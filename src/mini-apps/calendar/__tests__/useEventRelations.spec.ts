import { describe, it, expect, vi, beforeEach } from 'vitest';
import { ref } from 'vue';
import { setActivePinia, createPinia } from 'pinia';
import { useEventRelations } from '../composables/useEventRelations';
import type { EventFormData } from '../types';

// `confirmDelete` reads "Ask before deleting" from the app store; off here.
beforeEach(() => setActivePinia(createPinia()));

/**
 * A note deleted from inside an event used to be unlinked after a dialog of
 * its own — the same note that, deleted from Notes, went to the Trash. Now it
 * is an ordinary delete: off the list at once, trashed when the undo window
 * closes, and back on Undo without the file having been touched.
 */
describe('deleting a note linked to an event', () => {
  const note = { id: 'Notes/standup.md', title: 'Standup notes', node_type: 'note' };

  function harness() {
    const ns = {
      trashNode: vi.fn(async () => '.trash/Notes/standup.md'),
      deleteNode: vi.fn(async () => {}),
      writeNode: vi.fn(async () => {}),
    };
    const form = ref({
      id: 'Events/a.md', title: 'Standup', isEdit: true,
      relations: ['[Standup notes](synabit://note/Notes/standup.md)'],
    } as unknown as EventFormData);
    const rel = useEventRelations(ns, form, () => {}, () => {});
    rel.eventBacklinks.value = [note];
    return { ns, form, rel };
  }

  it('trashes it when the window closes, never unlinks it', async () => {
    const h = harness();
    await h.rel.deleteRelationNode(note);
    expect(h.rel.eventBacklinks.value, 'off the list at once').toEqual([]);
    expect(h.ns.trashNode, 'nothing touched yet').not.toHaveBeenCalled();

    await h.rel.relationUndo.commit();
    expect(h.ns.trashNode).toHaveBeenCalledWith({ relPath: 'Notes/standup.md' });
    expect(h.ns.deleteNode).not.toHaveBeenCalled();
    expect(h.form.value.relations, 'and the event no longer links to it').toEqual([]);
  });

  it('puts it back on Undo', async () => {
    const h = harness();
    await h.rel.deleteRelationNode(note);
    h.rel.relationUndo.undo();
    expect(h.rel.eventBacklinks.value).toEqual([note]);
    await h.rel.relationUndo.commit();
    expect(h.ns.trashNode).not.toHaveBeenCalled();
  });

  it('leaves another event alone if the form moved on before the window closed', async () => {
    const h = harness();
    await h.rel.deleteRelationNode(note);
    h.form.value = { id: 'Events/b.md', relations: ['x'] } as unknown as EventFormData;
    await h.rel.relationUndo.commit();
    expect(h.ns.trashNode).toHaveBeenCalledOnce();
    expect(h.ns.writeNode).not.toHaveBeenCalled();
    expect(h.form.value.relations).toEqual(['x']);
  });
});
