/**
 * What the Utilities screen is doing: which tool is open, which files are in
 * it, what the options say, and where a run has got to.
 *
 * One tool is open at a time and it is one screen with four states (`docs/features/utilities.md`
 * §6.2): `empty` (nothing to work on yet), `loaded`, `running`, `done`. Going
 * back from `done` to `loaded` keeps the files and the options, so changing
 * one thing and running again does not mean starting over.
 *
 * Module-level state, so the sidebar, the grid and the tool screen read the
 * same thing without passing it down three levels.
 */
import { computed, reactive, ref, shallowRef } from 'vue';
import * as api from './api';
import { errorText } from '../../shared/errorText';
import { showAppNotice } from '../../composables/useAppNotice';
import {
  asJpeg, canEncode, closePdf, cutOut, encodeCanvas, encodeImage, imageMark, loadImage, openPdf, pageAsImage, pageWords, pagePixels,
  pdfText, pixelsOf, textMark, blackedPage, contentBox, formFields, shownPageSize, straightenedJpeg, type FormField, type Region,
} from './render';
import {
  availability, cleansInPlace, everyN, extensionFor, fitWithin, fits, isJpegName, kindOf, linesToText, ocrLanguages, outputName,
  ownFormat, pageImageName, parseRanges, span, stem, toolById, PAPERS, isWhole, shareOf, type ImageFormat, type InputKind,
  type FindKind, type OfficeStatus, type PaperId, type TextLine, type ToolDef, type ToolId, type VisionAbilities,
  type VideoProbe, videoExt, audioExt, leastTarget, takes, LONGEST_GIF, LONGEST_RINGTONE,
} from './tools';
import { i18n } from '../../i18n';
import { INKS, edges, markPicture, newId, valuePicture, type Hidden, type Ink, type Mark } from './marks';
import { WHOLE, type Quad } from './straighten';
import { canvasOf, collageCanvas, cover, dated, encode, idPhotoCanvas, markedCanvas, sheetCanvas, shotAtOf, shrink, turnedCanvas, type Cover } from './canvas';
import { centredFrame, frameFace, idPixels, withDpi, type CollageLayout, type IdSize, ID_SIZES } from './photo';

export interface Item {
  input: api.Input;
  kind: InputKind | null;
  /** Pages, once pdf.js has opened it. */
  pages?: number;
  /** A picture's size in pixels, upright, once decoded. */
  width?: number;
  height?: number;
  /** Whether a PDF asks for a password; known for the unlock tool. */
  lock?: api.Lock;
  /** What ffprobe said of a video, once it has looked (in a sealed room). */
  probe?: VideoProbe;
  /** Why it cannot be used, when it cannot. */
  problem?: 'unreadable' | 'unreadable_image' | 'heic' | 'locked' | 'wrong-kind' | 'unreadable_video' | 'no_audio' | 'audio_only';
}

export interface PageSlot {
  /** Page number in the source, 1-based. */
  page: number;
  /** Degrees clockwise to add. */
  rotate: number;
  /** Tells two copies of one page apart in a list. */
  key: string;
}

export type Phase = 'empty' | 'loaded' | 'running' | 'done';

const tool = ref<ToolId | null>(null);
const items = ref<Item[]>([]);
const phase = ref<Phase>('empty');
const progress = reactive({ done: 0, total: 0 });
const job = shallowRef<api.Job | null>(null);
/**
 * Bytes in, for a tool that makes things smaller: only the files that made a
 * result, so one left out as already small is not counted as saved.
 */
const before = ref<number | undefined>(undefined);
/** A failure to show above the work, as a locale key and its values. */
const failure = shallowRef<{ key: string; values?: Record<string, unknown> } | null>(null);
/**
 * The run in progress, if any. A run belongs to the screen it was started
 * from: leaving that screen — another tool, the home grid, a result from the
 * sidebar — cancels it. (Letting it carry on off screen meant it read the
 * next tool's options and wrote its progress bar.)
 */
interface Run {
  job: string | null;
  cancelled: boolean;
}
let active: Run | null = null;

/** Stop the run in progress and forget it; its work is thrown away. */
function stopActive() {
  if (!active) return;
  active.cancelled = true;
  if (active.job) void api.cancel(active.job).catch(() => {});
  active = null;
}

const options = reactive({
  merge: { bookmarks: true },
  split: {
    mode: 'ranges' as 'ranges' | 'every' | 'pick',
    ranges: '',
    every: 1,
    picked: new Set<number>(),
    zip: true,
  },
  organize: { pages: [] as PageSlot[] },
  rotate: { angle: 90 as 90 | 180 | 270 },
  pdf2img: { format: 'png' as 'png' | 'jpeg', dpi: 150 },
  img2pdf: {
    size: 'a4' as api.Layout['size'],
    orientation: 'auto' as api.Layout['orientation'],
    margin: 18,
    /** Pictures on a page: both sides of an ID card on one sheet is 2. */
    perPage: 1 as 1 | 2 | 4,
    /** Photos of pages: cut to the page and made flat. */
    straighten: false,
    /** And made to look scanned: white paper, dark ink. */
    scan: true,
    /** By input id: the page's corners in each photo. */
    corners: {} as Record<string, Quad>,
  },
  watermark: {
    mode: 'text' as 'text' | 'image',
    text: '',
    color: '#d93838',
    opacity: 0.25,
    size: 0.6,
    rotate: -35,
    position: 4,
    tile: false,
    under: false,
    exceptFirst: false,
    logo: null as api.Input | null,
  },
  numbers: { position: 4, format: '{n} / {total}', start: 1, skipFirst: false, size: 10 },
  protect: { password: '', confirm: '' },
  unlock: { password: '' },
  imgcompress: {
    quality: 0.75,
    format: 'keep' as 'keep' | ImageFormat,
    /** At most this many kilobytes each; 0 for no limit. */
    target: 0,
  },
  /** For every tool that redraws a photo: write its date back into the JPEG. */
  photo: { keepDate: true },
  imgrotate: { quarters: 1, flipH: false, flipV: false },
  collage: { layout: 'vertical' as CollageLayout, gap: 20 },
  idphoto: {
    size: '3x4' as IdSize,
    /** `keep`, or the colour behind the person. */
    backdrop: '#ffffff',
    /** The cut, in the picture's pixels, and its fixed ratio for the box. */
    rect: null as Region | null,
    aspect: '3:4',
    /** Also a 10 × 15 sheet of copies to print. */
    sheet: true,
  },
  imgblur: {
    style: 'blur' as Cover,
    /** Find faces and cover them. */
    faces: true,
    /** By input id: the boxes on that picture. */
    boxes: {} as Record<string, Hidden[]>,
    /** Pictures whose faces have been looked for. */
    scanned: {} as Record<string, boolean>,
    index: 0,
    selected: null as string | null,
  },
  resize: { mode: 'percent' as 'percent' | 'fit', percent: 50, width: 1600, height: 1600, enlarge: false },
  crop: { aspect: 'free' as string, rect: null as Region | null },
  imgconvert: { format: 'jpeg' as ImageFormat },
  removebg: { backdrop: 'transparent' as string, trim: false },
  ocr: { pdf: true, text: false, skipText: true, language: 'vi' as 'vi' | 'auto' },
  imgtext: { language: 'vi' as 'vi' | 'auto' },
  compress: { level: 1 as 0 | 1 | 2 },
  vidcompress: {
    /** Shorter side at most this; 0 keeps the size. */
    height: 1080 as 0 | 480 | 720 | 1080 | 1440,
    codec: 'h264' as 'h264' | 'hevc',
    quality: 'balanced' as 'high' | 'balanced' | 'small',
    /** Aim at a size rather than a quality. */
    bySize: false,
    targetMb: 25,
  },
  vidconvert: { format: 'mp4' as 'mp4' | 'mov' | 'mkv' | 'webm' },
  vidtrim: { start: 0, end: 0, exact: false },
  vidaudio: { format: 'm4a' as 'm4a' | 'mp3' | 'wav' | 'flac' | 'opus' },
  audconvert: { format: 'mp3' as 'mp3' | 'm4a' | 'opus' | 'flac' | 'alac' | 'wav', level: 'medium' as 'high' | 'medium' | 'small' },
  audtrim: { start: 0, end: 0, fadeIn: 0, fadeOut: 0 },
  audmerge: { crossfade: 0 },
  /** Shared by the audio tool and the video one (`vidloud`). */
  audloud: { mode: 'podcast' as 'podcast' | 'music' | 'speech' | 'gain', gain: 6 },
  auddenoise: { strength: 'medium' as 'light' | 'medium' | 'strong' },
  audsilence: { pause: 1 },
  audspeed: { factor: 1.5 },
  audring: { start: 0, end: 0 },
  vidrotate: { turn: 'right' as 'right' | 'left' | 'half' },
  vidframes: { mode: 'every' as 'every' | 'at', every: 5, at: 0, png: false },
  vidgif: { start: 0, end: 0, width: 480, fps: 12 },
  sign: {
    marks: [] as Mark[],
    page: 1,
    selected: null as string | null,
    /** Signatures drawn or picked this session, newest first; not kept after. */
    inks: [] as Ink[],
    color: INKS[0] as string,
    /** The shown page's width over its height, for what is placed next. */
    aspect: 1 / Math.SQRT2,
  },
  fillform: {
    fields: [] as FormField[],
    /** By field name: text, a list's value, "on"/"" for a checkbox, the chosen button for radios. */
    values: {} as Record<string, string>,
    initial: {} as Record<string, string>,
    page: 1,
    loaded: false,
    flatten: false,
  },
  redact: {
    boxes: [] as Hidden[],
    page: 1,
    selected: null as string | null,
    kind: 'text' as FindKind,
    find: '',
    /** Read the blacked-out pages again so their other words can still be found. */
    ocr: true,
    /** Take the title, author and other document information out as well. */
    clean: true,
  },
  pdfcrop: {
    mode: 'auto' as 'auto' | 'manual' | 'size',
    /** For `manual`: the box, in the pixels of the first page drawn as `frame`. */
    aspect: 'free',
    rect: null as Region | null,
    frame: null as { width: number; height: number } | null,
    /** For `auto`: points left around what is on the page. */
    margin: 12,
    paper: 'a4' as PaperId,
    orientation: 'auto' as api.Layout['orientation'],
  },
});

