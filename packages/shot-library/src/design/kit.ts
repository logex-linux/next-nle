/**
 * Shot design kit: responsive type ramp and reusable, deterministic MG components.
 * Shots compose these instead of re-inventing layout so the library keeps one
 * coherent visual language across 16:9 / 9:16 / 1:1.
 */
import {
  circleNode,
  clamp,
  Easing,
  fitText,
  glyphMetric,
  group,
  kerning,
  layoutText,
  lineOrigins,
  pathNode,
  rectNode,
  resolveStyle,
  roundedRectPath,
  shapeLine,
  spring,
  textBlockBox,
  textNodes,
  type MotionPalette,
  type Rect,
  type SceneDef,
  type SceneNode,
  type ShotContext,
  type SpringConfig,
  type TextBlock,
  type TextNode,
  type TextStyle,
} from '@next-nle/motion-engine';

export interface TypeRamp {
  hero: number;
  title: number;
  heading: number;
  body: number;
  caption: number;
  label: number;
  metric: number;
}

export function typeRamp(ctx: ShotContext<unknown>): TypeRamp {
  const base = ctx.isLandscape
    ? { hero: 132, title: 72, heading: 44, body: 32, caption: 26, label: 21, metric: 210 }
    : ctx.isPortrait
      ? { hero: 116, title: 68, heading: 46, body: 34, caption: 28, label: 23, metric: 190 }
      : { hero: 104, title: 60, heading: 40, body: 30, caption: 25, label: 21, metric: 170 };
  const u = ctx.u;
  return {
    hero: base.hero * u,
    title: base.title * u,
    heading: base.heading * u,
    body: base.body * u,
    caption: base.caption * u,
    label: base.label * u,
    metric: base.metric * u,
  };
}

/** Upper-cases Latin letters only (CJK is unaffected), for mono eyebrows. */
export function caps(text: string): string {
  return text.replace(/[a-z]/g, (c) => c.toUpperCase());
}

export interface EyebrowOptions {
  text: string;
  x: number;
  y: number;
  maxWidth: number;
  size: number;
  color: string;
  tick: string;
  backdrop: string;
  id: string;
  /** 0..1 typewriter progress. */
  progress?: number;
  opacity?: number;
  /** Allow wrapping for narrow columns (default 1). */
  maxLines?: number;
}

/** Mono eyebrow label with an accent tick; optional deterministic typewriter. */
export function eyebrow(ctx: ShotContext<unknown>, o: EyebrowOptions): { nodes: SceneNode[]; box: Rect; height: number } {
  const u = ctx.u;
  const tickW = 26 * u;
  const gap = 14 * u;
  const style: TextStyle = { face: 'mono', weight: 500, size: o.size, tracking: 0.14, cjkTracking: 0.08, mixedGap: 0.1 };
  const textMax = Math.max(10, o.maxWidth - tickW - gap);
  const full = fitText(caps(o.text), style, { maxWidth: textMax, maxLines: o.maxLines ?? 1, minSize: o.size * 0.72, balance: (o.maxLines ?? 1) > 1 });
  const fitted: TextStyle = { ...style, size: full.style.size };
  const p = clamp(o.progress ?? 1);
  const chars = [...caps(o.text)];
  const shown = chars.slice(0, Math.ceil(p * chars.length)).join('');
  const block = p >= 1 ? full : { ...layoutText(shown, fitted, { maxWidth: textMax, maxLines: o.maxLines ?? 1 }), overflow: full.overflow, missingGlyphs: full.missingGlyphs };
  const height = full.height;
  const tickGrow = Easing.snappy(clamp(p * 3));
  const tickY = o.y + full.lineHeightPx / 2 - 1.5 * u;
  const nodes: SceneNode[] = [
    rectNode({ x: o.x, y: tickY, width: tickW * tickGrow, height: 3 * u }, { fill: o.tick, rx: 1.5 * u, opacity: o.opacity }),
    ...(shown
      ? textNodes(block, { x: o.x + tickW + gap, y: o.y, fill: o.color, backdrop: o.backdrop, id: o.id, opacity: o.opacity, critical: true })
      : []),
  ];
  const box = { x: o.x, y: o.y, width: tickW + gap + full.width, height };
  return { nodes, box, height };
}

