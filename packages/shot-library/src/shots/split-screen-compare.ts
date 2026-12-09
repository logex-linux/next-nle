/**
 * split-screen-compare — 分屏对比 (action).
 * One continuous stage splits into two panes: the seam draws in from the carried
 * focus, the left pane proves the "before" state (struck-through items), the right
 * pane lands the "after" state (checked items), and a carried indicator travels
 * across the seam so the eye tracks one object instead of resetting.
 */
import {
  clamp,
  continuousStage,
  Easing,
  fitText,
  getPalette,
  group,
  HANDOFF_SCHEMA,
  lerp,
  PALETTE_SCHEMA,
  rectNode,
  stageBackdrop,
  stageHandoffOut,
  type Rect,
  type SceneNode,
  type ShotContext,
  type ShotModule,
} from '@next-nle/motion-engine';
import { card, checkPath, chip, crossPath, eyebrow, kineticText, revealLines, shadowDef, typeRamp } from '../design/kit';
import { ALL_ORIENTATIONS, DEFAULT_HANDOFF, STANDARD_QUALITY, type LibraryShot } from '../types';

export interface SplitScreenCompareProps {
  title: string;
  beforeLabel: string;
  afterLabel: string;
  before: string[];
  after: string[];
  palette: string;
}

const MAX_ROWS = 4;

/** Pane geometry: side-by-side on landscape, stacked on portrait with the "after" pane on top. */
function panes(ctx: ShotContext<SplitScreenCompareProps>, top: number, height: number): { before: Rect; after: Rect; seam: { x1: number; y1: number; x2: number; y2: number } } {
  const u = ctx.u;
  const s = ctx.safe;
  const gap = 26 * u;
  if (ctx.isPortrait) {
    const each = (height - gap) / 2;
    return {
      before: { x: s.x, y: top, width: s.width, height: each },
      after: { x: s.x, y: top + each + gap, width: s.width, height: each },
      seam: { x1: s.x, y1: top + each + gap / 2, x2: s.x + s.width, y2: top + each + gap / 2 },
    };
  }
  const each = (s.width - gap) / 2;
  return {
    before: { x: s.x, y: top, width: each, height },
    after: { x: s.x + each + gap, y: top, width: each, height },
    seam: { x1: s.x + each + gap / 2, y1: top, x2: s.x + each + gap / 2, y2: top + height },
  };
}

