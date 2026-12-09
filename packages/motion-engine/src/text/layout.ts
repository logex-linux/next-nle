/**
 * Deterministic paragraph layout for mixed Chinese / Latin text.
 * - CJK breaks between ideographs; Latin breaks at spaces (emergency char breaks).
 * - Kinsoku: closing punctuation never starts a line, opening never ends one.
 * - Inserts a measured gap at CJK↔Latin boundaries (盘古之白) without editing text.
 * - Separate tracking for Latin and CJK runs; tabular digits on request.
 */
import { FONT_FAMILIES, glyphMetric, kerning, resolveWeight, type FaceKind, type GlyphSource } from './metrics';

export interface TextStyle {
  face: FaceKind;
  weight: number;
  /** Font size in px. */
  size: number;
  /** Latin / mono tracking in em. */
  tracking?: number;
  /** CJK tracking in em. */
  cjkTracking?: number;
  /** Line-height multiplier; defaults depend on face and script. */
  lineHeight?: number;
  tabular?: boolean;
  /** Gap inserted at CJK/Latin boundaries, in em. */
  mixedGap?: number;
}

export interface GlyphRun {
  text: string;
  source: Exclude<GlyphSource, 'missing'>;
  family: string;
  weight: number;
  /** px applied after each glyph (SVG letter-spacing). */
  letterSpacing: number;
  /** px shift before the run (script-boundary gap). */
  dx: number;
  /** Advance including letter-spacing on every glyph, excluding dx. */
  advance: number;
  tabular: boolean;
}

export interface TextLine {
  text: string;
  runs: GlyphRun[];
  /** Ink-relevant width: advances + gaps − trailing letter-spacing. */
  width: number;
  hasCjk: boolean;
}

export interface TextBlock {
  text: string;
  style: Required<Omit<TextStyle, 'lineHeight'>> & { lineHeight: number };
  lines: TextLine[];
  lineHeightPx: number;
  width: number;
  height: number;
  /** True when the text could not fit the requested box (QC error). */
  overflow: boolean;
  truncated: boolean;
  missingGlyphs: string[];
}

const CLOSING = new Set([...'，。、；：！？）」』】〉》〕〗”’…—～·%‰°,.;:!?)]}％、']);
const OPENING = new Set([...'（「『【〈《〔〖“‘([{$￥#']);

export function isCjkCodePoint(cp: number): boolean {
  return (
    (cp >= 0x2e80 && cp <= 0x2fdf) ||
    (cp >= 0x3000 && cp <= 0x30ff) ||
    (cp >= 0x3400 && cp <= 0x4dbf) ||
    (cp >= 0x4e00 && cp <= 0x9fff) ||
    (cp >= 0xf900 && cp <= 0xfaff) ||
    (cp >= 0xfe30 && cp <= 0xfe4f) ||
    (cp >= 0xff00 && cp <= 0xffef)
  );
}

function isIdeograph(cp: number): boolean {
  return (cp >= 0x3400 && cp <= 0x9fff) || (cp >= 0x3040 && cp <= 0x30ff) || (cp >= 0xf900 && cp <= 0xfaff);
}

function isLatinAlnum(ch: string): boolean {
  return /[A-Za-z0-9\u00C0-\u024F]/.test(ch);
}

export function resolveStyle(style: TextStyle): TextBlock['style'] {
  const defaults = {
    display: { tracking: -0.022, cjkTracking: 0.01 },
    text: { tracking: -0.004, cjkTracking: 0.02 },
    mono: { tracking: 0, cjkTracking: 0 },
  }[style.face];
  return {
    face: style.face,
    weight: style.face === 'mono' ? style.weight : resolveWeight(style.face, style.weight),
    size: style.size,
    tracking: style.tracking ?? defaults.tracking,
    cjkTracking: style.cjkTracking ?? defaults.cjkTracking,
    tabular: style.tabular ?? false,
    mixedGap: style.mixedGap ?? (style.face === 'mono' ? 0 : 0.18),
    lineHeight: style.lineHeight ?? 0,
  };
}

function defaultLineHeight(face: FaceKind, hasCjk: boolean): number {
  if (face === 'mono') return 1.55;
  if (face === 'display') return hasCjk ? 1.2 : 1.04;
  return hasCjk ? 1.58 : 1.36;
}

