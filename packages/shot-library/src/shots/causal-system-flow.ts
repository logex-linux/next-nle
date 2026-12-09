/**
 * causal-system-flow — input state → action → system response → visible result.
 * Cards arrive in sequence; connectors draw with a traveling pulse; a focus
 * ring (the hero, carried from the previous shot) steps to the active card.
 * Landscape: row. Portrait: column. Square: 2×2 clockwise loop (4 steps) or column.
 */
import {
  circleNode,
  clamp,
  continuousStage,
  cubicPath,
  Easing,
  fitText,
  getPalette,
  group,
  HANDOFF_SCHEMA,
  lerp,
  lerpRect,
  mixHex,
  pathNode,
  PALETTE_SCHEMA,
  rectNode,
  bezierPointAtLength,
  stageBackdrop,
  stageHandoffOut,
  type MotionPalette,
  type Point,
  type Rect,
  type SceneNode,
  type ShotContext,
  type ShotModule,
} from '@next-nle/motion-engine';
import { card, checkPath, chip, kineticText, revealLines, shadowDef, typeRamp } from '../design/kit';
import { ALL_ORIENTATIONS, DEFAULT_HANDOFF, STANDARD_QUALITY, type LibraryShot } from '../types';

type StepKind = 'input' | 'action' | 'response' | 'result';
interface Step {
  label: string;
  detail: string;
  kind: StepKind;
}

export interface CausalSystemFlowProps {
  title: string;
  steps: Step[];
  activeStep: number;
  palette: string;
  showIndex: boolean;
}

const KIND_LABEL: Record<StepKind, string> = { input: 'INPUT', action: 'ACTION', response: 'RESPONSE', result: 'RESULT' };

function kindColor(kind: StepKind, p: MotionPalette): string {
  return kind === 'input' ? p.accent2 : kind === 'action' ? p.accent : kind === 'response' ? p.accent2 : p.positive;
}

interface FlowLayout {
  cards: Rect[];
  connectors: Array<[Point, Point, Point, Point]>;
  titleRect: Rect;
  direction: number;
}

function layoutFlow(ctx: ShotContext<CausalSystemFlowProps>, n: number, titleH: number): FlowLayout {
  const u = ctx.u;
  const s = ctx.safe;
  const top = s.y + titleH;
  const avail = { x: s.x, y: top, width: s.width, height: s.y + s.height - top };
  const cards: Rect[] = [];
  const connectors: FlowLayout['connectors'] = [];
  const titleRect = { x: s.x, y: s.y, width: s.width, height: titleH };
  if (ctx.isLandscape) {
    const gap = 56 * u;
    const w = (avail.width - gap * (n - 1)) / n;
    const h = Math.min(avail.height * 0.82, 380 * u);
    const y = avail.y + (avail.height - h) / 2;
    for (let i = 0; i < n; i += 1) cards.push({ x: avail.x + i * (w + gap), y, width: w, height: h });
    for (let i = 0; i < n - 1; i += 1) {
      const a = cards[i]!;
      const b = cards[i + 1]!;
      const p0 = { x: a.x + a.width + 8 * u, y: a.y + a.height / 2 };
      const p3 = { x: b.x - 8 * u, y: b.y + b.height / 2 };
      connectors.push([p0, { x: p0.x + gap * 0.5, y: p0.y }, { x: p3.x - gap * 0.5, y: p3.y }, p3]);
    }
    return { cards, connectors, titleRect, direction: 0 };
  }
  if (ctx.isSquare && n === 4) {
    const gap = 44 * u;
    const w = (avail.width - gap) / 2;
    const h = (avail.height - gap - 12 * u) / 2;
    const pos = [
      [0, 0],
      [1, 0],
      [1, 1],
      [0, 1],
    ];
    for (const [cx, cy] of pos) cards.push({ x: avail.x + cx! * (w + gap), y: avail.y + 12 * u + cy! * (h + gap), width: w, height: h });
    const [c0, c1, c2, c3] = cards as [Rect, Rect, Rect, Rect];
    const r = (a: Point, b: Point): [Point, Point, Point, Point] => [a, { x: lerp(a.x, b.x, 0.5), y: a.y }, { x: lerp(a.x, b.x, 0.5), y: b.y }, b];
    connectors.push(r({ x: c0.x + c0.width + 6 * u, y: c0.y + c0.height / 2 }, { x: c1.x - 6 * u, y: c1.y + c1.height / 2 }));
    const down = { x: c1.x + c1.width / 2, y: c1.y + c1.height + 6 * u };
    const downEnd = { x: c2.x + c2.width / 2, y: c2.y - 6 * u };
    connectors.push([down, { x: down.x, y: lerp(down.y, downEnd.y, 0.5) }, { x: downEnd.x, y: lerp(down.y, downEnd.y, 0.5) }, downEnd]);
    connectors.push(r({ x: c2.x - 6 * u, y: c2.y + c2.height / 2 }, { x: c3.x + c3.width + 6 * u, y: c3.y + c3.height / 2 }));
    return { cards, connectors, titleRect, direction: 90 };
  }
  const gap = (ctx.isPortrait ? 44 : 30) * u;
  const h = Math.min((avail.height - gap * (n - 1)) / n, 300 * u);
  const total = h * n + gap * (n - 1);
  const y0 = avail.y + (avail.height - total) / 2;
  for (let i = 0; i < n; i += 1) cards.push({ x: avail.x, y: y0 + i * (h + gap), width: avail.width, height: h });
  for (let i = 0; i < n - 1; i += 1) {
    const a = cards[i]!;
    const b = cards[i + 1]!;
    const x = a.x + 64 * u;
    const p0 = { x, y: a.y + a.height + 6 * u };
    const p3 = { x, y: b.y - 6 * u };
    connectors.push([p0, { x, y: lerp(p0.y, p3.y, 0.4) }, { x, y: lerp(p0.y, p3.y, 0.6) }, p3]);
  }
  return { cards, connectors, titleRect, direction: 90 };
}

