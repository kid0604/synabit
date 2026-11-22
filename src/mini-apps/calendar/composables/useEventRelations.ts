import { ref, computed } from 'vue';
import type { Ref } from 'vue';
import type { EventFormData } from '../types';
import { buildEventPayload } from '../helpers';
import { logger } from '../../../utils/logger';
import { i18n } from '../../../i18n';
import { confirmDelete } from '../../../composables/useConfirmDelete';
import { useUndoableAction } from '../../../composables/useUndoableAction';
import { openCheckboxes } from '../checkboxes';
import type { NoteCheckbox } from '../checkboxes';

export function useEventRelations(
    ns: any,
    eventForm: Ref<EventFormData>,
    closeEventForm: () => void,
    emit: (e: 'open-node', id: string, type: string) => void,
) {
    const eventBacklinks = ref<{ id: string, title: string, node_type: string }[]>([]);
    const isCreatingNote = ref(false);
    const newNoteTitle = ref('');

    // ── Who was there ───────────────────────────────────────
    //
    // Attendees are person nodes, not email addresses. That is the whole
    // difference: an address can be shown next to a meeting, but a node can be
    // asked "and when else did we meet?".
    const peopleQuery = ref('');
    const peopleMatches = ref<{ id: string, title: string }[]>([]);
    const isAddingPerson = ref(false);

    const searchPeople = async () => {
        const text = peopleQuery.value.trim();
        if (!text) { peopleMatches.value = []; return; }
        try {
            const found: any[] = await ns.getNodeSummaries('person');
            const needle = text.toLowerCase();
            peopleMatches.value = found
                .filter((p: any) => (p.title || '').toLowerCase().includes(needle))
                .slice(0, 8)
                .map((p: any) => ({ id: p.id, title: p.title }));
        } catch (e) {
            logger.error('Could not look up people:', e);
            peopleMatches.value = [];
        }
    };

    /** The people this event already names. */
    const eventPeople = computed(() =>
        eventRelations.value.filter(r => r.node_type === 'person'));

    const addPerson = async (person: { id: string, title: string }) => {
        const mention = `[${person.title}](synabit://person/${person.id})`;
        eventForm.value.relations = eventForm.value.relations || [];
        if (!eventForm.value.relations.some(link => link.includes(person.id))) {
            eventForm.value.relations.push(mention);
        }
        peopleQuery.value = '';
        peopleMatches.value = [];
        isAddingPerson.value = false;

        // Saved straight away, because the graph edge is what makes the
        // question answerable and a link that only exists in an open form
        // answers nothing.
        if (eventForm.value.isEdit && eventForm.value.id) {
            await ns.writeNode(buildEventPayload(eventForm.value, {
                relPath: eventForm.value.id,
                silent: true,
            }));
            if (eventForm.value.title && eventForm.value.id) {
                await loadEventBacklinks(eventForm.value.title, eventForm.value.id);
            }
        }
    };

    const removePerson = async (id: string) => {
        eventForm.value.relations = (eventForm.value.relations || [])
            .filter(link => !link.includes(id));
        eventBacklinks.value = eventBacklinks.value.filter(n => n.id !== id);
        if (eventForm.value.isEdit && eventForm.value.id) {
            await ns.writeNode(buildEventPayload(eventForm.value, {
                relPath: eventForm.value.id,
                silent: true,
            }));
        }
    };

    const loadEventBacklinks = async (title: string, id: string) => {
        try {
            eventBacklinks.value = await ns.getLinkedNodes(title, id);
        } catch (e) {
            console.error("Failed to load event backlinks", e);
            eventBacklinks.value = [];
        }
    };

    const eventRelations = computed(() => {
        const items = [...eventBacklinks.value];
        if (eventForm.value.relations && eventForm.value.relations.length > 0) {
            const mdLinkRe = /\[([^\]]+)\]\(synabit:\/\/(note|node|person|task|quickcap|event)\/([^)]+)\)/;
            for (const link of eventForm.value.relations) {
                const match = mdLinkRe.exec(link);
                if (match) {
                    const title = match[1];
                    const type = match[2];
                    const id = match[3];
                    if (!items.find(n => n.id === id)) {
                        items.push({ id, title, node_type: type });
                    }
                }
            }
        }
        return items;
    });

    const createMeetingNote = async () => {
        if (!newNoteTitle.value.trim() || !eventForm.value.title) return;
        try {
            const relPath = `Notes/note_${Date.now()}.md`;
            await ns.writeNode({
                relPath,
                nodeType: 'note',
                title: newNoteTitle.value.trim(),
                properties: {},
                content: ``,
                eventType: 'created',
            });
            
            const noteMention = `[${newNoteTitle.value.trim()}](synabit://note/${relPath})`;
            eventForm.value.relations = eventForm.value.relations || [];
            eventForm.value.relations.push(noteMention);
            
            isCreatingNote.value = false;
            newNoteTitle.value = '';
            
            if (eventForm.value.id) {
                // Auto-save the event so the graph edge is created immediately
                await ns.writeNode(buildEventPayload(eventForm.value, {
                    relPath: eventForm.value.id,
                    silent: true,
                }));
                await loadEventBacklinks(eventForm.value.title, eventForm.value.id);
            }
        } catch (e) {
            console.error("Failed to create note", e);
        }
    };

    /**
     * Delete a note or board linked to the event, as it would be deleted from
     * Notes or the whiteboard: off the list at once, into the Trash when the
     * undo window closes, and only "Ask before deleting" in front of it. It
     * used to unlink the file after a dialog of its own, so the same note was
     * recoverable from one app and gone for good from this one.
     *
     * The event form is a dialog over the calendar, so its toast is elevated
     * (`relationUndo`, drawn by CalendarApp). The event's link to the note is
     * taken out when the window closes, and only if that event is still the
     * one open: the form is what holds its relations.
     */
    // No `onError`: a failure puts the row back and the shared notice says so.
    const relationUndo = useUndoableAction();

    const deleteRelationNode = async (bl: { id: string; title: string; node_type: string }) => {
        if (!(await confirmDelete({ name: bl.title || undefined }))) return;
        const eventId = eventForm.value.id;
        const at = eventBacklinks.value.findIndex(n => n.id === bl.id);
        if (at === -1) return;
        eventBacklinks.value = eventBacklinks.value.filter(n => n.id !== bl.id);
        const sameEvent = () => !!eventId && eventForm.value.id === eventId;

        await relationUndo.run(
            i18n.global.t('common.deleted_item', { name: bl.title }),
            async () => {
                await ns.trashNode({ relPath: bl.id });
                const relations = eventForm.value.relations;
                if (!sameEvent() || !relations) return;
                const kept = relations.filter(link => !link.includes(bl.id));
                if (kept.length === relations.length) return;
                eventForm.value.relations = kept;
                // Not the delete failing if this does: the note is in the Trash.
                try {
                    await ns.writeNode(buildEventPayload(eventForm.value, { relPath: eventId, silent: true }));
                } catch (e) {
                    logger.error('Trashed the note but could not unlink it from the event', e);
                }
            },
            () => {
                if (!sameEvent() || eventBacklinks.value.some(n => n.id === bl.id)) return;
                const next = [...eventBacklinks.value];
                next.splice(Math.min(at, next.length), 0, bl);
                eventBacklinks.value = next;
            },
        );
    };

    const openLinkedNote = (id: string, type: string) => {
        closeEventForm();
        emit('open-node', id, type);
    };

    // ── What came out of the meeting ────────────────────────
    //
    // The boxes somebody ticked into a meeting note, offered as tasks. Read,
    // never inferred: `- [ ] call Anh back` is an action because markdown says
    // so, and a note full of prose produces nothing rather than a guess.
    const noteActions = ref<{ noteId: string; noteTitle: string; box: NoteCheckbox }[]>([]);
    const isMakingTasks = ref(false);

    const loadNoteActions = async () => {
        const notes = eventRelations.value.filter(r => r.node_type === 'note');
        const found: { noteId: string; noteTitle: string; box: NoteCheckbox }[] = [];
        for (const note of notes) {
            try {
                const full = await ns.getNode(note.id);
                const body = typeof full?.content === 'string' ? full.content : '';
                for (const box of openCheckboxes(body)) {
                    found.push({ noteId: note.id, noteTitle: note.title, box });
                }
            } catch (e) {
                logger.error('Could not read a linked note:', e);
            }
        }
        noteActions.value = found;
    };

    /**
     * Turn the chosen boxes into tasks that point back at both the meeting and
     * the note they came out of, so "why is this on my list" has an answer.
     */
    const makeTasksFromNotes = async (chosen: number[]): Promise<number> => {
        if (chosen.length === 0) return 0;
        isMakingTasks.value = true;
        let made = 0;
        try {
            for (const index of chosen) {
                const item = noteActions.value[index];
                if (!item) continue;
                const links = [`[${eventForm.value.title}](synabit://event/${eventForm.value.id})`];
                if (item.noteId) links.push(`[${item.noteTitle}](synabit://note/${item.noteId})`);
                try {
                    await ns.writeNode({
                        relPath: `Tasks/${crypto.randomUUID()}.md`,
                        title: item.box.text,
                        nodeType: 'task',
                        properties: { status: 'todo', relations: links },
                        content: '',
                        eventType: 'created',
                    });
                    made++;
                } catch (e) {
                    logger.error('Could not create a task from a note:', e);
                }
            }
        } finally {
            isMakingTasks.value = false;
        }
        return made;
    };

    const resetEventBacklinks = () => { eventBacklinks.value = []; noteActions.value = []; };
    const resetCreatingNote = () => { isCreatingNote.value = false; };

    return {
        eventBacklinks, isCreatingNote, newNoteTitle,
        eventRelations, eventPeople,
        noteActions, isMakingTasks, loadNoteActions, makeTasksFromNotes,
        peopleQuery, peopleMatches, isAddingPerson, searchPeople, addPerson, removePerson,
        loadEventBacklinks, createMeetingNote, deleteRelationNode, openLinkedNote,
        relationUndo,
        resetEventBacklinks, resetCreatingNote,
    };
}
