<script setup lang="ts">
import { computed, ref, watch, inject, type ComputedRef } from 'vue';
import { BaseEdge, EdgeLabelRenderer, getBezierPath, getStraightPath, getSmoothStepPath, useVueFlow } from '@vue-flow/core';
import * as d3 from 'd3';
import { markerUrl } from '../edgeMarkers';
import { paint } from '../ink';
import { LINE_COLOR } from '../composables/useNodeOperations';
import { CONNECTABLE, anchorAt, endNear, lineEndOf, orthogonalRoute, roundedPath, siblingsOf, sidesFacing, spreadAt, squareThrough, type LineEnd, type Side } from '../routing';
import { reachOf } from '../autoRoute';
import type { Box } from '../inkLayer';

const props = defineProps<{
  id: string;
  sourceX: number;
  sourceY: number;
  targetX: number;
  targetY: number;
  sourcePosition: string;
  targetPosition: string;
  data?: any;
  markerEnd?: string;
  markerStart?: string;
  selected?: boolean;
  style?: Record<string, any>;
  edgeType?: string;
  label?: string;
  sourceNode?: any;
  targetNode?: any;
}>();

const { screenToFlowCoordinate, getNodes, getEdges, viewport } = useVueFlow();

/** A canvas item's box as drawn, or null before it has been measured. */
function boxOf(n: any): Box | null {
  if (!n) return null;
  const width = n.dimensions?.width || Number(n.data?.width) || 0;
  const height = n.dimensions?.height || Number(n.data?.height) || 0;
  if (!width || !height) return null;
  return { x: n.computedPosition?.x ?? n.position.x, y: n.computedPosition?.y ?? n.position.y, width, height };
}

/**
 * A line the router drew, while a box at one end of it is being dragged: it
 * is drawn as a stepped line that finds its own way, so it follows the box,
 * and is routed again when the box is let go (`linesToFollow`, autoRoute.ts).
 * Its bends were a way around where the box was; held while the box moved,
 * the line ran through the box it was attached to.
 */
const following = computed(() => !!props.data?.routed && !!(props.sourceNode?.dragging || props.targetNode?.dragging));

/**
 * Where each end of the line is: the place along a side the line says
 * (`sourceAt`/`targetAt`, see `lineEndOf`), or else its handle — the middle of
 * the side it was drawn from.
 */
const sourceAt = computed(() => (endDrag.value?.which === 'source' ? endDrag.value.at : following.value ? null : lineEndOf(props.data?.sourceAt)));
const targetAt = computed(() => (endDrag.value?.which === 'target' ? endDrag.value.at : following.value ? null : lineEndOf(props.data?.targetAt)));

/**
 * An end being dragged (`startDragEnd`): the item it is over and its place
 * on that item's outline, drawn until it is let go and the line says so.
 */
type End = 'source' | 'target';
const endDrag = ref<{ which: End; nodeId: string; box: Box; at: LineEnd; moved: boolean } | null>(null);

/** The box an end is on: the one it is being dragged over, or its own item's. */
const endBox = (which: End): Box | null =>
  endDrag.value?.which === which ? endDrag.value.box : boxOf(which === 'source' ? props.sourceNode : props.targetNode);

const fixedEnd = (which: End): { x: number; y: number; side: Side } => {
  const at = which === 'source' ? sourceAt.value : targetAt.value;
  const box = endBox(which);
  if (at && box) return { ...anchorAt(box, at.side, at.t), side: at.side };
  return which === 'source'
    ? { x: props.sourceX, y: props.sourceY, side: props.sourcePosition as Side }
    : { x: props.targetX, y: props.targetY, side: props.targetPosition as Side };
};

/**
 * Ends that choose their own sides (see routing.ts): for a line set to, while
 * nobody has bent it by hand. A bent line keeps the sides it was bent from.
 * An end that says where it is keeps that place; the other still chooses.
 */
