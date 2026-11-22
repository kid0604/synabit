import { describe, it, expect, vi, beforeEach } from 'vitest';
import { computed } from 'vue';
import { useEventForm } from '../composables/useEventForm';
import { indexOccurrencesByDate } from '../helpers';
import type { EventMetadata } from '../types';
import type { EventsInRange } from '../../../types/ipc';
import { appNotices } from '../../../composables/useAppNotice';
import { setActivePinia, createPinia } from 'pinia';
import { useAppStore } from '../../../stores/useAppStore';
import { pendingDeleteQuestion, answerDeleteQuestion } from '../../../composables/useConfirmDelete';

// `confirmDelete` reads "Ask before deleting" from the app store.
beforeEach(() => setActivePinia(createPinia()));


const event = (over: Partial<EventMetadata>): EventMetadata => ({
    id: 'Events/a.md', title: 'Standup', is_all_day: false,
    start_at: '2026-03-02T09:00', end_at: '2026-03-02T09:15',
    location: '', tags: [], content: '', created_at: '',
    relations: [], recurrence: 'none', recurrence_end_at: '', exceptions: [],
    series_id: '', reminders: [],
    ...over,
});

/** `Array.prototype.at` is newer than this project's `lib` target. */
const last = <T>(xs: T[]): T => xs[xs.length - 1];

function harness(events: EventMetadata[] = []) {
    const writes: any[] = [];
    const deletes: any[] = [];
    const ns = {
        writeNode: vi.fn(async (p: any) => { writes.push(p); }),
        deleteNode: vi.fn(async (p: any) => { deletes.push(p); }),
        // What a delete the user asked for uses: the Trash, not an unlink.
        trashNode: vi.fn(async (p: any) => { deletes.push(p); return `.trash/${p.relPath}`; }),
        // The series is fetched, not filtered out of what is on screen: a
        // split-off occurrence can fall outside the days being shown.
        getEventSeries: vi.fn(async (rootId: string) =>
            events.filter(e => e.id === rootId || e.series_id === rootId)),
        getNode: vi.fn(async (id: string) => events.find(e => e.id === id) ?? null),
    };
    const form = useEventForm(
        ns,
        computed(() => '2026-03-02'),
        async () => {}, async () => {}, () => {}, () => {},
    );
    return { form, ns, writes, deletes };
}

describe('reminders', () => {
    let h: ReturnType<typeof harness>;
    beforeEach(() => { h = harness(); h.form.openAddEventModal(); });

    /**
     * The regression. The select fires `update:reminderPreset` and
     * `add-reminder` in the same tick, so choosing "Custom…" ran `addReminder`
     * while the text box was still empty. It cleared the preset, the box's
     * `v-if` never became true, and custom reminders were unreachable.
     */
    it('choosing Custom keeps the box open instead of closing it', () => {
        h.form.reminderPreset.value = 'custom';
        h.form.addReminder();
        expect(h.form.reminderPreset.value).toBe('custom');
        expect(h.form.eventForm.value.reminders).toEqual([]);
        expect(h.form.reminderError.value).toBe('');
    });

    it('accepts a custom offset once one has been typed', () => {
        h.form.reminderPreset.value = 'custom';
        h.form.customReminder.value = '45m';
        h.form.addReminder();
        expect(h.form.eventForm.value.reminders).toEqual(['45m']);
        expect(h.form.reminderPreset.value).toBe('');
        expect(h.form.customReminder.value).toBe('');
    });

    it('explains a malformed offset in the form rather than an alert', () => {
        h.form.reminderPreset.value = 'custom';
        h.form.customReminder.value = 'soon';
        h.form.addReminder();
        expect(h.form.eventForm.value.reminders).toEqual([]);
        expect(h.form.reminderError.value).not.toBe('');
        expect(h.form.reminderPreset.value).toBe('custom'); // still editable
    });

    it('adds a preset straight away and does not duplicate it', () => {
        h.form.reminderPreset.value = '15m';
        h.form.addReminder();
        h.form.reminderPreset.value = '15m';
        h.form.addReminder();
        expect(h.form.eventForm.value.reminders).toEqual(['15m']);
    });
});

