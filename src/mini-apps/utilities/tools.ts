/**
 * The tools Utilities offers, and the small decisions about them that do not
 * need a screen to test: which tools fit which files, what a search matches,
 * what a range of pages means, what a result is called.
 *
 * Design: `docs/features/utilities.md` §2. Only tools that are built are
 * listed: the grid never shows a card for something that does not work yet.
 *
 * Names, descriptions and button words live in the locale files under
 * `utilities.tools.<id>`, so this file holds no English a person reads.
 */
import type { Component } from 'vue';
import {
  Crop, Eraser, EyeOff, FileDown, FileImage, FileInput, FileOutput, FileSearch, FileStack, FileType, FormInput, Frame, Images, LayoutGrid,
  Grid2x2, ListOrdered, Lock, LockOpen, Minimize2, Repeat, RotateCw, RotateCwSquare, Scaling, ScanFace, ScanText, Scissors, Signature,
  SquareMinus, SquareUser, Stamp, BadgeCheck, Shrink, Repeat2, Clapperboard, AudioLines, ShieldOff, Combine, ImagePlay, VolumeX, GalleryHorizontalEnd,
  FileMusic, Volume2, Sparkles, AudioWaveform, Gauge, BellRing,
} from 'lucide-vue-next';

export type ToolId =
  | 'merge' | 'split' | 'organize' | 'rotate' | 'compress' | 'watermark' | 'numbers' | 'protect' | 'unlock'
  | 'pdfcrop' | 'sign' | 'fillform' | 'redact'
  | 'ocr' | 'office2pdf' | 'pdf2word' | 'img2pdf' | 'pdf2img' | 'pdf2text'
  | 'removebg' | 'imgtext' | 'imgcompress' | 'resize' | 'crop' | 'imgconvert' | 'exif'
  | 'idphoto' | 'imgmark' | 'collage' | 'imgrotate' | 'imgblur'
  | 'vidcompress' | 'vidconvert' | 'vidtrim' | 'vidaudio' | 'vidstrip' | 'vidmerge' | 'vidgif' | 'vidrotate' | 'vidmute' | 'vidframes' | 'vidloud'
  | 'audconvert' | 'audtrim' | 'audmerge' | 'audloud' | 'auddenoise' | 'audsilence' | 'audspeed' | 'audring';
export type CategoryId = 'pdf' | 'convert' | 'image' | 'video' | 'audio';
export type InputKind = 'pdf' | 'image' | 'office' | 'video' | 'audio';

export interface ToolDef {
  id: ToolId;
  category: CategoryId;
  icon: Component;
  /** The kind of file it is for. */
  accepts: InputKind;
  /** Other kinds it takes too: the audio tools work on a video's sound. */
  alsoAccepts?: InputKind[];
  /** Fewest files it can run with. */
  min: number;
  /** Most files it takes, when there is a limit. */
  max?: number;
  /**
   * What the middle of the screen shows once files are in: a list of files to
   * put in order, the pages of one file, a preview of the first page with what
   * will be drawn on it, or one picture to cut.
   */
  workspace: 'files' | 'pages' | 'preview' | 'crop' | 'cutout' | 'frame' | 'board' | 'form' | 'idphoto' | 'imgmark' | 'collage' | 'imgblur' | 'clip';
  /**
   * What it needs that is not always there, on macOS only: Apple's Vision
   * (`utilities::vision`), or a program the sealed room runs.
   */
  needs?: 'subject' | 'text' | 'libreoffice' | 'pdf2docx' | 'ffmpeg';
}

export const CATEGORIES: readonly CategoryId[] = ['pdf', 'convert', 'image', 'video', 'audio'];