const autoEnds = computed(() => {
  if (!following.value && (props.data?.sides !== 'auto' || localWaypoints.value.length)) return null;
  const a = endBox('source');
  const b = endBox('target');
  if (!a || !b) return null;
  const facing = sidesFacing(a, b);
  const from = sourceAt.value?.side ?? facing.from;
  const to = targetAt.value?.side ?? facing.to;
  const s = anchorAt(a, from, sourceAt.value?.t ?? spread(a, from));
  const t = anchorAt(b, to, targetAt.value?.t ?? spread(b, to));
  return { a, b, from, to, s, t };
});

/**
 * Where this line ends along a side when it does not say: the middle, or its
 * own place beside the other lines between the same two things (`siblingsOf`).
 */
const sibling = computed(() => siblingsOf(getEdges.value).get(props.id));
function spread(box: Box, side: Side): number {
  const place = sibling.value;
  if (!place) return 0.5;
  return spreadAt(side === 'top' || side === 'bottom' ? box.width : box.height, place.index, place.count);
}

/**
 * What a stepped line goes around: the items on the board, frames aside — a
 * line inside a frame is meant to be in it. One list for every line, worked
 * out once by the board (`wbObstacles`); a board that offers none (the one in
 * a note) has each line work it out.
 */
const shared = inject<ComputedRef<Box[]> | null>('wbObstacles', null);
const obstacles = computed(() => {
  if (!autoEnds.value || (props.edgeType || props.data?.type) !== 'step') return [];
  if (shared) return shared.value;
  return getNodes.value
    .filter((n) => n.type !== 'frame' && n.type !== 'stroke')
    .map(boxOf)
    .filter((b): b is Box => !!b);
});

// The line's ends, from what it says it has, in its own colour.
const lineColor = computed(() => paint(props.data?.color) || LINE_COLOR);
const endMarker = computed(() => markerUrl(props.data?.markerEnd, lineColor.value));
const startMarker = computed(() => markerUrl(props.data?.markerStart, lineColor.value));
/** How round a stepped line's corners are, in board pixels. */
const CORNER = 8;
const updateEdgeWaypoints = inject<(id: string, waypoints: any[]) => void>('updateEdgeWaypoints');

const isDragging = ref(false);
const activeDragIndex = ref<number | null>(null);
const localWaypoints = ref<any[]>([]);

watch(() => props.data?.waypoints, (newWp) => {
  if (!isDragging.value) {
    localWaypoints.value = JSON.parse(JSON.stringify(newWp || []));
  }
}, { immediate: true, deep: true });

/**
 * The point halfway along a path, by its length.
 *
 * Where a label goes. The middle *bend* is not the middle of the line: on a
 * line with one long run and two short ones the label sat at the end of the
 * long run, next to the wrong box.
 */
let measurer: SVGPathElement | null = null;
function halfwayAlong(d: string): { x: number; y: number } | null {
  return along(d, labelAt.value);
}

/**
 * Where the label sits, as a share of the way along the line: the middle,
 * unless the line says otherwise (`labelAt`). A share rather than a point, so
 * the label stays on its line when a box is moved — a layout that put the
 * label of a "no" branch near its question writes 0.2, and it stays near it.
 */
const labelAt = computed(() => {
  const at = props.data?.labelAt;
  return typeof at === 'number' && Number.isFinite(at) ? Math.min(1, Math.max(0, at)) : 0.5;
});

function along(d: string, share: number): { x: number; y: number } | null {
  try {
    measurer ??= document.createElementNS('http://www.w3.org/2000/svg', 'path');
    measurer.setAttribute('d', d);
    const length = measurer.getTotalLength();
    if (!length) return null;
    const p = measurer.getPointAtLength(length * share);
    return { x: p.x, y: p.y };
  } catch {
    return null;
  }
}

/** A path and its label's place, the place moved if the line asks for one. */
function withLabel(drawn: [string, number, number, ...unknown[]]): [string, number, number] {
  const [d, x, y] = drawn;
  if (labelAt.value === 0.5) return [d, x, y];
  const p = along(d, labelAt.value);
  return p ? [d, p.x, p.y] : [d, x, y];
}

