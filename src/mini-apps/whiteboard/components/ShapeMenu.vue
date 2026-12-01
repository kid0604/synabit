<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { Trash2, X } from 'lucide-vue-next';
import { SHAPES, SHAPES_MAP, borderWidthOf } from '../shapes';
import CustomColorSwatch from './CustomColorSwatch.vue';
import ItemActions from './ItemActions.vue';

const props = defineProps<{
  nodeId: string;
  nodeData: {
    shapeType: string;
    label: string;
    color: string;
    fillColor?: string;
    borderWidth?: number;
    dashStyle?: string;
    opacity?: number;
    fontSize?: number;
    locked?: boolean;
  };
  /** Whether a look has been copied that this shape could take. */
  canPasteStyle?: boolean;
}>();

const emit = defineEmits<{
  (e: 'update', nodeId: string, data: Record<string, any>): void;
  (e: 'delete', nodeId: string): void;
  (e: 'close'): void;
  (e: 'action', id: string, el?: HTMLElement): void;
  (e: 'change-type', nodeId: string, shapeType: string): void;
}>();

// ─── Shape type ─────────────────────────────────────────
// Changing what a shape is, keeping where it is and what it says: a box that
// turns out to be a decision should not have to be drawn again.
const CATEGORIES = ['basic', 'flowchart', 'arrow', 'uml', 'er', 'network', 'bpmn', 'wireframe', 'callout'] as const;
const category = ref<string>(SHAPES_MAP[props.nodeData.shapeType]?.category ?? 'basic');
watch(() => props.nodeId, () => {
  category.value = SHAPES_MAP[props.nodeData.shapeType]?.category ?? 'basic';
});
const shapesInCategory = computed(() => SHAPES.filter((sh) => sh.category === category.value));

// ─── Local State ────────────────────────────────────────
const strokeColor = ref(props.nodeData.color || '#7c3aed');
const fillColor = ref(props.nodeData.fillColor || '');
const borderWidth = ref(borderWidthOf(props.nodeData));
const dashStyle = ref(props.nodeData.dashStyle || 'solid');
const opacity = ref(props.nodeData.opacity ?? 100);
const fontSize = ref(props.nodeData.fontSize || 13);
const nodeLabel = ref(props.nodeData.label || '');

// Follow the node, not just the selection: renamed on the canvas, resized,
// undone — whatever this panel shows has to be what the node now is.
watch(() => props.nodeData, () => {
  strokeColor.value = props.nodeData.color || '#7c3aed';
  fillColor.value = props.nodeData.fillColor || '';
  borderWidth.value = borderWidthOf(props.nodeData);
  dashStyle.value = props.nodeData.dashStyle || 'solid';
  opacity.value = props.nodeData.opacity ?? 100;
  fontSize.value = props.nodeData.fontSize || 13;
  nodeLabel.value = props.nodeData.label || '';
}, { deep: true });

// The first is none of its own: the board's default colour (defaultColor.ts).
const COLORS = [
  { value: '', labelKey: 'whiteboard.colors.default' },
  { value: '#7c3aed', labelKey: 'whiteboard.colors.purple' },
  { value: '#3b82f6', labelKey: 'whiteboard.colors.blue' },
  { value: '#10b981', labelKey: 'whiteboard.colors.green' },
  { value: '#f59e0b', labelKey: 'whiteboard.colors.amber' },
  { value: '#ef4444', labelKey: 'whiteboard.colors.red' },
  { value: '#ec4899', labelKey: 'whiteboard.colors.pink' },
  { value: '#06b6d4', labelKey: 'whiteboard.colors.cyan' },
  { value: '#6b7280', labelKey: 'whiteboard.colors.gray' },
  { value: '#000000', labelKey: 'whiteboard.colors.black' },
];

const FILL_COLORS = [
  { value: '', labelKey: 'whiteboard.colors.none' },
  ...COLORS.slice(1),
];

const WIDTHS = [1, 2, 3, 4, 5];

const DASH_STYLES = [
  { value: 'solid', labelKey: 'whiteboard.dash.solid', dash: '0' },
  { value: 'dashed', labelKey: 'whiteboard.dash.dashed', dash: '8 4' },
  { value: 'dotted', labelKey: 'whiteboard.dash.dotted', dash: '2 4' },
];

const FONT_SIZES = [10, 12, 13, 14, 16, 18, 20, 24];

/**
 * Send what this control changed, and only that.
 *
 * The panel used to send every field it held each time, from its own copy —
 * so a label typed on the canvas after the panel opened was put back to the
 * old one by the next colour click.
 */