export const TOOLS: readonly ToolDef[] = [
  { id: 'merge',    category: 'pdf',     icon: FileStack,  accepts: 'pdf',   min: 2,         workspace: 'files' },
  { id: 'split',    category: 'pdf',     icon: Scissors,   accepts: 'pdf',   min: 1, max: 1, workspace: 'pages' },
  { id: 'organize', category: 'pdf',     icon: LayoutGrid, accepts: 'pdf',   min: 1, max: 1, workspace: 'pages' },
  { id: 'rotate',   category: 'pdf',     icon: RotateCw,   accepts: 'pdf',   min: 1,         workspace: 'files' },
  { id: 'compress', category: 'pdf',     icon: FileDown,   accepts: 'pdf',   min: 1,         workspace: 'files' },
  { id: 'watermark', category: 'pdf',    icon: Stamp,      accepts: 'pdf',   min: 1,         workspace: 'preview' },
  { id: 'numbers',  category: 'pdf',     icon: ListOrdered, accepts: 'pdf',  min: 1,         workspace: 'preview' },
  { id: 'protect',  category: 'pdf',     icon: Lock,       accepts: 'pdf',   min: 1,         workspace: 'files' },
  { id: 'unlock',   category: 'pdf',     icon: LockOpen,   accepts: 'pdf',   min: 1,         workspace: 'files' },
  { id: 'sign',     category: 'pdf',     icon: Signature,  accepts: 'pdf',   min: 1, max: 1, workspace: 'board' },
  { id: 'fillform', category: 'pdf',     icon: FormInput,  accepts: 'pdf',   min: 1, max: 1, workspace: 'form' },
  { id: 'redact',   category: 'pdf',     icon: SquareMinus, accepts: 'pdf',  min: 1, max: 1, workspace: 'board' },
  { id: 'pdfcrop',  category: 'pdf',     icon: Frame,      accepts: 'pdf',   min: 1,         workspace: 'frame' },
  { id: 'ocr',      category: 'pdf',     icon: FileSearch, accepts: 'pdf',   min: 1,         workspace: 'files', needs: 'text' },
  { id: 'office2pdf', category: 'convert', icon: FileInput, accepts: 'office', min: 1,       workspace: 'files', needs: 'libreoffice' },
  { id: 'pdf2word', category: 'convert', icon: FileOutput, accepts: 'pdf',   min: 1,         workspace: 'files', needs: 'pdf2docx' },
  { id: 'img2pdf',  category: 'convert', icon: FileImage,  accepts: 'image', min: 1,         workspace: 'files' },
  { id: 'pdf2img',  category: 'convert', icon: Images,     accepts: 'pdf',   min: 1,         workspace: 'files' },
  { id: 'pdf2text', category: 'convert', icon: FileType,   accepts: 'pdf',   min: 1,         workspace: 'files' },
  { id: 'removebg', category: 'image',   icon: Eraser,     accepts: 'image', min: 1,         workspace: 'cutout', needs: 'subject' },
  { id: 'imgtext',  category: 'image',   icon: ScanText,   accepts: 'image', min: 1,         workspace: 'files', needs: 'text' },
  { id: 'imgcompress', category: 'image', icon: Minimize2, accepts: 'image', min: 1,         workspace: 'files' },
  { id: 'resize',   category: 'image',   icon: Scaling,    accepts: 'image', min: 1,         workspace: 'files' },
  { id: 'crop',     category: 'image',   icon: Crop,       accepts: 'image', min: 1,         workspace: 'crop' },
  { id: 'idphoto',  category: 'image',   icon: SquareUser, accepts: 'image', min: 1, max: 1, workspace: 'idphoto' },
  { id: 'imgmark',  category: 'image',   icon: BadgeCheck, accepts: 'image', min: 1,         workspace: 'imgmark' },
  { id: 'collage',  category: 'image',   icon: Grid2x2,    accepts: 'image', min: 2,         workspace: 'collage' },
  { id: 'imgrotate', category: 'image',  icon: RotateCwSquare, accepts: 'image', min: 1,     workspace: 'files' },
  { id: 'imgblur',  category: 'image',   icon: ScanFace,   accepts: 'image', min: 1,         workspace: 'imgblur' },
  { id: 'imgconvert', category: 'image', icon: Repeat,     accepts: 'image', min: 1,         workspace: 'files' },
  { id: 'exif',     category: 'image',   icon: EyeOff,     accepts: 'image', min: 1,         workspace: 'files' },
  { id: 'vidcompress', category: 'video', icon: Shrink,    accepts: 'video', min: 1,         workspace: 'files', needs: 'ffmpeg' },
  { id: 'vidtrim',  category: 'video',   icon: Clapperboard, accepts: 'video', min: 1, max: 1, workspace: 'clip', needs: 'ffmpeg' },
  { id: 'vidconvert', category: 'video', icon: Repeat2,    accepts: 'video', min: 1,         workspace: 'files', needs: 'ffmpeg' },
  { id: 'vidaudio', category: 'video',   icon: AudioLines, accepts: 'video', min: 1,         workspace: 'files', needs: 'ffmpeg' },
  { id: 'vidmerge', category: 'video',   icon: Combine,    accepts: 'video', min: 2,         workspace: 'files', needs: 'ffmpeg' },
  { id: 'vidgif',   category: 'video',   icon: ImagePlay,  accepts: 'video', min: 1, max: 1, workspace: 'clip', needs: 'ffmpeg' },
  { id: 'vidrotate', category: 'video',  icon: RotateCwSquare, accepts: 'video', min: 1,     workspace: 'files', needs: 'ffmpeg' },
  { id: 'vidmute',  category: 'video',   icon: VolumeX,    accepts: 'video', min: 1,         workspace: 'files', needs: 'ffmpeg' },
  { id: 'vidframes', category: 'video',  icon: GalleryHorizontalEnd, accepts: 'video', min: 1, max: 1, workspace: 'clip', needs: 'ffmpeg' },
  { id: 'vidstrip', category: 'video',   icon: ShieldOff,  accepts: 'video', min: 1,         workspace: 'files', needs: 'ffmpeg' },
  { id: 'vidloud',  category: 'video',   icon: Volume2,    accepts: 'video', min: 1,         workspace: 'files', needs: 'ffmpeg' },
  { id: 'audconvert', category: 'audio', icon: FileMusic,  accepts: 'audio', alsoAccepts: ['video'], min: 1, workspace: 'files', needs: 'ffmpeg' },
  { id: 'audtrim',  category: 'audio',   icon: Scissors,   accepts: 'audio', alsoAccepts: ['video'], min: 1, max: 1, workspace: 'clip', needs: 'ffmpeg' },
  { id: 'audmerge', category: 'audio',   icon: Combine,    accepts: 'audio', alsoAccepts: ['video'], min: 2, workspace: 'files', needs: 'ffmpeg' },
  { id: 'audloud',  category: 'audio',   icon: Volume2,    accepts: 'audio', alsoAccepts: ['video'], min: 1, workspace: 'files', needs: 'ffmpeg' },
  { id: 'auddenoise', category: 'audio', icon: Sparkles,   accepts: 'audio', alsoAccepts: ['video'], min: 1, workspace: 'files', needs: 'ffmpeg' },
  { id: 'audsilence', category: 'audio', icon: AudioWaveform, accepts: 'audio', alsoAccepts: ['video'], min: 1, workspace: 'files', needs: 'ffmpeg' },
  { id: 'audspeed', category: 'audio',   icon: Gauge,      accepts: 'audio', alsoAccepts: ['video'], min: 1, workspace: 'files', needs: 'ffmpeg' },
  { id: 'audring',  category: 'audio',   icon: BellRing,   accepts: 'audio', alsoAccepts: ['video'], min: 1, max: 1, workspace: 'clip', needs: 'ffmpeg' },
];