function render(ctx: ShotContext<SplitScreenCompareProps>) {
  const p = ctx.props;
  const u = ctx.u;
  const R = typeRamp(ctx);
  const palette = getPalette(p.palette);
  const backdrop = stageBackdrop(palette);
  const s = ctx.safe;
  const nodes: SceneNode[] = [];

  const title = p.title
    ? fitText(p.title, { face: 'display', weight: 700, size: R.title * 0.8 }, { maxWidth: s.width, maxLines: ctx.isPortrait ? 2 : 1, minSize: R.title * 0.46, balance: true })
    : null;
  const titleGap = 28 * u;
  const titleH = title ? title.height + titleGap : 0;


  const seamDraw = Easing.inOutCubic(ctx.beat(0.06, 0.3));
  const rows = Math.min(MAX_ROWS, Math.max(p.before.length, p.after.length));
  // Cards are sized to their content and centered in the stage: a fixed tall pane left
  // dead bands inside the cards, which read as unfinished layout rather than spacing.
  const labelH = (ctx.isPortrait ? 46 : 56) * u;
  const bottomPad = 22 * u;
  const gap = 26 * u;
  const stack = ctx.isPortrait ? 2 : 1;
  const room = s.height - titleH - (stack - 1) * gap;
  // Each pane is sized to its own rows; portrait stacks two panes, so the budget is halved
  // there — sizing both to one pane's content overflowed the cards in 9:16.
  const rowH = Math.max(56 * u, Math.min((ctx.isPortrait ? 84 : 96) * u, (room / stack - labelH - bottomPad) / Math.max(1, rows)));
  const paneH = labelH + rows * rowH + bottomPad;
  // Title and panes are one composition: centering them separately detached the title.
  const top = s.y + (s.height - (titleH + stack * paneH + (stack - 1) * gap)) / 2;
  const { before, after, seam } = panes(ctx, top + titleH, stack * paneH + (stack - 1) * gap);
  if (title) {
    nodes.push(...kineticText({ block: title, x: s.x, y: top, width: s.width, align: 'start', fill: palette.ink, backdrop, id: 'title', frame: ctx.frame, fps: ctx.fps, start: ctx.at(0.02), stagger: 1, config: { mass: 1, stiffness: 220, damping: 22 }, settleFrame: ctx.settleFrame }).nodes);
  }

  const paneCard = (r: Rect, fill: string, stroke: string) => card(r, { fill, stroke, radius: 16 * u, u, shadow: true, shadowOpacity: 0.24 });
  nodes.push(...paneCard(before, palette.surface, palette.stroke));
  nodes.push(...paneCard(after, palette.surfaceRaised, palette.accent));

  // Seam: a hairline that draws from the carried focus downward.
  const seamLen = Math.hypot(seam.x2 - seam.x1, seam.y2 - seam.y1);
  nodes.push(
    rectNode(
      { x: seam.x1 - 0.75 * u, y: seam.y1, width: 1.5 * u, height: seamLen * seamDraw },
      { fill: palette.stroke },
    ),
  );

  const label = (text: string, x: number, y: number, accent: boolean, id: string) =>
    eyebrow(ctx, { text, x, y, maxWidth: before.width - 40 * u, size: R.label, color: accent ? palette.accent : palette.inkMuted, tick: accent ? palette.accent : palette.stroke, backdrop, id, progress: ctx.beat(0.16, 0.34) }).nodes;

  const padX = 22 * u;
  nodes.push(...label(p.beforeLabel, before.x + padX, before.y + 20 * u, false, 'lb-before'));
  nodes.push(...label(p.afterLabel, after.x + padX, after.y + 20 * u, true, 'lb-after'));

  const rowTop = (pane: Rect, i: number) => pane.y + labelH + i * rowH;
  /** Each row's text is centered in its slot, so the list reads as a deliberate column. */
  const rowY = (pane: Rect, i: number, blockHeight: number) => rowTop(pane, i) + (rowH - blockHeight) / 2;

  p.before.slice(0, MAX_ROWS).forEach((item, i) => {
    const reveal = ctx.beat(0.2 + i * 0.05, 0.4 + i * 0.05);
    const style = { face: 'text' as const, weight: 500 as const, size: R.body * (ctx.isPortrait ? 1.0 : 1.1) };
    const block = fitText(item, style, { maxWidth: before.width - padX * 2 - 34 * u, maxLines: 2, minSize: R.body * 0.7 });
    const y = rowY(before, i, block.height);
    nodes.push(...revealLines({ block, x: before.x + padX + 32 * u, y, width: before.width - padX * 2 - 34 * u, fill: palette.inkMuted, backdrop: palette.surface, id: `b${i}`, progress: () => reveal }).nodes);
    // Struck through once the "after" pane has landed: the change is legible, not implied.
    const strike = ctx.beat(0.56 + i * 0.04, 0.74 + i * 0.04, Easing.outCubic);
    if (strike > 0) {
      nodes.push(rectNode({ x: before.x + padX + 32 * u - 2 * u, y: y + block.lineHeightPx * 0.5, width: (block.width + 10 * u) * strike, height: Math.max(2, 2.2 * u) }, { rx: 1.1 * u, fill: palette.negative, opacity: 0.78 }));
    }
    nodes.push(group([pathNodeCross(before.x + padX + 12 * u, y + block.lineHeightPx * 0.46, 7 * u, palette.negative)], { opacity: clamp(reveal * 1.4) }));
  });

  p.after.slice(0, MAX_ROWS).forEach((item, i) => {
    const reveal = ctx.beat(0.4 + i * 0.05, 0.6 + i * 0.05);
    const style = { face: 'text' as const, weight: 600 as const, size: R.body * (ctx.isPortrait ? 1.0 : 1.1) };
    const block = fitText(item, style, { maxWidth: after.width - padX * 2 - 34 * u, maxLines: 2, minSize: R.body * 0.7 });
    const y = rowY(after, i, block.height);
    nodes.push(...revealLines({ block, x: after.x + padX + 32 * u, y, width: after.width - padX * 2 - 34 * u, fill: palette.ink, backdrop: palette.surfaceRaised, id: `a${i}`, progress: () => reveal }).nodes);
    const pop = Easing.outBack(ctx.beat(0.42 + i * 0.05, 0.56 + i * 0.05));
    if (pop > 0) {
      const cx = after.x + padX + 12 * u;
      const cy = y + block.lineHeightPx * 0.46;
      nodes.push(group([rectNode({ x: cx - 9 * u, y: cy - 9 * u, width: 18 * u, height: 18 * u }, { rx: 9 * u, fill: palette.accent }), pathNodeRaw(checkPath(cx, cy, 6 * u), palette.accentInk)], { transform: { scale: lerp(0.4, 1, pop), originX: cx, originY: cy }, opacity: clamp(pop * 1.6) }));
    }
  });

  // Carried indicator: travels from the before pane's centre to the after pane's, across the seam.
  const fromC = { x: before.x + before.width / 2, y: before.y + before.height * 0.5 };
  const toC = { x: after.x + after.width / 2, y: after.y + after.height * 0.5 };
  const travel = Easing.inOutCubic(clamp(ctx.beat(0.26, 0.7)));
  const indW = 64 * u;
  const indH = 12 * u;
  const heroRect: Rect = {
    x: lerp(fromC.x, toC.x, travel) - indW / 2,
    y: lerp(fromC.y, toC.y, travel) - indH / 2,
    width: indW,
    height: indH,
  };
  const finalRect: Rect = { x: toC.x - indW / 2, y: toC.y - indH / 2, width: indW, height: indH };

  const stage = continuousStage(ctx, {
    palette,
    background: 'field',
    hero: { rect: heroRect, radius: indH / 2, fill: palette.accent },
    carryTarget: finalRect,
    drift: { x: 12, y: -8 },
    content: nodes,
    defs: [shadowDef(ctx)],
    glow: { x: toC.x / ctx.width, y: toC.y / ctx.height, strength: 0.9 },
  });
  return {
    scene: stage.scene,
    heroRect: stage.heroRect,
    handoffOut: stageHandoffOut(ctx, {
      finalRect,
      finalRadius: indH / 2,
      momentum: 0.55,
      heading: ctx.isPortrait ? 90 : 0,
      palette,
      drift: { x: 12, y: -8 },
      glow: { x: toC.x / ctx.width, y: toC.y / ctx.height, strength: 0.9 },
    }),
  };
}