function render(ctx: ShotContext<CausalSystemFlowProps>) {
  const p = ctx.props;
  const u = ctx.u;
  const palette = getPalette(p.palette);
  const backdrop = stageBackdrop(palette);
  const R = typeRamp(ctx);
  const steps = p.steps;
  const n = steps.length;

  const title = p.title
    ? fitText(p.title, { face: 'display', weight: 700, size: R.title * 0.86 }, { maxWidth: ctx.safe.width, maxLines: ctx.isLandscape ? 1 : 2, minSize: R.title * 0.5, balance: true })
    : null;
  const titleH = title ? title.height + 40 * u : 0;
  const L = layoutFlow(ctx, n, titleH);

  // Progression timeline (fractions of the active range).
  const auto = p.activeStep < 0;
  const target = auto ? n - 1 : clamp(p.activeStep, 0, n - 1);
  const t0 = 0.2;
  const t1 = 0.86;
  const slot = (t1 - t0) / Math.max(1, n);
  const stepPos = auto ? clamp((ctx.frame / Math.max(1, ctx.settleFrame) - t0) / slot, 0, n - 1) : target;
  const active = Math.min(target, Math.floor(stepPos + 1e-9));
  const within = auto ? clamp(stepPos - active) : 0;
  const ringT = Easing.inOutCubic(clamp((within - 0.55) / 0.45));
  const ringIndexA = active;
  const ringIndexB = Math.min(target, active + 1);

  const nodes: SceneNode[] = [];
  const underlay: SceneNode[] = [];
  if (title) {
    nodes.push(...kineticText({ block: title, x: ctx.safe.x, y: ctx.safe.y, fill: palette.ink, backdrop, id: 'title', frame: ctx.frame, fps: ctx.fps, start: ctx.at(0.02), stagger: 1, config: { mass: 1, stiffness: 220, damping: 22 }, settleFrame: ctx.settleFrame }).nodes);
  }

  // Connectors with trim and traveling pulse.
  L.connectors.forEach((c, i) => {
    const drawStart = t0 + slot * i + slot * 0.55;
    const dp = auto ? clamp((ctx.frame / Math.max(1, ctx.settleFrame) - drawStart) / (slot * 0.45)) : i < target ? 1 : 0;
    const d = cubicPath(...c);
    underlay.push(pathNode(d, { stroke: palette.stroke, strokeWidth: 2 * u, dash: [2 * u, 8 * u], cap: 'round', opacity: ctx.beat(0.1, 0.25) }));
    if (dp > 0) {
      underlay.push(pathNode(d, { stroke: palette.accent, strokeWidth: 3 * u, cap: 'round', trim: { start: 0, end: Easing.inOutCubic(dp) } }));
      if (dp < 1) {
        const pt = bezierPointAtLength(c[0], c[1], c[2], c[3], Easing.inOutCubic(dp));
        underlay.push(circleNode(pt.x, pt.y, 9 * u, { fill: palette.accent, opacity: 0.25 }), circleNode(pt.x, pt.y, 5 * u, { fill: palette.accent }));
      } else {
        const end = c[3];
        underlay.push(pathNode(`M${end.x - 9 * u} ${end.y - 7 * u}L${end.x} ${end.y}L${end.x - 9 * u} ${end.y + 7 * u}`, { stroke: palette.accent, strokeWidth: 3 * u, cap: 'round', join: 'round', opacity: L.direction === 0 || (ctx.isSquare && i !== 1) ? 1 : 0 }));
      }
    }
  });

  // Cards.
  L.cards.forEach((r, i) => {
    const step = steps[i]!;
    const enter = Easing.emphasized(ctx.beat(0.04 + i * 0.05, 0.2 + i * 0.05));
    const isActive = i === active;
    const done = i < active || (!auto && i < target);
    const emphasis = i === n - 1 && active === n - 1 ? Easing.snappy(clamp(ctx.frame / Math.max(1, ctx.settleFrame) * 1 - (t0 + slot * (n - 1)))) : 0;
    const fill = isActive ? palette.surfaceRaised : palette.surface;
    const textOpacity = isActive || done ? 1 : 0.62;
    const pad = (ctx.isLandscape ? 30 : 26) * u;
    const inner: SceneNode[] = [...card(r, { fill, stroke: isActive ? mixHex(palette.stroke, palette.accent, 0.5) : palette.stroke, radius: 20 * u, u, shadowOpacity: palette.mode === 'dark' ? 0.3 : 0.1 })];
    const kc = kindColor(step.kind, palette);
    const chipSize = R.label * 0.86;
    const chipText = p.showIndex ? `${String(i + 1).padStart(2, '0')} · ${KIND_LABEL[step.kind]}` : KIND_LABEL[step.kind];
    const chipInkColor = palette.mode === 'dark' ? mixHex(kc, '#FFFFFF', 0.35) : mixHex(kc, '#000000', 0.25);
    const chipH = chipSize * 2.1;
    const stacked = !ctx.isLandscape && !(ctx.isSquare && n === 4);
    // Compact row layout when a stacked card is too short for chip + label + detail.
    const compact = stacked && r.height < pad * 2 + chipH + 14 * u + R.heading * 1.2 + (step.detail ? 10 * u + R.caption * 1.58 : 0);
    const checkSpace = done ? 44 * u : 0;
    let chipRect: Rect;
    if (compact) {
      const chipRes = chip({ text: chipText, x: r.x + pad, y: r.y + (r.height - chipH) / 2, size: chipSize, fill: mixHex(fill, kc, 0.16), ink: chipInkColor, id: `kind${i}` });
      inner.push(...chipRes.nodes);
      chipRect = chipRes.rect;
      const textX = chipRes.rect.x + chipRes.rect.width + 22 * u;
      const textW = r.x + r.width - pad - checkSpace - textX;
      const vpad = Math.max(10 * u, Math.min(pad, (r.height - R.heading * 1.2) / 2));
      const label = fitText(step.label, { face: 'display', weight: 700, size: R.heading }, { maxWidth: textW, maxLines: 1, minSize: R.heading * 0.6, maxHeight: r.height - vpad * 2 });
      const detail = step.detail
        ? fitText(step.detail, { face: 'text', weight: 400, size: R.caption }, { maxWidth: textW, maxLines: 1, minSize: R.caption * 0.72 })
        : null;
      // Secondary detail is shown only when the row has room for it (responsive rule).
      const showDetail = detail !== null && !detail.overflow && label.height + 6 * u + detail.height <= r.height - vpad * 2;
      const blockH = label.height + (showDetail ? 6 * u + detail!.height : 0);
      const top = r.y + (r.height - blockH) / 2;
      inner.push(...revealLines({ block: label, x: textX, y: top, fill: palette.ink, backdrop: fill, id: `label${i}`, progress: () => clamp(enter * 1.2 - 0.1), container: r }).nodes);
      if (showDetail) inner.push(...revealLines({ block: detail!, x: textX, y: top + label.height + 6 * u, fill: palette.inkMuted, backdrop: fill, id: `detail${i}`, progress: () => clamp(enter * 1.3 - 0.2), container: r }).nodes);
    } else {
      const chipRes = chip({ text: chipText, x: r.x + pad, y: r.y + pad, size: chipSize, fill: mixHex(fill, kc, 0.16), ink: chipInkColor, id: `kind${i}` });
      inner.push(...chipRes.nodes);
      chipRect = chipRes.rect;
      const labelTop = stacked ? r.y + pad + chipRes.rect.height + 14 * u : chipRes.rect.y + chipRes.rect.height + 22 * u;
      const labelMaxW = r.width - pad * 2 - checkSpace;
      const label = fitText(step.label, { face: 'display', weight: 700, size: R.heading }, { maxWidth: labelMaxW, maxLines: stacked ? 1 : 2, minSize: R.heading * 0.6, balance: true });
      const detailTop = labelTop + label.height + 10 * u;
      const detailMaxH = r.y + r.height - pad - detailTop;
      const detail = step.detail
        ? fitText(step.detail, { face: 'text', weight: 400, size: R.caption }, { maxWidth: r.width - pad * 2, maxLines: stacked ? 2 : 3, minSize: R.caption * 0.72, maxHeight: Math.max(R.caption * 1.58, detailMaxH), balance: true })
        : null;
      inner.push(...revealLines({ block: label, x: r.x + pad, y: labelTop, fill: palette.ink, backdrop: fill, id: `label${i}`, progress: () => clamp(enter * 1.2 - 0.1), container: r }).nodes);
      if (detail && !detail.overflow) inner.push(...revealLines({ block: detail, x: r.x + pad, y: detailTop, fill: palette.inkMuted, backdrop: fill, id: `detail${i}`, progress: (li) => clamp(enter * 1.3 - 0.2 - li * 0.1), container: r }).nodes);
    }
    if (done) {
      const cx = r.x + r.width - pad - 14 * u;
      const cy = compact ? r.y + r.height / 2 : r.y + pad + chipRect.height / 2;
      inner.push(circleNode(cx, cy, 15 * u, { fill: mixHex(fill, palette.positive, 0.2) }), pathNode(checkPath(cx, cy, 16 * u), { stroke: palette.positive, strokeWidth: 3 * u, cap: 'round', join: 'round' }));
    }
    const scale = 1 + 0.03 * emphasis;
    nodes.push(group([group(inner, { opacity: textOpacity })], { opacity: enter, transform: { y: (1 - enter) * 36 * u, scale, originX: r.x + r.width / 2, originY: r.y + r.height / 2 } }));
  });

  // Hero: focus ring stepping across cards.
  const inflate = (r: Rect, d: number): Rect => ({ x: r.x - d, y: r.y - d, width: r.width + d * 2, height: r.height + d * 2 });
  const ringA = inflate(L.cards[ringIndexA]!, 10 * u);
  const ringB = inflate(L.cards[ringIndexB]!, 10 * u);
  const heroRect = lerpRect(ringA, ringB, ringT);
  const finalRing = inflate(L.cards[target]!, 10 * u);
  const stage = continuousStage(ctx, {
    palette,
    background: 'field',
    hero: { rect: heroRect, radius: 28 * u, fill: palette.accent, fillOpacity: 0.06, stroke: palette.accent, strokeWidth: 2.5 * u },
    underlay,
    drift: L.direction === 0 ? { x: -40, y: 0 } : { x: 0, y: -40 },
    content: nodes,
    defs: [shadowDef(ctx)],
  });
  return {
    scene: stage.scene,
    heroRect: stage.heroRect,
    handoffOut: stageHandoffOut(ctx, {
      finalRect: finalRing,
      finalRadius: 28 * u,
      momentum: 0.55,
      heading: L.direction,
      palette,
      label: steps[target]?.label,
      drift: L.direction === 0 ? { x: -40, y: 0 } : { x: 0, y: -40 },
      fillOpacity: 0.06,
      strokeWidth: 2.5 * u,
    }),
  };
}