export interface ChipOptions {
  text: string;
  x: number;
  y: number;
  size: number;
  fill: string;
  ink: string;
  stroke?: string;
  face?: 'mono' | 'text' | 'display';
  weight?: number;
  id: string;
  opacity?: number;
  /** Uniform scale about the chip center (for pop-ins). */
  scale?: number;
  align?: 'start' | 'center' | 'end';
}

export function chipMetrics(text: string, size: number, face: 'mono' | 'text' | 'display' = 'mono', weight = 600) {
  const style: TextStyle = face === 'mono' ? { face, weight, size, tracking: 0.06 } : { face, weight, size };
  const block = layoutText(face === 'mono' ? caps(text) : text, style, { maxWidth: 100000, maxLines: 1 });
  const padX = size * 0.85;
  const height = size * 2.1;
  return { block, width: block.width + padX * 2, height, padX };
}

/** Pill-shaped chip with centered text. Returns nodes and its rect. */
export function chip(o: ChipOptions): { nodes: SceneNode[]; rect: Rect } {
  const face = o.face ?? 'mono';
  const m = chipMetrics(o.text, o.size, face, o.weight ?? 600);
  const x = o.align === 'center' ? o.x - m.width / 2 : o.align === 'end' ? o.x - m.width : o.x;
  const rect = { x, y: o.y, width: m.width, height: m.height };
  const textY = o.y + (m.height - m.block.lineHeightPx) / 2;
  const inner = [
    rectNode(rect, { rx: m.height / 2, fill: o.fill, stroke: o.stroke, strokeWidth: o.stroke ? Math.max(1, o.size * 0.06) : undefined }),
    ...textNodes(m.block, { x: x + m.padX, y: textY, fill: o.ink, backdrop: o.fill, id: o.id, container: rect }),
  ];
  const s = o.scale ?? 1;
  return {
    nodes: [group(inner, { opacity: o.opacity, transform: s !== 1 ? { scale: s, originX: x + m.width / 2, originY: o.y + m.height / 2 } : undefined })],
    rect,
  };
}

export const SHADOW_DEF_ID = 'kit-shadow';
export function shadowDef(ctx: ShotContext<unknown>): SceneDef {
  return { kind: 'blur', id: SHADOW_DEF_ID, stdDeviation: 22 * ctx.u };
}

export interface CardOptions {
  fill: string;
  stroke?: string;
  radius: number;
  shadow?: boolean;
  shadowOpacity?: number;
  opacity?: number;
  u: number;
  /** Thin highlight along the top edge (glass sheen). */
  sheen?: string;
}

/** Surface card with hairline stroke and soft drop shadow. */
export function card(r: Rect, o: CardOptions): SceneNode[] {
  const nodes: SceneNode[] = [];
  if (o.shadow !== false) {
    nodes.push(rectNode({ x: r.x + 6 * o.u, y: r.y + 22 * o.u, width: r.width - 12 * o.u, height: r.height }, { rx: o.radius, fill: '#000000', opacity: o.shadowOpacity ?? 0.32, filter: SHADOW_DEF_ID }));
  }
  nodes.push(rectNode(r, { rx: o.radius, fill: o.fill, stroke: o.stroke, strokeWidth: o.stroke ? Math.max(1, 1.25 * o.u) : undefined }));
  if (o.sheen) {
    nodes.push(pathNode(`M${r.x + o.radius} ${r.y + 0.75 * o.u}H${r.x + r.width - o.radius}`, { stroke: o.sheen, strokeWidth: 1.25 * o.u, opacity: 0.5 }));
  }
  return [group(nodes, { opacity: o.opacity })];
}

