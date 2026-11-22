<script setup lang="ts">
/**
 * Where `offerTrashUndo` shows its toast. Mounted once, in App.vue, beside
 * `DeleteConfirmHost`. Elevated: the deletes that use it are made in sheets
 * and dialogs.
 */
import UndoToast from './UndoToast.vue';
import { trashUndo } from '../../composables/useTrashUndo';
import { i18n } from '../../i18n';

const t = i18n.global.t;
</script>

<template>
  <UndoToast
    :show="trashUndo.show.value"
    :restart-key="trashUndo.key.value"
    :message="trashUndo.message.value"
    :undo-label="t('common.undo')"
    :seconds="trashUndo.seconds"
    :hint="t('common.in_trash_hint')"
    elevated
    @undo="trashUndo.undo"
    @pause="trashUndo.pause"
    @resume="trashUndo.resume"
  />
</template>