/**
 * The three compression levels: how many dots an inch a picture keeps at the
 * page's size, and the JPEG quality it is written at.
 */
export const COMPRESS_LEVELS = [
  { dpi: 200, quality: 0.85 },
  { dpi: 150, quality: 0.7 },
  { dpi: 100, quality: 0.5 },
] as const;

/** What the room-backed tools have here; asked again after an install. */
const office = ref<OfficeStatus | null | undefined>(undefined);
function askOffice(): Promise<void> {
  return api
    .officeStatus()
    .then((o) => {
      office.value = o ?? null;
      // Videos added before ffmpeg was installed are looked at now.
      if (o?.ffmpeg) for (const i of items.value) if ((i.kind === 'video' || i.kind === 'audio') && !i.probe && !i.problem) void inspect(i);
    })
    .catch(() => { office.value = null; });
}

/**
 * Installing pdf2docx: minutes, once, through the room that reaches only the
 * package registry. Kept here rather than on the tool's screen, which is made
 * anew each time the tool opens: leaving and coming back showed "Install"
 * again while the first install went on, and a second could start beside it.
 */
const installing = ref(false);
const installError = ref('');
async function installPdf2docx(): Promise<void> {
  if (installing.value) return;
  installing.value = true;
  installError.value = '';
  try {
    await api.installPdf2docx();
    await askOffice();
  } catch (e) {
    // Rust says `install-failed: <why>`; the sentence around it says the first part.
    installError.value = errorText(e).replace(/^install-failed:\s*/, '');
  } finally {
    installing.value = false;
  }
}

/** What Vision can do here: `undefined` until asked, `null` off macOS. */
const vision = ref<VisionAbilities | null | undefined>(undefined);
let visionAsked: Promise<void> | null = null;
function askVision(): Promise<void> {
  visionAsked ??= api.visionStatus().then((v) => { vision.value = v ?? null; }).catch(() => { vision.value = null; });
  return visionAsked;
}

/**
 * The corners of the page in a photo, found once: by Vision where there is
 * one, else the whole photo, for the person to drag in.
 */
const finding = new Map<string, Promise<void>>();
function findCorners(item: Item): Promise<void> {
  const id = item.input.id;
  if (options.img2pdf.corners[id]) return Promise.resolve();
  let found = finding.get(id);
  if (!found) {
    found = (async () => {
      let quad: Quad = WHOLE;
      if (vision.value) {
        try {
          const px = pixelsOf(await loadImage(item.input.path), 1024);
          const corners = await api.findDocument(px.width, px.height, px.rgba);
          if (corners?.length === 4) quad = corners as Quad;
        } catch {
          // Not found is the whole photo, to set by hand.
        }
      }
      options.img2pdf.corners[id] ??= quad;
    })().finally(() => finding.delete(id));
    finding.set(id, found);
  }
  return found;
}

/** What an ID photo is called, by its size. */
const SIZE_NAMES: Record<IdSize, string> = { '3x4': 'anh-the-3x4', '4x6': 'anh-the-4x6', '2x3': 'anh-the-2x3', '35x45': 'anh-the-3.5x4.5', '5x5': 'anh-the-5x5' };

/**
 * Where an ID photo is cut: around the largest face Vision finds, or the
 * middle of the picture where it finds none (or there is no Vision).
 */
async function frameIdPhoto(item: Item) {
  const p = options.idphoto;
  const [w, h] = ID_SIZES[p.size];
  p.aspect = `${w}:${h}`;
  if (!item.width || !item.height) return;
  let rect = centredFrame(item.width, item.height, w / h);
  if (vision.value) {
    try {
      const px = pixelsOf(await loadImage(item.input.path), 1600);
      const [face] = await api.findFaces(px.width, px.height, px.rgba);
      if (face) rect = frameFace({ x: face[0], y: face[1], w: face[2], h: face[3] }, item.width, item.height, w / h);
    } catch {
      // No face to go by: the middle.
    }
  }
  if (usable.value[0]?.input.id === item.input.id) p.rect = rect;
}

/** The faces in a picture, found once, added as boxes to cover — a little larger than the face. */
const facing = new Map<string, Promise<void>>();
function findFaces(item: Item): Promise<void> {
  const b = options.imgblur;
  const id = item.input.id;
  if (b.scanned[id] || !vision.value) return Promise.resolve();
  let found = facing.get(id);
  if (!found) {
    found = (async () => {
      try {
        const px = pixelsOf(await loadImage(item.input.path), 1600);
        const faces = await api.findFaces(px.width, px.height, px.rgba);
        const boxes = faces.map(([x, y, w, h]) => {
          const [gx, gy] = [w * 0.2, h * 0.25];
          const box = { x: Math.max(0, x - gx), y: Math.max(0, y - gy), w: Math.min(1, w + 2 * gx), h: Math.min(1, h + 2 * gy) };
          return { ...box, w: Math.min(box.w, 1 - box.x), h: Math.min(box.h, 1 - box.y), id: newId('f'), page: 1 };
        });
        b.boxes[id] = [...(b.boxes[id] ?? []), ...boxes];
      } catch {
        // No faces found is no boxes.
      }
      b.scanned[id] = true;
    })().finally(() => facing.delete(id));
    facing.set(id, found);
  }
  return found;
}

/** Subject masks already found, by input id, so the preview's work is not done twice. */
export interface Mask { width: number; height: number; mask: Uint8Array }
const masks = new Map<string, Promise<Mask>>();

/** The subject of a picture, found once. */
function maskFor(item: Item): Promise<Mask> {
  let found = masks.get(item.input.id);
  if (!found) {
    found = loadImage(item.input.path).then(async (img) => {
      const px = pixelsOf(img);
      return { width: px.width, height: px.height, mask: await api.subjectMask(px.width, px.height, px.rgba) };
    });
    found.catch(() => masks.delete(item.input.id));
    masks.set(item.input.id, found);
  }
  return found;
}

const unsaved = ref<api.Job[]>([]);

const current = computed<ToolDef | undefined>(() => toolById(tool.value));
const usable = computed(() => items.value.filter((i) => !i.problem));
const firstPdf = computed(() => usable.value.find((i) => i.kind === 'pdf'));