/** Whether a tool takes files of this kind. */
export function takes(tool: ToolDef, kind: InputKind | null): boolean {
  return kind !== null && (kind === tool.accepts || !!tool.alsoAccepts?.includes(kind));
}

export function toolById(id: string | null | undefined): ToolDef | undefined {
  return TOOLS.find((t) => t.id === id);
}

const IMAGE_EXTENSIONS = ['jpg', 'jpeg', 'jfif', 'png', 'heic', 'heif', 'webp', 'gif', 'bmp', 'tif', 'tiff'];
const OFFICE_EXTENSIONS = ['docx', 'doc', 'odt', 'rtf', 'xlsx', 'xls', 'ods', 'csv', 'pptx', 'ppt', 'odp'];
/** As `utilities::video::EXTENSIONS`. */
export const VIDEO_EXTENSIONS = ['mp4', 'mov', 'm4v', 'mkv', 'webm', 'avi', '3gp', 'mts', 'm2ts', 'wmv', 'flv', 'mpg', 'mpeg'];
/** As `utilities::audio::EXTENSIONS`. */
export const AUDIO_EXTENSIONS = ['mp3', 'm4a', 'aac', 'wav', 'flac', 'ogg', 'oga', 'opus', 'aiff', 'aif', 'wma', 'amr', 'caf', 'm4r'];

/** What kind of file a name is, or null for one no tool takes. */
export function kindOf(name: string): InputKind | null {
  const ext = name.toLowerCase().split('.').pop() ?? '';
  if (ext === 'pdf') return 'pdf';
  if (IMAGE_EXTENSIONS.includes(ext)) return 'image';
  if (OFFICE_EXTENSIONS.includes(ext)) return 'office';
  if (VIDEO_EXTENSIONS.includes(ext)) return 'video';
  if (AUDIO_EXTENSIONS.includes(ext)) return 'audio';
  return null;
}

