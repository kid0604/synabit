import { ref, watch } from 'vue';
import { isInk } from './ink';

/**
 * The colour a shape or a line is drawn in when it has none of its own.
 *
 * There were two: a new shape was given purple when it was drawn, and a line
 * with no colour was drawn in the theme's grey, so a diagram drawn with
 * neither colour chosen came out purple boxes joined by grey lines. Now both
 * are drawn in this one colour, which starts as the board's black (as in
 * draw.io) and is chosen in the board's options. A shape is no longer given a
 * colour when it is drawn, unless one was picked for it, so changing the
 * default changes every shape and line that has none.
 *
 * A preference of this device, like the grid and the guides: kept here, and
 * read by every board that draws itself (the Whiteboard app, a board in a
 * note, one beside a conversation).
 */
export const DEFAULT_COLOR = '#1e1e1e';
const KEY = 'whiteboard:default-color';

/**
 * What a board paints a colourless shape or line with: the default colour, or
 * — while that is the board's black — its ink, which each board sets for its
 * own theme (`--wb-ink`, see ink.ts). The default is a variable on the page
 * rather than a value handed to every item, so a change repaints them all.
 */
export const DEFAULT_PAINT = 'var(--wb-default, var(--wb-ink, #1e1e1e))';

const valid = (v: unknown): v is string => typeof v === 'string' && /^#(?:[0-9a-f]{3}|[0-9a-f]{6})$/i.test(v);

function stored(): string {
  try {
    const v = localStorage.getItem(KEY);
    return valid(v) ? v : DEFAULT_COLOR;
  } catch {
    return DEFAULT_COLOR;
  }
}

export const defaultColor = ref(stored());

function apply(color: string) {
  if (typeof document === 'undefined') return;
  const root = document.documentElement.style;
  if (isInk(color)) root.removeProperty('--wb-default');
  else root.setProperty('--wb-default', color);
}

apply(defaultColor.value);

watch(defaultColor, (color) => {
  if (!valid(color)) {
    defaultColor.value = DEFAULT_COLOR;
    return;
  }
  try {
    localStorage.setItem(KEY, color);
  } catch {
    /* storage unavailable: kept for this session */
  }
  apply(color);
});

// Another window of the app (a note, the quick entry) changed it.
if (typeof window !== 'undefined') {
  window.addEventListener('storage', (e) => {
    if (e.key === KEY) defaultColor.value = stored();
  });
}

/** The default colour as hex, for a file another tool opens. */
export function defaultHex(): string {
  return defaultColor.value;
}