function getTangentPoint(x: number, y: number, pos: string) {
  const DIST = 40;
  switch (pos) {
    case 'left': return { x: x - DIST, y };
    case 'right': return { x: x + DIST, y };
    case 'top': return { x, y: y - DIST };
    case 'bottom': return { x, y: y + DIST };
    default: return { x, y };
  }
}

const edgePaths = computed(() => {
  const type = props.edgeType || props.data?.type || 'default';
  const waypoints = localWaypoints.value;
  
  const ends = autoEnds.value;
  if (ends) {
    const at = { sourceX: ends.s.x, sourceY: ends.s.y, sourcePosition: ends.from, targetX: ends.t.x, targetY: ends.t.y, targetPosition: ends.to };
    if (type === 'straight') return withLabel(getStraightPath(at as any));
    if (type === 'step') {
      const route = orthogonalRoute(ends.s, ends.from, ends.t, ends.to, obstacles.value);
      const d = roundedPath(route, CORNER);
      const half = halfwayAlong(d) ?? route[Math.floor(route.length / 2)];
      return [d, half.x, half.y];
    }
    return withLabel(getBezierPath(at as any));
  }

  const source = fixedEnd('source');
  const target = fixedEnd('target');
  if (waypoints.length === 0) {
    // Two ends facing each other a pixel or two out of line are one straight
    // run, not a step with a sliver in the middle.
    if (type === 'step') {
      const square = squareThrough(
        { ...source, box: boxOf(props.sourceNode) },
        [],
        { ...target, box: boxOf(props.targetNode) },
      );
      if (square.length === 2 && (square[0].x === square[1].x || square[0].y === square[1].y)) {
        return withLabel(getStraightPath({ sourceX: square[0].x, sourceY: square[0].y, targetX: square[1].x, targetY: square[1].y } as any));
      }
    }
    const at = { sourceX: source.x, sourceY: source.y, sourcePosition: source.side, targetX: target.x, targetY: target.y, targetPosition: target.side };
    if (type === 'straight') return withLabel(getStraightPath(at as any));
    if (type === 'step') return withLabel(getSmoothStepPath({ ...at, borderRadius: CORNER } as any));
    return withLabel(getBezierPath(at as any));
  }

  // Calculate label position (middle of the points)
  const allPoints = [
    { x: source.x, y: source.y },
    ...waypoints,
    { x: target.x, y: target.y }
  ];
  const midIndex = Math.floor((allPoints.length - 1) / 2);
  let lx, ly;
  if (allPoints.length % 2 === 0) {
    lx = (allPoints[midIndex].x + allPoints[midIndex + 1].x) / 2;
    ly = (allPoints[midIndex].y + allPoints[midIndex + 1].y) / 2;
  } else {
    lx = allPoints[midIndex].x;
    ly = allPoints[midIndex].y;
  }

  let p = '';
  if (type === 'straight') {
    const points = allPoints.map(p => [p.x, p.y]);
    p = d3.line()(points as [number, number][]) || '';
  } else if (type === 'step') {
    // Upright and level runs through the bends, square at both ends (see
    // `squareThrough`), with the corners rounded.
    p = roundedPath(
      squareThrough({ ...source, box: boxOf(props.sourceNode) }, waypoints, { ...target, box: boxOf(props.targetNode) }),
      CORNER,
    );
  } else {
    const startTp = getTangentPoint(source.x, source.y, source.side);
    const endTp = getTangentPoint(target.x, target.y, target.side);
    const points = [
      [source.x, source.y],
      [startTp.x, startTp.y],
      ...waypoints.map((w: any) => [w.x, w.y]),
      [endTp.x, endTp.y],
      [target.x, target.y]
    ];
    p = d3.line().curve(d3.curveCatmullRom.alpha(0.5))(points as [number, number][]) || '';
  }
  const half = halfwayAlong(p);
  if (half) {
    lx = half.x;
    ly = half.y;
  }
  return [p, lx, ly];
});

const path = computed(() => edgePaths.value[0]);
const labelX = computed(() => edgePaths.value[1]);
const labelY = computed(() => edgePaths.value[2]);