export const causalSystemFlowModule: ShotModule<CausalSystemFlowProps> = {
  shotId: 'causal-system-flow',
  render,
  keyMoments: (ctx) => ({ entry: ctx.at(0.2), peak: ctx.at(0.2 + 0.66 * ((ctx.props.steps.length - 1.5) / ctx.props.steps.length)), freeze: ctx.lastFrame }),
};

const DEFAULT_STEPS: Step[] = [
  { label: '输入状态', detail: '原始素材与文字脚本进入项目', kind: 'input' },
  { label: '执行动作', detail: 'Agent 下发一条 EditorCommand', kind: 'action' },
  { label: '系统反应', detail: '内核校验修订号并原子提交', kind: 'response' },
  { label: '可见结果', detail: '时间线与预览在同一帧刷新', kind: 'result' },
];

export const causalSystemFlow: LibraryShot<CausalSystemFlowProps> = {
  definition: {
    shotId: 'causal-system-flow',
    version: '1.0.0',
    title: 'Causal System Flow / 因果机制流',
    category: 'abstract',
    narrativeRole: 'action',
    semanticTags: ['action', 'causal-chain', 'system-diagram', 'process', 'step-highlight', 'connector', 'input-action-response-result', 'explainer'],
    description:
      'Explains a mechanism as input state → action → system response → visible result: cards arrive in sequence, connectors draw with a traveling pulse, and a carried focus ring steps to the active card before resting on the result.',
    propsSchema: {
      type: 'object',
      additionalProperties: false,
      required: ['steps'],
      properties: {
        title: { type: 'string', maxLength: 48, default: '', title: 'Title' },
        steps: {
          type: 'array',
          minItems: 3,
          maxItems: 5,
          title: 'Steps',
          items: {
            type: 'object',
            additionalProperties: false,
            required: ['label', 'kind'],
            properties: {
              label: { type: 'string', minLength: 1, maxLength: 18, title: 'Label' },
              detail: { type: 'string', maxLength: 40, default: '', title: 'Detail' },
              kind: { type: 'string', enum: ['input', 'action', 'response', 'result'], title: 'Kind' },
            },
          },
        },
        activeStep: { type: 'integer', minimum: -1, maximum: 4, default: -1, title: 'Active step', description: '-1 auto-advances to the last step' },
        palette: { ...PALETTE_SCHEMA, default: 'ink' },
        showIndex: { type: 'boolean', default: true, title: 'Show step index' },
      },
    },
    handoffSchema: HANDOFF_SCHEMA as LibraryShot['definition']['handoffSchema'],
    supportedOrientations: ALL_ORIENTATIONS,
    defaultProps: { title: '一条剪辑命令的因果链', steps: DEFAULT_STEPS, activeStep: -1, palette: 'ink', showIndex: true },
    defaultHandoff: { ...DEFAULT_HANDOFF },
    continuity: {
      resetPolicy: 'continuous',
      acceptsHandoff: true,
      producesHandoff: true,
      notes: 'Incoming focus marker becomes the focus ring on step 1 and steps along the chain; hands off the ring around the result card, heading along the flow.',
    },
    renderHints: { defaultDurationMicros: '6000000', renderer: 'react-svg', motionStyle: 'spring', camera: 'static', palette: ['#111522', '#1D2537', '#5B8CFF', '#43D69B'] },
    qualityRequirements: { ...STANDARD_QUALITY },
  },
  module: causalSystemFlowModule,
  samples: {
    zh: {},
    en: {
      title: 'Cause and effect of one edit command',
      steps: [
        { label: 'Input state', detail: 'Footage and script enter the project', kind: 'input' },
        { label: 'Action', detail: 'An agent sends one EditorCommand', kind: 'action' },
        { label: 'Response', detail: 'Core checks revision, commits atomically', kind: 'response' },
        { label: 'Result', detail: 'Timeline and preview refresh together', kind: 'result' },
      ],
    },
    stress: {
      title: '五步因果链：从语音转写到自动音效对齐的完整机制说明',
      steps: [
        { label: '语音转写与语义锚点', detail: '逐字稿生成词级时间戳并标注语义节拍', kind: 'input' },
        { label: 'Agent 规划剪辑', detail: 'Plan cuts, B-roll and MG shots per beat', kind: 'action' },
        { label: '事务原子提交', detail: 'transaction.apply 全部成功或全部回滚', kind: 'response' },
        { label: '音效自动绑定', detail: 'Cue-to-SFX links follow anchors', kind: 'response' },
        { label: '可见结果', detail: '预览、导出与质检使用同一渲染快照', kind: 'result' },
      ],
    },
  },
};
