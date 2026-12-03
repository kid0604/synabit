<script setup lang="ts">
/**
 * An answer that has days in it, drawn down the days.
 *
 * The design is `docs/features/nexus.md` §6.3. A table hides the one
 * thing a question about time is asking: how the rows sit against each other
 * in time. Three things on one day and then nothing for five months is an
 * answer, and in a table it is four rows.
 *
 * Keeps the same contract as `TableView` and `ListView`:
 *
 * 1. It is given a result; it does not fetch one.
 * 2. It never asks what type a row is in order to decide what to do.
 *
 * Which column holds the day comes from `shapeFor`, so this and the chooser
 * cannot disagree about it.
 */
import { computed } from 'vue';
import type { QueryResult, QueryRow } from './types';
import { dateColumn } from './shapeFor';

const props = defineProps<{
  result: QueryResult | null;
  selectedId?: string | null;
  /** Shown when a row has no title of its own. */
  untitledLabel?: string;
  /**
   * Whether a row may be put away — asked of the caller rather than assumed,
   * because a refusal is a decision about the timeline and this view also
   * draws ordinary tables of notes. The `shared/putAway` this was written for
   * is gone, and no caller sets it today.
   */
  offerPutAway?: boolean;
  /**
   * The stretch of time being looked at, when one was chosen.
   *
   * Only for the rows that began before it and were still going inside it:
   * a job of three years belongs under the day it began, which may be years
   * above the top of this list, and «nothing happened» would be the wrong
   * reading of a window it filled. Those are pinned at the top instead.
   */
  range?: { from: string; to: string } | null;
}>();

const emit = defineEmits<{ open: [row: QueryRow]; putAway: [row: QueryRow] }>();

const at = computed(() => (props.result ? dateColumn(props.result) : -1));

/** The columns worth showing beside the title: everything but title and day. */
const rest = computed(() => {
  if (!props.result) return [];
  return props.result.columns
    .map((name, index) => ({ name, index }))
    .filter(c => c.index !== at.value && c.name !== 'title');
});

interface Day {
  day: string;
  rows: QueryRow[];
}

/**
 * Rows gathered under the day they happened, in the order they arrived.
 *
 * The query decided the order — `sort:` is part of the question — so this
 * groups without reordering. Sorting here would quietly overrule `sort:when`.
 */
const dayOfRow = (row: QueryRow) => (at.value >= 0 ? row.cells[at.value] : '')?.trim() || '';

/** Stretches that began before this window and were still going in it. */
const ongoing = computed<QueryRow[]>(() => {
  const range = props.range;
  if (!range || !props.result) return [];
  return props.result.rows.filter(row => {
    const day = dayOfRow(row);
    return !!day && day < range.from && !!row.until && row.until >= range.from;
  });
});

const days = computed<Day[]>(() => {
  if (!props.result) return [];
  const pinned = new Set(ongoing.value.map(row => row.id));
  const out: Day[] = [];
  for (const row of props.result.rows) {
    if (pinned.has(row.id)) continue;
    const day = dayOfRow(row);
    const last = out[out.length - 1];
    if (last && last.day === day) last.rows.push(row);
    else out.push({ day, rows: [row] });
  }
  return out;
});

const hasMore = computed(
  () => !!props.result && props.result.total > props.result.rows.length,
);

const cells = (row: QueryRow) =>
  rest.value.map(c => (row.cells[c.index] ?? '').trim()).filter(Boolean);

/**
 * A stretch says where it ends, beside its title.
 *
 * Under the day it began, like everything else — a job that ran three years
 * is not three years of rows — but «2019-01-01» alone would read as the day
 * it happened, which it is not.
 */
const until = (row: QueryRow) => {
  const day = (at.value >= 0 ? row.cells[at.value] : '')?.trim() || '';
  return row.until && row.until > day ? row.until : '';
};
</script>