/** Position of every character on a laid-out line (x relative to line start). */
export function charPositions(block: TextBlock, lineIndex: number): Array<{ ch: string; x: number; advance: number }> {
  const line = block.lines[lineIndex]!;
  const out: Array<{ ch: string; x: number; advance: number }> = [];
  let x = 0;
  for (const run of line.runs) {
    x += run.dx;
    let prev = 0;
    for (const ch of run.text) {
      const cp = ch.codePointAt(0)!;
      const m = glyphMetric(cp, block.style.face, block.style.weight, block.style.tabular);
      if (prev && run.source === 'latin') {
        const k = kerning(prev, cp, block.style.face, block.style.weight) * block.style.size;
        x += k;
        if (out.length) out[out.length - 1]!.advance += k;
      }
      const adv = m.advance * block.style.size + run.letterSpacing;
      out.push({ ch, x, advance: adv });
      x += adv;
      prev = cp;
    }
  }
  return out;
}

export interface Unit {
  text: string;
  line: number;
  index: number;
  /** x offset from the line start. */
  x: number;
  width: number;
}

/** Kinetic units: each CJK character, or each Latin word (with trailing space). */
export function kineticUnits(block: TextBlock): Unit[] {
  const units: Unit[] = [];
  block.lines.forEach((_, li) => {
    const chars = charPositions(block, li);
    let cur: { text: string; x: number; end: number } | null = null;
    const flush = () => {
      if (cur && cur.text.trim()) units.push({ text: cur.text, line: li, index: units.length, x: cur.x, width: cur.end - cur.x });
      cur = null;
    };
    for (const c of chars) {
      const cp = c.ch.codePointAt(0)!;
      const cjk = cp >= 0x2e80;
      if (c.ch === ' ') {
        if (cur) (cur as { end: number }).end = c.x;
        flush();
        continue;
      }
      if (cjk) {
        flush();
        // Closing punctuation travels with the previous character.
        const prev = units[units.length - 1];
        if (/[，。、；：！？）」』】》…]/.test(c.ch) && prev && prev.line === li) {
          prev.text += c.ch;
          prev.width = c.x + c.advance - prev.x;
          continue;
        }
        units.push({ text: c.ch, line: li, index: units.length, x: c.x, width: c.advance });
        continue;
      }
      if (!cur) cur = { text: '', x: c.x, end: c.x };
      cur.text += c.ch;
      cur.end = c.x + c.advance;
    }
    flush();
  });
  units.forEach((u, i) => (u.index = i));
  return units;
}

export interface KineticTextOptions {
  block: TextBlock;
  x: number;
  y: number;
  width?: number;
  align?: 'start' | 'center' | 'end';
  fill: string;
  backdrop: string;
  id: string;
  frame: number;
  fps: number;
  /** Frame the first unit starts. */
  start: number;
  /** Frames between consecutive units. */
  stagger: number;
  config: SpringConfig;
  /** Per-unit fill override (e.g. accent words). */
  unitFill?: (unit: Unit) => string;
  /** Frame by which every unit must be exactly settled. */
  settleFrame: number;
}

