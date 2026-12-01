import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { nextTick } from 'vue';
import type { WBEdge, WBNode } from '../boardFile';

const KEY = 'whiteboard:default-color';

/** The module afresh, reading what this device has kept. */
async function load() {
  vi.resetModules();
  return import('../defaultColor');
}

const node = (id: string, x: number, data: Record<string, any>): WBNode =>
  ({ id, type: 'shape', position: { x, y: 0 }, data: { shapeType: 'rectangle', label: id, width: 120, height: 60, ...data }, updated: 1000 });
const edge = (id: string, source: string, target: string, data: Record<string, any> = {}): WBEdge =>
  ({ id, source, target, type: 'default', data: { markerEnd: 'arrow', ...data }, updated: 1000 });

describe('the default colour of shapes and lines', () => {
  beforeEach(() => {
    const kept = new Map<string, string>();
    vi.stubGlobal('localStorage', {
      getItem: (k: string) => kept.get(k) ?? null,
      setItem: (k: string, v: string) => void kept.set(k, String(v)),
      removeItem: (k: string) => void kept.delete(k),
      clear: () => kept.clear(),
    });
    document.documentElement.style.removeProperty('--wb-default');
  });
  afterEach(() => vi.unstubAllGlobals());

  it('starts as the board\'s ink, left to each board\'s theme', async () => {
    const { defaultColor, DEFAULT_COLOR } = await load();
    expect(defaultColor.value).toBe(DEFAULT_COLOR);
    expect(document.documentElement.style.getPropertyValue('--wb-default')).toBe('');
  });

  it('puts a chosen colour on the page, and keeps it on this device', async () => {
    const { defaultColor } = await load();
    defaultColor.value = '#3b82f6';
    await nextTick();
    expect(document.documentElement.style.getPropertyValue('--wb-default')).toBe('#3b82f6');
    expect(localStorage.getItem(KEY)).toBe('#3b82f6');
    const again = await load();
    expect(again.defaultColor.value).toBe('#3b82f6');
  });

  it('reads past something that is not a colour', async () => {
    localStorage.setItem(KEY, 'url(javascript:1)');
    const { defaultColor, DEFAULT_COLOR } = await load();
    expect(defaultColor.value).toBe(DEFAULT_COLOR);
  });

  it('is what a file for another tool gives shapes and lines with no colour', async () => {
    const { defaultColor } = await load();
    defaultColor.value = '#10b981';
    await nextTick();
    const { toDrawio } = await import('../exporters');
    const xml = await toDrawio({
      nodes: [node('a', 0, {}), node('b', 300, { color: '#ef4444' })],
      edges: [edge('plain', 'a', 'b'), edge('red', 'b', 'a', { color: '#ef4444' })],
    });
    const styleOf = (id: string) => new DOMParser().parseFromString(xml, 'application/xml').querySelector(`mxCell[id="${id}"]`)?.getAttribute('style') ?? '';
    expect(styleOf('a')).toContain('strokeColor=#10b981');
    expect(styleOf('b')).toContain('strokeColor=#ef4444');
    expect(styleOf('plain')).toContain('strokeColor=#10b981');
    expect(styleOf('red')).toContain('strokeColor=#ef4444');
  });
});