describe('validation', () => {
    it('refuses an event that ends before it starts, and says so', async () => {
        const h = harness();
        h.form.openAddEventModal();
        h.form.eventForm.value.title = 'Retro';
        h.form.eventForm.value.start_at = '2026-03-02T15:00';
        h.form.eventForm.value.end_at = '2026-03-02T14:00';

        expect(h.form.formError.value).not.toBe('');
        await h.form.submitEvent();
        expect(h.ns.writeNode).not.toHaveBeenCalled();
        expect(h.form.showErrors.value).toBe(true);
        expect(h.form.showEventForm.value).toBe(true);
    });

    it('refuses a repeat that ends before the event starts', () => {
        const h = harness();
        h.form.openAddEventModal();
        h.form.eventForm.value.title = 'Standup';
        h.form.eventForm.value.start_at = '2026-03-02T09:00';
        h.form.eventForm.value.end_at = '2026-03-02T09:15';
        h.form.eventForm.value.recurrence = {
            freq: 'weekly', interval: 1, byDay: ['MO'],
            endMode: 'until', until: '2026-02-01', count: 10,
        };
        expect(h.form.formError.value).not.toBe('');
    });

    /**
     * `FREQ=WEEKLY` with no `BYDAY` is legal — it means "weekly on the day it
     * starts" — and is what nearly every calendar exports. Refusing it made
     * every imported weekly event impossible to edit or drag.
     */
    it('accepts a weekly rule that names no weekday, because that is a real rule', async () => {
        const h = harness();
        h.form.openAddEventModal();
        h.form.eventForm.value.title = 'Standup';
        h.form.eventForm.value.recurrence = {
            freq: 'weekly', interval: 1, byDay: [],
            endMode: 'never', until: '', count: 10,
        };
        expect(h.form.formError.value).toBe('');
        await h.form.submitEvent();
        expect(last(h.writes).properties.rrule).toBe('FREQ=WEEKLY');
    });

    it('lets a well formed event through', async () => {
        const h = harness();
        h.form.openAddEventModal();
        h.form.eventForm.value.title = 'Standup';
        expect(h.form.formError.value).toBe('');
        await h.form.submitEvent();
        expect(h.ns.writeNode).toHaveBeenCalledOnce();
    });
});

describe('editing a whole series', () => {
    /**
     * The data-loss bug. `exceptions` records both "the user cancelled this
     * occurrence" and "a split child covers this occurrence", and the merge
     * back used to clear the array wholesale — so cancelling one standup and
     * then editing the series brought the cancelled one back.
     */
    it('keeps an occurrence the user cancelled', async () => {
        const root = event({
            recurrence: 'weekly', start_at: '2026-03-02T09:00', end_at: '2026-03-02T09:15',
            exceptions: ['2026-03-16'],
        });
        const h = harness([root]);
        await h.form.openEditEventModal(root, '2026-03-09');
        h.form.eventForm.value.title = 'Standup (30m)';
        await h.form.submitEvent();          // opens the scope modal
        h.form.scopeSelection.value = 'all';
        await h.form.confirmScopeAction();

        const write = last(h.writes);
        expect(write.properties.exceptions).toEqual(['2026-03-16']);
    });

    /** A date a split child owned is free to come back when that child goes. */
    it('drops only the exception the deleted child was covering', async () => {
        const root = event({
            recurrence: 'weekly', start_at: '2026-03-02T09:00', end_at: '2026-03-02T09:15',
            exceptions: ['2026-03-16', '2026-03-23'],
        });
        const child = event({
            id: 'Events/b.md', series_id: 'Events/a.md',
            recurrence: 'none', start_at: '2026-03-23T11:00', end_at: '2026-03-23T11:30',
        });
        const h = harness([root, child]);
        await h.form.openEditEventModal(root, '2026-03-09');
        await h.form.submitEvent();
        h.form.scopeSelection.value = 'all';
        await h.form.confirmScopeAction();

        expect(h.deletes.map(d => d.relPath)).toEqual(['Events/b.md']);
        expect(last(h.writes).properties.exceptions).toEqual(['2026-03-16']);
    });
});

