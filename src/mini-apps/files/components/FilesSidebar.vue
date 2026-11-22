<script setup lang="ts">
import { FolderOpen, FolderSync, X, Plus, Trash2, HardDrive, Camera, Bookmark,
  ImageIcon, Video, Music, Code, FileType, Copy, FilePlus2 } from 'lucide-vue-next';
import type { useFileStore } from '../composables/useFileStore';
import { computed } from 'vue';

const props = defineProps<{
  store: ReturnType<typeof useFileStore>;
  isOpen: boolean;
  /** Folders and collections waiting out an undo window: off the list, not yet removed. */
  held?: Set<string>;
}>();
const emit = defineEmits<{
  (e: 'update:isOpen', v: boolean): void;
  (e: 'showDuplicates'): void;
  (e: 'saveCollection'): void;
  /** The removal itself, with its undo, is FilesApp's: this sidebar comes and goes with the mode. */
  (e: 'removeSource', source: { id: string; name: string }): void;
  (e: 'deleteCollection', saved: { id: string; name: string }): void;
}>();

const shownSources = computed(() =>
  props.held?.size ? props.store.sources.value.filter(s => !props.held!.has(s.id)) : props.store.sources.value,
);
const shownCollections = computed(() =>
  props.held?.size ? props.store.collections.value.filter(c => !props.held!.has(c.id)) : props.store.collections.value,
);

const categories = ['Images', 'Documents', 'Videos', 'Audio', 'Code', 'Archives'] as const;
const catIcon = (t: string) => {
  if (t === 'Images') return ImageIcon;
  if (t === 'Videos') return Video;
  if (t === 'Audio') return Music;
  if (t === 'Code') return Code;
  return FileType;
};

</script>

