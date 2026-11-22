import { describe, it, expect } from 'vitest';
import { readFileSync, readdirSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';

// Vitest runs this under Node; the app's tsconfig does not know that.
declare const __dirname: string;

/**
 * Every delete in the app, and the way back from it.
 *
 * Deletes drifted apart once already: one screen asked in a dialog, the next
 * deleted on the click with nothing behind it, a third had an Undo, and the
 * setting "Ask before deleting" promised the same thing everywhere while
 * meaning it in half the places. The rule since is one rule:
 *
 * - **ordinary** — one press, off the screen at once, an Undo toast, and the
 *   Trash behind it where the thing is a file. Only `confirmDelete` (the
 *   app-wide "Ask before deleting", off by default) stands in front of it.
 * - **asks** — the delete is final, or reaches far past the thing pointed at
 *   (a tag across every file, a field across a kind, the Trash emptied), so
 *   it always asks and the question says what it will touch.
 * - **not a delete** — the app tidying after itself, a primitive, or a switch
 *   that is turned back on rather than restored.
 *
 * This test holds that rule in place. Every file that calls a delete is named
 * below with the reason it is allowed to; a new one fails until somebody
 * decides which of the three it is. For an ordinary delete it checks the
 * screen that starts it: that it goes through `confirmDelete`, and that it has
 * its way back.
 */

type Entry =
  | { kind: 'ordinary'; gate: string[]; wayBack: string }
  | { kind: 'asks'; why: string }
  | { kind: 'not-a-delete'; why: string };

/** Undo held through the window, or the Trash's Undo for a delete already moved. */
const UNDO = 'useUndoableAction(';
const TRASH_UNDO = 'offerTrashUndo(';

const DELETES: Record<string, Entry> = {
  // ── The machinery itself ──────────────────────────────────────────
  'composables/useNodeService.ts': { kind: 'not-a-delete', why: 'trashNode / deleteNode, the primitives' },
  'composables/useTrashUndo.ts': { kind: 'not-a-delete', why: 'the Undo: restore_from_trash' },
  'App.vue': { kind: 'not-a-delete', why: 'purge_trash of what has sat 30 days in the Trash' },
  'shared/components/TrashPanel.vue': { kind: 'asks', why: 'Delete forever: nothing behind it' },
  'shared/components/SyncConflictsDialog.vue': { kind: 'not-a-delete', why: 'trashes only copies identical to the one kept' },
  'stores/useAppLockStore.ts': { kind: 'not-a-delete', why: 'turning the app lock off, behind the PIN' },

  // ── Ordinary deletes ──────────────────────────────────────────────
  'mini-apps/note/composables/useNoteDelete.ts': { kind: 'ordinary', gate: ['mini-apps/note/NoteApp.vue'], wayBack: '<UndoToast' },
  'mini-apps/note/NoteDuplicatesModal.vue': { kind: 'ordinary', gate: ['mini-apps/note/NoteDuplicatesModal.vue'], wayBack: TRASH_UNDO },
  'mini-apps/task/composables/useTaskDelete.ts': { kind: 'ordinary', gate: ['mini-apps/task/composables/useTaskCrud.ts'], wayBack: 'useTaskDelete(' },
  'mini-apps/task/composables/useProjectManager.ts': { kind: 'ordinary', gate: ['mini-apps/task/composables/useProjectManager.ts'], wayBack: UNDO },
  'mini-apps/task/composables/useTaskFilters.ts': { kind: 'ordinary', gate: ['mini-apps/task/TaskApp.vue'], wayBack: TRASH_UNDO },
  'mini-apps/quickcap/QuickCapApp.vue': { kind: 'ordinary', gate: ['mini-apps/quickcap/QuickCapApp.vue'], wayBack: UNDO },
  'mini-apps/people/PeopleApp.vue': { kind: 'ordinary', gate: ['mini-apps/people/PeopleApp.vue'], wayBack: TRASH_UNDO },
  'mini-apps/people/TimelineTab.vue': { kind: 'ordinary', gate: ['mini-apps/people/TimelineTab.vue'], wayBack: TRASH_UNDO },
  'shared/components/MomentSheet.vue': { kind: 'ordinary', gate: ['shared/components/MomentSheet.vue'], wayBack: TRASH_UNDO },
  'mini-apps/things/composables/useThingsRowActions.ts': { kind: 'ordinary', gate: ['mini-apps/things/ThingsApp.vue'], wayBack: '<UndoToast' },
  'mini-apps/things/composables/useThingsViews.ts': { kind: 'ordinary', gate: ['mini-apps/things/ThingsApp.vue'], wayBack: TRASH_UNDO },
  'mini-apps/whiteboard/composables/useWhiteboardStore.ts': { kind: 'ordinary', gate: ['mini-apps/whiteboard/WhiteboardApp.vue'], wayBack: UNDO },
  'mini-apps/whiteboard/shapeLibraries.ts': { kind: 'ordinary', gate: ['mini-apps/whiteboard/WhiteboardApp.vue'], wayBack: TRASH_UNDO },
  'mini-apps/files/composables/useFileStore.ts': { kind: 'ordinary', gate: ['mini-apps/files/FilesApp.vue'], wayBack: UNDO },
  'mini-apps/files/composables/usePdfAnnotations.ts': { kind: 'ordinary', gate: ['mini-apps/files/viewers/PdfFileViewer.vue'], wayBack: UNDO },
  'mini-apps/feeds/composables/useArticleService.ts': {
    kind: 'ordinary',
    gate: ['mini-apps/feeds/FeedsApp.vue', 'mini-apps/feeds/components/ArticleReader.vue'],
    wayBack: UNDO,
  },
  'mini-apps/calendar/CalendarApp.vue': { kind: 'ordinary', gate: ['mini-apps/calendar/CalendarApp.vue'], wayBack: UNDO },
  'mini-apps/calendar/composables/useEventForm.ts': { kind: 'ordinary', gate: ['mini-apps/calendar/composables/useEventForm.ts'], wayBack: UNDO },
  'mini-apps/calendar/composables/useEventRelations.ts': { kind: 'ordinary', gate: ['mini-apps/calendar/composables/useEventRelations.ts'], wayBack: UNDO },
  'mini-apps/calendar/composables/useSubscriptions.ts': { kind: 'ordinary', gate: ['mini-apps/calendar/CalendarApp.vue'], wayBack: UNDO },
  'mini-apps/messages/MessagesApp.vue': { kind: 'ordinary', gate: ['mini-apps/messages/MessagesApp.vue'], wayBack: UNDO },
  'mini-apps/messages/composables/useSynRuns.ts': { kind: 'ordinary', gate: ['mini-apps/messages/components/RunInspector.vue'], wayBack: UNDO },
  'mini-apps/messages/composables/useSynMemory.ts': { kind: 'ordinary', gate: ['mini-apps/messages/components/RunInspector.vue'], wayBack: TRASH_UNDO },
  'mini-apps/messages/components/RoutinesPanel.vue': { kind: 'ordinary', gate: ['mini-apps/messages/components/RoutinesPanel.vue'], wayBack: UNDO },
  'mini-apps/messages/composables/useSynConnectors.ts': { kind: 'ordinary', gate: ['mini-apps/messages/components/SynConnectorSettings.vue'], wayBack: UNDO },
  'mini-apps/messages/composables/useSynDeclared.ts': { kind: 'ordinary', gate: ['mini-apps/messages/components/SynConnections.vue'], wayBack: UNDO },
  'mini-apps/safe/api.ts': { kind: 'ordinary', gate: ['mini-apps/safe/ItemDetail.vue'], wayBack: 'setTrashed(' },

  // ── Always asks ───────────────────────────────────────────────────
  'mini-apps/nexus/components/NexusTagManager.vue': { kind: 'asks', why: 'a tag is taken out of every file that carries it' },
  'shared/views/DeleteFieldDialog.vue': { kind: 'asks', why: 'a field across every node of a kind, counted first' },
  'shared/views/RemoveKindDialog.vue': { kind: 'asks', why: 'a kind across every node, counted first' },
  'shared/views/RenameKindDialog.vue': { kind: 'not-a-delete', why: 'counts with preview_delete_kind; renames' },
  'mini-apps/things/composables/useThingsSchema.ts': { kind: 'not-a-delete', why: 'a declaration moved when its kind is renamed or removed' },

  // ── Not deletes ───────────────────────────────────────────────────
  'mini-apps/note/nodes/ImageNode.vue': { kind: 'not-a-delete', why: "a block out of the editor; the editor's own undo" },
  'mini-apps/note/nodes/ImageGalleryNode.vue': { kind: 'not-a-delete', why: "a block out of the editor; the editor's own undo" },
  'mini-apps/note/nodes/TransclusionNodeView.vue': { kind: 'not-a-delete', why: "a block out of the editor; the editor's own undo" },
  'mini-apps/messages/components/SynMachine.vue': { kind: 'not-a-delete', why: 'closing a door Syn was let through; opened again, not restored' },
  'mini-apps/messages/composables/useSynModels.ts': { kind: 'not-a-delete', why: 'deleteModel: no screen calls it' },
  'mini-apps/finance/useStagedImports.ts': { kind: 'not-a-delete', why: 'staging dropped once its rows are in the ledger' },
  'mini-apps/utilities/api.ts': { kind: 'not-a-delete', why: 'a result nobody saved' },
};

const SRC = resolve(__dirname, '..');

/** Anything that removes, unlinks or trashes, by command name or through the node service. */
const DELETE_CALL =
  /invoke(?:<[^>]*>)?\(\s*'[a-z_]*(?:delete|remove|trash|purge|discard|forget)[a-z_]*'|\.(?:deleteNode|trashNode)\(/;

function sources(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return entry.name === '__tests__' ? [] : sources(path);
    return /\.(vue|ts)$/.test(entry.name) && !/\.(spec|test)\.ts$/.test(entry.name) ? [path] : [];
  });
}

const read = (rel: string) => readFileSync(join(SRC, rel), 'utf8');

describe('deletes', () => {
  it('names every file that deletes anything, and why', () => {
    const found = sources(SRC)
      .filter((path) => DELETE_CALL.test(readFileSync(path, 'utf8')))
      .map((path) => relative(SRC, path).replace(/\\/g, '/'))
      .sort();
    expect(found, 'a delete nobody has decided about, or an entry left behind').toEqual(Object.keys(DELETES).sort());
  });

  /**
   * The setting is one function, so it means the same thing everywhere, and
   * an ordinary delete is never without its way back.
   */
  it('puts every ordinary delete behind "Ask before deleting", with its way back', () => {
    const missing: string[] = [];
    for (const [file, entry] of Object.entries(DELETES)) {
      if (entry.kind !== 'ordinary') continue;
      for (const gate of entry.gate) {
        const text = read(gate);
        if (!text.includes('confirmDelete(')) missing.push(`${gate} (for ${file}): no confirmDelete`);
        if (!text.includes(entry.wayBack)) missing.push(`${gate} (for ${file}): no ${entry.wayBack}`);
      }
    }
    expect(missing).toEqual([]);
  });
});