/** Drag a bend — by mouse, pen or finger. */
function startDragWaypoint(index: number, e: PointerEvent) {
  activeDragIndex.value = index;
  isDragging.value = true;
  (e.currentTarget as Element | null)?.setPointerCapture?.(e.pointerId);
  
  function onMouseMove(ev: PointerEvent) {
    if (activeDragIndex.value === null) return;
    const pos = screenToFlowCoordinate({ x: ev.clientX, y: ev.clientY });
    // Reassign array to guarantee reactivity triggers for the computed path
    const newWps = [...localWaypoints.value];
    newWps[activeDragIndex.value] = { x: pos.x, y: pos.y };
    localWaypoints.value = newWps;
  }
  
  function onMouseUp() {
    window.removeEventListener('pointermove', onMouseMove);
    window.removeEventListener('pointerup', onMouseUp);
    window.removeEventListener('pointercancel', onMouseUp);
    activeDragIndex.value = null;
    isDragging.value = false;
    
    if (updateEdgeWaypoints) {
      updateEdgeWaypoints(props.id, [...localWaypoints.value]);
    }
  }
  
  window.addEventListener('pointermove', onMouseMove);
  window.addEventListener('pointerup', onMouseUp);
  window.addEventListener('pointercancel', onMouseUp);
}

function addWaypoint(e: MouseEvent) {
  const pos = screenToFlowCoordinate({ x: e.clientX, y: e.clientY });
  const waypoints = [...localWaypoints.value];
  
  const source = fixedEnd('source');
  const target = fixedEnd('target');
  const pts = [
    { x: source.x, y: source.y },
    ...waypoints,
    { x: target.x, y: target.y }
  ];
  
  let bestIndex = 0;
  let minDiff = Infinity;
  for (let i = 0; i < pts.length - 1; i++) {
    const p1 = pts[i];
    const p2 = pts[i+1];
    const dist = (a: any, b: any) => Math.hypot(a.x - b.x, a.y - b.y);
    const d1 = dist(p1, pos);
    const d2 = dist(pos, p2);
    const dLine = dist(p1, p2);
    const diff = d1 + d2 - dLine;
    if (diff < minDiff) {
      minDiff = diff;
      bestIndex = i;
    }
  }
  
  waypoints.splice(bestIndex, 0, { x: pos.x, y: pos.y });
  localWaypoints.value = waypoints;
  
  if (updateEdgeWaypoints) {
    updateEdgeWaypoints(props.id, waypoints);
  }
}

function removeWaypoint(index: number) {
  const waypoints = [...localWaypoints.value];
  waypoints.splice(index, 1);
  localWaypoints.value = waypoints;
  
  if (updateEdgeWaypoints) {
    updateEdgeWaypoints(props.id, waypoints);
  }
}
// ─── Its ends, dragged along an item's outline or onto another ───

/**
 * Where a line meets its items, moved by hand: select the line and drag
 * either end — along its item's outline to the place it should meet it, or
 * onto another item to join that one instead. A double-click lets the end
 * choose its own place again. What the board does with it is `moveEdgeEnd`
 * (WhiteboardApp.vue); a board that offers none has no ends to drag.
 */
const moveEdgeEnd = inject<((id: string, which: End, nodeId: string, at: LineEnd | null) => void) | null>('moveEdgeEnd', null);

const ownNode = (which: End) => (which === 'source' ? props.sourceNode : props.targetNode);

/** The line from a mind-map item to its branch: the tree's, and moved with it. */
const branchLine = computed(() => props.sourceNode?.type === 'mindmap' && props.targetNode?.type === 'mindmap' && !props.data?.relation);
const endsMovable = computed(() => !!moveEdgeEnd && !branchLine.value);

/** Where the line's ends are drawn: where the handles to drag them go. */
const drawnEnds = computed(() => {
  const ends = autoEnds.value;
  if (ends) return { source: ends.s, target: ends.t };
  return { source: fixedEnd('source'), target: fixedEnd('target') };
});

/** Whether an end says where it is, or chooses. */
const pinned = (which: End) => !!lineEndOf(which === 'source' ? props.data?.sourceAt : props.data?.targetAt);