/** A JPEG goes into a PDF as it is; anything else is redrawn as one first. */
export function isJpegName(name: string): boolean {
  return /\.(jpe?g|jfif)$/i.test(name);
}

/** Whether a tool can run with this many files. */
export function fits(tool: ToolDef, count: number): boolean {
  return count >= tool.min && (tool.max === undefined || count <= tool.max);
}

/**
 * The tools to offer for files dropped on the home screen, best first: those
 * that take this kind and this many, in the order people most often want
 * them. One PDF does not offer merge; three do not offer split.
 */
const SUGGESTION_ORDER: Record<InputKind, ToolId[]> = {
  pdf: [
    'merge', 'compress', 'split', 'sign', 'fillform', 'pdf2word', 'watermark', 'numbers', 'organize', 'rotate', 'redact', 'pdfcrop', 'ocr',
    'protect', 'unlock', 'pdf2img', 'pdf2text',
  ],
  office: ['office2pdf'],
  image: ['removebg', 'img2pdf', 'imgcompress', 'resize', 'collage', 'imgmark', 'idphoto', 'imgrotate', 'imgblur', 'exif', 'imgtext', 'imgconvert', 'crop'],
  video: ['vidcompress', 'vidtrim', 'vidmerge', 'vidaudio', 'vidconvert', 'vidgif', 'vidrotate', 'vidloud', 'vidmute', 'vidframes', 'vidstrip'],
  audio: ['audconvert', 'audtrim', 'audmerge', 'audloud', 'auddenoise', 'audsilence', 'audspeed', 'audring'],
};

export function suggestionsFor(kind: InputKind, count: number): ToolDef[] {
  return SUGGESTION_ORDER[kind].map((id) => toolById(id)!).filter((t) => fits(t, count));
}

/**
 * The kind most of the dropped files are, and which ones are left out of it.
 * A mixed drop is offered tools for the larger group, and says what it set aside.
 */
export function sortDrop<T extends { name: string }>(files: T[]): { kind: InputKind | null; taken: T[]; left: T[] } {
  // Ties go to the earlier kind in this list.
  const groups = (['pdf', 'image', 'video', 'audio', 'office'] as const).map((kind) => ({ kind, files: files.filter((f) => kindOf(f.name) === kind) }));
  const best = groups.reduce((a, b) => (b.files.length > a.files.length ? b : a));
  if (!best.files.length) return { kind: null, taken: [], left: files };
  return { kind: best.kind, taken: best.files, left: files.filter((f) => !best.files.includes(f)) };
}

/**
 * Text folded for search: lower case, no diacritics, đ as d. "nen", "Nén"
 * and "NÉN" are one query, which is how people type Vietnamese in a hurry.
 */
export function fold(text: string): string {
  return text.normalize('NFD').replace(/[̀-ͯ]/g, '').replace(/đ/gi, 'd').toLowerCase();
}

/** Whether a tool matches a search, given its name and description as shown. */
export function matches(query: string, tool: ToolDef, name: string, desc: string): boolean {
  const q = fold(query.trim());
  if (!q) return true;
  return fold(`${name} ${desc} ${tool.id}`).includes(q);
}

/**
 * Page ranges as people write them — "1-3, 5, 8-10" — each one a file.
 * Errors name the part that is wrong so the screen can say which.
 */
export function parseRanges(text: string, pageCount: number): { ranges: [number, number][]; bad: string | null } {
  const ranges: [number, number][] = [];
  for (const raw of text.split(/[,;]/)) {
    const part = raw.trim();
    if (!part) continue;
    const m = part.match(/^(\d+)\s*(?:[-–—]\s*(\d+)?)?$/);
    if (!m) return { ranges, bad: part };
    const from = Number(m[1]);
    // "8-" means to the end.
    const to = m[2] !== undefined ? Number(m[2]) : part.includes('-') || part.includes('–') || part.includes('—') ? pageCount : from;
    if (from < 1 || to < from || to > pageCount) return { ranges, bad: part };
    ranges.push([from, to]);
  }
  return { ranges, bad: null };
}