function emitUpdate(changed: Record<string, any>) {
  emit('update', props.nodeId, changed);
}

function setStrokeColor(c: string) { strokeColor.value = c; emitUpdate({ color: c }); }
function setFillColor(c: string) { fillColor.value = c; emitUpdate({ fillColor: c }); }
function setWidth(w: number) { borderWidth.value = w; emitUpdate({ borderWidth: w }); }
function setDash(d: string) { dashStyle.value = d; emitUpdate({ dashStyle: d }); }
function setFontSize(s: number) { fontSize.value = s; emitUpdate({ fontSize: s }); }
function updateLabel() { emitUpdate({ label: nodeLabel.value }); }

function handleDelete() {
  emit('delete', props.nodeId);
}
</script>

<template>
  <div class="sp-panel" role="region" :aria-label="$t('whiteboard.panel_for', { what: $t('whiteboard.shape') })" @mousedown.stop @click.stop @keydown.escape.stop="$emit('close')">
    <!-- Header -->
    <div class="sp-header">
      <span class="sp-title">{{ $t('whiteboard.shape') }}</span>
      <div class="sp-header-actions">
        <button @click="handleDelete" class="sp-icon-btn sp-delete-btn" :title="$t('whiteboard.delete')" :aria-label="$t('whiteboard.delete')">
          <Trash2 :size="14" />
        </button>
        <button @click="$emit('close')" class="sp-icon-btn" :title="$t('whiteboard.close')" :aria-label="$t('whiteboard.close')">
          <X :size="14" />
        </button>
      </div>
    </div>

    <div class="sp-body">
      <!-- Actions -->
      <div class="sp-section">
        <span class="sp-label">{{ $t('whiteboard.actions') }}</span>
        <ItemActions :locked="nodeData.locked" :can-paste-style="canPasteStyle" @action="(id: string, el?: HTMLElement) => emit('action', id, el)" />
      </div>

      <!-- Shape type -->
      <div class="sp-section">
        <span class="sp-label">{{ $t('whiteboard.change_shape') }}</span>
        <select v-model="category" class="sp-select" :aria-label="$t('whiteboard.change_shape')">
          <option v-for="c in CATEGORIES" :key="c" :value="c">{{ $t('whiteboard.shape_category.' + c) }}</option>
        </select>
        <div class="sp-shape-grid">
          <button
            v-for="sh in shapesInCategory"
            :key="sh.id"
            :class="['sp-shape', nodeData.shapeType === sh.id && 'active']"
            :title="$t(sh.labelKey)"
            :aria-label="$t(sh.labelKey)"
            :aria-pressed="nodeData.shapeType === sh.id"
            @click="emit('change-type', nodeId, sh.id)"
          >
            <svg viewBox="0 0 100 100" class="sp-shape-icon">
              <path :d="sh.path" fill="none" stroke="currentColor" stroke-width="6" stroke-linejoin="round" />
            </svg>
          </button>
        </div>
      </div>

      <!-- Border Color -->
      <div class="sp-section">
        <span class="sp-label">{{ $t('whiteboard.border') }}</span>
        <div class="sp-color-grid">
          <button
            v-for="c in COLORS"
            :key="c.value"
            @click="setStrokeColor(c.value)"
            :class="['sp-swatch', strokeColor === c.value && 'active', !c.value && 'sp-swatch-default']"
            :style="c.value ? { '--sw-color': c.value } : {}"
            :title="$t(c.labelKey)" :aria-label="$t(c.labelKey)"
          />
          <CustomColorSwatch :value="strokeColor" :presets="COLORS.map((c) => c.value)" :label="$t('whiteboard.custom_color')" @pick="setStrokeColor" />
        </div>
      </div>

      <!-- Fill Color -->
      <div class="sp-section">
        <span class="sp-label">{{ $t('whiteboard.fill') }}</span>
        <div class="sp-color-grid">
          <button
            v-for="c in FILL_COLORS"
            :key="c.value"
            @click="setFillColor(c.value)"
            :class="['sp-swatch', fillColor === c.value && 'active', !c.value && 'sp-swatch-none']"
            :style="c.value ? { '--sw-color': c.value } : {}"
            :title="$t(c.labelKey)" :aria-label="$t(c.labelKey)"
          />
          <CustomColorSwatch :value="fillColor" :presets="FILL_COLORS.map((c) => c.value)" :label="$t('whiteboard.custom_color')" @pick="setFillColor" />
        </div>
      </div>

      <!-- Border Width + Style (compact row) -->
      <div class="sp-section">
        <span class="sp-label">{{ $t('whiteboard.stroke') }}</span>
        <div class="sp-row">
          <div class="sp-width-group">
            <button
              v-for="w in WIDTHS"
              :key="w"
              @click="setWidth(w)"
              :class="['sp-chip', borderWidth === w && 'active']"
              :title="`${w}px`"
            >
              <div class="sp-width-bar" :style="{ height: w + 'px' }" />
            </button>
          </div>
        </div>
        <div class="sp-dash-group">
          <button
            v-for="ds in DASH_STYLES"
            :key="ds.value"
            @click="setDash(ds.value)"
            :class="['sp-dash-chip', dashStyle === ds.value && 'active']"
            :title="$t(ds.labelKey)"
          >
            <svg viewBox="0 0 28 6" class="sp-dash-icon">
              <line x1="1" y1="3" x2="27" y2="3" stroke="currentColor" stroke-width="2"
                stroke-linecap="round" :stroke-dasharray="ds.dash" />
            </svg>
          </button>
        </div>
      </div>

      <!-- Opacity -->
      <div class="sp-section">
        <span class="sp-label">{{ $t('whiteboard.opacity') }} <span class="sp-value">{{ opacity }}%</span></span>
        <input
          type="range" min="10" max="100" step="5"
          v-model.number="opacity" @input="emitUpdate({ opacity })"
          :aria-label="$t('whiteboard.opacity')"
          class="sp-slider"
        />
      </div>

      <!-- Font Size -->
      <div class="sp-section">
        <span class="sp-label">{{ $t('whiteboard.font') }}</span>
        <div class="sp-font-row">
          <button
            v-for="s in FONT_SIZES"
            :key="s"
            @click="setFontSize(s)"
            :class="['sp-font-chip', fontSize === s && 'active']"
          >{{ s }}</button>
        </div>
      </div>

      <!-- Label -->
      <div class="sp-section">
        <span class="sp-label">{{ $t('whiteboard.label') }}</span>
        <input
          v-model="nodeLabel"
          @input="updateLabel"
          @keydown.enter="($event.target as HTMLInputElement).blur()"
          class="sp-input"
          :placeholder="$t('whiteboard.type_here')"
        />
      </div>
    </div>
  </div>