function pathNodeRaw(d: string, stroke: string): SceneNode {
  return { kind: 'path', d, stroke, strokeWidth: 2.2, cap: 'round', join: 'round' } as SceneNode;
}

function pathNodeCross(cx: number, cy: number, s: number, stroke: string): SceneNode {
  return { kind: 'path', d: crossPath(cx, cy, s), stroke, strokeWidth: 1.6, cap: 'round' } as SceneNode;
}

export const splitScreenCompareModule: ShotModule<SplitScreenCompareProps> = {
  shotId: 'split-screen-compare',
  render,
  keyMoments: (ctx) => ({ entry: ctx.at(0.22), peak: ctx.at(0.52), freeze: ctx.lastFrame }),
};

export const splitScreenCompare: LibraryShot<SplitScreenCompareProps> = {
  definition: {
    shotId: 'split-screen-compare',
    version: '1.0.0',
    title: 'Split-Screen Compare / 分屏对比',
    category: 'data',
    narrativeRole: 'action',
    semanticTags: ['comparison', 'before-after', 'split-screen', 'proof', 'workflow', 'paired-panes'],
    description:
      'Two panes on one continuous stage: the prior state is struck through while the new state checks in, and a carried indicator crosses the seam so the eye tracks one object instead of a hard cut.',
    propsSchema: {
      type: 'object',
      additionalProperties: false,
      required: ['before', 'after'],
      properties: {
        title: { type: 'string', maxLength: 40, default: '', title: 'Title' },
        beforeLabel: { type: 'string', minLength: 1, maxLength: 20, title: 'Left label' },
        afterLabel: { type: 'string', minLength: 1, maxLength: 20, title: 'Right label' },
        before: { type: 'array', minItems: 1, maxItems: MAX_ROWS, items: { type: 'string', minLength: 1, maxLength: 34 }, title: 'Before items' },
        after: { type: 'array', minItems: 1, maxItems: MAX_ROWS, items: { type: 'string', minLength: 1, maxLength: 34 }, title: 'After items' },
        palette: { ...PALETTE_SCHEMA, default: 'ink' },
      },
    },
    handoffSchema: HANDOFF_SCHEMA as LibraryShot['definition']['handoffSchema'],
    supportedOrientations: ALL_ORIENTATIONS,
    defaultProps: {
      title: '手工粗剪 vs 确定性工作流',
      beforeLabel: 'BEFORE · 手工',
      afterLabel: 'AFTER · next-nle',
      before: ['时间线靠记忆对齐', '修改无法复现', '交接靠导出文件'],
      after: ['命令式编辑，随时回放', '每帧可审计', '工程文件即事实来源'],
      palette: 'ink',
    },
    defaultHandoff: { ...DEFAULT_HANDOFF, focusX: 0.28, momentum: 0.5 },
    continuity: {
      resetPolicy: 'continuous',
      acceptsHandoff: true,
      producesHandoff: true,
      notes: 'The indicator arrives as the incoming focus and settles in the right pane; the stage drift carries through.',
    },
    renderHints: { defaultDurationMicros: '4600000', renderer: 'react-svg', motionStyle: 'spring', camera: 'pan', palette: ['#111522', '#F3F5FA', '#5B8CFF'] },
    qualityRequirements: { ...STANDARD_QUALITY },
  },
  module: splitScreenCompareModule,
  samples: {
    zh: {},
    en: {
      title: 'Manual cut vs deterministic workflow',
      beforeLabel: 'BEFORE · MANUAL',
      afterLabel: 'AFTER · NEXT-NLE',
      before: ['Timing by memory', 'Edits not reproducible', 'Handoff by file export'],
      after: ['Command-based edits', 'Every frame auditable', 'Project file is the truth'],
    },
    stress: {
      title: '跨平台交付前的最后一道人工质检与自动化质量门禁对比',
      before: ['依赖人工逐帧检查，遗漏率高且无法回溯', '导出参数散落在多人文档中，版本经常不一致', '返工只能重剪，无法定位到具体镜头'],
      after: ['确定性渲染逐帧比对，任何偏差都可定位到帧', '导出配置随工程走，团队始终使用同一份', '质量门禁失败即阻断，并给出可执行的修正'],
    },
  },
};
