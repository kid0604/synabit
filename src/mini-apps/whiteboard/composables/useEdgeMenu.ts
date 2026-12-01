import { ref, computed, type Ref } from 'vue';
import { useVueFlow } from '@vue-flow/core';
import { stampElement } from '../boardFile';
import type { WBNode, WBEdge } from './useWhiteboardStore';
import { LINE_WIDTH } from './useNodeOperations';

export function useEdgeMenu(
  store: any,
  vfEdges: Ref<any[]>,
  vfNodes: Ref<any[]>,
  buildVfEdge: (edge: WBEdge, nodes: WBNode[]) => any,
  scheduleSave: () => void,
) {
  const { removeEdges, addEdges } = useVueFlow({ id: 'whiteboard-flow' });

  const selectedEdgeId = ref<string | null>(null);
  const edgeMenuPos = ref({ x: 0, y: 0 });

  const selectedEdgeData = computed(() => {
    if (!selectedEdgeId.value || !store.currentBoardData.value) return null;
    const edge = store.currentBoardData.value.edges.find((e: WBEdge) => e.id === selectedEdgeId.value);
    if (!edge) return null;
    return {
      type: edge.type || 'default',
      color: edge.data?.color || '',
      strokeWidth: edge.data?.strokeWidth || LINE_WIDTH,
      animated: edge.data?.animated || false,
      label: edge.data?.label || '',
      markerEnd: edge.data?.markerEnd || 'none',
      markerStart: edge.data?.markerStart || 'none',
      dashStyle: edge.data?.dashStyle || 'solid',
    };
  });

  function handleEdgeClick({ edge, event }: any) {
    if (store.activeTool.value !== 'select') return;
    selectedEdgeId.value = edge.id;
    edgeMenuPos.value = { x: event.clientX, y: event.clientY };
  }

  // Guard flag to prevent handleEdgesChange from deleting the edge during update
  let updatingEdgeId: string | null = null;

  function handleEdgeUpdate(edgeId: string, data: Record<string, any>) {
    if (!store.currentBoardData.value) return;
    const wbEdge = store.currentBoardData.value.edges.find((e: WBEdge) => e.id === edgeId);
    if (!wbEdge) return;

    // Update store. The menu emits on `input`, so a colour or width dragged
    // across its range arrives as a stream; keyed on the edge, the stream is
    // one step back rather than one per pixel.
    store.pushUndoState(`edge:${edgeId}`);
    wbEdge.type = data.type || wbEdge.type;
    wbEdge.data = { ...wbEdge.data, ...data };
    stampElement(wbEdge);

    const newVfEdge = buildVfEdge(wbEdge, store.currentBoardData.value.nodes);

    // Set guard flag, remove old edge, add new edge, clear flag
    updatingEdgeId = edgeId;
    removeEdges([edgeId]);
    addEdges([newVfEdge]);
    updatingEdgeId = null;

    scheduleSave();
  }

  function handleEdgeDelete(edgeId: string) {
    store.removeEdge(edgeId);
    vfEdges.value = vfEdges.value.filter((e: any) => e.id !== edgeId);
    selectedEdgeId.value = null;
    scheduleSave();
  }

  function closeEdgeMenu() {
    selectedEdgeId.value = null;
  }

  function updateEdgeWaypoints(edgeId: string, waypoints: any[]) {
    if (!store.currentBoardData.value) return;
    const wbEdge = store.currentBoardData.value.edges.find((e: WBEdge) => e.id === edgeId);
    if (wbEdge) {
      // Dragging a waypoint reports every pointer move; same treatment.
      store.pushUndoState(`waypoints:${edgeId}`);
      // Bent by hand: the bends are the user's now, and stay put when a box
      // moves rather than being routed again (autoRoute.ts).
      const { routed: _routed, ...rest } = wbEdge.data ?? {};
      wbEdge.data = { ...rest, waypoints };
      stampElement(wbEdge);
    }

    const vfEdge = vfEdges.value.find((e: any) => e.id === edgeId);
    if (vfEdge) {
      if (!vfEdge.data) vfEdge.data = {};
      vfEdge.data.waypoints = waypoints;
      delete vfEdge.data.routed;
    }

    scheduleSave();
  }

  /** Getter for the updatingEdgeId guard flag (used by handleEdgesChange) */
  function getUpdatingEdgeId() {
    return updatingEdgeId;
  }

  return {
    selectedEdgeId,
    edgeMenuPos,
    selectedEdgeData,
    handleEdgeClick,
    handleEdgeUpdate,
    handleEdgeDelete,
    closeEdgeMenu,
    updateEdgeWaypoints,
    getUpdatingEdgeId,
  };
}