/** The files each split part will hold, or why there are none. */
const splitPlan = computed<{ parts: number[][]; bad: string | null }>(() => {
  const pages = firstPdf.value?.pages ?? 0;
  if (!pages) return { parts: [], bad: null };
  const s = options.split;
  if (s.mode === 'pick') {
    const picked = [...s.picked].filter((p) => p <= pages).sort((a, b) => a - b);
    return { parts: picked.length ? [picked] : [], bad: null };
  }
  if (s.mode === 'every') {
    if (!positive(s.every)) return { parts: [], bad: null };
    return { parts: everyN(s.every, pages).map(span), bad: null };
  }
  const { ranges, bad } = parseRanges(s.ranges, pages);
  return { parts: ranges.map(span), bad };
});

/** A number typed into a field, and above nought. (An emptied field gives ''.) */
const positive = (v: unknown) => typeof v === 'number' && Number.isFinite(v) && v > 0;

/** Whether the run button can be pressed. */
const ready = computed(() => {
  const t = current.value;
  if (!t || phase.value !== 'loaded') return false;
  if (availability(t, vision.value, office.value) !== 'ready') return false;
  if (!fits(t, usable.value.length)) return false;
  if (t.id !== 'unlock' && usable.value.some((i) => i.kind === 'pdf' && !i.pages)) return false;
  if (usable.value.some((i) => i.kind === 'image' && !i.width)) return false;
  if (usable.value.some((i) => (i.kind === 'video' || i.kind === 'audio') && !i.probe)) return false;
  if (t.category === 'video' || t.category === 'audio') return videoReady(t.id);
  if (t.id === 'split') return splitPlan.value.parts.length > 0 && !splitPlan.value.bad;
  if (t.id === 'organize') return options.organize.pages.length > 0;
  if (t.id === 'watermark') {
    const w = options.watermark;
    return w.mode === 'text' ? !!w.text.trim() : !!w.logo;
  }
  if (t.id === 'ocr') return options.ocr.pdf || options.ocr.text;
  if (t.id === 'protect') return !!options.protect.password && options.protect.password === options.protect.confirm;
  if (t.id === 'crop') return !!options.crop.rect && options.crop.rect.width >= 1 && options.crop.rect.height >= 1;
  if (t.id === 'imgcompress') return Number.isFinite(options.imgcompress.target) && options.imgcompress.target >= 0;
  if (t.id === 'imgrotate') {
    // Nothing to do: no turn and no mirror, or half a turn mirrored both ways (which is no change).
    const r = options.imgrotate;
    const q = ((r.quarters % 4) + 4) % 4;
    return !((q === 0 && !r.flipH && !r.flipV) || (q === 2 && r.flipH && r.flipV));
  }
  if (t.id === 'imgmark') {
    const w = options.watermark;
    return w.mode === 'text' ? !!w.text.trim() : !!w.logo;
  }
  if (t.id === 'idphoto') return !!options.idphoto.rect;
  if (t.id === 'imgblur') return usable.value.some((i) => (options.imgblur.boxes[i.input.id]?.length ?? 0) > 0);
  if (t.id === 'sign') return options.sign.marks.length > 0;
  if (t.id === 'fillform') {
    const f = options.fillform;
    return f.loaded && f.fields.length > 0 && (f.flatten || f.fields.some((x) => f.values[x.name] !== f.initial[x.name]));
  }
  if (t.id === 'redact') return options.redact.boxes.length > 0;
  if (t.id === 'pdfcrop') {
    const c = options.pdfcrop;
    if (c.mode !== 'manual') return c.mode === 'size' || (Number.isFinite(c.margin) && c.margin >= 0);
    return !!c.rect && !!c.frame && !isWhole(shareOf(c.rect, c.frame.width, c.frame.height));
  }
  if (t.id === 'resize') {
    const r = options.resize;
    return r.mode === 'percent' ? positive(r.percent) : positive(r.width) && positive(r.height);
  }
  if (t.id === 'numbers') {
    const n = options.numbers;
    return Number.isInteger(n.start) && n.start >= 0 && positive(n.size) && n.size >= 6 && n.size <= 36;
  }
  return true;
});

/** Whether a video or audio tool's settings make sense for the files it has. */
function videoReady(id: ToolId): boolean {
  const first = usable.value[0]?.probe;
  if (!first) return false;
  const duration = first.duration;
  const inRange = (start: number, end: number) => Number.isFinite(start) && Number.isFinite(end) && start >= 0 && end - start >= 0.1 && end <= duration + 0.5;
  switch (id) {
    case 'vidtrim': {
      const o = options.vidtrim;
      // The whole file is no cut at all.
      return inRange(o.start, o.end) && !(o.start <= 0.05 && o.end >= duration - 0.05);
    }
    case 'vidgif': {
      const o = options.vidgif;
      return inRange(o.start, o.end) && o.end - o.start <= LONGEST_GIF;
    }
    case 'vidframes': {
      const o = options.vidframes;
      return o.mode === 'at' ? Number.isFinite(o.at) && o.at >= 0 && o.at <= duration : positive(o.every) && o.every >= 0.1;
    }
    case 'audtrim': {
      const o = options.audtrim;
      return inRange(o.start, o.end) && !(o.start <= 0.05 && o.end >= duration - 0.05) && o.fadeIn >= 0 && o.fadeOut >= 0;
    }
    case 'audring': {
      const o = options.audring;
      return inRange(o.start, o.end) && o.end - o.start <= LONGEST_RINGTONE;
    }
    case 'audloud':
    case 'vidloud':
      return options.audloud.mode !== 'gain' || (Number.isFinite(options.audloud.gain) && Math.abs(options.audloud.gain) >= 0.1);
    case 'audsilence':
      return positive(options.audsilence.pause) && options.audsilence.pause >= 0.2;
    case 'audmerge':
      return Number.isFinite(options.audmerge.crossfade) && options.audmerge.crossfade >= 0;
    case 'vidcompress': {
      const o = options.vidcompress;
      if (!o.bySize) return true;
      return positive(o.targetMb) && usable.value.every((i) => o.targetMb >= leastTarget(i.probe!.duration, !!i.probe!.audio, o.quality === 'small'));
    }
    default:
      return true;
  }
}

/** Whether the WebView can write WebP, which decides whether it is offered. */
const webp = computed(() => canEncode('image/webp'));

let slotSerial = 0;
function slots(pages: number): PageSlot[] {
  return Array.from({ length: pages }, (_, i) => ({ page: i + 1, rotate: 0, key: `p${++slotSerial}` }));
}

/**
 * Read what can be known about a file before running: a PDF's pages (from
 * pdf.js), a picture's size. For the unlock tool a password-protected PDF is
 * the point rather than a problem, so it is asked about instead of refused.
 */
async function inspect(item: Item) {
  if (item.kind === 'image') {
    try {
      const img = await loadImage(item.input.path);
      item.width = img.naturalWidth;
      item.height = img.naturalHeight;
    } catch {
      // HEIC is read by the WebView only on a Mac; elsewhere say that, not "damaged".
      const heic = /\.hei[cf]$/i.test(item.input.name) && !/Mac/.test(navigator.userAgent);
      item.problem = heic ? 'heic' : 'unreadable_image';
    }
  } else if (item.kind === 'video' || item.kind === 'audio') {
    // Looked at by ffprobe in a sealed room; until ffmpeg is here, the setup
    // card says so and this waits (`askOffice`).
    if (!office.value?.ffmpeg) return;
    try {
      const probe = await api.videoProbe(item.input.id);
      item.probe = probe;
      const forSound = current.value?.category === 'audio' || tool.value === 'vidaudio';
      if (forSound && !probe.audio) item.problem = probe.video ? 'no_audio' : 'unreadable_video';
      // A voice note in a .webm or .mp4 has no picture: say what it is, not that it is broken.
      else if (!forSound && !probe.video) item.problem = probe.audio ? 'audio_only' : 'unreadable_video';
      else if (tool.value === 'vidloud' && !probe.audio) item.problem = 'no_audio';
    } catch {
      item.problem = 'unreadable_video';
    }
  } else if (item.kind === 'pdf') {
    if (tool.value === 'unlock') {
      try {
        [item.lock] = await api.lockStatus([item.input.id]);
      } catch {
        item.problem = 'unreadable';
      }
    }
    if (!item.problem) {
      try {
        const doc = await openPdf(item.input.path);
        item.pages = doc.numPages;
      } catch (e) {
        const locked = (e as { name?: string })?.name === 'PasswordException';
        if (!(locked && tool.value === 'unlock')) item.problem = locked ? 'locked' : 'unreadable';
      }
    }
  }
  // Removed, or the tool changed, while it was being read: nothing to update,
  // and the next tool's page options are not this file's to reset.
  if (!items.value.some((i) => i.input.id === item.input.id)) return;
  items.value = [...items.value];
  resetPageOptions();
}