describe('taking a drag back', () => {
    const meeting = () => event({
        id: 'Events/m.md',
        start_at: '2026-03-10T09:00', end_at: '2026-03-10T10:00',
    });

    it('remembers where a plain event came from, and puts it back there', async () => {
        const ev = meeting();
        const h = harness([ev]);
        await h.form.rescheduleEvent(ev, '2026-03-10', '2026-03-10T14:00', '2026-03-10T15:00');

        expect(last(h.writes).properties.start_at).toBe('2026-03-10T14:00');
        expect(h.form.lastMove.value).not.toBeNull();

        expect(await h.form.undoMove()).toBe(true);
        const back = last(h.writes).properties;
        expect(back.start_at).toBe('2026-03-10T09:00');
        expect(back.end_at).toBe('2026-03-10T10:00');
    });

    /**
     * A series goes through the this/following/all question and may have been
     * split into a new node on the way. Offering an undo that quietly does
     * something else is worse than not offering one.
     */
    it('offers nothing to undo after moving one occurrence of a series', async () => {
        const series = event({
            id: 'Events/s.md', rrule: 'FREQ=WEEKLY',
            start_at: '2026-03-02T09:00', end_at: '2026-03-02T09:15',
        });
        const h = harness([series]);
        await h.form.rescheduleEvent(series, '2026-03-09', '2026-03-09T11:00', '2026-03-09T11:15');

        expect(h.form.showScopeModal.value).toBe(true);
        expect(h.form.lastMove.value).toBeNull();
    });

    it('can only be taken back once', async () => {
        const ev = meeting();
        const h = harness([ev]);
        await h.form.rescheduleEvent(ev, '2026-03-10', '2026-03-10T14:00', '2026-03-10T15:00');
        expect(await h.form.undoMove()).toBe(true);
        expect(await h.form.undoMove()).toBe(false);
    });

    /** Somebody else's calendar was never moved, so there is nothing to put back. */
    it('has nothing to undo for a subscribed event', async () => {
        const theirs = event({ id: 'subscription:s1/x', subscription_id: 's1' });
        const h = harness([theirs]);
        await h.form.rescheduleEvent(theirs, '2026-03-10', '2026-03-10T14:00', '2026-03-10T15:00');
        expect(h.writes).toHaveLength(0);
        expect(h.form.lastMove.value).toBeNull();
    });
});

describe('trimming a series from a given day', () => {
    /**
     * `toISOString()` on a local midnight reads as the previous day anywhere
     * east of Greenwich, so "delete this and following" set the end one day
     * early and took an extra occurrence with it.
     */
    it('ends the parent on the day before, in local time', async () => {
        const root = event({ recurrence: 'weekly', start_at: '2026-03-02T09:00', end_at: '2026-03-02T09:15' });
        const h = harness([root]);
        await h.form.deleteEvent(root, '2026-03-23');
        h.form.scopeSelection.value = 'following';
        await h.form.confirmScopeAction();

        const written = last(h.writes).properties;
        expect(written.rrule).toBe('FREQ=WEEKLY;UNTIL=20260322');
        // The legacy pair is removed on write, so nothing is left to disagree.
        expect(written.recurrence).toBeNull();
        expect(written.recurrence_end_at).toBeNull();
    });
});

/**
 * Every event a user can click on came out of `indexOccurrencesByDate`, and
 * what the vault sends is an `EventSummary`: it has an `id` and nothing called
 * `path`. The fixtures above used to set a `path` as well, which is how a
 * delete that called `delete_node_file` with `undefined` — failing into a
 * `logger.error` and leaving the event on screen — and an edit that saw "no
 * path" as "new event" and wrote a duplicate both passed a green suite.
 *
 * So these two take their event from that seam rather than from a fixture.
 */