<template>
  <div v-if="result" data-dated-view class="px-4 py-3">
    <p v-if="!result.rows.length" data-dated-empty class="py-2 text-[12px] text-gray-500 dark:text-gray-400">
      {{ $t('nexus.lens_nothing') }}
    </p>

    <!-- What was already going on: the job, the course, the trip that began
         before this stretch and ran into it. -->
    <div v-if="ongoing.length" data-ongoing class="flex gap-4 py-1.5">
      <span class="w-[86px] flex-shrink-0 pt-[3px] text-xs text-gray-500 dark:text-gray-400">{{ $t('nexus.dated_ongoing') }}</span>
      <div class="flex min-w-0 flex-grow flex-col gap-1">
        <button
          v-for="row in ongoing"
          :key="row.id"
          type="button"
          data-dated-row
          class="flex min-w-0 items-baseline gap-2 rounded-md px-2 py-1 text-left transition-colors hover:bg-gray-100 dark:hover:bg-[#3a3a3c]"
          @click="emit('open', row)"
        >
          <span class="min-w-0 flex-grow break-words text-[13px] text-gray-900 dark:text-gray-100">
            {{ row.title || untitledLabel || $t('nexus.lens_untitled') }}
          </span>
          <span class="flex-shrink-0 text-xs tabular-nums text-gray-500 dark:text-gray-400">{{ dayOfRow(row) }} → {{ row.until }}</span>
        </button>
      </div>
    </div>

    <div v-for="group in days" :key="group.day" data-day class="flex gap-4 py-1.5">
      <span
        data-day-label
        class="w-[86px] flex-shrink-0 pt-[3px] text-xs tabular-nums text-gray-500 dark:text-gray-400"
      >
        {{ group.day || '—' }}
      </span>

      <div class="flex min-w-0 flex-grow flex-col gap-1">
        <span v-for="row in group.rows" :key="row.id" class="group flex items-center gap-1">
        <!-- `min-w-0 flex-1`: a flex item will not shrink below its content
             unless told it may, so a long title pushed the whole row past the
             edge of a narrowed column and was clipped there. -->
        <button
          type="button"
          data-dated-row
          class="flex min-w-0 flex-1 items-baseline gap-2 rounded-md px-2 py-1 text-left transition-colors hover:bg-gray-100 dark:hover:bg-[#3a3a3c]"
          :class="row.id === selectedId ? 'bg-gray-100 dark:bg-[#3a3a3c]' : ''"
          @click="emit('open', row)"
        >
          <!-- Wrapped, not truncated: the end of a sentence is often the part
               that says what happened, and an ellipsis takes exactly that. -->
          <span data-dated-title class="min-w-0 flex-grow break-words text-[13px] text-gray-900 dark:text-gray-100">
            {{ row.title || untitledLabel || $t('nexus.lens_untitled') }}
            <span v-if="until(row)" data-dated-until class="text-xs tabular-nums text-gray-500 dark:text-gray-400">
              → {{ until(row) }}
            </span>
          </span>
          <span
            v-for="cell in cells(row)"
            :key="cell"
            class="max-w-[40%] flex-shrink-0 truncate text-xs text-gray-500 dark:text-gray-400"
          >
            {{ cell }}
          </span>
        </button>
        <button
          v-if="offerPutAway"
          type="button"
          data-put-away
          :aria-label="$t('nexus.put_away_moment')"
          :title="$t('nexus.put_away_moment')"
          class="flex-shrink-0 px-1 text-[13px] leading-none text-gray-500 dark:text-gray-400 opacity-0 transition-opacity focus-visible:opacity-100 group-hover:opacity-100 group-focus-within:opacity-100 pointer-coarse:opacity-100 hover:text-gray-600 dark:hover:text-gray-200"
          @click="emit('putAway', row)"
        >
          ×
        </button>
        </span>
      </div>
    </div>

    <p v-if="hasMore" data-dated-more class="pt-2 text-xs text-gray-500 dark:text-gray-400">
      {{ $t('nexus.lens_more', { count: result.total - result.rows.length }) }}
    </p>
  </div>
</template>