/** Every `n` pages, as ranges: 10 pages by 4 is 1–4, 5–8, 9–10. */
export function everyN(n: number, pageCount: number): [number, number][] {
  const step = Math.max(1, Math.floor(n));
  const out: [number, number][] = [];
  for (let from = 1; from <= pageCount; from += step) out.push([from, Math.min(pageCount, from + step - 1)]);
  return out;
}

/** The pages from..to, inclusive. */
export function span([from, to]: [number, number]): number[] {
  return Array.from({ length: to - from + 1 }, (_, i) => from + i);
}

/** A file name without its extension. */
export function stem(name: string): string {
  const dot = name.lastIndexOf('.');
  return dot > 0 ? name.slice(0, dot) : name;
}

/**
 * What a result is called: the first input's name, then what was done, in
 * plain ASCII so it travels well by mail and chat — "hop-dong-gop.pdf" style
 * suffixes (`docs/features/utilities.md` §2.4).
 */
const SUFFIX: Record<ToolId, string> = {
  merge: 'gop',
  split: 'phan',
  organize: 'sap-xep',
  rotate: 'xoay',
  watermark: 'watermark',
  numbers: 'danh-so',
  protect: 'khoa',
  unlock: 'mo-khoa',
  pdfcrop: 'cat-le',
  sign: 'da-ky',
  fillform: 'da-dien',
  redact: 'da-che',
  compress: 'nen',
  office2pdf: '',
  pdf2word: '',
  ocr: 'tim-duoc',
  removebg: 'tach-nen',
  imgtext: '',
  pdf2img: 'trang',
  img2pdf: '',
  pdf2text: '',
  imgcompress: 'nen',
  resize: 'doi-co',
  crop: 'cat',
  imgconvert: '',
  exif: 'sach',
  idphoto: 'anh-the',
  imgmark: 'dong-dau',
  collage: 'ghep',
  imgrotate: 'xoay',
  imgblur: 'che',
  vidcompress: 'nen',
  vidconvert: '',
  vidtrim: 'cat',
  vidaudio: '',
  vidstrip: 'sach',
  vidmerge: 'gop',
  vidgif: '',
  vidrotate: 'xoay',
  vidmute: 'tat-tieng',
  vidframes: '',
  vidloud: 'chuan-am',
  audconvert: '',
  audtrim: 'cat',
  audmerge: 'gop',
  audloud: 'chuan-am',
  auddenoise: 'loc-on',
  audsilence: 'bo-lang',
  audspeed: 'toc-do',
  audring: '',
};

/** A file name's extension, lower case, without the dot. */
export function extension(name: string): string {
  const dot = name.lastIndexOf('.');
  return dot > 0 ? name.slice(dot + 1).toLowerCase() : '';
}

/**
 * What a result is called. `ext` is the extension of what is made, for tools
 * whose output is not a PDF; it defaults to the input's own.
 */
export function outputName(tool: ToolId, firstInput: string, part?: number, ext?: string): string {
  const base = stem(firstInput);
  if (tool === 'img2pdf') return `${base}.pdf`;
  if (tool === 'pdf2text' || tool === 'imgtext') return `${base}.txt`;
  if (tool === 'office2pdf') return `${base}.pdf`;
  if (tool === 'pdf2word') return `${base}.docx`;
  if (tool === 'split') return `${base}-${SUFFIX.split}-${part ?? 1}.pdf`;
  const category = toolById(tool)?.category;
  if (category === 'image' || category === 'video' || category === 'audio') {
    const out = ext ?? extension(firstInput);
    return SUFFIX[tool] ? `${base}-${SUFFIX[tool]}.${out}` : `${base}.${out}`;
  }
  return `${base}-${SUFFIX[tool]}.pdf`;
}

/** The name of one page drawn as a picture. */
export function pageImageName(firstInput: string, page: number, pages: number, format: 'png' | 'jpeg'): string {
  const width = String(pages).length;
  return `${stem(firstInput)}-${String(page).padStart(width, '0')}.${format === 'png' ? 'png' : 'jpg'}`;
}

/** A size for people: 2,1 MB, 640 KB. */
export function formatSize(bytes: number, locale: string): string {
  const units = ['B', 'KB', 'MB', 'GB'];
  let n = bytes;
  let i = 0;
  while (n >= 1024 && i < units.length - 1) {
    n /= 1024;
    i++;
  }
  const digits = i === 0 || n >= 100 ? 0 : 1;
  return `${n.toLocaleString(locale, { maximumFractionDigits: digits })} ${units[i]}`;
}