describe('an event as it actually arrives from the vault', () => {
    const fromTheVault = (): EventMetadata => {
        const range: EventsInRange = {
            events: [{
                id: 'Events/a.md', title: 'Standup', is_all_day: false,
                start_at: '2026-03-02T09:00', end_at: '2026-03-02T09:15',
                location: '', tags: [], tzid: '', colour: '', subscription_id: '',
                rrule: '', recurrence: '', recurrence_end_at: '',
                series_id: '', exceptions: [], reminders: [], relations: [], created_at: '',
            }],
            occurrences: [{
                date: '2026-03-02', event: 0,
                start_at: '2026-03-02T09:00', end_at: '2026-03-02T09:15',
            }],
        };
        return indexOccurrencesByDate(range).get('2026-03-02')![0];
    };

    it('moves the file the event came from to the Trash, once the undo window closes', async () => {
        const ev = fromTheVault();
        const h = harness([ev]);
        await h.form.deleteEvent(ev, '2026-03-02');

        // Gone from the screen at once, still on disk.
        expect(h.form.heldEventIds.value.has('Events/a.md')).toBe(true);
        expect(h.deletes).toEqual([]);

        await h.form.eventUndo.commit();
        expect(h.deletes.map(d => d.relPath)).toEqual(['Events/a.md']);
        expect(h.ns.trashNode, 'trashed, never unlinked').toHaveBeenCalledOnce();
        expect(h.ns.deleteNode).not.toHaveBeenCalled();
        expect(h.form.heldEventIds.value.size).toBe(0);
    });

    it('asks nothing when "Ask before deleting" is off', async () => {
        const ev = fromTheVault();
        const h = harness([ev]);
        await h.form.deleteEvent(ev, '2026-03-02');
        expect(pendingDeleteQuestion.value).toBeNull();
        expect(h.form.heldEventIds.value.has('Events/a.md')).toBe(true);
    });

    it('asks first when "Ask before deleting" is on, and leaves the event alone on no', async () => {
        useAppStore().confirmBeforeDelete = true;
        const ev = fromTheVault();
        const h = harness([ev]);
        const closed = vi.fn();
        const going = h.form.deleteEvent(ev, '2026-03-02', closed);
        expect(pendingDeleteQuestion.value).toMatchObject({ name: 'Standup', toTrash: true });
        answerDeleteQuestion(false);
        await going;
        expect(closed).not.toHaveBeenCalled();
        expect(h.form.heldEventIds.value.has('Events/a.md')).toBe(false);
        await h.form.eventUndo.commit();
        expect(h.deletes).toEqual([]);

        const again = h.form.deleteEvent(ev, '2026-03-02', closed);
        answerDeleteQuestion(true);
        await again;
        expect(closed).toHaveBeenCalledOnce();
        expect(h.form.heldEventIds.value.has('Events/a.md')).toBe(true);
    });

    it('puts a deleted event back on Undo and never touches the file', async () => {
        const ev = fromTheVault();
        const h = harness([ev]);
        await h.form.deleteEvent(ev, '2026-03-02');
        h.form.eventUndo.undo();

        expect(h.form.heldEventIds.value.size).toBe(0);
        await h.form.eventUndo.commit();
        expect(h.deletes).toEqual([]);
    });

    /**
     * The delete used to swallow every error: the event stayed gone from the
     * screen, stayed in the vault, and nobody was told.
     */
    it('brings the event back and says so when the delete fails', async () => {
        appNotices.value = [];
        const ev = fromTheVault();
        const h = harness([ev]);
        h.ns.trashNode.mockRejectedValueOnce(new Error('read-only vault'));
        await h.form.deleteEvent(ev, '2026-03-02');

        await h.form.eventUndo.commit();
        expect(h.form.heldEventIds.value.size).toBe(0);
        expect(appNotices.value.map(n => n.kind)).toEqual(['error']);
    });

    it('does not call a delete failed because the reload after it did', async () => {
        appNotices.value = [];
        const ev = fromTheVault();
        const deletes: string[] = [];
        const ns = {
            writeNode: vi.fn(async () => {}),
            trashNode: vi.fn(async (p: any) => { deletes.push(p.relPath); return ''; }),
            getEventSeries: vi.fn(async () => [ev]),
            getNode: vi.fn(async () => ev),
        };
        const form = useEventForm(
            ns, computed(() => '2026-03-02'),
            async () => { throw new Error('index busy'); },
            async () => {}, () => {}, () => {},
        );
        await form.deleteEvent(ev, '2026-03-02');
        await form.eventUndo.commit();

        expect(deletes).toEqual(['Events/a.md']);
        expect(appNotices.value).toEqual([]);
    });

    it('saves an edit over that file rather than writing a second one', async () => {
        const ev = fromTheVault();
        const h = harness([ev]);
        await h.form.openEditEventModal(ev, '2026-03-02');
        h.form.eventForm.value.location = 'Room 2';
        await h.form.submitEvent();

        expect(h.writes.map(w => w.relPath)).toEqual(['Events/a.md']);
    });
});