/** Shape one line of text into runs and measure it. */
export function shapeLine(text: string, style: TextBlock['style']): { line: TextLine; missing: string[] } {
  const runs: GlyphRun[] = [];
  const missing: string[] = [];
  let hasCjk = false;
  let prevChar = '';
  let prevSource: GlyphSource | null = null;
  for (const ch of text) {
    const cp = ch.codePointAt(0)!;
    const metric = glyphMetric(cp, style.face, style.weight, style.tabular);
    let source = metric.source;
    if (source === 'missing') {
      missing.push(ch);
      source = 'latin';
    }
    if (source === 'cjk') hasCjk = true;
    const spacing = (source === 'cjk' ? style.cjkTracking : style.tracking) * style.size;
    const advance = metric.advance * style.size + spacing;
    const last = runs[runs.length - 1];
    let gap = 0;
    if (prevChar && style.mixedGap > 0) {
      const a = prevChar.codePointAt(0)!;
      if ((isIdeograph(a) && isLatinAlnum(ch)) || (isLatinAlnum(prevChar) && isIdeograph(cp))) gap = style.mixedGap * style.size;
    }
    if (last && last.source === source && gap === 0) {
      // Browsers kern within a shaped run; mirror GPOS pair kerning for Latin runs.
      if (source === 'latin' && prevChar) last.advance += kerning(prevChar.codePointAt(0)!, cp, style.face, style.weight) * style.size;
      last.text += ch;
      last.advance += advance;
    } else {
      runs.push({
        text: ch,
        source,
        family: source === 'cjk' ? FONT_FAMILIES.cjk : FONT_FAMILIES[style.face],
        weight: style.weight,
        letterSpacing: spacing,
        dx: gap,
        advance,
        tabular: style.tabular,
      });
    }
    prevChar = ch;
    prevSource = source;
  }
  void prevSource;
  const total = runs.reduce((sum, r) => sum + r.dx + r.advance, 0);
  const trailing = runs.length ? runs[runs.length - 1]!.letterSpacing : 0;
  return { line: { text, runs, width: Math.max(0, total - trailing), hasCjk }, missing };
}

interface Atom {
  text: string;
  space: boolean;
}

/** Code-point indices (within `chars`) before which a line break is forbidden. */
function glueIndices(chars: string[], keep: readonly string[] | undefined): Set<number> {
  const glue = new Set<number>();
  if (!keep?.length) return glue;
  const joined = chars.join('');
  for (const phrase of keep) {
    if (!phrase) continue;
    let from = 0;
    for (;;) {
      const at = joined.indexOf(phrase, from);
      if (at < 0) break;
      const start = [...joined.slice(0, at)].length;
      const len = [...phrase].length;
      for (let i = start + 1; i < start + len; i += 1) glue.add(i);
      from = at + phrase.length;
    }
  }
  return glue;
}

/** Split into break atoms honoring kinsoku rules and keep-together phrases. */
function atomize(paragraph: string, keep?: readonly string[]): Atom[] {
  const chars = [...paragraph];
  const glue = glueIndices(chars, keep);
  const raw: Atom[] = [];
  let word = '';
  const flush = () => {
    if (word) raw.push({ text: word, space: false });
    word = '';
  };
  chars.forEach((ch, i) => {
    const cp = ch.codePointAt(0)!;
    if (glue.has(i)) {
      if (word) word += ch;
      else if (raw.length) {
        const last = raw.pop()!;
        word = last.text + ch;
      } else word = ch;
      return;
    }
    if (ch === ' ' || ch === '\u3000') {
      flush();
      const last = raw[raw.length - 1];
      if (last?.space) last.text += ch;
      else raw.push({ text: ch, space: true });
    } else if (isCjkCodePoint(cp)) {
      flush();
      raw.push({ text: ch, space: false });
    } else {
      word += ch;
    }
  });
  flush();
  const atoms: Atom[] = [];
  for (let i = 0; i < raw.length; i += 1) {
    const atom = raw[i]!;
    const first = [...atom.text][0]!;
    const prev = atoms[atoms.length - 1];
    if (!atom.space && prev && !prev.space && CLOSING.has(first)) {
      prev.text += atom.text;
      continue;
    }
    if (prev && !prev.space && OPENING.has([...prev.text].pop()!)) {
      if (!atom.space) {
        prev.text += atom.text;
        continue;
      }
    }
    atoms.push({ ...atom });
  }
  return atoms;
}