/**
 * The format a picture is written back in: its own when the WebView can
 * write it, JPEG otherwise. HEIC, GIF, BMP and TIFF can be read but not
 * written by a canvas.
 */
export type ImageFormat = 'jpeg' | 'png' | 'webp';

export function ownFormat(name: string, canWebp: boolean): ImageFormat {
  const ext = extension(name);
  if (ext === 'png') return 'png';
  if (ext === 'webp' && canWebp) return 'webp';
  return 'jpeg';
}

export function extensionFor(format: ImageFormat): string {
  return format === 'jpeg' ? 'jpg' : format;
}

/** Whether `exif` can clean a file without redrawing it. */
export function cleansInPlace(name: string): boolean {
  return ['jpg', 'jpeg', 'jfif', 'png'].includes(extension(name));
}

/** Width and height that fit inside a box, never larger than the original. */
export function fitWithin(width: number, height: number, maxW: number, maxH: number, enlarge = false): [number, number] {
  let scale = Math.min(maxW / width, maxH / height);
  if (!enlarge) scale = Math.min(scale, 1);
  return [Math.max(1, Math.round(width * scale)), Math.max(1, Math.round(height * scale))];
}

/** Paper sizes a page can be put on, in points, portrait. */
export const PAPERS = {
  a4: [595.28, 841.89],
  a5: [419.53, 595.28],
  letter: [612, 792],
  legal: [612, 1008],
} as const;
export type PaperId = keyof typeof PAPERS;

/** A box in a picture's pixels as shares of it: left, top, right, bottom, 0–1. */
export function shareOf(r: { x: number; y: number; width: number; height: number }, w: number, h: number): [number, number, number, number] {
  const c = (v: number) => Math.min(1, Math.max(0, v));
  return [c(r.x / w), c(r.y / h), c((r.x + r.width) / w), c((r.y + r.height) / h)];
}

/** Whether a share box is (nearly) the whole page, which crops nothing. */
export function isWhole(share: [number, number, number, number]): boolean {
  return share[0] <= 0.002 && share[1] <= 0.002 && share[2] >= 0.998 && share[3] >= 0.998;
}

/**
 * One character folded for finding: lower case, without its accent, đ as d —
 * one character in, one out, so a match's place in folded text is its place
 * in the real text.
 */
export function foldChar(c: string): string {
  if (c === 'đ' || c === 'Đ') return 'd';
  return (c.normalize('NFD')[0] ?? c).toLowerCase();
}

export function foldChars(text: string): string {
  return Array.from(text).map(foldChar).join('');
}

/** What Redact can look for on the pages. */
export type FindKind = 'text' | 'phone' | 'email' | 'id';

const PATTERNS: Record<Exclude<FindKind, 'text'>, RegExp> = {
  // Vietnamese numbers: 0 or +84, then 9 digits, spaced or dotted as people write them.
  phone: /(?<![\d+])(?:\+84|0)[\s.-]?\d{2,3}(?:[\s.-]?\d{3}){2}(?!\d)/g,
  email: /[a-z0-9._%+-]+@[a-z0-9.-]+\.[a-z]{2,}/g,
  // An old ID card's 9 digits, or a citizen card's 12.
  id: /(?<!\d)(?:\d{12}|\d{9})(?!\d)/g,
};

/**
 * Where `kind` (or, for `text`, the words typed) is in a run of folded text:
 * each match's start and end, in characters.
 */
export function finder(kind: FindKind, query: string): (folded: string) => [number, number][] {
  if (kind === 'text') {
    const needle = foldChars(query.trim());
    if (!needle) return () => [];
    return (folded) => {
      const out: [number, number][] = [];
      const chars = Array.from(folded);
      const n = Array.from(needle);
      for (let i = 0; i + n.length <= chars.length; i++) {
        if (n.every((c, k) => chars[i + k] === c)) {
          out.push([i, i + n.length]);
          i += n.length - 1;
        }
      }
      return out;
    };
  }
  const pattern = PATTERNS[kind];
  return (folded) => {
    const chars = Array.from(folded);
    // RegExp indexes UTF-16 units; turned back into characters for the boxes.
    const unitToChar: number[] = [];
    chars.forEach((c, i) => {
      for (let u = 0; u < c.length; u++) unitToChar.push(i);
    });
    unitToChar.push(chars.length);
    return [...folded.matchAll(new RegExp(pattern.source, pattern.flags))].map((m) => [unitToChar[m.index!], unitToChar[m.index! + m[0].length]]);
  };
}

