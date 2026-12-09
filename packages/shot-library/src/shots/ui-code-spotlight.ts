/**
 * ui-code-spotlight — product UI / code walkthrough (input).
 * A window lands from the incoming focus marker (which becomes the focus-line
 * highlight). Lines reveal, highlights sweep, then a camera *inside* the
 * window pushes in on the focus line while the rest dims; a caption/callout
 * explains it. The window frame never leaves the safe area.
 */
import {
  circleNode,
  clamp,
  continuousStage,
  Easing,
  fitText,
  getPalette,
  group,
  HANDOFF_SCHEMA,
  intersectRect,
  layoutText,
  shapeSingleLine,
  lerp,
  mixHex,
  ensureContrast,
  pathNode,
  PALETTE_SCHEMA,
  rectNode,
  shapeLine,
  resolveStyle,
  stageHandoffOut,
  type MotionPalette,
  type Rect,
  type SceneDef,
  type SceneNode,
  type ShotContext,
  type ShotModule,
  type TextNode,
} from '@next-nle/motion-engine';
import { card, charPositions, chip, revealLines, shadowDef, typeRamp } from '../design/kit';
import { ALL_ORIENTATIONS, DEFAULT_HANDOFF, RECT_SCHEMA, STANDARD_QUALITY, type LibraryShot } from '../types';

export interface UiCodeSpotlightProps {
  mode: 'code' | 'ui';
  windowTitle: string;
  language: string;
  code: string;
  highlightLines: number[];
  focusLine: number;
  callout: string;
  caption: string;
  zoom: number;
  uiFocus: { x: number; y: number; width: number; height: number };
  palette: string;
}

const KEYWORDS = new Set(
  'export function const let var return import from if else for while new type interface class extends async await fn pub use mut impl struct enum match def true false null undefined self this let in of as'.split(' '),
);

type TokenKind = 'kw' | 'str' | 'num' | 'com' | 'fn' | 'type' | 'punct' | 'plain' | 'space';