/** What a form box holds when the file is opened, the way the screen keeps it. */
function heldValue(f: FormField): string {
  if (f.type === 'checkbox') return f.value && f.value !== 'Off' ? 'on' : '';
  if (f.type === 'radiobutton') return f.value && f.value !== 'Off' ? f.value : '';
  return f.value;
}

/** Read the form of the open PDF, its boxes and what they hold. */
let formLoad = 0;
async function loadForm() {
  const mine = ++formLoad;
  const f = firstPdf.value;
  Object.assign(options.fillform, { fields: [], values: {}, initial: {}, page: 1, loaded: false });
  if (!f?.pages) return;
  let fields: FormField[] = [];
  try {
    fields = await formFields(f.input.path);
  } catch {
    // A form pdf.js cannot read is a PDF with nothing to fill in, here.
  }
  if (mine !== formLoad || tool.value !== 'fillform') return;
  const values: Record<string, string> = {};
  for (const field of fields) if (!(field.name in values) || heldValue(field)) values[field.name] = heldValue(field);
  Object.assign(options.fillform, { fields, values, initial: { ...values }, page: fields[0]?.page ?? 1, loaded: true });
}

/** The crop box for a picture and an aspect: the largest that fits, centred. */
function defaultCrop(width: number, height: number, aspect: string): Region {
  const [a, b] = aspect.split(':').map(Number);
  if (!a || !b) return { x: 0, y: 0, width, height };
  const ratio = a / b;
  const w = Math.min(width, height * ratio);
  const h = w / ratio;
  return { x: (width - w) / 2, y: (height - h) / 2, width: w, height: h };
}

function resetCrop() {
  const img = usable.value.find((i) => i.kind === 'image');
  options.crop.rect = img?.width ? defaultCrop(img.width, img.height!, options.crop.aspect) : null;
}

function resetPageOptions() {
  if (tool.value === 'crop') resetCrop();
  // What was placed or drawn belongs to the file it was on.
  if (tool.value === 'sign') Object.assign(options.sign, { marks: [], page: 1, selected: null });
  if (tool.value === 'redact') Object.assign(options.redact, { boxes: [], page: 1, selected: null });
  if (tool.value === 'fillform') void loadForm();
  if (tool.value === 'idphoto') {
    options.idphoto.rect = null;
    const first = usable.value.find((i) => i.kind === 'image' && i.width);
    if (first) void frameIdPhoto(first);
  }
  if (tool.value === 'imgblur') options.imgblur.index = Math.min(options.imgblur.index, Math.max(0, usable.value.length - 1));
  resetClip();
  const pages = firstPdf.value?.pages ?? 0;
  if (tool.value === 'organize') options.organize.pages = slots(pages);
  if (tool.value === 'split') {
    options.split.picked = new Set();
    // Split in two by default, so there is something to see at once.
    const half = Math.ceil(pages / 2);
    options.split.ranges = pages > 1 ? `1-${half}, ${half + 1}-${pages}` : '1';
  }
}

/**
 * A cut, a GIF or a frame starts over when the video changes, and only then:
 * the whole video to cut from, its first five seconds as a GIF, one second
 * in as a frame.
 */
let clipOf: string | null = null;
function resetClip() {
  const first = usable.value.find((i) => (i.kind === 'video' || i.kind === 'audio') && i.probe);
  if (!first || first.input.id === clipOf) return;
  clipOf = first.input.id;
  const d = first.probe!.duration;
  Object.assign(options.vidtrim, { start: 0, end: d });
  Object.assign(options.audtrim, { start: 0, end: d });
  Object.assign(options.audring, { start: 0, end: Math.min(d, 30) });
  Object.assign(options.vidgif, { start: 0, end: Math.min(d, 5) });
  options.vidframes.at = Math.min(1, d);
}

/** What belongs to one tool's screen and not the next. */
function forgetScreen() {
  stopActive();
  clipOf = null;
  for (const i of items.value) if (i.kind === 'pdf') void closePdf(i.input.path);
  masks.clear();
  options.protect.password = options.protect.confirm = '';
  options.unlock.password = '';
  before.value = undefined;
}

function openTool(id: ToolId, inputs: api.Input[] = []) {
  forgetScreen();
  tool.value = id;
  items.value = [];
  job.value = null;
  failure.value = null;
  phase.value = 'empty';
  if (inputs.length) addInputs(inputs);
}

function closeTool() {
  forgetScreen();
  tool.value = null;
  items.value = [];
  job.value = null;
  failure.value = null;
  phase.value = 'empty';
}

/**
 * Add files to the open tool. Files of a kind the tool does not take are
 * kept out, and the count of them comes back so the screen can say so.
 */
function addInputs(inputs: api.Input[]): number {
  const t = current.value;
  if (!t) return inputs.length;
  let room = t.max === undefined ? Infinity : t.max - usable.value.length;
  // A one-file tool given a new file swaps it in — only a file it takes: one
  // of the wrong kind is refused and the file already open stays.
  if (t.max === 1 && inputs.some((i) => takes(t, kindOf(i.name)))) {
    for (const i of items.value) if (i.kind === 'pdf') void closePdf(i.input.path);
    items.value = [];
    room = 1;
  }
  let refused = 0;
  const added: Item[] = [];
  for (const input of inputs) {
    const kind = kindOf(input.name);
    if (!takes(t, kind) || room <= 0) {
      refused++;
      continue;
    }
    room--;
    added.push({ input, kind });
  }
  if (added.length) {
    items.value = [...items.value, ...added];
    phase.value = 'loaded';
    failure.value = null;
    for (const item of added) void inspect(items.value.find((i) => i.input.id === item.input.id)!);
  }
  return refused;
}

function removeItem(index: number) {
  const [gone] = items.value.splice(index, 1);
  if (gone?.kind === 'pdf') void closePdf(gone.input.path);
  items.value = [...items.value];
  if (!items.value.length) phase.value = 'empty';
  resetPageOptions();
}

function moveItem(from: number, to: number) {
  if (from === to) return;
  const list = [...items.value];
  const [moved] = list.splice(from, 1);
  list.splice(to, 0, moved);
  items.value = list;
}

function sortByName() {
  items.value = [...items.value].sort((a, b) => a.input.name.localeCompare(b.input.name, undefined, { numeric: true }));
}

function clearItems() {
  for (const i of items.value) if (i.kind === 'pdf') void closePdf(i.input.path);
  items.value = [];
  phase.value = 'empty';
}

/** What the Rust error says, as a locale key the screen can show. */
function explain(e: unknown): { key: string; values?: Record<string, unknown> } | null {
  const text = errorText(e);
  if (/cancelled/.test(text)) return null;
  if (/no-subject/.test(text)) return { key: 'utilities.errors.no_subject' };
  if (/not-smaller/.test(text)) return { key: 'utilities.errors.not_smaller' };
  if (/missing-(libreoffice|pdf2docx|ffmpeg)/.test(text)) return { key: 'utilities.errors.missing_program' };
  const small = text.match(/video-too-small: ([\d.]+)/);
  if (small) return { key: 'utilities.errors.video_too_small', values: { mb: Number(small[1]).toLocaleString(i18n.global.locale.value) } };
  const video = text.match(/video-(no-audio|no-video|bad-range|too-long|busy|silent)/);
  if (video) return { key: `utilities.errors.video_${video[1].replace('-', '_')}` };
  const failed = text.match(/video-failed: “(.+?)”/);
  if (failed) return { key: 'utilities.errors.video_failed', values: { name: failed[1] } };
  if (/no-room/.test(text)) return { key: 'utilities.errors.no_room' };
  if (/install-failed/.test(text)) return { key: 'utilities.errors.install_failed', values: { reason: text } };
  const named = text.match(/(locked|unreadable): “(.+?)”/);
  if (named) {
    // For the unlock tool, "locked" can only mean the password given was not it.
    const key = named[1] === 'locked' && tool.value === 'unlock' ? 'wrong_password' : named[1];
    return { key: `utilities.errors.${key}`, values: { name: named[2] } };
  }
  return { key: 'utilities.errors.other', values: { reason: text } };
}

