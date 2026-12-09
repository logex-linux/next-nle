/**
 * continuous-timeline-compare — evolution over time, or old vs new (response).
 * timeline: an axis draws, a carried progress marker (hero) travels milestone
 * to milestone, labels rise as they are reached.
 * compare: before/after panels; a carried tab indicator (hero) slides from the
 * old panel to the new one while old items strike through and new items check in.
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
  lerp,
  mixHex,
  pathNode,
  PALETTE_SCHEMA,
  rectNode,
  stageBackdrop,
  stageHandoffOut,
  type MotionPalette,
  type Rect,
  type SceneNode,
  type ShotContext,
  type ShotModule,
} from '@next-nle/motion-engine';
import { card, checkPath, chip, crossPath, kineticText, revealLines, shadowDef, typeRamp } from '../design/kit';
import { ALL_ORIENTATIONS, DEFAULT_HANDOFF, STANDARD_QUALITY, type LibraryShot } from '../types';

interface Milestone {
  label: string;
  caption: string;
}
interface Side {
  title: string;
  items: string[];
}

export interface ContinuousTimelineCompareProps {
  mode: 'timeline' | 'compare';
  title: string;
  milestones: Milestone[];
  before: Side;
  after: Side;
  palette: string;
}

interface Built {
  nodes: SceneNode[];
  underlay: SceneNode[];
  hero: { rect: Rect; radius: number; fillOpacity?: number };
  finalHero: Rect;
  heading: number;
}

function titleBlock(ctx: ShotContext<ContinuousTimelineCompareProps>, palette: MotionPalette) {
  const R = typeRamp(ctx);
  const p = ctx.props;
  if (!p.title) return { nodes: [] as SceneNode[], height: 0 };
  const compareSquare = p.mode === 'compare' && ctx.isSquare;
  const block = fitText(p.title, { face: 'display', weight: 700, size: R.title * 0.86 }, { maxWidth: ctx.safe.width, maxLines: ctx.isLandscape || compareSquare ? 1 : 2, minSize: R.title * 0.5, balance: true });
  const k = kineticText({ block, x: ctx.safe.x, y: ctx.safe.y, fill: palette.ink, backdrop: stageBackdrop(palette), id: 'title', frame: ctx.frame, fps: ctx.fps, start: ctx.at(0.02), stagger: 1, config: { mass: 1, stiffness: 220, damping: 22 }, settleFrame: ctx.settleFrame });
  return { nodes: k.nodes, height: block.height + (compareSquare ? 32 : 48) * ctx.u };
}

function buildTimeline(ctx: ShotContext<ContinuousTimelineCompareProps>, palette: MotionPalette, top: number): Built {
  const u = ctx.u;
  const R = typeRamp(ctx);
  const p = ctx.props;
  const s = ctx.safe;
  const ms = p.milestones;
  const n = ms.length;
  const backdrop = stageBackdrop(palette);
  const nodes: SceneNode[] = [];
  const underlay: SceneNode[] = [];
  const horizontal = !ctx.isPortrait;
  const area = { x: s.x, y: top, width: s.width, height: s.y + s.height - top };
  const axisDraw = Easing.inOutCubic(ctx.beat(0.04, 0.26));
  const travel = clamp((ctx.frame / Math.max(1, ctx.settleFrame) - 0.2) / 0.62);
  const pos = Easing.inOutCubic(travel) * (n - 1);
  const markerW = horizontal ? 56 * u : 14 * u;
  const markerH = horizontal ? 14 * u : 56 * u;
  let marker: Rect;
  let finalMarker: Rect;
  if (horizontal) {
    const axisY = area.y + area.height * (ctx.isSquare ? 0.42 : 0.46);
    const x0 = area.x + 24 * u;
    const x1 = area.x + area.width - 24 * u;
    const xs = ms.map((_, i) => lerp(x0, x1, n === 1 ? 0 : i / (n - 1)));
    underlay.push(rectNode({ x: x0, y: axisY - 2 * u, width: (x1 - x0) * axisDraw, height: 4 * u }, { rx: 2 * u, fill: palette.stroke }));
    const markerX = lerp(x0, x1, pos / Math.max(1, n - 1));
    underlay.push(rectNode({ x: x0, y: axisY - 2 * u, width: Math.max(0, markerX - x0), height: 4 * u }, { rx: 2 * u, fill: palette.accent }));
    const colW = (x1 - x0) / Math.max(1, n - 1);
    ms.forEach((m, i) => {
      const reached = pos >= i - 0.02;
      const pop = Easing.outBack(clamp((pos - i + 0.3) / 0.3));
      const x = xs[i]!;
      underlay.push(circleNode(x, axisY, 11 * u * (0.6 + 0.4 * axisDraw), { opacity: clamp(axisDraw * n - i), fill: reached ? palette.accent : palette.surfaceRaised, stroke: reached ? palette.accent : palette.stroke, strokeWidth: 2.5 * u }));
      const labelW = Math.min(colW * 0.92, 420 * u);
      const align = i === 0 ? 'start' : i === n - 1 ? 'end' : 'center';
      const boxX = align === 'start' ? x - 4 * u : align === 'end' ? x - labelW + 4 * u : x - labelW / 2;
      const label = fitText(m.label, { face: 'display', weight: 700, size: R.heading * 1.05 }, { maxWidth: labelW, maxLines: 1, minSize: R.heading * 0.6 });
      const caption = m.caption ? fitText(m.caption, { face: 'text', weight: 400, size: R.caption }, { maxWidth: labelW, maxLines: 2, minSize: R.caption * 0.75 }) : null;
      const reveal = clamp((pos - i + 0.45) / 0.45) * ctx.beat(0.06, 0.22, Easing.outCubic);
      const isLast = i === n - 1;
      nodes.push(...revealLines({ block: label, x: boxX, y: axisY - 36 * u - label.height, width: labelW, align, fill: isLast && reached ? palette.accent : palette.ink, backdrop, id: `ms${i}`, progress: () => reveal }).nodes);
      if (caption) nodes.push(...revealLines({ block: caption, x: boxX, y: axisY + 34 * u, width: labelW, align, fill: palette.inkMuted, backdrop, id: `mc${i}`, progress: (li) => clamp(reveal * 1.2 - 0.15 - li * 0.1) }).nodes);
      void pop;
    });
    marker = { x: markerX - markerW / 2, y: axisY - markerH / 2, width: markerW, height: markerH };
    finalMarker = { x: x1 - markerW / 2, y: axisY - markerH / 2, width: markerW, height: markerH };
    return { nodes, underlay, hero: { rect: marker, radius: markerH / 2 }, finalHero: finalMarker, heading: 0 };
  }
  // Vertical (portrait).
  const axisX = area.x + 40 * u;
  const textX = axisX + 48 * u;
  const textW = area.x + area.width - textX;
  const labelOf = (m: Milestone) => fitText(m.label, { face: 'display', weight: 700, size: R.heading * 1.1 }, { maxWidth: textW, maxLines: 1, minSize: R.heading * 0.6 });
  const captionOf = (m: Milestone) => (m.caption ? fitText(m.caption, { face: 'text', weight: 400, size: R.caption * 1.05 }, { maxWidth: textW, maxLines: 2, minSize: R.caption * 0.75, balance: true }) : null);
  const lastLabel = labelOf(ms[n - 1]!);
  const lastCaption = captionOf(ms[n - 1]!);
  const top0 = area.y + Math.max(30 * u, labelOf(ms[0]!).height / 2);
  const bottom = area.y + area.height - (lastLabel.height / 2 + (lastCaption ? 6 * u + lastCaption.height : 0)) - 8 * u;
  // Compact rhythm: cap the step so milestones read as one group, biased toward the upper third.
  const step = Math.min((bottom - top0) / Math.max(1, n - 1), 250 * u);
  const span = step * (n - 1);
  const y0 = top0 + (bottom - top0 - span) * 0.35;
  const y1 = y0 + span;
  const ys = ms.map((_, i) => lerp(y0, y1, n === 1 ? 0 : i / (n - 1)));
  underlay.push(rectNode({ x: axisX - 2 * u, y: y0, width: 4 * u, height: (y1 - y0) * axisDraw }, { rx: 2 * u, fill: palette.stroke }));
  const markerY = lerp(y0, y1, pos / Math.max(1, n - 1));
  underlay.push(rectNode({ x: axisX - 2 * u, y: y0, width: 4 * u, height: Math.max(0, markerY - y0) }, { rx: 2 * u, fill: palette.accent }));
  ms.forEach((m, i) => {
    const reached = pos >= i - 0.02;
    const y = ys[i]!;
    underlay.push(circleNode(axisX, y, 11 * u * (0.6 + 0.4 * axisDraw), { opacity: clamp(axisDraw * n - i), fill: reached ? palette.accent : palette.surfaceRaised, stroke: reached ? palette.accent : palette.stroke, strokeWidth: 2.5 * u }));
    const label = labelOf(m);
    const caption = captionOf(m);
    const reveal = clamp((pos - i + 0.45) / 0.45) * ctx.beat(0.06, 0.22, Easing.outCubic);
    const isLast = i === n - 1;
    const labelY = y - label.height / 2;
    nodes.push(...revealLines({ block: label, x: textX, y: labelY, fill: isLast && reached ? palette.accent : palette.ink, backdrop, id: `ms${i}`, progress: () => reveal }).nodes);
    if (caption) nodes.push(...revealLines({ block: caption, x: textX, y: labelY + label.height + 6 * u, fill: palette.inkMuted, backdrop, id: `mc${i}`, progress: (li) => clamp(reveal * 1.2 - 0.15 - li * 0.1) }).nodes);
  });
  marker = { x: axisX - markerW / 2, y: markerY - markerH / 2, width: markerW, height: markerH };
  finalMarker = { x: axisX - markerW / 2, y: y1 - markerH / 2, width: markerW, height: markerH };
  return { nodes, underlay, hero: { rect: marker, radius: markerW / 2 }, finalHero: finalMarker, heading: 90 };
}

function buildCompare(ctx: ShotContext<ContinuousTimelineCompareProps>, palette: MotionPalette, top: number): Built {
  const u = ctx.u;
  const R = typeRamp(ctx);
  const p = ctx.props;
  const s = ctx.safe;
  const nodes: SceneNode[] = [];
  const underlay: SceneNode[] = [];
  const area = { x: s.x, y: top, width: s.width, height: s.y + s.height - top };
  const gap = 40 * u;
  const side = ctx.isLandscape;
  const panels: Rect[] = side
    ? [
        { x: area.x, y: area.y, width: (area.width - gap) / 2, height: area.height },
        { x: area.x + (area.width + gap) / 2, y: area.y, width: (area.width - gap) / 2, height: area.height },
      ]
    : [
        { x: area.x, y: area.y, width: area.width, height: (area.height - gap) / 2 },
        { x: area.x, y: area.y + (area.height + gap) / 2, width: area.width, height: (area.height - gap) / 2 },
      ];
  const swap = Easing.inOutCubic(ctx.beat(0.42, 0.62));
  const sides: Side[] = [p.before, p.after];
  sides.forEach((sd, k) => {
    const r = panels[k]!;
    const enter = Easing.emphasized(ctx.beat(k === 0 ? 0.04 : 0.36, k === 0 ? 0.2 : 0.54));
    const isAfter = k === 1;
    const fill = isAfter ? palette.surfaceRaised : palette.surface;
    const pad = (ctx.isSquare ? 28 : 36) * u;
    const inner: SceneNode[] = [...card(r, { fill, stroke: isAfter ? mixHex(palette.stroke, palette.accent, 0.45 * swap) : palette.stroke, radius: 24 * u, u, shadowOpacity: palette.mode === 'dark' ? 0.3 : 0.1 })];
    const tag = chip({ text: isAfter ? 'NEW' : 'BEFORE', x: r.x + pad, y: r.y + pad, size: R.label * 0.86, fill: isAfter ? palette.accent : mixHex(fill, palette.inkMuted, 0.18), ink: isAfter ? palette.accentInk : palette.ink, id: `tag${k}` });
    inner.push(...tag.nodes);
    const head = fitText(sd.title, { face: 'display', weight: 700, size: R.heading * 1.1 }, { maxWidth: r.width - pad * 2, maxLines: 1, minSize: R.heading * 0.6 });
    const headY = tag.rect.y + tag.rect.height + (ctx.isSquare ? 12 : 18) * u;
    inner.push(...revealLines({ block: head, x: r.x + pad, y: headY, fill: palette.ink, backdrop: fill, id: `head${k}`, progress: () => clamp(enter * 1.3 - 0.2), container: r }).nodes);
    let y = headY + head.height + (ctx.isSquare ? 14 : 22) * u;
    const itemW = r.width - pad * 2 - 46 * u;
    const avail = r.y + r.height - pad - y;
    const per = avail / Math.max(1, sd.items.length);
    sd.items.forEach((item, i) => {
      const block = fitText(item, { face: 'text', weight: 500, size: R.body * 0.92 }, { maxWidth: itemW, maxLines: 2, minSize: R.caption * 0.8, maxHeight: per - 8 * u, balance: true });
      const itemIn = clamp(enter * 1.4 - 0.3 - i * 0.12);
      const iconCx = r.x + pad + 14 * u;
      const iconCy = y + block.lineHeightPx / 2;
      const iconColor = isAfter ? palette.positive : palette.negative;
      inner.push(group([circleNode(iconCx, iconCy, 14 * u, { fill: mixHex(fill, iconColor, 0.18) }), pathNode(isAfter ? checkPath(iconCx, iconCy, 14 * u) : crossPath(iconCx, iconCy, 14 * u), { stroke: iconColor, strokeWidth: 2.6 * u, cap: 'round', join: 'round' })], { opacity: itemIn }));
      const textFill = isAfter ? palette.ink : palette.inkMuted;
      inner.push(...revealLines({ block, x: r.x + pad + 46 * u, y, fill: textFill, backdrop: fill, id: `item${k}-${i}`, progress: () => itemIn, container: r }).nodes);
      if (!isAfter) {
        const strike = ctx.beat(0.5 + i * 0.04, 0.66 + i * 0.04);
        block.lines.forEach((ln, li) => {
          const sy = y + li * block.lineHeightPx + block.lineHeightPx / 2 + 0.06 * block.style.size;
          inner.push(pathNode(`M${r.x + pad + 46 * u} ${sy}H${r.x + pad + 46 * u + ln.width}`, { stroke: palette.negative, strokeWidth: 2 * u, cap: 'round', trim: { start: 0, end: Easing.inOutCubic(strike) }, opacity: 0.75 }));
        });
      }
      y += Math.max(block.height + 14 * u, per * 0.5);
    });
    nodes.push(group(inner, { opacity: enter, transform: { y: (1 - enter) * 30 * u } }));
  });
  const tab = (r: Rect): Rect => ({ x: r.x + 24 * u, y: r.y - 3 * u, width: r.width - 48 * u, height: 6 * u });
  const heroRect = {
    x: lerp(tab(panels[0]!).x, tab(panels[1]!).x, swap),
    y: lerp(tab(panels[0]!).y, tab(panels[1]!).y, swap),
    width: lerp(tab(panels[0]!).width, tab(panels[1]!).width, swap),
    height: 6 * u,
  };
  return { nodes, underlay, hero: { rect: heroRect, radius: 3 * u }, finalHero: tab(panels[1]!), heading: side ? 0 : 90 };
}

function render(ctx: ShotContext<ContinuousTimelineCompareProps>) {
  const palette = getPalette(ctx.props.palette);
  const title = titleBlock(ctx, palette);
  const top = ctx.safe.y + title.height;
  const built = ctx.props.mode === 'compare' ? buildCompare(ctx, palette, top) : buildTimeline(ctx, palette, top);
  const drift = built.heading === 0 ? { x: -48, y: 0 } : { x: 0, y: -48 };
  const stage = continuousStage(ctx, {
    palette,
    background: 'field',
    hero: { rect: built.hero.rect, radius: built.hero.radius, fill: palette.accent },
    underlay: built.underlay,
    drift,
    content: [...title.nodes, ...built.nodes],
    defs: [shadowDef(ctx)],
  });
  return {
    scene: stage.scene,
    heroRect: stage.heroRect,
    handoffOut: stageHandoffOut(ctx, { finalRect: built.finalHero, finalRadius: built.hero.radius, momentum: 0.6, heading: built.heading, palette, drift }),
  };
}

export const continuousTimelineCompareModule: ShotModule<ContinuousTimelineCompareProps> = {
  shotId: 'continuous-timeline-compare',
  render,
  keyMoments: (ctx) => ({ entry: ctx.at(0.2), peak: ctx.at(ctx.props.mode === 'compare' ? 0.55 : 0.6), freeze: ctx.lastFrame }),
};

export const continuousTimelineCompare: LibraryShot<ContinuousTimelineCompareProps> = {
  definition: {
    shotId: 'continuous-timeline-compare',
    version: '1.0.0',
    title: 'Continuous Timeline / Compare / 时间线演进与新旧对照',
    category: 'data',
    narrativeRole: 'response',
    semanticTags: ['response', 'timeline', 'milestones', 'evolution', 'before-after', 'comparison', 'progress-marker', 'roadmap'],
    description:
      'Shows how the system responded over time: either a milestone axis with a carried progress marker traveling and revealing labels, or before/after panels where a carried tab indicator moves to the new approach while old items strike through.',
    propsSchema: {
      type: 'object',
      additionalProperties: false,
      required: ['mode'],
      properties: {
        mode: { type: 'string', enum: ['timeline', 'compare'], default: 'timeline', title: 'Mode' },
        title: { type: 'string', maxLength: 48, default: '', title: 'Title' },
        milestones: {
          type: 'array',
          minItems: 2,
          maxItems: 6,
          title: 'Milestones',
          items: { type: 'object', additionalProperties: false, required: ['label'], properties: { label: { type: 'string', minLength: 1, maxLength: 16, title: 'Label' }, caption: { type: 'string', maxLength: 28, default: '', title: 'Caption' } } },
        },
        before: {
          type: 'object',
          additionalProperties: false,
          required: ['title', 'items'],
          title: 'Before',
          properties: { title: { type: 'string', minLength: 1, maxLength: 20 }, items: { type: 'array', minItems: 1, maxItems: 4, items: { type: 'string', minLength: 1, maxLength: 40 } } },
        },
        after: {
          type: 'object',
          additionalProperties: false,
          required: ['title', 'items'],
          title: 'After',
          properties: { title: { type: 'string', minLength: 1, maxLength: 20 }, items: { type: 'array', minItems: 1, maxItems: 4, items: { type: 'string', minLength: 1, maxLength: 40 } } },
        },
        palette: { ...PALETTE_SCHEMA, default: 'ink' },
      },
    },
    handoffSchema: HANDOFF_SCHEMA as LibraryShot['definition']['handoffSchema'],
    supportedOrientations: ALL_ORIENTATIONS,
    defaultProps: {
      mode: 'timeline',
      title: '从 v0.1 到 v1.0 的演进',
      milestones: [
        { label: 'v0.1', caption: '契约与基线' },
        { label: 'v0.2', caption: '确定性运行时' },
        { label: 'v0.3', caption: '镜头库与质检' },
        { label: 'v1.0', caption: '双平台发布' },
      ],
      before: { title: '旧方案', items: ['手动对齐字幕与音效', '每次导出重新调色', 'PPT 式清屏转场'] },
      after: { title: '新方案', items: ['语义锚点自动对齐', '共享渲染快照', '连续空间接力'] },
      palette: 'ink',
    },
    defaultHandoff: { ...DEFAULT_HANDOFF },
    continuity: {
      resetPolicy: 'continuous',
      acceptsHandoff: true,
      producesHandoff: true,
      notes: 'Incoming marker becomes the progress marker (timeline) or tab indicator (compare); hands it off at the final milestone / new panel.',
    },
    renderHints: { defaultDurationMicros: '6000000', renderer: 'react-svg', motionStyle: 'cinematic', camera: 'pan', palette: ['#111522', '#161C2B', '#5B8CFF'] },
    qualityRequirements: { ...STANDARD_QUALITY },
  },
  module: continuousTimelineCompareModule,
  samples: {
    zh: {},
    en: {
      title: 'From v0.1 to v1.0',
      milestones: [
        { label: 'v0.1', caption: 'Contracts & baseline' },
        { label: 'v0.2', caption: 'Deterministic runtime' },
        { label: 'v0.3', caption: 'Shot library & QC' },
        { label: 'v1.0', caption: 'Dual-platform release' },
      ],
      before: { title: 'Before', items: ['Hand-align captions and SFX', 'Re-grade on every export', 'PPT-style hard resets'] },
      after: { title: 'After', items: ['Semantic anchors align it', 'One shared render snapshot', 'Continuous-space handoffs'] },
    },
    stress: {
      mode: 'compare',
      title: '新旧工作流对照：同一条九十秒发布短片 Workflow',
      before: { title: '传统手工流程 Legacy', items: ['逐条手动对齐字幕、音效与镜头节拍', 'Every export re-renders and re-grades', '转场依赖整屏清空再淡入的模板', '多人协作时覆盖彼此的修改'] },
      after: { title: 'next-nle 流程', items: ['语义锚点驱动字幕与音效自动对齐', 'Preview and export share one snapshot', '持续对象在镜头之间连续接力', '修订号冲突被显式拒绝并提示'] },
    },
  },
};