/** Page numbers as `stamp::Numbering` writes them. */
export const NUMBER_FORMATS = ['{n}', '{n} / {total}', 'Trang {n}', 'Trang {n} / {total}', 'Page {n} of {total}'] as const;

export function numberText(format: string, n: number, total: number): string {
  return format.replace('{n}', String(n)).replace('{total}', String(total));
}

/**
 * Whether a password has characters Preview on the Mac cannot take: it opens
 * an AES-256 PDF only when the password is plain ASCII, though the standard
 * (and pdf.js, and Chrome) allow any.
 */
export function previewMayRefuse(password: string): boolean {
  return /[^\x20-\x7e]/.test(password);
}

/**
 * Where a watermark's centres fall on a page, in points with y up: the same
 * sums as `centres` in `stamp.rs`, so the preview shows what the file gets.
 */
export function markCentres(
  layout: { position: number; tile: boolean },
  page: [number, number],
  box: [number, number],
): [number, number][] {
  const [pw, ph] = page;
  const [bw, bh] = box;
  if (layout.tile) {
    const [sx, sy] = [bw * 1.35 + 12, bh * 1.8 + 12];
    const out: [number, number][] = [];
    let row = 0;
    for (let y = ph - bh / 2; y > -bh / 2; y -= sy, row++) {
      for (let x = row % 2 === 0 ? bw / 2 : bw / 2 + sx / 2; x < pw + bw / 2; x += sx) out.push([x, y]);
    }
    return out;
  }
  const margin = 0.05 * Math.min(pw, ph);
  const col = layout.position % 3;
  const row = Math.floor(Math.min(layout.position, 8) / 3);
  return [[[margin + bw / 2, pw / 2, pw - margin - bw / 2][col], [ph - margin - bh / 2, ph / 2, margin + bh / 2][row]]];
}

/** The box a w × h rectangle takes once turned by `degrees`. */
export function turnedBox(w: number, h: number, degrees: number): [number, number] {
  const r = (degrees * Math.PI) / 180;
  const [s, c] = [Math.abs(Math.sin(r)), Math.abs(Math.cos(r))];
  return [w * c + h * s, w * s + h * c];
}

/** What Vision on this machine can do; `null` off macOS (`utility_vision_status`). */
export interface VisionAbilities {
  subject: boolean;
  text: boolean;
  languages: string[];
}

/** What the room-backed tools need (`utility_office_status`). */
export interface OfficeStatus {
  room: boolean;
  libreoffice: boolean;
  pdf2docx: boolean;
  ffmpeg: boolean;
}

/**
 * Whether a tool can run here, and if not, why: not on this operating system,
 * not on this version of it, or waiting for something to be installed.
 */
export type Availability = 'ready' | 'not-mac' | 'old-mac' | 'needs-install';

export function availability(
  tool: ToolDef,
  vision: VisionAbilities | null | undefined,
  office?: OfficeStatus | null,
): Availability {
  if (!tool.needs) return 'ready';
  if (!vision) return 'not-mac';
  if (tool.needs === 'subject' || tool.needs === 'text') return vision[tool.needs] ? 'ready' : 'old-mac';
  if (!office?.room) return 'old-mac';
  return office[tool.needs] ? 'ready' : 'needs-install';
}

/** The languages to ask Vision for: Vietnamese and English where offered. */
export function ocrLanguages(vision: VisionAbilities | null | undefined, choice: 'vi' | 'auto'): string[] {
  if (choice === 'auto' || !vision) return [];
  return ['vi-VT', 'en-US'].filter((l) => vision.languages.includes(l));
}