/**
 * One picture from a PDF, smaller: scaled so its longer side is at most
 * `most` pixels and written as a JPEG at `quality`. The WebView decodes it —
 * a JPEG as a file, raw pixels as they are — so Rust needs no codec.
 */
async function shrinkPicture(bytes: Uint8Array, p: api.PdfPicture, most: number, quality: number): Promise<Uint8Array | null> {
  let source: CanvasImageSource;
  let url: string | null = null;
  if (p.stored === 'jpeg') {
    url = URL.createObjectURL(new Blob([bytes as BlobPart], { type: 'image/jpeg' }));
    const img = new Image();
    img.src = url;
    try {
      await img.decode();
    } catch {
      URL.revokeObjectURL(url);
      return null;
    }
    source = img;
  } else {
    const raw = document.createElement('canvas');
    raw.width = p.width;
    raw.height = p.height;
    const ctx = raw.getContext('2d')!;
    const data = ctx.createImageData(p.width, p.height);
    const per = p.stored === 'rgb' ? 3 : 1;
    for (let i = 0, j = 0; i < p.width * p.height; i++, j += per) {
      data.data[i * 4] = bytes[j];
      data.data[i * 4 + 1] = bytes[j + (per === 3 ? 1 : 0)];
      data.data[i * 4 + 2] = bytes[j + (per === 3 ? 2 : 0)];
      data.data[i * 4 + 3] = 255;
    }
    ctx.putImageData(data, 0, 0);
    source = raw;
  }
  const [w, h] = fitWithin(p.width, p.height, most, most);
  const canvas = document.createElement('canvas');
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext('2d')!;
  ctx.fillStyle = '#fff';
  ctx.fillRect(0, 0, w, h);
  ctx.imageSmoothingQuality = 'high';
  ctx.drawImage(source, 0, 0, w, h);
  if (url) URL.revokeObjectURL(url);
  const out = await encodeCanvas(canvas, 'jpeg', quality);
  canvas.width = canvas.height = 0;
  if (source instanceof HTMLCanvasElement) source.width = source.height = 0;
  return out;
}

/** Each file and the name its result gets. */
function perFile(t: ToolId, files: Item[]): api.PerFile[] {
  return files.map((f) => ({ input: f.input.id, name: outputName(t, f.input.name) }));
}

/** What a video result is called before Rust names it for good. */
function videoExtFor(id: ToolId, name: string): string {
  return videoExt(id, name, {
    convert: options.vidconvert.format,
    trimExact: options.vidtrim.exact,
    audio: options.vidaudio.format,
    framesPng: options.vidframes.png,
  });
}

/** What an audio result is called before Rust names it for good. */
function audioExtFor(id: ToolId, name: string): string {
  return audioExt(id, name, options.audconvert.format);
}

/** The settings of an audio tool, as `utilities::audio::AudioTask` takes them. */
function audioTask(id: ToolId): api.AudioTask {
  switch (id) {
    case 'audconvert':
      return { tool: 'convert', ...options.audconvert };
    case 'audtrim':
      return { tool: 'trim', ...options.audtrim };
    case 'auddenoise':
      return { tool: 'denoise', strength: options.auddenoise.strength };
    case 'audsilence':
      return { tool: 'silence', pause: options.audsilence.pause };
    case 'audspeed':
      return { tool: 'speed', factor: options.audspeed.factor };
    case 'audring':
      return { tool: 'ringtone', ...options.audring };
    default:
      return { tool: 'loudness', ...options.audloud };
  }
}

/** The settings of a video tool, as `utilities::video::Task` takes them. */
function videoTask(id: ToolId): api.VideoTask {
  switch (id) {
    case 'vidcompress': {
      const o = options.vidcompress;
      return { tool: 'compress', height: o.height || null, codec: o.codec, quality: o.quality, targetMb: o.bySize ? o.targetMb : null };
    }
    case 'vidconvert':
      return { tool: 'convert', format: options.vidconvert.format };
    case 'vidtrim':
      return { tool: 'trim', ...options.vidtrim };
    case 'vidaudio':
      return { tool: 'audio', format: options.vidaudio.format };
    case 'vidrotate':
      return { tool: 'rotate', turn: options.vidrotate.turn };
    case 'vidmute':
      return { tool: 'mute' };
    case 'vidframes': {
      const o = options.vidframes;
      return { tool: 'frames', every: o.mode === 'every' ? o.every : null, at: o.mode === 'at' ? o.at : null, png: o.png };
    }
    case 'vidgif':
      return { tool: 'gif', ...options.vidgif };
    default:
      return { tool: 'strip' };
  }
}

/** Redraw a picture and add it to the run. */
async function putPicture(job: string, f: Item, w: number, h: number, format: ImageFormat, quality: number, tool: ToolId, region?: Region) {
  const img = await loadImage(f.input.path);
  const shotAt = options.photo.keepDate ? await shotAtOf(f.input.path, f.input.name) : undefined;
  const bytes = dated(await encodeImage(img, w, h, format, quality, region), format, shotAt);
  await api.putOutput(job, outputName(tool, f.input.name, undefined, extensionFor(format)), bytes);
}

/**
 * Where a crop goes on each picture of a batch: the box drawn on the first;
 * on the others, the same ratio in the middle — or, cut freely, the same box
 * by share of the picture.
 */
function cropFor(f: Item, first: Item): Region {
  const rect = options.crop.rect!;
  if (f === first) return { ...rect };
  if (options.crop.aspect !== 'free') return defaultCrop(f.width!, f.height!, options.crop.aspect);
  const [sx, sy] = [f.width! / first.width!, f.height! / first.height!];
  return { x: rect.x * sx, y: rect.y * sy, width: rect.width * sx, height: rect.height * sy };
}

async function runPdfJob(id: string, inputs: string[], outputs: api.PdfOutput[]) {
  return api.assemble(id, inputs, outputs);
}

