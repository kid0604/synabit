import { describe, expect, it } from 'vitest';
import { SIBLING_GAP, anchor, anchorAt, endNear, lineEndOf, orthogonalRoute, roundedPath, siblingsOf, sidesFacing, spreadAt, squareThrough, stepThrough, type Point } from '../routing';
import type { Box } from '../inkLayer';

const box = (x: number, y: number, width = 100, height = 60): Box => ({ x, y, width, height });

const throughAny = (path: Point[], boxes: Box[]) =>
  path.some((p, i) => i > 0 && boxes.some((b) => {
    const a = path[i - 1];
    return Math.max(a.x, p.x) > b.x && Math.min(a.x, p.x) < b.x + b.width && Math.max(a.y, p.y) > b.y && Math.min(a.y, p.y) < b.y + b.height;
  }));

describe('the sides a line takes', () => {
  it('takes the sides that face each other', () => {
    expect(sidesFacing(box(0, 0), box(300, 10))).toEqual({ from: 'right', to: 'left' });
    expect(sidesFacing(box(300, 10), box(0, 0))).toEqual({ from: 'left', to: 'right' });
    expect(sidesFacing(box(0, 0), box(20, 300))).toEqual({ from: 'bottom', to: 'top' });
  });

  it('joins two wide boxes stacked a little apart top to bottom', () => {
    expect(sidesFacing(box(0, 0, 400, 40), box(120, 100, 400, 40))).toEqual({ from: 'bottom', to: 'top' });
  });
});

describe('a stepped line', () => {
  it('goes around a box in its way', () => {
    const a = box(0, 0);
    const b = box(400, 0);
    const wall = box(180, -100, 60, 260);
    const path = orthogonalRoute(anchor(a, 'right'), 'right', anchor(b, 'left'), 'left', [a, b, wall]);
    expect(throughAny(path, [wall])).toBe(false);
    expect(path[0]).toEqual(anchor(a, 'right'));
    expect(path[path.length - 1]).toEqual(anchor(b, 'left'));
  });

  it('runs only upright and level, and straight when nothing is in the way', () => {
    const a = box(0, 0);
    const b = box(400, 0);
    const path = orthogonalRoute(anchor(a, 'right'), 'right', anchor(b, 'left'), 'left', [a, b]);
    expect(path).toHaveLength(2);
    const bent = orthogonalRoute(anchor(a, 'right'), 'right', anchor(box(400, 300), 'left'), 'left', [a]);
    bent.forEach((p, i) => { if (i) expect(p.x === bent[i - 1].x || p.y === bent[i - 1].y).toBe(true); });
  });
});

/**
 * A line's end anywhere along a side, rather than always at its middle: what
 * lets four lines into one side arrive at four points, and a router's spread
 * survive being drawn.
 */
describe('where along a side a line ends', () => {
  const b = box(100, 200, 200, 80);

  it('is the middle at one half, and the corners at the ends', () => {
    expect(anchorAt(b, 'top', 0.5)).toEqual(anchor(b, 'top'));
    expect(anchorAt(b, 'top', 0)).toEqual({ x: 100, y: 200 });
    expect(anchorAt(b, 'bottom', 1)).toEqual({ x: 300, y: 280 });
    expect(anchorAt(b, 'left', 0.25)).toEqual({ x: 100, y: 220 });
    expect(anchorAt(b, 'right', 0.75)).toEqual({ x: 300, y: 260 });
  });

  it('reads what a file says, and nothing that is not a side', () => {
    expect(lineEndOf({ side: 'left', t: 0.2 })).toEqual({ side: 'left', t: 0.2 });
    expect(lineEndOf({ side: 'left' })).toEqual({ side: 'left', t: 0.5 });
    expect(lineEndOf({ side: 'left', t: 7 })).toEqual({ side: 'left', t: 1 });
    expect(lineEndOf({ side: 'middle', t: 0.2 })).toBeNull();
    expect(lineEndOf(undefined)).toBeNull();
  });
});

describe('a stepped line, drawn', () => {
  it('rounds its corners and keeps its ends', () => {
    const d = roundedPath([{ x: 0, y: 0 }, { x: 100, y: 0 }, { x: 100, y: 100 }], 8);
    expect(d).toBe('M0,0 L92,0 Q100,0 100,8 L100,100');
  });

  it('rounds a short jog less, so it stays a jog', () => {
    const d = roundedPath([{ x: 0, y: 0 }, { x: 100, y: 0 }, { x: 100, y: 6 }, { x: 200, y: 6 }], 8);
    expect(d).toContain('L97,0 Q100,0 100,3');
  });

  it('steps between bends the way it always has: up or down, then across', () => {
    expect(stepThrough([{ x: 0, y: 0 }, { x: 50, y: 40 }, { x: 50, y: 90 }])).toEqual([
      { x: 0, y: 0 }, { x: 0, y: 40 }, { x: 50, y: 40 }, { x: 50, y: 90 },
    ]);
  });
});

/**
 * A routed line drawn on boxes a few pixels from where it was routed: it came
 * into "Xác nhận đã xử lý" sideways for its last pixel, and the arrowhead
 * pointed along that.
 */