export interface TextLine {
  text: string;
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Lines (already in reading order) as text, a row to a line: `plain_text` in `searchable.rs`. */
export function linesToText(lines: TextLine[]): string {
  let out = '';
  let previous: TextLine | null = null;
  for (const line of lines) {
    if (previous) {
      const sameRow = Math.abs(previous.y + previous.h / 2 - (line.y + line.h / 2)) < Math.min(previous.h, line.h) / 2;
      out += sameRow ? ' ' : '\n';
    }
    out += line.text;
    previous = line;
  }
  return out;
}

/** What ffprobe said about a file (`utilities::video::Probe`). */
export interface VideoProbe {
  duration: number;
  bytes: number;
  format: string;
  video: { codec: string; width: number; height: number; rotation: number; fps: number; pixFmt: string; bitrate: number | null } | null;
  audio: { codec: string; channels: number; rate: number; bitrate: number | null } | null;
  subtitles: string[];
}

/** Width and height as the picture is seen, turned as the file says. */
export function shownSize(v: NonNullable<VideoProbe['video']>): [number, number] {
  return ((v.rotation % 180) + 180) % 180 === 90 ? [v.height, v.width] : [v.width, v.height];
}

/** 75.5 seconds as 1:15.5; an hour or more as 1:02:03. */
export function clock(seconds: number, tenths = true): string {
  const s = Math.max(0, seconds);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const rest = s % 60;
  const sec = tenths ? (Math.floor(rest * 10) / 10).toFixed(1).padStart(4, '0') : String(Math.floor(rest)).padStart(2, '0');
  return h ? `${h}:${String(m).padStart(2, '0')}:${sec}` : `${m}:${sec}`;
}

/** "1:15.5", "75.5", "1:02:03" or "0:05" back to seconds; NaN when it is none of those. */
export function parseClock(text: string): number {
  const parts = text.trim().replace(',', '.').split(':');
  if (!parts.length || parts.length > 3 || parts.some((p) => !/^\d+(\.\d*)?$/.test(p))) return NaN;
  return parts.reduce((total, p) => total * 60 + Number(p), 0);
}

/** The extension a video run keeps when it writes the file's own container. */
function ownVideoExt(name: string): string {
  const ext = extension(name);
  return VIDEO_EXTENSIONS.includes(ext) ? ext : 'mkv';
}

/**
 * The extension a video tool's result gets, as `utilities::video::plan`
 * decides it, so the screen can name it before the run.
 */
export function videoExt(
  tool: ToolId,
  name: string,
  o: { convert: string; trimExact: boolean; audio: string; framesPng: boolean },
): string {
  switch (tool) {
    case 'vidcompress':
      return 'mp4';
    case 'vidconvert':
      return o.convert;
    case 'vidtrim':
      return o.trimExact ? 'mp4' : ownVideoExt(name);
    case 'vidaudio':
      return o.audio;
    case 'vidgif':
      return 'gif';
    case 'vidframes':
      return o.framesPng ? 'png' : 'jpg';
    case 'vidloud':
      return ownVideoExt(name);
    case 'vidrotate': {
      const own = ownVideoExt(name);
      return ['mp4', 'mov', 'm4v', '3gp', 'webm', 'mkv'].includes(own) ? own : 'mp4';
    }
    default:
      return ownVideoExt(name);
  }
}

/** The most pictures "one every N seconds" makes, as `utilities::video::MOST_FRAMES`. */
export const MOST_FRAMES = 500;

/** The longest GIF, in seconds, as `utilities::video::LONGEST_GIF`. */
export const LONGEST_GIF = 60;

/** Common sizes a file has to fit under, in MB: a chat app's, a mail's. */
export const VIDEO_TARGETS = [8, 16, 25, 50, 100] as const;

/**
 * The least size a target can be for this length, in MB, as `plan` refuses:
 * 150 kbit/s of picture, the sound, and 3 % for the container.
 */
export function leastTarget(seconds: number, hasAudio: boolean, small: boolean): number {
  const sound = hasAudio ? (small ? 96 : 128) : 0;
  return Math.ceil(((150 + sound) * seconds) / 8000 / 0.97 * 10) / 10;
}

/**
 * The extension an audio tool's result gets, as `utilities::audio::plan`
 * decides it: its own kind of file where ffmpeg writes that back, M4A where
 * it does not (WMA, AMR, a video's sound).
 */
export function audioExt(tool: ToolId, name: string, convert: 'mp3' | 'm4a' | 'opus' | 'flac' | 'alac' | 'wav'): string {
  if (tool === 'audring') return 'm4r';
  if (tool === 'audconvert') return convert === 'alac' ? 'm4a' : convert;
  const ext = extension(name);
  if (ext === 'aif') return 'aiff';
  if (ext === 'oga') return 'ogg';
  return ['mp3', 'wav', 'aiff', 'flac', 'opus', 'ogg'].includes(ext) ? ext : 'm4a';
}

/** The longest iPhone ringtone, in seconds, as `utilities::audio::LONGEST_RINGTONE`. */
export const LONGEST_RINGTONE = 40;
