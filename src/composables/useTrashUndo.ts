import { invoke } from '@tauri-apps/api/core';
import { i18n } from '../i18n';
import { logger } from '../utils/logger';
import { showAppNotice } from './useAppNotice';
import { useEventBus } from './useEventBus';
import { useUndoableAction } from './useUndoableAction';

/**
 * The Undo for a delete that has already gone to the Trash.
 *
 * Most deletes hold the thing back through the undo window and write nothing
 * until it closes (`useUndoableAction`). A few cannot: the delete happens in a
 * sheet or a dialog that closes with it, so a toast of its own would vanish
 * with the sheet, or in a screen that reloads its list from the vault at once.
 * Those trash first and offer this instead: the same toast, the same ten
 * seconds, and Undo restores from the Trash. That is safe against sync — a
 * restore pushed after the tombstone is applied after it everywhere; see
 * `commands/trash.rs`.
 *
 * One toast for the whole app, drawn by `TrashUndoHost` in App.vue and lifted
 * above dialogs, since the sheets and dialogs that use it are why it exists.
 * Made outside any component, so the window is a timer and nothing more:
 * there is nothing waiting to be written when the app is hidden.
 */
export const trashUndo = useUndoableAction();

/**
 * Offer Undo for something just moved to the Trash at `trashedTo`.
 * `onRestored` is the caller's reload; the bus is told too, for any list that
 * listens rather than being called.
 */
export function offerTrashUndo(options: {
  vaultPath: string;
  name: string;
  trashedTo: string;
  onRestored?: () => unknown;
}) {
  const { vaultPath, name, trashedTo, onRestored } = options;
  const t = i18n.global.t;
  void trashUndo.run(
    name ? t('common.deleted_item', { name }) : t('common.deleted_count', { count: 1 }, 1),
    () => {},
    () => {
      invoke<string>('restore_from_trash', { vaultPath, trashPath: trashedTo })
        .then(async (restoredTo) => {
          useEventBus().emit('node:created', { nodeType: '', id: restoredTo, title: name });
          await onRestored?.();
        })
        .catch((e) => {
          logger.error('Could not restore from the trash', e);
          showAppNotice(t('common.undo_restore_failed'), 'error');
        });
    },
  );
}