export function tokenizeLine(line: string): Array<{ text: string; kind: TokenKind }> {
  const out: Array<{ text: string; kind: TokenKind }> = [];
  const re = /(\/\/.*$|#.*$)|("(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|`[^`]*`)|(\b\d+(?:\.\d+)?\b)|([A-Za-z_$][\w$]*)|(\s+)|([^\sA-Za-z_$0-9"'`]+)/gu;
  let m: RegExpExecArray | null;
  while ((m = re.exec(line))) {
    if (m[1]) out.push({ text: m[1], kind: 'com' });
    else if (m[2]) out.push({ text: m[2], kind: 'str' });
    else if (m[3]) out.push({ text: m[3], kind: 'num' });
    else if (m[4]) {
      const rest = line.slice(re.lastIndex).trimStart();
      const kind: TokenKind = KEYWORDS.has(m[4]) ? 'kw' : rest.startsWith('(') ? 'fn' : /^[A-Z]/.test(m[4]) ? 'type' : 'plain';
      out.push({ text: m[4], kind });
    } else if (m[5]) out.push({ text: m[5], kind: 'space' });
    else if (m[6]) out.push({ text: m[6], kind: 'punct' });
  }
  return out;
}

function tokenColor(kind: TokenKind, p: MotionPalette): string {
  switch (kind) {
    case 'kw':
      return p.accent2;
    case 'str':
      return p.positive;
    case 'num':
    case 'fn':
      return p.accent;
    case 'com':
      return p.inkSubtle;
    case 'punct':
      return p.inkMuted;
    default:
      return p.ink;
  }
}

interface WindowLayout {
  window: Rect;
  header: number;
  content: Rect;
  caption: Rect;
  captionBelow: boolean;
}

function layoutWindow(ctx: ShotContext<UiCodeSpotlightProps>, contentHeight: number): WindowLayout {
  const u = ctx.u;
  const s = ctx.safe;
  const header = 62 * u;
  if (ctx.isLandscape) {
    const w = s.width * 0.6;
    const h = Math.min(s.height * 0.92, contentHeight + header);
    const window = { x: s.x, y: s.y + (s.height - h) / 2, width: w, height: h };
    const cx = window.x + w + 64 * u;
    return { window, header, content: { x: window.x, y: window.y + header, width: w, height: h - header }, caption: { x: cx, y: s.y, width: s.x + s.width - cx, height: s.height }, captionBelow: false };
  }
  const captionH = ctx.isPortrait ? s.height * 0.3 : s.height * 0.3;
  const maxWindowH = s.height - captionH - 48 * u;
  const h = Math.min(maxWindowH, contentHeight + header);
  const top = ctx.isPortrait ? s.y + (s.height - captionH - 48 * u - h) * 0.5 : s.y;
  const window = { x: s.x, y: top, width: s.width, height: h };
  return {
    window,
    header,
    content: { x: window.x, y: window.y + header, width: s.width, height: h - header },
    caption: { x: s.x, y: window.y + h + 48 * u, width: s.width, height: s.y + s.height - (window.y + h + 48 * u) },
    captionBelow: true,
  };
}

function windowChrome(ctx: ShotContext<UiCodeSpotlightProps>, L: WindowLayout, palette: MotionPalette, opacity: number): SceneNode[] {
  const u = ctx.u;
  const p = ctx.props;
  const w = L.window;
  const nodes: SceneNode[] = [...card(w, { fill: palette.surface, stroke: palette.stroke, radius: 22 * u, u, sheen: palette.mode === 'dark' ? '#FFFFFF' : undefined, shadowOpacity: palette.mode === 'dark' ? 0.4 : 0.14 })];
  const dotY = w.y + L.header / 2;
  ['#FF5F57', '#FEBC2E', '#28C840'].forEach((c, i) => nodes.push(circleNode(w.x + 30 * u + i * 24 * u, dotY, 7 * u, { fill: c, opacity: 0.9 })));
  nodes.push(rectNode({ x: w.x, y: w.y + L.header - 1 * u, width: w.width, height: 1.25 * u }, { fill: palette.stroke }));
  const R = typeRamp(ctx);
  const title = fitText(p.windowTitle, { face: 'mono', weight: 500, size: R.label }, { maxWidth: w.width * 0.6, maxLines: 1, minSize: R.label * 0.7 });
  nodes.push(...revealLines({ block: title, x: w.x + (w.width - title.width) / 2, y: dotY - title.lineHeightPx / 2, fill: palette.inkMuted, backdrop: palette.surface, id: 'win-title', progress: () => 1 }).nodes);
  if (p.language) {
    const c = chip({ text: p.language, x: w.x + w.width - 22 * u, y: dotY - R.label * 0.82 * 1.05, size: R.label * 0.82, fill: palette.surfaceRaised, ink: palette.inkMuted, stroke: palette.stroke, id: 'lang', align: 'end' });
    nodes.push(...c.nodes);
  }
  return [group(nodes, { opacity })];
}

function renderCode(ctx: ShotContext<UiCodeSpotlightProps>, palette: MotionPalette) {
  const p = ctx.props;
  const u = ctx.u;
  const R = typeRamp(ctx);
  const lines = p.code.replace(/\r\n?/g, '\n').replace(/\t/g, '  ').split('\n').slice(0, 24);
  const n = lines.length;
  const padX = 34 * u;
  const padY = 30 * u;
  // Measure at size 1 to pick a size that fits the longest line plus gutter.
  const unitStyle = resolveStyle({ face: 'mono', weight: 450, size: 1 });
  const widest = Math.max(...lines.map((l) => shapeLine(l, unitStyle).line.width), 1);
  const gutterCols = 3.6 * 0.6;
  const probeW = ctx.isLandscape ? ctx.safe.width * 0.6 : ctx.safe.width;
  const maxByWidth = (probeW - padX * 2) / (widest + gutterCols);
  const maxByHeight = (ctx.isLandscape ? ctx.safe.height * 0.92 - 62 * u - padY * 2 : ctx.safe.height * 0.6 - 62 * u - padY * 2) / (n * 1.62);
  const size = clamp(Math.min(R.body * 0.92, maxByWidth, maxByHeight), 14 * u, R.body);
  const lh = size * 1.62;
  const L = layoutWindow(ctx, padY * 2 + n * lh);
  const gutter = size * gutterCols;
  const codeX = L.content.x + padX + gutter;
  const codeTop = L.content.y + padY + Math.max(0, (L.content.height - padY * 2 - n * lh) / 2);
  const focus = clamp(Math.round(p.focusLine), 1, n) - 1;
  const focusRect = { x: L.content.x + 10 * u, y: codeTop + focus * lh, width: L.content.width - 20 * u, height: lh };
  const focusWidth = shapeLine(lines[focus] ?? '', resolveStyle({ face: 'mono', weight: 450, size })).line.width + gutter;
  const zoomTarget = clamp(Math.min(p.zoom, (L.content.width * 0.92) / Math.max(1, focusWidth + padX)), 1, 2.2);
  const e = Easing.camera(ctx.beat(0.42, 0.8));
  const z = lerp(1, zoomTarget, e);
  const flcx = codeX - gutter + focusWidth / 2;
  const flcy = focusRect.y + lh / 2;
  const contentCx = L.content.x + L.content.width / 2;
  const contentCy = L.content.y + L.content.height / 2;
  const pan = { x: (contentCx - flcx) * e, y: (contentCy - flcy) * e };
  const toScreen = (r: Rect): Rect => ({ x: flcx + (r.x - flcx) * z + pan.x, y: flcy + (r.y - flcy) * z + pan.y, width: r.width * z, height: r.height * z });

  const highlightBackdrop = mixHex(palette.surface, palette.accent, 0.14);
  const codeNodes: SceneNode[] = [];
  const hl = new Set(p.highlightLines.map((v) => v - 1));
  lines.forEach((line, i) => {
    const appear = ctx.beat(0.04 + i * (0.26 / Math.max(1, n)), 0.16 + i * (0.26 / Math.max(1, n)));
    const dim = i === focus ? 1 : 1 - 0.6 * e;
    const y0 = codeTop + i * lh;
    if (hl.has(i) && i !== focus) {
      const sweep = Easing.snappy(ctx.beat(0.36 + 0.03 * i / n, 0.5));
      codeNodes.push(rectNode({ x: L.content.x + 10 * u, y: y0, width: (L.content.width - 20 * u) * sweep, height: lh }, { fill: palette.accent, opacity: 0.14 * dim, rx: 6 * u }));
    }
    const block = shapeSingleLine(line || ' ', { face: 'mono', weight: 450, size, tracking: 0 });
    const chars = charPositions(block, 0);
    const baseline = y0 + lh / 2 + 0.37 * size;
    // The focus line also sits on the hero highlight (accent @ 0.2) drawn beneath the code.
    const base = hl.has(i) ? highlightBackdrop : palette.surface;
    const backdrop = i === focus ? mixHex(base, palette.accent, 0.2) : base;
    const lineNodes: TextNode[] = [];
    const num = layoutText(String(i + 1).padStart(2, ' '), { face: 'mono', weight: 450, size }, { maxWidth: 1000, maxLines: 1 });
    const numFill = ensureContrast(palette.inkSubtle, backdrop, 4.6);
    lineNodes.push({ kind: 'text', x: codeX - gutter + size * 0.2, y: baseline, size, fill: numFill, runs: num.lines[0]!.runs, qc: { id: `ln${i}`, role: 'text', critical: false, box: { x: codeX - gutter + size * 0.2, y: baseline - 0.86 * size, width: num.width, height: 1.1 * size }, text: String(i + 1), fontSize: size, fill: numFill, backdrop } });
    let ci = 0;
    tokenizeLine(line).forEach((tok, ti) => {
      const len = [...tok.text].length;
      if (tok.kind !== 'space') {
        const start = chars[ci];
        if (start) {
          const shaped = shapeLine(tok.text, resolveStyle({ face: 'mono', weight: tok.kind === 'kw' ? 600 : 450, size, tracking: 0 })).line;
          const fill = ensureContrast(tokenColor(tok.kind, palette), backdrop, 4.6);
          lineNodes.push({
            kind: 'text',
            x: codeX + start.x,
            y: baseline,
            size,
            fill,
            runs: shaped.runs,
            qc: { id: `c${i}:${ti}`, role: 'text', critical: i === focus, box: { x: codeX + start.x, y: baseline - 0.86 * size, width: shaped.width, height: 1.1 * size }, text: tok.text, fontSize: size, fill, backdrop, missingGlyphs: block.missingGlyphs },
          });
        }
      }
      ci += len;
    });
    codeNodes.push(group(lineNodes, { opacity: Easing.outCubic(appear) * dim, transform: { y: (1 - Easing.snappy(appear)) * 10 * u } }));
  });
  const clipRect = { x: L.content.x + 1, y: L.content.y, width: L.content.width - 2, height: L.content.height - 1 };
  // Soft edge fades (no wider than the padding, so unzoomed text is never covered) hide
  // half-clipped glyph rows when the in-window camera pushes in.
  const fades = [
    rectNode({ x: clipRect.x, y: clipRect.y, width: clipRect.width, height: padY * 0.9 }, { fill: 'url(#code-fade-down)' }),
    rectNode({ x: clipRect.x, y: clipRect.y + clipRect.height - padY * 0.9, width: clipRect.width, height: padY * 0.9 }, { fill: 'url(#code-fade-up)' }),
    rectNode({ x: clipRect.x + clipRect.width - padX * 0.9, y: clipRect.y, width: padX * 0.9, height: clipRect.height }, { fill: 'url(#code-fade-left)' }),
  ];
  const zoomed = group([group(codeNodes, { transform: { x: pan.x, y: pan.y, scale: z, originX: flcx, originY: flcy } }), ...fades], { clip: clipRect });
  const heroScreen = intersectRect(toScreen(focusRect), clipRect) ?? focusRect;
  const finalZoomRect = (() => {
    const zf = zoomTarget;
    const pf = { x: contentCx - flcx, y: contentCy - flcy };
    const r = { x: flcx + (focusRect.x - flcx) * zf + pf.x, y: flcy + (focusRect.y - flcy) * zf + pf.y, width: focusRect.width * zf, height: focusRect.height * zf };
    return intersectRect(r, clipRect) ?? r;
  })();
  const focusEndScreen = toScreen({ x: codeX, y: focusRect.y, width: focusWidth - gutter, height: lh });
  return { L, zoomed, heroScreen, finalZoomRect, focusEndScreen, size, radius: 6 * u * z };
}

function renderUi(ctx: ShotContext<UiCodeSpotlightProps>, palette: MotionPalette) {
  const u = ctx.u;
  const p = ctx.props;
  const contentH = ctx.isLandscape ? ctx.safe.height * 0.78 : ctx.safe.height * 0.5;
  const L = layoutWindow(ctx, contentH);
  const c = L.content;
  const pad = 22 * u;
  const nodes: SceneNode[] = [];
  const side = { x: c.x + pad, y: c.y + pad, width: c.width * 0.22, height: c.height - pad * 2 };
  nodes.push(rectNode(side, { rx: 12 * u, fill: palette.surfaceRaised }));
  for (let i = 0; i < 7; i += 1) {
    nodes.push(rectNode({ x: side.x + 16 * u, y: side.y + 20 * u + i * 40 * u, width: side.width * (i === 1 ? 0.78 : 0.62 - (i % 3) * 0.08), height: 12 * u }, { rx: 6 * u, fill: i === 1 ? palette.accent : palette.stroke, opacity: i === 1 ? 0.9 : 1 }));
  }
  const main = { x: side.x + side.width + pad, y: side.y, width: c.x + c.width - pad - (side.x + side.width + pad), height: side.height };
  nodes.push(rectNode({ x: main.x, y: main.y, width: main.width, height: 44 * u }, { rx: 10 * u, fill: palette.surfaceRaised }));
  for (let i = 0; i < 3; i += 1) nodes.push(rectNode({ x: main.x + 14 * u + i * 92 * u, y: main.y + 13 * u, width: 76 * u, height: 18 * u }, { rx: 9 * u, fill: palette.stroke }));
  const gridTop = main.y + 60 * u;
  const cellW = (main.width - pad) / 2;
  const cellH = (main.y + main.height - gridTop - pad) / 2;
  for (let r = 0; r < 2; r += 1) {
    for (let k = 0; k < 2; k += 1) {
      const cell = { x: main.x + k * (cellW + pad), y: gridTop + r * (cellH + pad), width: cellW, height: cellH };
      nodes.push(rectNode(cell, { rx: 12 * u, fill: palette.surfaceRaised, stroke: palette.stroke, strokeWidth: 1.25 * u }));
      for (let j = 0; j < 3; j += 1) nodes.push(rectNode({ x: cell.x + 16 * u, y: cell.y + 18 * u + j * 26 * u, width: cell.width * (0.7 - j * 0.15), height: 10 * u }, { rx: 5 * u, fill: palette.stroke }));
    }
  }
  const f = p.uiFocus;
  const focusRect = { x: c.x + f.x * c.width, y: c.y + f.y * c.height, width: f.width * c.width, height: f.height * c.height };
  const e = Easing.camera(ctx.beat(0.48, 0.82));
  const zoomTarget = clamp(Math.min(p.zoom, (c.width * 0.86) / focusRect.width, (c.height * 0.86) / focusRect.height), 1, 2.2);
  const z = lerp(1, zoomTarget, e);
  const fcx = focusRect.x + focusRect.width / 2;
  const fcy = focusRect.y + focusRect.height / 2;
  const pan = { x: (c.x + c.width / 2 - fcx) * e, y: (c.y + c.height / 2 - fcy) * e };
  const toScreen = (r: Rect, zz = z, pp = pan): Rect => ({ x: fcx + (r.x - fcx) * zz + pp.x, y: fcy + (r.y - fcy) * zz + pp.y, width: r.width * zz, height: r.height * zz });
  // Cursor travels to the focus and clicks.
  const travel = Easing.inOutCubic(ctx.beat(0.22, 0.42));
  const cur = { x: lerp(c.x + c.width * 0.92, fcx, travel), y: lerp(c.y + c.height * 0.95, fcy, travel) };
  const click = ctx.beat(0.42, 0.56);
  const cursorNodes: SceneNode[] = [];
  if (click > 0 && click < 1) cursorNodes.push(circleNode(cur.x, cur.y, 10 * u + 46 * u * Easing.outCubic(click), { fill: 'none', stroke: palette.accent, strokeWidth: 2.5 * u, opacity: 1 - click }));
  cursorNodes.push(pathNode(`M${cur.x} ${cur.y}l0 ${30 * u}l${8 * u} ${-7 * u}l${7 * u} ${13 * u}l${6 * u} ${-3 * u}l${-7 * u} ${-13 * u}l${11 * u} ${-1 * u}Z`, { fill: palette.ink, stroke: palette.bg1, strokeWidth: 1.5 * u, opacity: 1 - 0.0 * e }));
  const clipRect = { x: c.x + 1, y: c.y, width: c.width - 2, height: c.height - 1 };
  const zoomed = group([group([...nodes, ...cursorNodes], { transform: { x: pan.x, y: pan.y, scale: z, originX: fcx, originY: fcy } })], { clip: clipRect });
  const heroScreen = intersectRect(toScreen(focusRect), clipRect) ?? focusRect;
  const finalZoomRect = intersectRect(toScreen(focusRect, zoomTarget, { x: c.x + c.width / 2 - fcx, y: c.y + c.height / 2 - fcy }), clipRect) ?? focusRect;
  return { L, zoomed, heroScreen, finalZoomRect, focusEndScreen: heroScreen, size: 0, radius: 14 * u * z };
}

function fadeDefs(color: string): SceneDef[] {
  const stops = [
    { offset: 0, color, opacity: 1 },
    { offset: 1, color, opacity: 0 },
  ];
  return [
    { kind: 'linearGradient', id: 'code-fade-down', units: 'objectBoundingBox', x1: 0, y1: 0, x2: 0, y2: 1, stops },
    { kind: 'linearGradient', id: 'code-fade-up', units: 'objectBoundingBox', x1: 0, y1: 1, x2: 0, y2: 0, stops },
    { kind: 'linearGradient', id: 'code-fade-left', units: 'objectBoundingBox', x1: 1, y1: 0, x2: 0, y2: 0, stops },
  ];
}

function render(ctx: ShotContext<UiCodeSpotlightProps>) {
  const p = ctx.props;
  const u = ctx.u;
  const palette = getPalette(p.palette);
  const R = typeRamp(ctx);
  const body = p.mode === 'ui' ? renderUi(ctx, palette) : renderCode(ctx, palette);
  const { L } = body;
  const windowIn = Easing.emphasized(ctx.beat(0, 0.16));
  const underlay = [group(windowChrome(ctx, L, palette, 1), { opacity: windowIn, transform: { y: (1 - windowIn) * 40 * u } })];

  // Caption column / block.
  const overlay: SceneNode[] = [];
  const capIn = ctx.beat(0.6, 0.84);
  const cap = L.caption;
  const chipSize = R.label;
  const chipH = chipSize * 2.1;
  const captionBlock = fitText(p.caption, { face: 'text', weight: 500, size: R.body * (ctx.isLandscape ? 1.08 : 1) }, { maxWidth: cap.width, maxLines: ctx.isLandscape ? 5 : 3, minSize: R.body * 0.72, maxHeight: cap.height - chipH - 26 * u });
  const groupH = chipH + 26 * u + captionBlock.height;
  const anchorY = L.captionBelow ? cap.y : clamp(body.focusEndScreen.y + body.focusEndScreen.height / 2 - chipH / 2, cap.y, cap.y + cap.height - groupH);
  const finalAnchorY = L.captionBelow
    ? cap.y
    : clamp(body.finalZoomRect.y + body.finalZoomRect.height / 2 - chipH / 2, cap.y, cap.y + cap.height - groupH);
  const cy = L.captionBelow ? anchorY : finalAnchorY;
  const capPop = Easing.snappy(clamp(capIn * 1.6));
  if (p.callout) {
    const c = chip({ text: p.callout, x: cap.x, y: cy, size: chipSize, fill: palette.accent, ink: palette.accentInk, id: 'callout', opacity: Easing.outCubic(clamp(capIn * 2)), scale: 0.92 + 0.08 * capPop });
    overlay.push(...c.nodes);
    if (!L.captionBelow) {
      const from = { x: Math.min(body.finalZoomRect.x + body.finalZoomRect.width, L.window.x + L.window.width) - 6 * u, y: body.finalZoomRect.y + body.finalZoomRect.height / 2 };
      const to = { x: cap.x - 14 * u, y: cy + chipH / 2 };
      const midX = lerp(from.x, to.x, 0.55);
      overlay.push(
        pathNode(`M${from.x} ${from.y}H${midX}L${midX + (to.y - from.y === 0 ? 0 : 0)} ${to.y}H${to.x}`, { stroke: palette.accent, strokeWidth: 2 * u, cap: 'round', join: 'round', trim: { start: 0, end: Easing.inOutCubic(ctx.beat(0.56, 0.72)) } }),
        circleNode(from.x, from.y, 5 * u * Easing.snappy(ctx.beat(0.54, 0.6)), { fill: palette.accent }),
      );
    }
  }
  overlay.push(
    ...revealLines({
      block: captionBlock,
      x: cap.x,
      y: cy + chipH + 26 * u,
      fill: palette.ink,
      backdrop: mixHex(palette.bg0, palette.accent, palette.mode === 'dark' ? 0.16 : 0.1),
      id: 'caption',
      progress: (i) => ctx.beat(0.64 + i * 0.04, 0.84 + i * 0.03),
    }).nodes,
  );

  const heroRect = body.heroScreen;
  const glow = { x: (L.window.x + L.window.width / 2) / ctx.width, y: (L.window.y + L.window.height / 2) / ctx.height, strength: 0.8 };
  const stage = continuousStage(ctx, {
    palette,
    background: 'field',
    hero: { rect: heroRect, radius: body.radius, fill: palette.accent, fillOpacity: p.mode === 'ui' ? 0.12 : 0.2, stroke: p.mode === 'ui' ? palette.accent : undefined, strokeWidth: 2.5 * u },
    underlay,
    drift: { x: -18, y: 10 },
    content: [body.zoomed],
    overlay,
    defs: [shadowDef(ctx), ...fadeDefs(palette.surface)],
    glow,
  });
  return {
    scene: stage.scene,
    heroRect: stage.heroRect,
    handoffOut: stageHandoffOut(ctx, {
      finalRect: body.finalZoomRect,
      finalRadius: body.radius,
      momentum: 0.45,
      heading: ctx.isLandscape ? 0 : 90,
      zoom: 1,
      palette,
      drift: { x: -18, y: 10 },
      fillOpacity: p.mode === 'ui' ? 0.12 : 0.2,
      strokeWidth: p.mode === 'ui' ? 2.5 * u : 0,
      glow,
    }),
  };
}

export const uiCodeSpotlightModule: ShotModule<UiCodeSpotlightProps> = {
  shotId: 'ui-code-spotlight',
  render,
  keyMoments: (ctx) => ({ entry: ctx.at(0.22), peak: ctx.at(0.7), freeze: ctx.lastFrame }),
};

const DEFAULT_CODE = [
  'export function renderFrame(input: RenderInput) {',
  '  // 纯函数：同一输入，永远同一帧',
  '  assertDeterministic(input);',
  '  const ctx = createShotContext(input);',
  '  const scene = shot.render(ctx);',
  '  return sceneToSvg(scene);',
  '}',
].join('\n');

export const uiCodeSpotlight: LibraryShot<UiCodeSpotlightProps> = {
  definition: {
    shotId: 'ui-code-spotlight',
    version: '1.0.0',
    title: 'UI / Code Spotlight / 界面与代码聚焦',
    category: 'product',
    narrativeRole: 'input',
    semanticTags: ['input', 'code', 'product-ui', 'walkthrough', 'focus-zoom', 'highlight-lines', 'callout', 'developer'],
    description:
      'Product UI or code walkthrough: a window lands from the incoming focus marker, which becomes the focus-line highlight; lines reveal, highlights sweep, an in-window camera pushes in while the rest dims, and a callout explains the moment.',
    propsSchema: {
      type: 'object',
      additionalProperties: false,
      required: ['code'],
      properties: {
        mode: { type: 'string', enum: ['code', 'ui'], default: 'code', title: 'Mode' },
        windowTitle: { type: 'string', maxLength: 40, default: 'render.ts', title: 'Window title' },
        language: { type: 'string', maxLength: 20, default: 'TypeScript', title: 'Language chip' },
        code: { type: 'string', minLength: 1, maxLength: 1400, title: 'Code', 'x-control': 'code' },
        highlightLines: { type: 'array', maxItems: 8, items: { type: 'integer', minimum: 1, maximum: 24 }, default: [5, 6], title: 'Highlighted lines' },
        focusLine: { type: 'integer', minimum: 1, maximum: 24, default: 5, title: 'Focus line' },
        callout: { type: 'string', maxLength: 32, default: 'SHARED RENDER ENTRY', title: 'Callout chip' },
        caption: { type: 'string', maxLength: 90, default: '', title: 'Caption', 'x-control': 'textarea' },
        zoom: { type: 'number', minimum: 1, maximum: 2.2, default: 1.45, title: 'Focus zoom' },
        uiFocus: { ...RECT_SCHEMA, title: 'UI focus region', default: { x: 0.56, y: 0.2, width: 0.36, height: 0.34 } },
        palette: { ...PALETTE_SCHEMA, default: 'ink' },
      },
    },
    handoffSchema: HANDOFF_SCHEMA as LibraryShot['definition']['handoffSchema'],
    supportedOrientations: ALL_ORIENTATIONS,
    defaultProps: {
      mode: 'code',
      windowTitle: 'render.ts',
      language: 'TypeScript',
      code: DEFAULT_CODE,
      highlightLines: [5, 6],
      focusLine: 5,
      callout: 'SHARED RENDER ENTRY',
      caption: '预览、单帧检查与导出调用同一个确定性渲染函数。',
      zoom: 1.45,
      uiFocus: { x: 0.56, y: 0.2, width: 0.36, height: 0.34 },
      palette: 'ink',
    },
    defaultHandoff: { ...DEFAULT_HANDOFF },
    continuity: {
      resetPolicy: 'continuous',
      acceptsHandoff: true,
      producesHandoff: true,
      notes: 'The incoming marker becomes the focus-line highlight and follows the in-window camera; hands off the zoomed highlight rect.',
    },
    renderHints: { defaultDurationMicros: '5400000', renderer: 'react-svg', motionStyle: 'cinematic', camera: 'push-in', palette: ['#111522', '#161C2B', '#5B8CFF', '#9A8CFF'] },
    qualityRequirements: { ...STANDARD_QUALITY },
  },
  module: uiCodeSpotlightModule,
  samples: {
    zh: {},
    en: { caption: 'Preview, single-frame inspection and export call one deterministic render function.', callout: 'SHARED RENDER ENTRY' },
    stress: {
      mode: 'ui',
      windowTitle: 'next-nle · Timeline Workspace — 多轨时间线',
      callout: 'AGENT LIVE SYNC 实时同步',
      caption: '外部 Agent 通过 EditorCommand 修改时间线，界面在同一修订号上实时刷新，冲突会被明确拒绝而不是静默覆盖。',
      zoom: 2,
    },
  },
};
