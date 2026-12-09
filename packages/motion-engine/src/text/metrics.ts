/**
 * Decoder for the generated font metric tables. Gives deterministic, DOM-free
 * glyph advances for the bundled fonts so layout (wrapping, fitting, overflow QC)
 * is identical in Node, the Tauri webview, and headless export.
 */
import { RAW_FONT_METRICS } from './font-metrics.generated';

export type FaceKind = 'display' | 'text' | 'mono';

/** CSS family aliases declared in packages/motion-engine/fonts/fonts.css. */
export const FONT_FAMILIES = {
  display: 'NLE Display',
  text: 'NLE Text',
  mono: 'NLE Mono',
  cjk: 'NLE CJK',
} as const;

const WEIGHTS: Record<FaceKind, readonly number[]> = {
  display: [600, 700, 800],
  text: [400, 500, 600],
  mono: [400, 500, 600, 700, 800],
};

interface DecodedFace {
  unitsPerEm: number;
  advances: Map<number, number>;
  kerning: Map<number, Map<number, number>>;
  tnumDigit: number | null;
  ascender: number;
  descender: number;
  capHeight: number;
  xHeight: number;
}

interface DecodedCjk extends DecodedFace {
  defaultAdvance: number;
  coverage: Array<[number, number]>;
}

function decodePairs(encoded: string): Map<number, number> {
  const out = new Map<number, number>();
  if (!encoded) return out;
  let cp = 0;
  for (const token of encoded.split(',')) {
    const [delta, adv] = token.split(':');
    cp += Number.parseInt(delta!, 16);
    out.set(cp, Number.parseInt(adv!, 16));
  }
  return out;
}

function decodeRanges(encoded: string): Array<[number, number]> {
  const out: Array<[number, number]> = [];
  let prev = 0;
  for (const token of encoded.split(',')) {
    const [delta, len] = token.split('+');
    const lo = prev + Number.parseInt(delta!, 16);
    const hi = lo + Number.parseInt(len!, 16);
    out.push([lo, hi]);
    prev = hi;
  }
  return out;
}

function decodeKerning(encoded: string | undefined): Map<number, Map<number, number>> {
  const out = new Map<number, Map<number, number>>();
  if (!encoded) return out;
  for (const group of encoded.split(';')) {
    const [first, rest] = group.split('=');
    const inner = new Map<number, number>();
    for (const token of rest!.split(',')) {
      const [second, value] = token.split(':');
      inner.set(Number.parseInt(second!, 16), Number.parseInt(value!, 10));
    }
    out.set(Number.parseInt(first!, 16), inner);
  }
  return out;
}

type RawFace = {
  unitsPerEm: number;
  ascender: number;
  descender: number;
  capHeight: number;
  xHeight: number;
  tnumDigit: number | null;
  advances?: string;
  kerning?: string;
};

function decodeFace(raw: RawFace): DecodedFace {
  return {
    unitsPerEm: raw.unitsPerEm,
    advances: decodePairs(raw.advances ?? ''),
    kerning: decodeKerning(raw.kerning),
    tnumDigit: raw.tnumDigit,
    ascender: raw.ascender,
    descender: raw.descender,
    capHeight: raw.capHeight,
    xHeight: raw.xHeight,
  };
}

const faces = RAW_FONT_METRICS.faces;
const latinFaces = new Map<string, DecodedFace>();
for (const key of ['display-600', 'display-700', 'display-800', 'text-400', 'text-500', 'text-600', 'mono'] as const) {
  latinFaces.set(key, decodeFace(faces[key] as RawFace));
}
const cjkRaw = faces.cjk;
const cjkFace: DecodedCjk = {
  ...decodeFace({ ...cjkRaw, advances: cjkRaw.advanceExceptions } as RawFace),
  defaultAdvance: cjkRaw.defaultAdvance,
  coverage: decodeRanges(cjkRaw.coverage),
};

export function resolveWeight(face: FaceKind, weight: number): number {
  const options = WEIGHTS[face];
  let best = options[0]!;
  for (const w of options) if (Math.abs(w - weight) < Math.abs(best - weight)) best = w;
  return best;
}

function latinKey(face: FaceKind, weight: number): string {
  return face === 'mono' ? 'mono' : `${face}-${resolveWeight(face, weight)}`;
}

function cjkCovers(cp: number): boolean {
  const ranges = cjkFace.coverage;
  let lo = 0;
  let hi = ranges.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    const [a, b] = ranges[mid]!;
    if (cp < a) hi = mid - 1;
    else if (cp > b) lo = mid + 1;
    else return true;
  }
  return false;
}

export type GlyphSource = 'latin' | 'cjk' | 'missing';

export interface GlyphMetric {
  source: GlyphSource;
  /** Advance in em units. */
  advance: number;
}

const DIGITS = /[0-9]/;

/**
 * Advance for one code point, using the same fallback order the renderer emits:
 * primary Latin face first, then the CJK face. Missing glyphs are reported so QC
 * can fail before a tofu box (乱码) reaches a frame.
 */
export function glyphMetric(cp: number, face: FaceKind, weight: number, tabular = false): GlyphMetric {
  const latin = latinFaces.get(latinKey(face, weight))!;
  const adv = latin.advances.get(cp);
  if (adv !== undefined) {
    if (tabular && latin.tnumDigit && DIGITS.test(String.fromCodePoint(cp))) {
      return { source: 'latin', advance: latin.tnumDigit / latin.unitsPerEm };
    }
    return { source: 'latin', advance: adv / latin.unitsPerEm };
  }
  if (cjkCovers(cp)) {
    const exception = cjkFace.advances.get(cp);
    return { source: 'cjk', advance: (exception ?? cjkFace.defaultAdvance) / cjkFace.unitsPerEm };
  }
  return { source: 'missing', advance: 0.6 };
}

/** GPOS pair kerning (em) between two Latin code points rendered in the same run. */
export function kerning(a: number, b: number, face: FaceKind, weight: number): number {
  const f = latinFaces.get(latinKey(face, weight))!;
  const v = f.kerning.get(a)?.get(b);
  return v ? v / f.unitsPerEm : 0;
}

export function hasGlyph(cp: number, face: FaceKind = 'text', weight = 400): boolean {
  return glyphMetric(cp, face, weight).source !== 'missing';
}

/** Characters in `text` that no bundled font can render. Whitespace controls are ignored. */
export function missingGlyphs(text: string, face: FaceKind = 'text', weight = 400): string[] {
  const missing = new Set<string>();
  for (const ch of text) {
    if (ch === '\n' || ch === '\r' || ch === '\t') continue;
    if (!hasGlyph(ch.codePointAt(0)!, face, weight)) missing.add(ch);
  }
  return [...missing];
}

export function faceVerticalMetrics(face: FaceKind, weight: number) {
  const f = latinFaces.get(latinKey(face, weight))!;
  return {
    ascender: f.ascender / f.unitsPerEm,
    descender: -f.descender / f.unitsPerEm,
    capHeight: f.capHeight / f.unitsPerEm,
    xHeight: f.xHeight / f.unitsPerEm,
  };
}

export const CJK_VERTICAL = {
  ascender: cjkFace.ascender / cjkFace.unitsPerEm,
  descender: -cjkFace.descender / cjkFace.unitsPerEm,
};

export function cjkCoverageSize(): number {
  return cjkFace.coverage.reduce((n, [a, b]) => n + (b - a + 1), 0);
}