async function run() {
  const t = current.value;
  if (!t || !ready.value) return;
  const files = usable.value;
  const first = files[0].input.name;
  phase.value = 'running';
  failure.value = null;
  progress.done = 0;
  progress.total = 0;
  stopActive();
  const run: Run = { job: null, cancelled: false };
  active = run;
  /** Whether the screen still shows this run: not cancelled, not since left. */
  const shown = () => active === run;
  /** Stop here if the run was cancelled: checked before each step that costs. */
  const check = () => {
    if (run.cancelled) throw new Error('cancelled');
  };
  /** Progress, written only while this run is the one on screen. */
  const tick = () => {
    if (shown()) progress.done++;
  };
  const expect = (n: number) => {
    if (shown()) progress.total += n;
  };
  let started: api.Job | null = null;
  let sizeIn: number | undefined = files.reduce((n, f) => n + f.input.size, 0);
  try {
    started = await api.newJob(t.id);
    run.job = started.id;
    check();
    const ids = files.map((f) => f.input.id);
    let result: api.Job;
    switch (t.id) {
      case 'merge':
        result = await runPdfJob(started.id, ids, [
          {
            name: outputName('merge', first),
            picks: files.map((_, source) => ({ source, pages: null, rotate: 0 })),
            // Each file under a bookmark of its name, its own bookmarks inside.
            outline: options.merge.bookmarks ? { byFile: files.map((f) => stem(f.input.name)) } : 'keep',
          },
        ]);
        break;
      case 'split': {
        const parts = splitPlan.value.parts;
        const name = (k: number) =>
          options.split.mode === 'pick' ? `${stem(first)}-trich.pdf` : outputName('split', first, k);
        result = await runPdfJob(
          started.id,
          [ids[0]],
          parts.map((pages, k) => ({ name: name(k + 1), picks: [{ source: 0, pages, rotate: 0 }] })),
        );
        break;
      }
      case 'organize':
        result = await runPdfJob(started.id, [ids[0]], [
          {
            name: outputName('organize', first),
            picks: options.organize.pages.map((s) => ({ source: 0, pages: [s.page], rotate: s.rotate })),
          },
        ]);
        break;
      case 'rotate':
        result = await runPdfJob(
          started.id,
          ids,
          files.map((f, source) => ({ name: outputName('rotate', f.input.name), picks: [{ source, pages: null, rotate: options.rotate.angle }] })),
        );
        break;
      case 'img2pdf': {
        // A JPEG goes in as it is; anything else is redrawn as one here, and
        // a photo of a page is cut to the page and made flat.
        const { straighten, scan, corners } = options.img2pdf;
        const jpegs: string[] = [];
        expect(files.length);
        for (const f of files) {
          check();
          if (straighten) {
            const flat = await straightenedJpeg(f.input.path, corners[f.input.id] ?? WHOLE, scan);
            jpegs.push((await api.stage(`${stem(f.input.name)}.jpg`, flat)).id);
          } else if (isJpegName(f.input.name)) jpegs.push(f.input.id);
          else jpegs.push((await api.stage(`${stem(f.input.name)}.jpg`, await asJpeg(f.input.path))).id);
          tick();
        }
        const { size, orientation, margin, perPage } = options.img2pdf;
        result = await api.imagesToPdf(started.id, jpegs, { size, orientation, margin, perPage }, outputName('img2pdf', first));
        break;
      }
      case 'pdf2img': {
        const { format, dpi } = options.pdf2img;
        expect(files.reduce((n, f) => n + (f.pages ?? 0), 0));
        for (const f of files) {
          const pages = f.pages ?? 0;
          for (let p = 1; p <= pages; p++) {
            check();
            const bytes = await pageAsImage(f.input.path, p, dpi, format);
            await api.putOutput(started.id, pageImageName(f.input.name, p, pages, format), bytes);
            tick();
          }
        }
        result = await api.getJob(started.id);
        break;
      }
      case 'watermark': {
        const w = options.watermark;
        const picture =
          w.mode === 'text' ? textMark(w.text, w.color, w.opacity) : imageMark(await loadImage(w.logo!.path), w.opacity);
        if (!picture) throw new Error('no watermark');
        result = await api.watermark(
          started.id,
          perFile(t.id, files),
          picture,
          { position: w.position, tile: w.tile, size: w.size, rotate: w.rotate, under: w.under },
          w.exceptFirst,
        );
        break;
      }
      case 'numbers': {
        const n = options.numbers;
        result = await api.numberPages(started.id, perFile(t.id, files), {
          position: n.position, format: n.format, start: n.start, skipFirst: n.skipFirst, size: n.size,
        });
        break;
      }
      case 'protect':
        result = await api.protect(started.id, perFile(t.id, files), options.protect.password);
        break;
      case 'unlock':
        result = await api.unlock(started.id, perFile(t.id, files), options.unlock.password);
        break;
      case 'pdfcrop': {
        const c = options.pdfcrop;
        const named = (boxes: api.FramedFile['boxes']) => (f: Item) => ({ ...perFile(t.id, [f])[0], boxes });
        if (c.mode === 'size') {
          const [width, height] = PAPERS[c.paper];
          result = await api.frame(started.id, files.map(named([])), { width, height, orientation: c.orientation });
        } else if (c.mode === 'manual') {
          const box = shareOf(c.rect!, c.frame!.width, c.frame!.height);
          result = await api.frame(started.id, files.map(named([box])), null);
        } else {
          // Each page to what is on it, found by drawing it.
          expect(files.reduce((n, f) => n + (f.pages ?? 0), 0));
          const framed: api.FramedFile[] = [];
          for (const f of files) {
            const boxes: api.FramedFile['boxes'] = [];
            for (let p = 1; p <= (f.pages ?? 0); p++) {
              check();
              boxes.push(await contentBox(f.input.path, p, c.margin));
              tick();
            }
            framed.push(named(boxes)(f));
          }
          result = await api.frame(started.id, framed, null);
        }
        break;
      }
      case 'sign': {
        // Each mark drawn as the picture it becomes, at the page's own size.
        const marks = options.sign.marks;
        expect(marks.length);
        const sizes = new Map<number, { width: number; height: number }>();
        const pictures: Uint8Array[] = [];
        const placed: Parameters<typeof api.place>[2] = [];
        for (const m of marks) {
          check();
          if (!sizes.has(m.page)) sizes.set(m.page, await shownPageSize(files[0].input.path, m.page));
          const picture = await markPicture(m, sizes.get(m.page)!);
          pictures.push(picture.rgba);
          placed.push({ page: m.page, share: edges(m), width: picture.width, height: picture.height });
          tick();
        }
        const pixels = new Uint8Array(pictures.reduce((n, p) => n + p.length, 0));
        pictures.reduce((at, p) => (pixels.set(p, at), at + p.length), 0);
        result = await api.place(started.id, perFile(t.id, files), placed, pixels);
        break;
      }
      case 'fillform': {
        const ff = options.fillform;
        const value = (f: FormField) => {
          const v = ff.values[f.name] ?? '';
          if (f.type === 'checkbox') return v ? 'on' : '';
          if (f.type === 'radiobutton') return v && v === f.exportValue ? 'on' : '';
          return v;
        };
        const kind = (f: FormField): api.Filled['kind'] =>
          f.type === 'text' ? 'text' : f.type === 'checkbox' ? 'check' : f.type === 'radiobutton' ? 'radio' : 'choice';
        const editable = ff.fields.filter((f) => !f.readOnly);
        if (!ff.flatten) {
          // Only what changed: an untouched box keeps its own appearance.
          const changed = editable.filter((f) => ff.values[f.name] !== ff.initial[f.name]);
          const values = changed.map((f) => ({ widget: f.id, kind: kind(f), value: value(f) }));
          result = await api.fillForm(started.id, perFile(t.id, files), values, false, [], new Uint8Array());
          break;
        }
        // Flattened: every box that holds something, drawn as it will stay.
        const sizes = new Map<number, { width: number; height: number }>();
        const pictures: Uint8Array[] = [];
        const placed: Parameters<typeof api.place>[2] = [];
        expect(ff.fields.length);
        for (const f of ff.fields) {
          check();
          const v = value(f);
          tick();
          if (!v) continue;
          if (!sizes.has(f.page)) sizes.set(f.page, await shownPageSize(files[0].input.path, f.page));
          const label = f.choices?.find((c) => c.value === v)?.label ?? v;
          const pic = f.type === 'checkbox'
            ? valuePicture('check', '', f.box, sizes.get(f.page)!)
            : f.type === 'radiobutton'
              ? valuePicture('dot', '', f.box, sizes.get(f.page)!)
              : valuePicture('text', label, f.box, sizes.get(f.page)!, f.multiline);
          pictures.push(pic.rgba);
          placed.push({ page: f.page, share: edges(f.box), width: pic.width, height: pic.height });
        }
        const pixels = new Uint8Array(pictures.reduce((n, p) => n + p.length, 0));
        pictures.reduce((at, p) => (pixels.set(p, at), at + p.length), 0);
        result = await api.fillForm(started.id, perFile(t.id, files), [], true, placed, pixels);
        break;
      }
      case 'redact': {
        const r = options.redact;
        const byPage = new Map<number, Hidden[]>();
        for (const b of r.boxes) byPage.set(b.page, [...(byPage.get(b.page) ?? []), b]);
        // Read the words left on a blacked-out page only where Vision can.
        const reading = r.ocr && !!vision.value?.text;
        const languages = ocrLanguages(vision.value, 'vi');
        expect(byPage.size);
        const pages: { page: number; lines: TextLine[] }[] = [];
        for (const [page, boxes] of [...byPage].sort((a, b) => a[0] - b[0])) {
          check();
          const drawn = await blackedPage(files[0].input.path, page, boxes);
          await api.pagePut(started.id, files[0].input.id, page, drawn.jpeg);
          const lines = reading ? await api.recognize(drawn.pixels.width, drawn.pixels.height, drawn.pixels.rgba, languages) : [];
          pages.push({ page, lines });
          tick();
        }
        result = await api.redact(started.id, perFile(t.id, files), pages, r.clean);
        break;
      }
      case 'pdf2text': {
        const tr = i18n.global.t;
        expect(files.length);
        for (const f of files) {
          const text = await pdfText(f.input.path, tr('utilities.options.text_page'), tr('utilities.options.text_none'), () => !run.cancelled);
          check();
          await api.putOutput(started.id, outputName('pdf2text', f.input.name), new TextEncoder().encode(text));
          tick();
        }
        result = await api.getJob(started.id);
        break;
      }
      case 'compress': {
        const { dpi, quality } = COMPRESS_LEVELS[options.compress.level];
        for (const f of files) {
          const { pictures, pageLongSide } = await api.pdfPictures(f.input.id);
          const most = Math.round((pageLongSide / 72) * dpi);
          expect(pictures.length);
          for (const p of pictures) {
            check();
            const smaller = await shrinkPicture(await api.pdfPicture(f.input.id, p.id), p, most, quality);
            if (smaller && smaller.length < p.bytes * 0.9) await api.compressPut(started.id, f.input.id, p.id, smaller);
            tick();
          }
        }
        result = await api.compressPdf(started.id, perFile(t.id, files));
        const kept = files.length - result.outputs.length;
        const made = new Set(result.outputs.map((o) => o.name));
        const shrunk = files.filter((f) => made.has(outputName('compress', f.input.name)));
        // Matched by name; two inputs of one name make that guesswork, so say nothing.
        sizeIn = shrunk.length === result.outputs.length ? shrunk.reduce((n, f) => n + f.input.size, 0) : undefined;
        if (kept > 0) showAppNotice(i18n.global.t('utilities.errors.some_not_smaller', { n: kept }, kept));
        break;
      }
      case 'office2pdf':
        result = await api.officeToPdf(started.id, perFile(t.id, files));
        break;
      case 'pdf2word':
        result = await api.pdfToWord(started.id, perFile(t.id, files));
        break;
      case 'audmerge':
        result = await api.audioMerge(started.id, ids, outputName(t.id, first, undefined, audioExtFor(t.id, first)), options.audmerge.crossfade);
        sizeIn = undefined;
        break;
      case 'vidloud':
      case 'audconvert':
      case 'audtrim':
      case 'audloud':
      case 'auddenoise':
      case 'audsilence':
      case 'audspeed':
      case 'audring': {
        const ext = (f: Item) => (t.id === 'vidloud' ? videoExtFor(t.id, f.input.name) : audioExtFor(t.id, f.input.name));
        const names = files.map((f) => ({ input: f.input.id, name: outputName(t.id, f.input.name, undefined, ext(f)) }));
        result = await api.audio(started.id, names, audioTask(t.id), t.id === 'vidloud');
        if (t.id !== 'audconvert') sizeIn = undefined;
        break;
      }
      case 'vidmerge':
        result = await api.videoMerge(started.id, ids, outputName(t.id, first, undefined, videoExtFor(t.id, first)));
        break;
      case 'vidcompress':
      case 'vidconvert':
      case 'vidtrim':
      case 'vidaudio':
      case 'vidstrip':
      case 'vidgif':
      case 'vidrotate':
      case 'vidmute':
      case 'vidframes': {
        const names = files.map((f) => ({ input: f.input.id, name: outputName(t.id, f.input.name, undefined, videoExtFor(t.id, f.input.name)) }));
        result = await api.video(started.id, names, videoTask(t.id));
        // Left out because it came out no smaller: said, as for PDFs.
        const kept = files.length - result.outputs.length;
        if (t.id === 'vidcompress' && kept > 0) showAppNotice(i18n.global.t('utilities.errors.some_not_smaller', { n: kept }, kept));
        if (t.id === 'vidcompress' && kept > 0) sizeIn = undefined;
        if (t.id !== 'vidcompress' && t.id !== 'vidtrim') sizeIn = undefined;
        break;
      }
      case 'removebg': {
        const { backdrop, trim } = options.removebg;
        const format = backdrop === 'transparent' ? 'png' : 'jpeg';
        expect(files.length);
        const skipped: string[] = [];
        for (const f of files) {
          check();
          let mask: Mask;
          try {
            mask = await maskFor(f);
          } catch (e) {
            // A picture with no subject is left out, not the reason the rest fail.
            if (!/no-subject/.test(errorText(e))) throw e;
            skipped.push(f.input.name);
            tick();
            continue;
          }
          const img = await loadImage(f.input.path);
          const canvas = cutOut(img, mask, backdrop, trim);
          const bytes = await encodeCanvas(canvas, format);
          canvas.width = canvas.height = 0;
          await api.putOutput(started.id, outputName('removebg', f.input.name, undefined, extensionFor(format)), bytes);
          tick();
        }
        if (skipped.length === files.length) throw new Error('no-subject');
        if (skipped.length) {
          showAppNotice(i18n.global.t('utilities.errors.some_without_subject', { names: skipped.join(', ') }, skipped.length));
        }
        result = await api.getJob(started.id);
        break;
      }
      case 'imgtext': {
        const languages = ocrLanguages(vision.value, options.imgtext.language);
        expect(files.length);
        for (const f of files) {
          check();
          const px = pixelsOf(await loadImage(f.input.path), 3000);
          const lines = await api.recognize(px.width, px.height, px.rgba, languages);
          await api.putOutput(started.id, outputName('imgtext', f.input.name), new TextEncoder().encode(linesToText(lines) + '\n'));
          tick();
        }
        result = await api.getJob(started.id);
        break;
      }
      case 'ocr': {
        const o = options.ocr;
        const languages = ocrLanguages(vision.value, o.language);
        const tr = i18n.global.t;
        expect(files.reduce((n, f) => n + (f.pages ?? 0), 0));
        const found: api.SearchableFile[] = [];
        for (const f of files) {
          const pages: { page: number; lines: TextLine[] }[] = [];
          const text: string[] = [];
          for (let p = 1; p <= (f.pages ?? 0); p++) {
            check();
            let lines: TextLine[] = [];
            // A page that has text already is not read again; the .txt takes
            // the text it has, not a "no text here".
            const own = o.skipText ? await pageWords(f.input.path, p) : '';
            if (!own) {
              check();
              const px = await pagePixels(f.input.path, p);
              lines = await api.recognize(px.width, px.height, px.rgba, languages);
            }
            pages.push({ page: p, lines });
            text.push(`—— ${tr('utilities.options.text_page')} ${p} ——\n\n${own || linesToText(lines) || tr('utilities.options.text_none')}`);
            tick();
          }
          found.push({ input: f.input.id, name: outputName('ocr', f.input.name), pages });
          if (o.text) await api.putOutput(started.id, outputName('pdf2text', f.input.name), new TextEncoder().encode(text.join('\n\n') + '\n'));
        }
        result = o.pdf ? await api.searchable(started.id, found) : await api.getJob(started.id);
        break;
      }
      case 'exif': {
        // JPEG and PNG are cleaned in Rust without re-encoding; anything else
        // is redrawn, which leaves nothing of what it carried.
        const inPlace = files.filter((f) => cleansInPlace(f.input.name));
        const redraw = files.filter((f) => !cleansInPlace(f.input.name));
        expect(redraw.length);
        for (const f of redraw) {
          check();
          await putPicture(started.id, f, f.width!, f.height!, ownFormat(f.input.name, webp.value), 0.92, 'exif');
          tick();
        }
        result = inPlace.length ? await api.stripMetadata(started.id, perFile(t.id, inPlace)) : await api.getJob(started.id);
        break;
      }
      case 'imgcompress': {
        // As small as asked; a picture that does not come out smaller is left out.
        const c = options.imgcompress;
        const target = Math.round(c.target * 1024);
        expect(files.length);
        const kept: Item[] = [];
        let over = 0;
        for (const f of files) {
          check();
          const format = c.format === 'keep' ? ownFormat(f.input.name, webp.value) : c.format;
          const shotAt = options.photo.keepDate ? await shotAtOf(f.input.path, f.input.name) : undefined;
          // The date goes in after the fitting: room is kept for it (86 bytes of EXIF).
          const room = target && shotAt && format === 'jpeg' ? Math.max(1, target - 96) : target;
          const canvas = canvasOf(await loadImage(f.input.path), 12000, format === 'jpeg');
          const { bytes: fitted, fits } = await shrink(canvas, format, c.quality, room);
          canvas.width = canvas.height = 0;
          tick();
          if (!fits) over++;
          const bytes = dated(fitted, format, shotAt);
          if (bytes.length >= f.input.size) continue;
          await api.putOutput(started.id, outputName('imgcompress', f.input.name, undefined, extensionFor(format)), bytes);
          kept.push(f);
        }
        if (!kept.length) throw new Error('not-smaller');
        sizeIn = kept.reduce((n, f) => n + f.input.size, 0);
        const left = files.length - kept.length;
        if (left) showAppNotice(i18n.global.t('utilities.errors.some_not_smaller_images', { n: left }, left));
        if (over) showAppNotice(i18n.global.t('utilities.errors.over_target', { n: over, kb: c.target }, over));
        result = await api.getJob(started.id);
        break;
      }
      case 'imgrotate': {
        // A JPEG turns by what it says, losslessly in Rust; anything else is redrawn.
        const turn = { ...options.imgrotate };
        const jpegs = files.filter((f) => isJpegName(f.input.name));
        const others = files.filter((f) => !isJpegName(f.input.name));
        expect(others.length);
        for (const f of others) {
          check();
          const format = ownFormat(f.input.name, webp.value);
          const canvas = turnedCanvas(await loadImage(f.input.path), turn, format === 'jpeg');
          await api.putOutput(started.id, outputName('imgrotate', f.input.name, undefined, extensionFor(format)), await encode(canvas, format, 0.95));
          canvas.width = canvas.height = 0;
          tick();
        }
        result = jpegs.length ? await api.turnJpegs(started.id, perFile('imgrotate', jpegs), turn) : await api.getJob(started.id);
        break;
      }
      case 'imgmark': {
        const w = options.watermark;
        const mark = w.mode === 'text' ? textMark(w.text, w.color, w.opacity) : imageMark(await loadImage(w.logo!.path), w.opacity);
        if (!mark) throw new Error('no watermark');
        expect(files.length);
        for (const f of files) {
          check();
          const format = ownFormat(f.input.name, webp.value);
          const canvas = await markedCanvas(await loadImage(f.input.path), mark, w, 12000, format === 'jpeg');
          const shotAt = options.photo.keepDate ? await shotAtOf(f.input.path, f.input.name) : undefined;
          await api.putOutput(started.id, outputName('imgmark', f.input.name, undefined, extensionFor(format)), dated(await encode(canvas, format), format, shotAt));
          canvas.width = canvas.height = 0;
          tick();
        }
        result = await api.getJob(started.id);
        break;
      }
      case 'collage': {
        expect(1);
        const canvas = await collageCanvas(files.map((f) => f.input.path), options.collage.layout, options.collage.gap);
        check();
        await api.putOutput(started.id, outputName('collage', first, undefined, 'jpg'), await encode(canvas, 'jpeg', 0.92));
        canvas.width = canvas.height = 0;
        tick();
        result = await api.getJob(started.id);
        break;
      }
      case 'idphoto': {
        const p = options.idphoto;
        const f = files[0];
        expect(p.sheet ? 2 : 1);
        const img = await loadImage(f.input.path);
        const recolour = p.backdrop !== 'keep' && !!vision.value?.subject;
        const mask = recolour ? await maskFor(f).catch(() => undefined) : undefined;
        const photo = idPhotoCanvas(img, p.rect!, idPixels(p.size), recolour ? p.backdrop : null, mask);
        const name = `${stem(f.input.name)}-${SIZE_NAMES[p.size]}`;
        await api.putOutput(started.id, `${name}.jpg`, withDpi(await encode(photo, 'jpeg', 0.95), 300));
        tick();
        if (p.sheet) {
          check();
          const sheet = sheetCanvas(photo);
          await api.putOutput(started.id, `${name}-to-in-10x15.jpg`, withDpi(await encode(sheet, 'jpeg', 0.95), 300));
          sheet.width = sheet.height = 0;
          tick();
        }
        photo.width = photo.height = 0;
        result = await api.getJob(started.id);
        break;
      }
      case 'imgblur': {
        const b = options.imgblur;
        expect(files.length);
        for (const f of files) {
          check();
          if (b.faces) await findFaces(f);
          const boxes = b.boxes[f.input.id] ?? [];
          if (boxes.length) {
            const format = ownFormat(f.input.name, webp.value);
            const canvas = canvasOf(await loadImage(f.input.path), 12000, format === 'jpeg');
            cover(canvas, boxes, b.style);
            await api.putOutput(started.id, outputName('imgblur', f.input.name, undefined, extensionFor(format)), await encode(canvas, format));
            canvas.width = canvas.height = 0;
          }
          tick();
        }
        result = await api.getJob(started.id);
        break;
      }
      case 'resize':
      case 'crop':
      case 'imgconvert': {
        expect(files.length);
        for (const f of files) {
          check();
          const own = ownFormat(f.input.name, webp.value);
          let [w, h] = [f.width!, f.height!];
          let format = own;
          const quality = 0.92;
          let region: Region | undefined;
          if (t.id === 'imgconvert') {
            format = options.imgconvert.format;
          } else if (t.id === 'resize') {
            const r = options.resize;
            [w, h] = r.mode === 'percent'
              ? [Math.max(1, Math.round((w * r.percent) / 100)), Math.max(1, Math.round((h * r.percent) / 100))]
              : fitWithin(w, h, r.width, r.height, r.enlarge);
          } else {
            region = cropFor(f, files[0]);
            [w, h] = [region.width, region.height];
          }
          await putPicture(started.id, f, w, h, format, quality, t.id, region);
          tick();
        }
        result = await api.getJob(started.id);
        break;
      }
    }
    // Cancelled while the last step finished anyway: its result is not wanted.
    check();
    job.value = result;
    before.value = sizeIn;
    phase.value = 'done';
    void refreshUnsaved();
  } catch (e) {
    if (started) void api.discard(started.id).catch(() => {}).then(refreshUnsaved);
    if (shown()) {
      failure.value = run.cancelled ? null : explain(e);
      phase.value = 'loaded';
    }
  } finally {
    if (active === run) active = null;
  }
}