/** How near, on screen, an end is pulled to the middle or a quarter of a side. */
const SNAP_PX = 8;
/**
 * How far past its own item's outline, on screen, an end stays on that item.
 * Further out, the item under the pointer takes it — the smallest, so a box
 * in a frame is joined rather than the frame.
 */
const OWN_PX = 24;
const OVER_PX = 8;

interface Target { id: string; box: Box; reach?: Partial<Record<Side, [number, number]>> }
const targetOf = (n: any): Target | null => {
  const box = boxOf(n);
  return box ? { id: n.id, box, reach: n.type === 'shape' ? reachOf(n.data?.shapeType) : undefined } : null;
};
const near = (b: Box, p: { x: number; y: number }, pad: number) =>
  p.x >= b.x - pad && p.x <= b.x + b.width + pad && p.y >= b.y - pad && p.y <= b.y + b.height + pad;

/** The item an end dragged to this point would join. */
function itemFor(which: End, p: { x: number; y: number }, zoom: number): Target | null {
  const own = targetOf(ownNode(which));
  if (own && near(own.box, p, OWN_PX / zoom)) return own;
  const other = ownNode(which === 'source' ? 'target' : 'source')?.id;
  let best: Target | null = null;
  for (const n of getNodes.value) {
    if (!CONNECTABLE.has(n.type) || n.hidden || n.id === other) continue;
    const item = targetOf(n);
    if (!item || !near(item.box, p, OVER_PX / zoom)) continue;
    if (!best || item.box.width * item.box.height < best.box.width * best.box.height) best = item;
  }
  return best ?? own;
}

function startDragEnd(which: End, e: PointerEvent) {
  const own = targetOf(ownNode(which));
  if (!own || !moveEdgeEnd) return;
  (e.currentTarget as Element | null)?.setPointerCapture?.(e.pointerId);
  const from = { x: e.clientX, y: e.clientY };
  const now = which === 'source' ? sourceAt.value : targetAt.value;
  endDrag.value = { which, nodeId: own.id, box: own.box, at: now ?? endNear(own.box, drawnEnds.value[which]), moved: false };

  const onMove = (ev: PointerEvent) => {
    const drag = endDrag.value;
    if (!drag) return;
    // A click, or the start of a double-click, is not a move.
    if (!drag.moved && Math.hypot(ev.clientX - from.x, ev.clientY - from.y) < 3) return;
    const zoom = viewport.value.zoom || 1;
    const p = screenToFlowCoordinate({ x: ev.clientX, y: ev.clientY });
    const item = itemFor(which, p, zoom) ?? own;
    endDrag.value = { which, nodeId: item.id, box: item.box, at: endNear(item.box, p, item.reach, SNAP_PX / zoom), moved: true };
  };
  const stop = (commit: boolean) => {
    window.removeEventListener('pointermove', onMove);
    window.removeEventListener('pointerup', onUp);
    window.removeEventListener('pointercancel', onCancel);
    window.removeEventListener('keydown', onKey, true);
    const drag = endDrag.value;
    if (commit && drag?.moved) moveEdgeEnd(props.id, which, drag.nodeId, drag.at);
    endDrag.value = null;
  };
  const onUp = () => stop(true);
  const onCancel = () => stop(false);
  const onKey = (ev: KeyboardEvent) => {
    if (ev.key !== 'Escape') return;
    ev.stopPropagation();
    stop(false);
  };
  window.addEventListener('pointermove', onMove);
  window.addEventListener('pointerup', onUp);
  window.addEventListener('pointercancel', onCancel);
  window.addEventListener('keydown', onKey, true);
}

/** An end let go of: it chooses its own place again. */
function freeEnd(which: End) {
  const own = ownNode(which);
  if (own && moveEdgeEnd && pinned(which)) moveEdgeEnd(props.id, which, own.id, null);
}
</script>