</template>

<style scoped>
.sp-select {
  width: 100%;
  margin-bottom: 6px;
  padding: 4px 6px;
  border-radius: 6px;
  font-size: 12px;
  border: 1px solid var(--color-border, #e6e6e6);
  background: transparent;
  color: inherit;
}
.dark .sp-select {
  border-color: var(--color-border-dark, #333);
}
.sp-shape-grid {
  display: grid;
  grid-template-columns: repeat(6, 1fr);
  gap: 3px;
  max-height: 120px;
  overflow-y: auto;
}
.sp-shape {
  display: flex;
  align-items: center;
  justify-content: center;
  aspect-ratio: 1;
  border-radius: 6px;
  color: var(--color-text-secondary, #52525b);
}
.sp-shape:hover,
.sp-shape:focus-visible,
.sp-shape.active {
  background: var(--color-surface-hover, #f4f4f5);
  color: var(--color-accent);
  outline: none;
}
.dark .sp-shape {
  color: var(--color-text-secondary-dark, #a1a1aa);
}
.dark .sp-shape:hover,
.dark .sp-shape:focus-visible,
.dark .sp-shape.active {
  background: var(--color-surface-hover-dark, #2a2a2a);
  color: var(--color-accent-dark);
}
.sp-shape-icon {
  width: 20px;
  height: 20px;
  overflow: visible;
}
.sp-panel {
  position: fixed;
  top: 60px;
  right: 12px;
  bottom: 12px;
  width: 232px;
  background: var(--color-surface, #fff);
  border: 1px solid var(--color-border, #e6e6e6);
  border-radius: 14px;
  box-shadow: 0 4px 24px rgba(0,0,0,0.08);
  z-index: 100;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  animation: spSlideIn 0.2s cubic-bezier(0.16, 1, 0.3, 1);
}
.dark .sp-panel {
  background: var(--color-surface-dark, #1e1e1e);
  border-color: var(--color-border-dark, #333);
  box-shadow: 0 4px 24px rgba(0,0,0,0.3);
}
@keyframes spSlideIn {
  from { opacity: 0; transform: translateX(24px); }
  to { opacity: 1; transform: translateX(0); }
}

/* ─── Header ──── */
.sp-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 10px 10px 8px;
  border-bottom: 1px solid var(--color-border, #e6e6e6);
}
.dark .sp-header {
  border-bottom-color: var(--color-border-dark, #333);
}
.sp-title {
  font-size: 12px;
  font-weight: 700;
  text-transform: uppercase;
  letter-spacing: 0.6px;
  color: var(--color-text, #18181b);
  opacity: 0.6;
}
.dark .sp-title {
  color: var(--color-text-dark, #f4f4f5);
}
.sp-header-actions {
  display: flex;
  gap: 2px;
}
.sp-icon-btn {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  border-radius: 6px;
  border: none;
  background: transparent;
  cursor: pointer;
  color: var(--color-text-secondary, #71717a);
  transition: all 0.12s;
}
.dark .sp-icon-btn { color: var(--color-text-secondary-dark, #a1a1aa); }
.sp-icon-btn:hover {
  background: var(--color-surface-hover, #f5f5f5);
}
.dark .sp-icon-btn:hover {
  background: var(--color-surface-hover-dark, #2a2a2a);
}
.sp-delete-btn:hover {
  background: #fee2e2 !important;
  color: #ef4444 !important;
}
.dark .sp-delete-btn:hover {
  background: rgba(239,68,68,0.15) !important;
}

/* ─── Body ──── */
.sp-body {
  flex: 1;
  overflow-y: auto;
  padding: 4px 0;
}
.sp-section {
  padding: 6px 10px;
}
.sp-label {
  display: block;
  font-size: 12px;
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: 0.3px;
  color: var(--color-text-secondary, #71717a);
  margin-bottom: 5px;
}
.dark .sp-label {
  color: var(--color-text-secondary-dark, #a1a1aa);
}

/* ─── Color Swatches ──── */
.sp-color-grid {
  display: flex;
  gap: 4px;
  flex-wrap: wrap;
}
.sp-swatch {
  width: 20px;
  height: 20px;
  border-radius: 50%;
  border: 2px solid transparent;
  background: var(--sw-color);
  cursor: pointer;
  transition: all 0.12s;
  padding: 0;
}
.sp-swatch.active {
  border-color: var(--color-accent);
  box-shadow: 0 0 0 2px color-mix(in oklab, var(--color-accent) 20%, transparent);
}
.sp-swatch:hover:not(.active) {
  transform: scale(1.15);
}
.sp-swatch-default {
  background: var(--color-surface-hover, #eee);
  position: relative;
}
.sp-swatch-default::after {
  content: '—';
  position: absolute;
  inset: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 12px;
  font-weight: 700;
  color: var(--color-text-secondary, #999);
}
.dark .sp-swatch-default {
  background: var(--color-surface-hover-dark, #2a2a2a);
}
.sp-swatch-none {
  background: var(--color-surface-hover, #f0f0f0);
  position: relative;
}
.sp-swatch-none::after {
  content: '';
  position: absolute;
  inset: 3px;
  border: 1.5px solid var(--color-text-secondary, #999);
  border-radius: 50%;
}
.sp-swatch-none::before {
  content: '';
  position: absolute;
  width: 1.5px;
  height: 70%;
  top: 15%;
  left: 50%;
  background: #ef4444;
  transform: translateX(-50%) rotate(45deg);
  border-radius: 1px;
}
.dark .sp-swatch-none {
  background: var(--color-surface-hover-dark, #2a2a2a);
}

/* ─── Stroke Width ──── */
.sp-row {
  display: flex;
  gap: 4px;
}
.sp-width-group {
  display: flex;
  gap: 3px;
  flex: 1;
}
.sp-chip {
  flex: 1;
  height: 26px;
  display: flex;
  align-items: center;
  justify-content: center;
  border-radius: 5px;
  border: 1.5px solid transparent;
  background: var(--color-surface-hover, #f5f5f5);
  cursor: pointer;
  transition: all 0.12s;
  padding: 0;
}
.dark .sp-chip {
  background: var(--color-surface-hover-dark, #2a2a2a);
}
.sp-chip.active {
  border-color: var(--color-accent);
  background: color-mix(in oklab, var(--color-accent) 8%, transparent);
}
.dark .sp-chip.active {
  background: color-mix(in oklab, var(--color-accent) 15%, transparent);
}
.sp-chip:hover:not(.active) {
  background: #ebebeb;
}
.dark .sp-chip:hover:not(.active) {
  background: #333;
}
.sp-width-bar {
  width: 60%;
  border-radius: 1px;
  background: var(--color-text, #18181b);
}
.dark .sp-width-bar {
  background: var(--color-text-dark, #f4f4f5);
}

/* ─── Dash Style ──── */
.sp-dash-group {
  display: flex;
  gap: 3px;
  margin-top: 5px;
}
.sp-dash-chip {
  flex: 1;
  height: 26px;
  display: flex;
  align-items: center;
  justify-content: center;
  border-radius: 5px;
  border: 1.5px solid transparent;
  background: var(--color-surface-hover, #f5f5f5);
  cursor: pointer;
  transition: all 0.12s;
  color: var(--color-text-secondary, #71717a);
  padding: 0;
}
.dark .sp-dash-chip {
  background: var(--color-surface-hover-dark, #2a2a2a);
  color: var(--color-text-secondary-dark, #a1a1aa);
}
.sp-dash-chip.active {
  border-color: var(--color-accent);
  background: color-mix(in oklab, var(--color-accent) 8%, transparent);
  color: var(--color-accent);
}
.dark .sp-dash-chip.active {
  background: color-mix(in oklab, var(--color-accent) 15%, transparent);
  color: var(--color-accent-dark);
}
.sp-dash-chip:hover:not(.active) {
  background: #ebebeb;
}
.dark .sp-dash-chip:hover:not(.active) {
  background: #333;
}
.sp-dash-icon {
  width: 28px;
  height: 6px;
}

/* ─── Opacity ──── */
.sp-value {
  float: right;
  font-weight: 500;
  color: var(--color-accent);
}
.sp-slider {
  width: 100%;
  height: 4px;
  -webkit-appearance: none;
  appearance: none;
  background: var(--color-border, #e6e6e6);
  border-radius: 2px;
  outline: none;
  cursor: pointer;
}
.dark .sp-slider {
  background: var(--color-border-dark, #444);
}
.sp-slider::-webkit-slider-thumb {
  -webkit-appearance: none;
  width: 14px;
  height: 14px;
  border-radius: 50%;
  background: var(--color-accent);
  cursor: pointer;
  border: 2px solid white;
  box-shadow: 0 1px 3px rgba(0,0,0,0.15);
}

/* ─── Font Size ──── */
.sp-font-row {
  display: flex;
  gap: 3px;
  flex-wrap: wrap;
}
.sp-font-chip {
  min-width: 26px;
  height: 24px;
  display: flex;
  align-items: center;
  justify-content: center;
  border-radius: 4px;
  border: 1.5px solid transparent;
  background: var(--color-surface-hover, #f5f5f5);
  cursor: pointer;
  font-size: 12px;
  font-weight: 600;
  color: var(--color-text-secondary, #71717a);
  transition: all 0.12s;
  padding: 0 2px;
}
.dark .sp-font-chip {
  background: var(--color-surface-hover-dark, #2a2a2a);
  color: var(--color-text-secondary-dark, #a1a1aa);
}
.sp-font-chip.active {
  border-color: var(--color-accent);
  background: color-mix(in oklab, var(--color-accent) 8%, transparent);
  color: var(--color-accent);
}
.dark .sp-font-chip.active {
  background: color-mix(in oklab, var(--color-accent) 15%, transparent);
  color: var(--color-accent-dark);
}
.sp-font-chip:hover:not(.active) {
  background: #ebebeb;
}
.dark .sp-font-chip:hover:not(.active) {
  background: #333;
}

/* ─── Label Input ──── */
.sp-input {
  width: 100%;
  padding: 5px 8px;
  border: 1px solid var(--color-border, #e6e6e6);
  border-radius: 6px;
  font-size: 12px;
  background: transparent;
  color: var(--color-text, #18181b);
  outline: none;
  transition: border-color 0.12s;
  box-sizing: border-box;
}
.dark .sp-input {
  border-color: var(--color-border-dark, #444);
  color: var(--color-text-dark, #f4f4f5);
}
.sp-input:focus {
  border-color: var(--color-accent);
}
/* The accent is 2.7:1 on the dark panel; borders, rings and text that carry
   it there take the paler dark accent. Fills under white text keep the accent. */
.dark .sp-swatch.active,
.dark .sp-chip.active,
.dark .sp-dash-chip.active,
.dark .sp-font-chip.active,
.dark .sp-input:focus {
  border-color: var(--color-accent-dark);
}
.dark .sp-swatch.active {
  box-shadow: 0 0 0 2px color-mix(in oklab, var(--color-accent-dark) 25%, transparent);
}
.dark .sp-value {
  color: var(--color-accent-dark);
}
</style>