function cancel() {
  if (!active) return;
  active.cancelled = true;
  if (active.job) void api.cancel(active.job);
}

/** Back from a result to the files and options that made it. */
function editAgain() {
  phase.value = items.value.length ? 'loaded' : 'empty';
  job.value = null;
  before.value = undefined;
}

/** Open a result from the sidebar. */
function showJob(saved: api.Job) {
  const id = toolById(saved.tool)?.id;
  if (!id) return;
  openTool(id);
  job.value = saved;
  phase.value = 'done';
}

/** Hand a result to another tool, as its input. */
async function chain(next: ToolId) {
  const from = job.value;
  if (!from) return;
  const inputs = await Promise.all(from.outputs.map((o) => api.inputFromOutput(from.id, o.name)));
  openTool(next, inputs);
}

async function refreshUnsaved() {
  try {
    const found = (await api.unsavedResults()) ?? [];
    // A run still going writes its files as it goes, so it has outputs, but it
    // is not a result yet: opening it from the list would cancel it and
    // throw those files away under the result on screen.
    unsaved.value = found.filter((j) => j.id !== active?.job);
  } catch {
    unsaved.value = [];
  }
}

function noteSaved(updated: api.Job) {
  if (job.value?.id === updated.id) job.value = updated;
  void refreshUnsaved();
}

let unlisten: (() => void) | null = null;
async function listenForProgress() {
  if (unlisten) return;
  unlisten = await api.onProgress((p) => {
    if (!active || p.job !== active.job) return;
    progress.done = p.done;
    progress.total = p.total;
  });
}

function stopListening() {
  unlisten?.();
  unlisten = null;
}

export function useWorkbench() {
  return {
    tool, current, items, usable, firstPdf, phase, progress, job, before, failure, options, unsaved, splitPlan, ready, webp,
    videoExtFor, audioExtFor, resetCrop, defaultCrop, vision, askVision, maskFor, findCorners, frameIdPhoto, findFaces, office, askOffice, installing, installError, installPdf2docx,
    openTool, closeTool, addInputs, removeItem, moveItem, sortByName, clearItems, run, cancel, editAgain,
    showJob, chain, refreshUnsaved, noteSaved, listenForProgress, stopListening,
  };
}

/** For tests: back to a fresh screen. */
export function resetWorkbench() {
  closeTool();
  unsaved.value = [];
}