<template>
  <BaseEdge
    :id="id"
    :path="path"
    :style="style"
    :marker-end="endMarker"
    :marker-start="startMarker"
  />
  
  <EdgeLabelRenderer v-if="label || data?.label">
    <div
      class="nodrag nopan absolute wb-edge-label"
      :data-edge-label="id"
      :style="{
        transform: `translate(-50%, -50%) translate(${labelX}px, ${labelY}px)`,
        pointerEvents: 'all'
      }"
    >
      {{ label || data?.label }}
    </div>
  </EdgeLabelRenderer>

  <g v-if="endDrag?.moved && endDrag.nodeId !== ownNode(endDrag.which)?.id">
    <!-- The item the dragged end will join. -->
    <rect
      :x="endDrag.box.x - 3"
      :y="endDrag.box.y - 3"
      :width="endDrag.box.width + 6"
      :height="endDrag.box.height + 6"
      rx="6"
      fill="none"
      stroke-width="2"
      stroke-dasharray="4 3"
      style="pointer-events: none; stroke: var(--wb-selection, var(--color-accent))"
    />
  </g>

  <g v-if="selected">
    <!-- Invisible thick path to allow double clicking to add waypoints -->
    <path
      :d="path"
      fill="none"
      stroke="transparent"
      stroke-width="15"
      class="cursor-pointer"
      @dblclick.stop.prevent="addWaypoint"
    />
    <!-- Waypoint visible circles -->
    <circle
      v-for="(wp, index) in localWaypoints"
      :key="index"
      :cx="wp.x"
      :cy="wp.y"
      r="4"
      stroke-width="2"
      style="pointer-events: none; fill: var(--wb-paper, #fff); stroke: var(--wb-selection, var(--color-accent))"
    />
    <!-- Transparent larger circles for easier grabbing -->
    <circle
      v-for="(wp, index) in localWaypoints"
      :key="`grab-${index}`"
      :cx="wp.x"
      :cy="wp.y"
      r="16"
      fill="rgba(0,0,0,0)"
      class="cursor-grab"
      style="pointer-events: all;"
      @pointerdown.stop.prevent="(e: PointerEvent) => startDragWaypoint(index, e)"
      @dblclick.stop.prevent="removeWaypoint(index)"
    />
    <!-- Its two ends: filled where the end says its place, open where it chooses. -->
    <template v-if="endsMovable">
      <g v-for="which in (['source', 'target'] as const)" :key="which" class="nodrag nopan wb-line-end" :data-line-end="which">
        <circle
          :cx="drawnEnds[which].x"
          :cy="drawnEnds[which].y"
          r="5"
          stroke-width="2"
          :style="{
            pointerEvents: 'none',
            fill: pinned(which) ? 'var(--wb-selection, var(--color-accent))' : 'var(--wb-paper, #fff)',
            stroke: 'var(--wb-selection, var(--color-accent))',
          }"
        />
        <circle
          :cx="drawnEnds[which].x"
          :cy="drawnEnds[which].y"
          r="12"
          fill="rgba(0,0,0,0)"
          class="cursor-move"
          style="pointer-events: all;"
          @pointerdown.stop.prevent="(e: PointerEvent) => startDragEnd(which, e)"
          @dblclick.stop.prevent="freeEnd(which)"
        >
          <title>{{ $t('whiteboard.connect.end_hint') }}</title>
        </circle>
      </g>
    </template>
  </g>
</template>

<style>
/*
 * A line's words, on the board's own paper so the line stops at them, and no
 * box of their own. They were drawn on `--wb-bg` with a `--wb-border`, which
 * nothing defined: no background, so the line ran through the words, and a
 * near-black outline and a shadow round every label.
 */
.wb-edge-label {
  /* Over the lines, which the Whiteboard app stacks above every node
     (EDGE_Z, useNodeOperations.ts): under them, a line ran through the
     words whatever was behind them. */
  z-index: 1000001;
  padding: 1px 5px;
  border-radius: 4px;
  font-size: 12px;
  font-weight: 500;
  line-height: 16px;
  white-space: nowrap;
  color: var(--wb-ink, currentColor);
  background: var(--wb-paper, #fdfdfc);
}
</style>