<template>
  <div class="absolute md:relative inset-y-0 left-0 w-64 flex-shrink-0 bg-surface-alt dark:bg-surface-alt-dark border-r border-border dark:border-border-dark flex flex-col z-40 transition-transform duration-300 md:translate-x-0"
       :class="isOpen ? 'translate-x-0 shadow-2xl' : '-translate-x-full'">
    <div class="p-4 md:p-6 flex items-center justify-between">
      <div class="flex items-center gap-3">
        <button @click="store.syncAllSources" :class="{'animate-spin text-white': store.isScanning.value}" class="w-8 h-8 rounded-lg bg-accent flex items-center justify-center transition-all cursor-pointer text-white hover:scale-105 active:scale-95 shadow-lg shadow-accent/20" :aria-label="$t('file.sync_all')">
          <FolderSync class="w-4 h-4" />
        </button>
        <h1 class="font-bold text-lg tracking-tight text-gray-900 dark:text-white">{{ $t('file.title') }}</h1>
      </div>
      <button @click="emit('update:isOpen', false)" class="md:hidden p-1.5 rounded-md hover:bg-gray-100 dark:hover:bg-[#333] text-gray-500 dark:text-gray-400 transition-colors" :aria-label="$t('file.close_panel')">
        <X class="w-5 h-5" />
      </button>
    </div>

    <div v-if="store.textProgress.value" class="mx-4 mb-3 px-3 py-2 rounded-xl bg-emerald-50 dark:bg-emerald-500/10 text-xs">
      <span class="font-medium text-emerald-700 dark:text-emerald-300">
        {{ $t('file.reading_text') }} · {{ $t('file.reading_remaining', { count: store.textProgress.value.remaining.toLocaleString($i18n.locale) }) }}
      </span>
    </div>

    <div v-if="store.scanProgress.value" class="mx-4 mb-3 px-3 py-2 rounded-xl bg-accent/10 text-xs">
      <div class="flex items-center justify-between gap-2">
        <span class="font-medium text-accent dark:text-accent-dark truncate">
          {{ $t('file.scan_files', { count: store.scanProgress.value.indexed.toLocaleString($i18n.locale) }) }}
          <span v-if="store.scanProgress.value.hashed" class="opacity-70">· {{ $t('file.scan_read', { count: store.scanProgress.value.hashed.toLocaleString($i18n.locale) }) }}</span>
        </span>
        <button @click="store.stopScanning" class="text-accent dark:text-accent-dark hover:underline font-semibold cursor-pointer flex-shrink-0">{{ $t('file.scan_stop') }}</button>
      </div>
      <p class="text-xs text-muted dark:text-muted-dark truncate mt-0.5">{{ store.scanProgress.value.source }}</p>
    </div>

    <div class="flex-1 overflow-y-auto px-4 pb-6 space-y-8">
      <!-- Sources -->
      <div>
        <div class="flex items-center justify-between px-2 mb-2">
          <h3 class="text-xs font-bold text-gray-500 dark:text-gray-400 uppercase tracking-wider">{{ $t('file.locations') }}</h3>
          <div class="flex items-center gap-1">
            <button @click="store.importFiles" class="text-gray-500 dark:text-gray-400 hover:text-emerald-500 transition-colors cursor-pointer" :title="$t('file.import_files')"><FilePlus2 class="w-4 h-4" /></button>
            <button @click="store.addNewSource" class="text-gray-500 dark:text-gray-400 hover:text-accent transition-colors cursor-pointer" :title="$t('file.add_folder')"><Plus class="w-4 h-4" /></button>
          </div>
        </div>
        <div class="space-y-1">
          <button @click="store.activeSourceId.value = null; store.activeType.value = null; store.activeTag.value = null"
            class="w-full flex items-center gap-3 px-3 py-2 rounded-xl text-sm font-medium transition-all cursor-pointer"
            :class="!store.activeSourceId.value && !store.activeType.value ? 'bg-accent/10 text-accent dark:text-accent-dark' : 'hover:bg-gray-100 dark:hover:bg-white/5 text-gray-600 dark:text-gray-400'">
            <HardDrive class="w-4 h-4" /> {{ $t('file.all_files') }}
          </button>
          <div v-for="source in shownSources" :key="source.id" class="group relative">
            <button @click="store.activeSourceId.value = source.id; store.activeType.value = null; store.activeTag.value = null"
              class="w-full flex items-center gap-3 px-3 py-2 rounded-xl text-sm font-medium transition-all cursor-pointer"
              :class="store.activeSourceId.value === source.id ? 'bg-accent/10 text-accent dark:text-accent-dark' : 'hover:bg-gray-100 dark:hover:bg-white/5 text-gray-600 dark:text-gray-400'">
              <FolderOpen class="w-4 h-4" /> <span class="truncate">{{ source.name }}</span>
            </button>
            <button @click="emit('removeSource', source)" class="absolute right-2 top-1/2 -translate-y-1/2 md:opacity-0 opacity-100 group-hover:opacity-100 group-focus-within:opacity-100 pointer-coarse:opacity-100 p-1.5 hover:bg-red-100 dark:hover:bg-red-500/20 text-red-500 rounded-md transition-all cursor-pointer" :aria-label="$t('file.remove_source')">
              <Trash2 class="w-3.5 h-3.5" />
            </button>
          </div>

        </div>
      </div>

      <!-- Categories -->
      <div>
        <h3 class="text-xs font-bold text-gray-500 dark:text-gray-400 uppercase tracking-wider px-2 mb-2">{{ $t('file.categories') }}</h3>
        <div class="space-y-1">
          <button v-for="t in categories" :key="t"
            @click="store.activeType.value = t; store.activeSourceId.value = null; store.activeTag.value = null"
            class="w-full flex items-center gap-3 px-3 py-2 rounded-xl text-sm font-medium transition-all cursor-pointer"
            :class="store.activeType.value === t ? 'bg-accent/10 text-accent dark:text-accent-dark' : 'hover:bg-gray-100 dark:hover:bg-white/5 text-gray-600 dark:text-gray-400'">
            <component :is="catIcon(t)" class="w-4 h-4" /> {{ t }}
          </button>
        </div>
      </div>

      <!-- Duplicates -->
      <div>
        <h3 class="text-xs font-bold text-gray-500 dark:text-gray-400 uppercase tracking-wider px-2 mb-2">{{ $t('file.tools') }}</h3>
        <button @click="$emit('showDuplicates')"
          class="w-full flex items-center gap-3 px-3 py-2 rounded-xl text-sm font-medium transition-all cursor-pointer hover:bg-gray-100 dark:hover:bg-white/5 text-gray-600 dark:text-gray-400">
          <Copy class="w-4 h-4" />
          <span>{{ $t('file.duplicates') }}</span>
          <span v-if="store.duplicateReport.value?.total_groups" class="ml-auto px-1.5 py-0.5 bg-amber-100 dark:bg-amber-500/20 text-amber-600 dark:text-amber-400 rounded text-xs font-bold">
            {{ store.duplicateReport.value.total_groups }}
          </span>
        </button>
      </div>

      <!-- Collections -->
      <div>
        <div class="flex items-center justify-between px-2 mb-2">
          <h3 class="text-xs font-bold text-gray-500 dark:text-gray-400 uppercase tracking-wider">{{ $t('file.collections') }}</h3>
          <button @click="emit('saveCollection')" class="text-gray-500 dark:text-gray-400 hover:text-accent transition-colors cursor-pointer" :title="$t('file.save_collection')">
            <Bookmark class="w-4 h-4" />
          </button>
        </div>
        <p v-if="shownCollections.length === 0" class="px-3 text-xs text-gray-500 dark:text-gray-400">{{ $t('file.save_collection') }}</p>
        <div v-else class="space-y-1">
          <div v-for="saved in shownCollections" :key="saved.id" class="group relative">
            <button @click="store.applyCollection(saved)"
              class="w-full flex items-center gap-3 px-3 py-2 rounded-xl text-sm font-medium transition-all cursor-pointer text-left hover:bg-gray-100 dark:hover:bg-white/5 text-gray-600 dark:text-gray-400">
              <Bookmark class="w-4 h-4 flex-shrink-0" /> <span class="truncate pr-6">{{ saved.name }}</span>
            </button>
            <button @click.stop="emit('deleteCollection', saved)"
              class="absolute right-2 top-1/2 -translate-y-1/2 md:opacity-0 opacity-100 group-hover:opacity-100 group-focus-within:opacity-100 pointer-coarse:opacity-100 p-1.5 hover:bg-red-100 dark:hover:bg-red-500/20 text-red-500 rounded-md transition-all cursor-pointer"
              :title="$t('file.delete_collection')">
              <Trash2 class="w-3.5 h-3.5" />
            </button>
          </div>
        </div>
      </div>

      <!-- Cameras -->
      <div v-if="store.cameras.value.length > 0">
        <h3 class="text-xs font-bold text-gray-500 dark:text-gray-400 uppercase tracking-wider px-2 mb-2">{{ $t('file.cameras') }}</h3>
        <div class="space-y-1">
          <button v-for="camera in store.cameras.value" :key="camera"
            @click="store.activeCamera.value = store.activeCamera.value === camera ? null : camera"
            class="w-full flex items-center gap-3 px-3 py-2 rounded-xl text-sm font-medium transition-all cursor-pointer text-left"
            :class="store.activeCamera.value === camera ? 'bg-sky-50 dark:bg-sky-500/10 text-sky-600 dark:text-sky-400' : 'hover:bg-gray-100 dark:hover:bg-white/5 text-gray-600 dark:text-gray-400'">
            <Camera class="w-4 h-4 flex-shrink-0" /> <span class="truncate">{{ camera }}</span>
          </button>
        </div>
      </div>

      <!-- Tags -->
      <div>
        <h3 class="text-xs font-bold text-gray-500 dark:text-gray-400 uppercase tracking-wider px-2 mb-2">{{ $t('file.tags') }}</h3>
        <div v-if="store.allTags.value.length > 0" class="flex flex-wrap gap-1.5 px-2">
          <button v-for="tag in store.allTags.value" :key="tag"
            @click="store.activeTag.value = store.activeTag.value === tag ? null : tag; store.activeSourceId.value = null; store.activeType.value = null"
            class="px-2.5 py-1 rounded-lg text-xs font-medium transition-all cursor-pointer border"
            :class="store.activeTag.value === tag
              ? 'bg-emerald-50 dark:bg-emerald-500/15 text-emerald-600 dark:text-emerald-400 border-emerald-200 dark:border-emerald-500/30'
              : 'bg-white/50 dark:bg-white/5 text-gray-500 dark:text-gray-400 border-gray-200/50 dark:border-white/10 hover:border-emerald-300 dark:hover:border-emerald-500/30 hover:text-emerald-600 dark:hover:text-emerald-400'">
            #{{ tag }}
          </button>
        </div>
        <p v-else class="px-3 text-xs text-gray-500 dark:text-gray-400 italic">{{ $t('file.no_tags') }}</p>
      </div>
    </div>
  </div>
</template>