describe('squareThrough', () => {
  const box = { x: 100, y: 200, width: 200, height: 56 };
  const runs = (pts: Point[]) => pts.slice(1).map((p, i) => [pts[i], p]);
  const square = (pts: Point[]) => runs(pts).every(([a, b]) => a.x === b.x || a.y === b.y);

  it('slides an end along its side onto the line, so the line comes in straight', () => {
    const pts = squareThrough({ x: 0, y: 0, side: 'right' }, [{ x: 196, y: 0 }], { x: 200, y: 200, side: 'top', box });
    expect(pts).toEqual([{ x: 0, y: 0 }, { x: 196, y: 0 }, { x: 196, y: 200 }]);
  });

  it('comes into a side straight even when the end is too far off to slide', () => {
    const pts = squareThrough({ x: 0, y: 0, side: 'right' }, [{ x: 150, y: 0 }], { x: 200, y: 200, side: 'top', box });
    expect(square(pts)).toBe(true);
    const [a, b] = pts.slice(-2);
    expect(a.x).toBe(b.x);
    expect(b).toEqual({ x: 200, y: 200 });
  });

  it('leaves a side straight out of it', () => {
    const pts = squareThrough({ x: 300, y: 228, side: 'right', box }, [{ x: 400, y: 100 }, { x: 600, y: 100 }], { x: 600, y: 0, side: 'bottom' });
    expect(square(pts)).toBe(true);
    expect(pts[1].y).toBe(228);
  });

  it('keeps an end on its side', () => {
    const pts = squareThrough({ x: 0, y: 0, side: 'right' }, [{ x: 305, y: 0 }], { x: 300, y: 200, side: 'top', box });
    expect(pts[pts.length - 1]).toEqual({ x: 300, y: 200 });
    expect(square(pts)).toBe(true);
  });

  it('draws two ends facing each other a pixel or two apart as one straight run', () => {
    const pts = squareThrough({ x: 0, y: 230, side: 'right' }, [], { x: 100, y: 228, side: 'left', box });
    expect(pts).toEqual([{ x: 0, y: 230 }, { x: 100, y: 230 }]);
  });

  it('puts no corner where there is none, and no run of no length', () => {
    const pts = squareThrough({ x: 0, y: 0, side: 'right' }, [{ x: 50, y: 0.4 }, { x: 100, y: 0 }], { x: 200, y: 0, side: 'left' });
    expect(pts).toEqual([{ x: 0, y: 0 }, { x: 200, y: 0 }]);
  });
});

describe('several lines between the same two things', () => {
  const line = (id: string, source: string, target: string) => ({ id, source, target });

  it('gives each line between a pair its place, whichever way it points', () => {
    const places = siblingsOf([line('e1', 'a', 'b'), line('e2', 'a', 'b'), line('e3', 'b', 'a'), line('e4', 'a', 'c')]);
    expect(places.get('e1')).toEqual({ index: 0, count: 3 });
    expect(places.get('e2')).toEqual({ index: 1, count: 3 });
    expect(places.get('e3')).toEqual({ index: 2, count: 3 });
    expect(places.get('e4')).toEqual({ index: 0, count: 1 });
  });

  it('ends a line of its own at the middle, and spreads more around it', () => {
    expect(spreadAt(100, 0, 1)).toBe(0.5);
    const ends = [0, 1, 2].map((i) => spreadAt(240, i, 3) * 240);
    expect(ends).toEqual([120 - SIBLING_GAP, 120, 120 + SIBLING_GAP]);
  });

  it('keeps them on the side when it is short', () => {
    const ends = [0, 1, 2, 3].map((i) => spreadAt(40, i, 4));
    expect(ends.every((t) => t > 0 && t < 1)).toBe(true);
    expect(new Set(ends).size).toBe(4);
  });

  it('ends a line and the one coming back in different places, at both ends', () => {
    const a = box(0, 0), b = box(300, 0);
    const places = siblingsOf([line('go', 'a', 'b'), line('back', 'b', 'a')]);
    const go = places.get('go')!, back = places.get('back')!;
    const goFacing = sidesFacing(a, b), backFacing = sidesFacing(b, a);
    const goStart = anchorAt(a, goFacing.from, spreadAt(a.height, go.index, go.count));
    const backEnd = anchorAt(a, backFacing.to, spreadAt(a.height, back.index, back.count));
    expect(goStart.x).toBe(backEnd.x);
    expect(goStart.y).not.toBe(backEnd.y);
  });
});

describe('an end dragged to a place on an item', () => {
  const b = box(100, 100, 200, 100);

  it('goes to the nearest place on the outline, from inside or out', () => {
    expect(endNear(b, { x: 150, y: 90 })).toEqual({ side: 'top', t: 0.25 });
    expect(endNear(b, { x: 290, y: 180 })).toEqual({ side: 'right', t: 0.8 });
    expect(endNear(b, { x: 160, y: 260 })).toEqual({ side: 'bottom', t: 0.3 });
  });

  it('stays on the side past a corner', () => {
    expect(endNear(b, { x: 50, y: 40 })).toEqual({ side: 'top', t: 0 });
  });

  it('is pulled to the middle or a quarter when near one', () => {
    expect(endNear(b, { x: 205, y: 90 }, undefined, 8)).toEqual({ side: 'top', t: 0.5 });
    expect(endNear(b, { x: 215, y: 90 }, undefined, 8)).toEqual({ side: 'top', t: 0.575 });
  });

  it('meets a shape only where its outline is', () => {
    // A diamond: touched at the middle of each side, nowhere else.
    expect(endNear(b, { x: 240, y: 80 }, {})).toEqual({ side: 'top', t: 0.5 });
    expect(endNear(b, { x: 280, y: 90 }, {})).toEqual({ side: 'right', t: 0.5 });
    // A shape whose top runs from a fifth to four fifths of the way across.
    expect(endNear(b, { x: 110, y: 90 }, { top: [0.2, 0.8] })).toEqual({ side: 'top', t: 0.2 });
  });
});