function breakParagraph(paragraph: string, style: TextBlock['style'], maxWidth: number, keep?: readonly string[]): string[] {
  if (!paragraph) return [''];
  const atoms = atomize(paragraph, keep);
  const lines: string[] = [];
  let current = '';
  const width = (t: string) => shapeLine(t, style).line.width;
  const place = (atomText: string) => {
    if (width(atomText) <= maxWidth) {
      current = atomText;
      return;
    }
    // Emergency break inside an over-long word.
    let piece = '';
    for (const ch of atomText) {
      if (piece && width(piece + ch) > maxWidth) {
        lines.push(piece);
        piece = ch;
      } else {
        piece += ch;
      }
    }
    current = piece;
  };
  for (const atom of atoms) {
    if (atom.space) {
      if (current) current += atom.text;
      continue;
    }
    if (!current.trim()) {
      place(atom.text);
      continue;
    }
    const candidate = current + atom.text;
    if (width(candidate.trimEnd()) <= maxWidth) {
      current = candidate;
    } else {
      lines.push(current.trimEnd());
      current = '';
      place(atom.text);
    }
  }
  if (current || lines.length === 0) lines.push(current.trimEnd());
  return lines;
}

export interface LayoutOptions {
  maxWidth: number;
  maxLines?: number;
  /** Replace the end of the last visible line with an ellipsis on truncation. */
  ellipsis?: boolean;
  /** Phrases that must not be broken across lines (e.g. an accent phrase). */
  keep?: readonly string[];
}

const layoutCache = new Map<string, TextBlock>();

/** Pure + memoized (results are treated as immutable by all callers). */
export function layoutText(text: string, style: TextStyle, options: LayoutOptions): TextBlock {
  const key = `${text}\u0000${JSON.stringify(style)}\u0000${options.maxWidth}|${options.maxLines ?? ''}|${options.ellipsis ?? ''}|${(options.keep ?? []).join('\u0001')}`;
  const cached = layoutCache.get(key);
  if (cached) return cached;
  const result = layoutTextUncached(text, style, options);
  if (layoutCache.size > 4000) layoutCache.clear();
  layoutCache.set(key, result);
  return result;
}

function layoutTextUncached(text: string, style: TextStyle, options: LayoutOptions): TextBlock {
  const resolved = resolveStyle(style);
  const maxWidth = Math.max(1, options.maxWidth);
  let rawLines: string[] = [];
  for (const paragraph of text.replace(/\r\n?/g, '\n').replace(/\t/g, '  ').split('\n')) {
    rawLines.push(...breakParagraph(paragraph, resolved, maxWidth, options.keep));
  }
  let truncated = false;
  if (options.maxLines !== undefined && rawLines.length > options.maxLines) {
    truncated = true;
    rawLines = rawLines.slice(0, Math.max(1, options.maxLines));
    if (options.ellipsis !== false) {
      const lastIndex = rawLines.length - 1;
      let last = rawLines[lastIndex]!;
      while (last && shapeLine(`${last}…`, resolved).line.width > maxWidth) last = [...last].slice(0, -1).join('');
      rawLines[lastIndex] = `${last.trimEnd()}…`;
    }
  }
  const missing = new Set<string>();
  const lines = rawLines.map((t) => {
    const shaped = shapeLine(t, resolved);
    shaped.missing.forEach((m) => missing.add(m));
    return shaped.line;
  });
  const hasCjk = lines.some((l) => l.hasCjk);
  const lineHeight = resolved.lineHeight || defaultLineHeight(resolved.face, hasCjk);
  const lineHeightPx = lineHeight * resolved.size;
  const width = lines.reduce((m, l) => Math.max(m, l.width), 0);
  return {
    text,
    style: { ...resolved, lineHeight },
    lines,
    lineHeightPx,
    width,
    height: lines.length * lineHeightPx,
    overflow: truncated || width > maxWidth + 0.5,
    truncated,
    missingGlyphs: [...missing],
  };
}