/** Mask-reveal kinetic typography: every unit rises from below its line mask on a spring. */
export function kineticText(o: KineticTextOptions): { nodes: SceneNode[]; box: Rect; units: Unit[] } {
  const { block } = o;
  const size = block.style.size;
  const origins = lineOrigins(block, { x: o.x, y: o.y, width: o.width, align: o.align });
  const units = kineticUnits(block);
  const lines: SceneNode[] = [];
  const style: TextStyle = { face: block.style.face, weight: block.style.weight, size, tracking: block.style.tracking, cjkTracking: block.style.cjkTracking, tabular: block.style.tabular, mixedGap: 0 };
  const resolved = resolveStyle(style);
  block.lines.forEach((line, li) => {
    const origin = origins[li]!;
    const nodes: TextNode[] = [];
    for (const unit of units.filter((u) => u.line === li)) {
      const delay = o.start + unit.index * o.stagger;
      let p = spring({ frame: o.frame, fps: o.fps, delay, config: o.config });
      if (o.frame >= o.settleFrame) p = 1;
      const dy = (1 - p) * size * 1.25;
      const opacity = clamp((o.frame - delay) / 4);
      const shaped = shapeLine(unit.text.trimEnd(), resolved).line;
      const fill = o.unitFill?.(unit) ?? o.fill;
      nodes.push({
        kind: 'text',
        x: origin.x + unit.x,
        y: origin.baseline + dy,
        size,
        fill,
        runs: shaped.runs,
        opacity: o.frame >= o.settleFrame ? 1 : opacity,
        qc: {
          id: `${o.id}:u${unit.index}`,
          role: 'text',
          critical: true,
          box: { x: origin.x + unit.x, y: origin.baseline + dy - 0.86 * size, width: shaped.width, height: 1.1 * size },
          text: unit.text,
          fontSize: size,
          fill,
          backdrop: o.backdrop,
          overflow: block.overflow,
          missingGlyphs: block.missingGlyphs,
          slack: Math.abs(shaped.runs[shaped.runs.length - 1]?.letterSpacing ?? 0),
        },
      });
    }
    lines.push(
      group(nodes, {
        clip: { x: origin.x - size * 0.3, y: origin.baseline - size * 1.02, width: line.width + size * 0.6, height: size * 1.34 },
      }),
    );
  });
  return { nodes: lines, box: textBlockBox(block, { x: o.x, y: o.y, width: o.width, align: o.align }), units };
}

/** Line-by-line mask reveal (lighter than per-unit kinetic) for secondary text. */
export function revealLines(o: {
  block: TextBlock;
  x: number;
  y: number;
  width?: number;
  align?: 'start' | 'center' | 'end';
  fill: string;
  backdrop: string;
  id: string;
  progress: (line: number) => number;
  container?: Rect;
}): { nodes: SceneNode[]; box: Rect } {
  const size = o.block.style.size;
  const nodes = textNodes(o.block, {
    x: o.x,
    y: o.y,
    width: o.width,
    align: o.align,
    fill: o.fill,
    backdrop: o.backdrop,
    id: o.id,
    container: o.container,
    lineStyle: (i) => {
      const p = clamp(o.progress(i));
      return { opacity: Easing.outCubic(p), dy: (1 - Easing.snappy(p)) * size * 0.55 };
    },
  });
  return { nodes, box: textBlockBox(o.block, { x: o.x, y: o.y, width: o.width, align: o.align }) };
}

/** Check-mark glyph path inside a box. */
export function checkPath(cx: number, cy: number, s: number): string {
  return `M${cx - s * 0.42} ${cy + s * 0.02}L${cx - s * 0.12} ${cy + s * 0.32}L${cx + s * 0.44} ${cy - s * 0.3}`;
}

export function crossPath(cx: number, cy: number, s: number): string {
  return `M${cx - s * 0.3} ${cy - s * 0.3}L${cx + s * 0.3} ${cy + s * 0.3}M${cx + s * 0.3} ${cy - s * 0.3}L${cx - s * 0.3} ${cy + s * 0.3}`;
}

/** Circular badge with a check (done) or index number. */
export function statusDot(cx: number, cy: number, r: number, fill: string, stroke?: string): SceneNode {
  return circleNode(cx, cy, r, { fill, stroke, strokeWidth: stroke ? r * 0.12 : undefined });
}

/** Ink color that reads on a chip filled with `fill` for this palette. */
export function chipInk(palette: MotionPalette): string {
  return palette.mode === 'dark' ? palette.bg1 : '#FFFFFF';
}

/** Transform a rect by the stage camera (zoom about origin, then pan). */
export function cameraRect(r: Rect, zoom: number, originX: number, originY: number, panX = 0, panY = 0): Rect {
  return {
    x: originX + (r.x - originX) * zoom + panX,
    y: originY + (r.y - originY) * zoom + panY,
    width: r.width * zoom,
    height: r.height * zoom,
  };
}

export { roundedRectPath };