/** One line, shaped verbatim (no wrapping, whitespace preserved) — for code and tabular text. */
export function shapeSingleLine(text: string, style: TextStyle): TextBlock {
  const resolved = resolveStyle(style);
  const { line, missing } = shapeLine(text, resolved);
  const lineHeight = resolved.lineHeight || defaultLineHeight(resolved.face, line.hasCjk);
  return {
    text,
    style: { ...resolved, lineHeight },
    lines: [line],
    lineHeightPx: lineHeight * resolved.size,
    width: line.width,
    height: lineHeight * resolved.size,
    overflow: false,
    truncated: false,
    missingGlyphs: [...new Set(missing)],
  };
}

export interface FitOptions {
  maxWidth: number;
  maxHeight?: number;
  maxLines?: number;
  minSize: number;
  /** Balance line lengths (like CSS text-wrap: balance) to avoid orphans. */
  balance?: boolean;
  keep?: readonly string[];
}

/**
 * Largest font size (<= style.size, >= minSize) whose layout fits the box.
 * Deterministic 14-step bisection. If even minSize does not fit, returns the
 * minSize layout with `overflow: true` and an ellipsis.
 */
export function fitText(text: string, style: TextStyle, options: FitOptions): TextBlock {
  const key = `${text}\u0000${JSON.stringify(style)}\u0000${JSON.stringify(options)}`;
  const cached = fitCache.get(key);
  if (cached) return cached;
  const result = fitTextUncached(text, style, options);
  if (fitCache.size > 2000) fitCache.clear();
  fitCache.set(key, result);
  return result;
}

const fitCache = new Map<string, TextBlock>();

function fitTextUncached(text: string, style: TextStyle, options: FitOptions): TextBlock {
  const maxSize = style.size;
  const minSize = Math.min(options.minSize, maxSize);
  const fits = (b: TextBlock) =>
    !b.truncated && b.width <= options.maxWidth + 0.5 && (options.maxHeight === undefined || b.height <= options.maxHeight + 0.5);
  const at = (size: number) => layoutText(text, { ...style, size }, { maxWidth: options.maxWidth, maxLines: options.maxLines, ellipsis: false, keep: options.keep });
  const top = at(maxSize);
  if (fits(top)) return options.balance ? balanceBlock(top, text, style, options) : top;
  let best = at(minSize);
  if (!fits(best)) {
    const fallback = layoutText(text, { ...style, size: minSize }, { maxWidth: options.maxWidth, maxLines: options.maxLines, ellipsis: true, keep: options.keep });
    return { ...fallback, overflow: true };
  }
  let lo = minSize;
  let hi = maxSize;
  for (let i = 0; i < 14; i += 1) {
    const mid = (lo + hi) / 2;
    const block = at(mid);
    if (fits(block)) {
      lo = mid;
      best = block;
    } else {
      hi = mid;
    }
  }
  return options.balance ? balanceBlock(best, text, style, options) : best;
}

/** Narrowest wrap width that keeps the same line count (deterministic bisection). */
function balanceBlock(block: TextBlock, text: string, style: TextStyle, options: FitOptions): TextBlock {
  const n = block.lines.length;
  if (n < 2) return block;
  const size = block.style.size;
  let lo = block.width / n;
  let hi = block.width;
  let best = block;
  for (let i = 0; i < 12; i += 1) {
    const mid = (lo + hi) / 2;
    const candidate = layoutText(text, { ...style, size }, { maxWidth: mid, maxLines: options.maxLines, ellipsis: false, keep: options.keep });
    if (!candidate.truncated && candidate.lines.length <= n && !candidate.overflow) {
      best = candidate;
      hi = mid;
    } else {
      lo = mid;
    }
  }
  return { ...best, overflow: block.overflow };
}

/** Baseline offset from the top of a line box (optical centering of CJK + Latin caps). */
export function baselineOffset(block: TextBlock): number {
  return block.lineHeightPx / 2 + 0.37 * block.style.size;
}

/** Conservative ink extents relative to the baseline, in px. */
export function inkExtents(size: number): { above: number; below: number } {
  return { above: 0.86 * size, below: 0.24 * size };
}
