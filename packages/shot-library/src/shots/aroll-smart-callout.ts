/**
 * aroll-smart-callout — spotlight + stroke annotation over live-action A-roll (callout).
 * Transparent background. The subject box (normalized, e.g. from a semantic
 * anchor) gets a carried focus ring and corner brackets; the label card is
 * placed automatically in the largest free region of the safe area so it never
 * covers the subject, and its accent is sampled from the footage plate colors.
 */
import {
  circleNode,
  clamp,
  continuousStage,
  contrastRatio,
  ensureContrast,
  Easing,
  fitText,
  getPalette,
  group,
  HANDOFF_SCHEMA,
  interpolateTracking,
  intersectRect,
  lerp,
  pathNode,
  PALETTE_SCHEMA,
  pickPlateAccent,
  plateLuminance,
  compositeHex,
  rectNode,
  settledSpring,
  stageHandoffOut,
  type Rect,
  type SceneNode,
  type ShotContext,
  type ShotModule,
  type TrackingSample,
} from '@next-nle/motion-engine';
import { revealLines, shadowDef, typeRamp, eyebrow } from '../design/kit';
import { ADAPTIVE_SCHEMA, ALL_ORIENTATIONS, DEFAULT_HANDOFF, DEPTH_LAYER_SCHEMA, PER_CANVAS_LAYOUT_SCHEMA, PLATE_COLORS_SCHEMA, RECT_SCHEMA, STANDARD_QUALITY, TRACKING_SCHEMA, type LibraryShot, type PerCanvasLayout } from '../types';

type Placement = 'auto' | 'left' | 'right' | 'top' | 'bottom';

/** Bounded avoidance props derived from approved anchors (never authored by hand). */
export interface AdaptiveCalloutProps {
  avoidRect: { x: number; y: number; width: number; height: number };
  anchorIds: string[];
  inputHash: string;
}

export interface CalloutTracking {
  clipStartMicros: string;
  samples: TrackingSample[];
  fallback?: 'static' | 'hold';
}

export interface ArollSmartCalloutProps {
  eyebrow: string;
  label: string;
  detail: string;
  target: { x: number; y: number; width: number; height: number };
  shape: 'spotlight' | 'ring' | 'bracket';
  plateColors: string[];
  placement: Placement;
  palette: string;
  /** Optional; absent keeps the shot's own free-space placement byte for byte. */
  adaptive?: AdaptiveCalloutProps;
  depthLayer?: 'above_subject' | 'behind_subject';
  tracking?: CalloutTracking;
  /** Per-canvas layout (M4 Sprint 2B); prefers this over `target`/`tracking` for the active canvas. */
  canvasLayout?: PerCanvasLayout;
}

/**
 * Card scrim + rim, deliberately independent of `props.palette`: the callout card sits
 * on live-action footage, so it carries its own high-contrast dark translucent backing
 * (≈ rgba(10, 14, 24, 0.84)) and a visible rim to stay readable over bright plates no
 * matter which MG palette surrounds it.
 */
const CARD_SCRIM = '#0A0E18';
const CARD_SCRIM_BEHIND = '#07090D';
/** Scrim alpha; text contrast is QC'd against the composite of scrim over the plate. */
const CARD_SCRIM_ALPHA = 0.84;
const CARD_RIM = '#FFFFFF';
const CARD_RIM_ALPHA = 0.32;
const CARD_RIM_ALPHA_BEHIND = 0.46;

function resolveTracking(
  tracking: CalloutTracking | undefined,
  micros: string,
  fallbackRect: Rect,
): { bbox: Rect; source: 'tracking' | 'static' } {
  if (!tracking) return { bbox: fallbackRect, source: 'static' };
  try {
    const result = interpolateTracking(tracking.samples, micros);
    const fallback = tracking.fallback ?? 'static';
    if (result) {
      if (!result.lowConfidence || fallback === 'hold') return { bbox: result.bbox, source: 'tracking' };
      return { bbox: fallbackRect, source: 'static' };
    }
    if (fallback === 'hold') {
      const local = BigInt(micros);
      let nearest: TrackingSample | null = null;
      let nearestTime: bigint | null = null;
      for (const sample of tracking.samples) {
        const time = BigInt(sample.micros);
        if (time <= local && (nearestTime === null || time > nearestTime)) {
          nearest = sample;
          nearestTime = time;
        }
      }
      if (nearest) return { bbox: nearest.bbox, source: 'tracking' };
    }
    return { bbox: fallbackRect, source: 'static' };
  } catch {
    return { bbox: fallbackRect, source: 'static' };
  }
}

function localMicros(ctx: ShotContext<unknown>): string {
  return ((BigInt(ctx.frame) * 1_000_000n * BigInt(ctx.fpsRational.denominator)) / BigInt(ctx.fpsRational.numerator)).toString();
}
const CARD_INK = '#F5F7FA';
const CARD_MUTED = '#B9C0CC';

export interface CalloutLayout {
  target: Rect;
  side: Exclude<Placement, 'auto'>;
  card: Rect;
  anchor: { x: number; y: number };
  elbow: { x: number; y: number };
  cardEdge: { x: number; y: number };
}

/**
 * Deterministic free-space placement: among the four regions around the subject
 * (inside the safe area) pick the largest one whose card — re-measured at that
 * region's width — fits; otherwise fall back to the largest region (QC will flag
 * any resulting occlusion).
 */
export function placeCallout(
  safe: Rect,
  target: Rect,
  size: { preferredWidth: number; minWidth: number; measure: (width: number) => number },
  gap: number,
  preferred: Placement,
): CalloutLayout {
  const regions: Record<Exclude<Placement, 'auto'>, Rect> = {
    left: { x: safe.x, y: safe.y, width: target.x - gap - safe.x, height: safe.height },
    right: { x: target.x + target.width + gap, y: safe.y, width: safe.x + safe.width - (target.x + target.width + gap), height: safe.height },
    top: { x: safe.x, y: safe.y, width: safe.width, height: target.y - gap - safe.y },
    bottom: { x: safe.x, y: target.y + target.height + gap, width: safe.width, height: safe.y + safe.height - (target.y + target.height + gap) },
  };
  const order: Array<Exclude<Placement, 'auto'>> = ['right', 'left', 'bottom', 'top'];
  const area = (s: Exclude<Placement, 'auto'>) => Math.max(0, regions[s].width) * Math.max(0, regions[s].height);
  const trial = (s: Exclude<Placement, 'auto'>) => {
    const w = Math.min(size.preferredWidth, regions[s].width);
    if (w < size.minWidth) return null;
    const h = size.measure(w);
    return h <= regions[s].height ? { w, h } : null;
  };
  let side: Exclude<Placement, 'auto'>;
  if (preferred !== 'auto' && trial(preferred)) side = preferred;
  else {
    const fitting = order.filter((s) => trial(s)).sort((a, b) => area(b) - area(a));
    side = fitting[0] ?? [...order].sort((a, b) => area(b) - area(a))[0]!;
  }
  const reg = regions[side];
  const w = Math.max(size.minWidth, Math.min(size.preferredWidth, reg.width));
  const h = size.measure(w);
  const cy = target.y + target.height / 2;
  const cx = target.x + target.width / 2;
  let card: Rect;
  if (side === 'left' || side === 'right') {
    const y = clamp(cy - h / 2, safe.y, safe.y + safe.height - h);
    const slack = Math.max(0, reg.width - w);
    const x = side === 'right' ? reg.x + Math.min(gap * 0.6, slack) : reg.x + reg.width - w - Math.min(gap * 0.6, slack);
    card = { x, y, width: w, height: h };
  } else {
    const x = clamp(cx - w / 2, safe.x, safe.x + safe.width - w);
    const slack = Math.max(0, reg.height - h);
    const y = side === 'bottom' ? reg.y + Math.min(gap * 0.4, slack) : reg.y + reg.height - h - Math.min(gap * 0.4, slack);
    card = { x, y, width: w, height: h };
  }
  const anchor =
    side === 'right' ? { x: target.x + target.width, y: clamp(card.y + 40, target.y + 12, target.y + target.height - 12) }
      : side === 'left' ? { x: target.x, y: clamp(card.y + 40, target.y + 12, target.y + target.height - 12) }
        : side === 'bottom' ? { x: clamp(card.x + card.width / 2, target.x + 12, target.x + target.width - 12), y: target.y + target.height }
          : { x: clamp(card.x + card.width / 2, target.x + 12, target.x + target.width - 12), y: target.y };
  const cardEdge =
    side === 'right' ? { x: card.x, y: card.y + 40 } : side === 'left' ? { x: card.x + card.width, y: card.y + 40 } : side === 'bottom' ? { x: card.x + card.width / 2, y: card.y } : { x: card.x + card.width / 2, y: card.y + card.height };
  const elbow = side === 'left' || side === 'right' ? { x: lerp(anchor.x, cardEdge.x, 0.45), y: anchor.y } : { x: anchor.x, y: lerp(anchor.y, cardEdge.y, 0.45) };
  return { target, side, card, anchor, elbow, cardEdge };
}

function bracketPath(r: Rect, len: number): string {
  const { x, y, width: w, height: h } = r;
  return (
    `M${x} ${y + len}V${y}H${x + len}` +
    `M${x + w - len} ${y}H${x + w}V${y + len}` +
    `M${x + w} ${y + h - len}V${y + h}H${x + w - len}` +
    `M${x + len} ${y + h}H${x}V${y + h - len}`
  );
}

function render(ctx: ShotContext<ArollSmartCalloutProps>) {
  const p = ctx.props;
  const u = ctx.u;
  const R = typeRamp(ctx);
  const palette = getPalette(p.palette);
  const plateLum = plateLuminance(p.plateColors);
  const lightest = p.plateColors.reduce((best, c) => (plateLuminance([c]) > plateLuminance([best]) ? c : best), p.plateColors[0] ?? '#808080');
  const accentRaw = pickPlateAccent(p.plateColors, palette.accent);
  const avgPlate = plateLum > 0.35 ? '#C8C8C8' : '#303030';
  const accent = ensureContrast(accentRaw, avgPlate, 3);
  const behind = p.depthLayer === 'behind_subject';
  const cardBg = behind ? CARD_SCRIM_BEHIND : CARD_SCRIM;
  // Per-canvas layout first: the active canvas' own subject box and tracking win over the
  // flat props, so 16:9 and 9:16 variants never share one layout. Absent keeps legacy bytes.
  const canvasLayout = p.canvasLayout?.[ctx.orientation];
  const layoutTracking = canvasLayout?.tracking ?? p.tracking;
  const baseTarget = canvasLayout?.target ?? p.target;
  let targetBox: Rect = baseTarget;
  if (layoutTracking) {
    const resolved = resolveTracking(layoutTracking, localMicros(ctx), baseTarget);
    if (resolved.source !== 'static') targetBox = resolved.bbox;
  }
  const target: Rect = { x: targetBox.x * ctx.width, y: targetBox.y * ctx.height, width: targetBox.width * ctx.width, height: targetBox.height * ctx.height };

  const pad = 26 * u;
  const blocks = (cardW: number) => {
    const textW = cardW - pad * 2;
    const narrow = cardW < 400 * u;
    const eyebrowH = p.eyebrow ? eyebrow(ctx, { text: p.eyebrow, x: 0, y: 0, maxWidth: textW, size: R.label, color: CARD_MUTED, tick: palette.accent, backdrop: cardBg, id: 'probe', maxLines: narrow ? 3 : 1 }).height + 14 * u : 0;
    const labelBlock = fitText(p.label, { face: 'display', weight: 700, size: R.heading }, { maxWidth: textW, maxLines: narrow ? 3 : 2, minSize: R.heading * 0.62, balance: true });
    const detailBlock = p.detail ? fitText(p.detail, { face: 'text', weight: 400, size: R.caption }, { maxWidth: textW, maxLines: narrow ? 5 : 3, minSize: R.caption * 0.72, balance: true }) : null;
    const height = pad * 2 + eyebrowH + labelBlock.height + (detailBlock ? 12 * u + detailBlock.height : 0);
    return { textW, labelBlock, detailBlock, height, eyebrowH, narrow };
  };
  const preferredWidth = Math.min(ctx.isLandscape ? 540 * u : 620 * u, ctx.safe.width * (ctx.isLandscape ? 0.36 : 0.9));
  // Approved-subject avoidance (M3): when bounded `adaptive` props are present the
  // card is placed only inside the derived avoid rectangle intersected with the
  // canvas safe area, so the approved subject can never be covered. Without the
  // props the placement is exactly the shot's own free-space placement.
  const adaptive = p.adaptive;
  const avoidPx: Rect | null = adaptive
    ? { x: adaptive.avoidRect.x * ctx.width, y: adaptive.avoidRect.y * ctx.height, width: adaptive.avoidRect.width * ctx.width, height: adaptive.avoidRect.height * ctx.height }
    : null;
  const adaptiveRegion = avoidPx ? intersectRect(ctx.safe, avoidPx) : null;
  const placeSafe: Rect = adaptiveRegion && adaptiveRegion.width > 0 && adaptiveRegion.height > 0 ? adaptiveRegion : ctx.safe;
  const L = placeCallout(placeSafe, target, { preferredWidth: Math.min(preferredWidth, placeSafe.width), minWidth: Math.min(230 * u, placeSafe.width), measure: (w) => blocks(w).height }, 40 * u, p.placement);
  if (placeSafe !== ctx.safe) {
    const w = Math.max(1, Math.min(L.card.width, placeSafe.width));
    const h = Math.max(1, Math.min(L.card.height, placeSafe.height));
    const x = Math.min(Math.max(L.card.x, placeSafe.x), placeSafe.x + placeSafe.width - w);
    const y = Math.min(Math.max(L.card.y, placeSafe.y), placeSafe.y + placeSafe.height - h);
    L.card = { x, y, width: w, height: h };
    L.cardEdge =
      L.side === 'right' ? { x: L.card.x, y: L.card.y + 40 }
        : L.side === 'left' ? { x: L.card.x + L.card.width, y: L.card.y + 40 }
          : L.side === 'bottom' ? { x: L.card.x + L.card.width / 2, y: L.card.y }
            : { x: L.card.x + L.card.width / 2, y: L.card.y + L.card.height };
  }
  const { textW, labelBlock, detailBlock, eyebrowH, narrow } = blocks(L.card.width);
  const cardBackdrop = compositeHex(cardBg, lightest, CARD_SCRIM_ALPHA);

  const nodes: SceneNode[] = [];
  // Subject box for occlusion QC (invisible).
  nodes.push(rectNode(target, { fill: 'none', qc: { id: 'subject', role: 'subject', critical: false, box: target } }));
  // Spotlight dim outside the subject.
  if (p.shape === 'spotlight') {
    const dim = Easing.outCubic(ctx.beat(0, 0.25)) * 0.42;
    // The dim stays exactly as intentional as before (same beat, same 0.42 opacity,
    // same subject ROI). Only its outer rectangle changes: it is drawn inside the
    // declared safe area instead of across the whole canvas.
    const s = ctx.safe;
    // Actor cutout keeps the exact subject box; it is clipped to the dim's own
    // extent so the compound path can never paint outside the safe area.
    const hx = Math.max(target.x, s.x);
    const hy = Math.max(target.y, s.y);
    const hw = Math.min(target.x + target.width, s.x + s.width) - hx;
    const hh = Math.min(target.y + target.height, s.y + s.height) - hy;
    if (hw > 0 && hh > 0) {
      const r = Math.max(0, Math.min(18 * u, hw / 2, hh / 2));
      // Counter-clockwise hole against the clockwise outer rectangle, so the cutout
      // holds under the default non-zero fill rule as well as even-odd.
      const hole =
        `M${hx + hw - r} ${hy}H${hx + r}Q${hx} ${hy} ${hx} ${hy + r}V${hy + hh - r}Q${hx} ${hy + hh} ${hx + r} ${hy + hh}` +
        `H${hx + hw - r}Q${hx + hw} ${hy + hh} ${hx + hw} ${hy + hh - r}V${hy + r}Q${hx + hw} ${hy} ${hx + hw - r} ${hy}Z`;
      nodes.push(pathNode(`M${s.x} ${s.y}H${s.x + s.width}V${s.y + s.height}H${s.x}Z${hole}`, { fill: '#05070A', opacity: dim }));
    }
  }
  // Corner brackets.
  const bIn = settledSpring({ frame: ctx.frame, fps: ctx.fps, delay: ctx.at(0.16), endFrame: ctx.settleFrame, config: { mass: 1, stiffness: 240, damping: 18 } });
  const grow = lerp(1.12, 1, bIn);
  const bracketRect = { x: target.x + target.width / 2 - (target.width * grow) / 2 - 10 * u, y: target.y + target.height / 2 - (target.height * grow) / 2 - 10 * u, width: target.width * grow + 20 * u, height: target.height * grow + 20 * u };
  if (p.shape !== 'ring') nodes.push(pathNode(bracketPath(bracketRect, Math.min(46 * u, target.width * 0.22)), { stroke: '#FFFFFF', strokeWidth: 3 * u, cap: 'round', join: 'round', opacity: clamp(bIn * 1.5) * 0.92 }));
  // Leader line.
  const leader = Easing.inOutCubic(ctx.beat(0.34, 0.52));
  const lineD = `M${L.anchor.x} ${L.anchor.y}L${L.elbow.x} ${L.elbow.y}L${L.cardEdge.x} ${L.cardEdge.y}`;
  nodes.push(pathNode(lineD, { stroke: accent, strokeWidth: 2.5 * u, cap: 'round', join: 'round', trim: { start: 0, end: leader } }));
  const dotIn = settledSpring({ frame: ctx.frame, fps: ctx.fps, delay: ctx.at(0.3), endFrame: ctx.settleFrame, config: { mass: 1, stiffness: 300, damping: 15 } });
  nodes.push(circleNode(L.anchor.x, L.anchor.y, 14 * u * dotIn, { fill: accent, opacity: 0.3 }), circleNode(L.anchor.x, L.anchor.y, 6.5 * u * dotIn, { fill: accent }));
  // Card.
  const cardIn = Easing.emphasized(ctx.beat(0.44, 0.66));
  const off = 28 * u * (1 - cardIn);
  const dx = L.side === 'right' ? -off : L.side === 'left' ? off : 0;
  const dy = L.side === 'bottom' ? -off : L.side === 'top' ? off : 0;
  const card: SceneNode[] = [
    rectNode({ x: L.card.x, y: L.card.y + 14 * u, width: L.card.width, height: L.card.height }, { rx: 18 * u, fill: '#000000', opacity: 0.35, filter: 'kit-shadow' }),
    rectNode(L.card, { rx: 18 * u, fill: cardBg, opacity: CARD_SCRIM_ALPHA }),
    rectNode(L.card, { rx: 18 * u, fill: 'none', stroke: CARD_RIM, strokeWidth: behind ? 1.25 * u * 1.5 : 1.25 * u, opacity: behind ? CARD_RIM_ALPHA_BEHIND : CARD_RIM_ALPHA }),
    rectNode({ x: L.card.x, y: L.card.y + 22 * u, width: 4 * u, height: Math.min(L.card.height - 44 * u, 64 * u) }, { fill: accent, rx: 2 * u }),
  ];
  let ty = L.card.y + pad;
  if (p.eyebrow) {
    card.push(...eyebrow(ctx, { text: p.eyebrow, x: L.card.x + pad, y: ty, maxWidth: textW, size: R.label, color: CARD_MUTED, tick: accent, backdrop: cardBackdrop, id: 'eyebrow', progress: ctx.beat(0.5, 0.7), maxLines: narrow ? 3 : 1 }).nodes);
    ty += eyebrowH;
  }
  card.push(...revealLines({ block: labelBlock, x: L.card.x + pad, y: ty, fill: CARD_INK, backdrop: cardBackdrop, id: 'label', progress: (i) => ctx.beat(0.5 + i * 0.04, 0.7 + i * 0.04), container: L.card }).nodes);
  ty += labelBlock.height + 12 * u;
  if (detailBlock) card.push(...revealLines({ block: detailBlock, x: L.card.x + pad, y: ty, fill: CARD_MUTED, backdrop: cardBackdrop, id: 'detail', progress: (i) => ctx.beat(0.56 + i * 0.04, 0.78 + i * 0.04), container: L.card }).nodes);
  nodes.push(group(card, { opacity: cardIn, transform: { x: dx, y: dy } }));

  const ringRect = { x: target.x - 4 * u, y: target.y - 4 * u, width: target.width + 8 * u, height: target.height + 8 * u };
  const ringStroke = behind ? 3 * u * 1.5 : 3 * u;
  const stage = continuousStage(ctx, {
    palette,
    background: 'transparent',
    hero: { rect: ringRect, radius: 18 * u, fill: accent, fillOpacity: 0, stroke: accent, strokeWidth: ringStroke, layer: 'over' },
    drift: { x: 0, y: 0 },
    content: nodes,
    defs: [shadowDef(ctx)],
    glow: null,
  });
  void contrastRatio;
  return {
    scene: stage.scene,
    heroRect: stage.heroRect,
    handoffOut: stageHandoffOut(ctx, { finalRect: ringRect, finalRadius: 18 * u, momentum: 0.3, heading: L.side === 'left' ? 180 : L.side === 'right' ? 0 : L.side === 'top' ? -90 : 90, accent, palette, label: p.label.slice(0, 48), fillOpacity: 0, strokeWidth: ringStroke, glow: null }),
  };
}

export const arollSmartCalloutModule: ShotModule<ArollSmartCalloutProps> = {
  shotId: 'aroll-smart-callout',
  // Overlay on a live-action plate: clip the final scene (incl. the transition's outgoing layer) to the safe rect.
  clipToSafeArea: true,
  render,
  keyMoments: (ctx) => ({ entry: ctx.at(0.24), peak: ctx.at(0.58), freeze: ctx.lastFrame }),
};

export const arollSmartCallout: LibraryShot<ArollSmartCalloutProps> = {
  definition: {
    shotId: 'aroll-smart-callout',
    version: '1.0.0',
    title: 'A-roll Smart Callout / 实拍聚光标注',
    category: 'people',
    narrativeRole: 'callout',
    semanticTags: ['callout', 'a-roll', 'live-action', 'spotlight', 'annotation', 'subject-aware', 'free-space-placement', 'plate-palette', 'transparent'],
    description:
      'Transparent overlay for live-action footage: spotlight dim, carried focus ring and corner brackets on the subject box, a leader line, and a label card auto-placed in the largest free safe-area region with an accent sampled from the plate.',
    propsSchema: {
      type: 'object',
      additionalProperties: false,
      required: ['label', 'target'],
      properties: {
        eyebrow: { type: 'string', maxLength: 36, default: '', title: 'Eyebrow' },
        label: { type: 'string', minLength: 1, maxLength: 36, title: 'Label' },
        detail: { type: 'string', maxLength: 80, default: '', title: 'Detail', 'x-control': 'textarea' },
        target: { ...RECT_SCHEMA, title: 'Subject box (normalized)' },
        adaptive: { ...ADAPTIVE_SCHEMA },
        depthLayer: DEPTH_LAYER_SCHEMA,
        tracking: TRACKING_SCHEMA,
        canvasLayout: PER_CANVAS_LAYOUT_SCHEMA,
        shape: { type: 'string', enum: ['spotlight', 'ring', 'bracket'], default: 'spotlight', title: 'Shape' },
        plateColors: { ...PLATE_COLORS_SCHEMA, default: [] },
        placement: { type: 'string', enum: ['auto', 'left', 'right', 'top', 'bottom'], default: 'auto', title: 'Placement' },
        palette: { ...PALETTE_SCHEMA, default: 'ink' },
      },
    },
    handoffSchema: HANDOFF_SCHEMA as LibraryShot['definition']['handoffSchema'],
    supportedOrientations: ALL_ORIENTATIONS,
    defaultProps: {
      eyebrow: 'LIVE · 实拍标注',
      label: 'Agent 连接指示灯',
      detail: '绿色常亮表示外部 Agent 已同步到当前修订号。',
      target: { x: 0.18, y: 0.22, width: 0.24, height: 0.5 },
      shape: 'spotlight',
      plateColors: ['#2B3A4A', '#C8A27A', '#6E7F8F', '#E9E4DC', '#3E5C76'],
      placement: 'auto',
      palette: 'ink',
    },
    defaultHandoff: { ...DEFAULT_HANDOFF },
    continuity: {
      resetPolicy: 'continuous',
      acceptsHandoff: true,
      producesHandoff: true,
      notes: 'Incoming focus marker expands into the ring around the subject; hands off the ring with heading toward the card side.',
    },
    renderHints: { defaultDurationMicros: '4500000', renderer: 'react-svg', motionStyle: 'spring', camera: 'static', palette: ['#0E1117', '#F5F7FA', '#5B8CFF'] },
    qualityRequirements: { ...STANDARD_QUALITY },
  },
  module: arollSmartCalloutModule,
  samples: {
    zh: {},
    en: { eyebrow: 'LIVE · ON CAMERA', label: 'Agent link indicator', detail: 'Solid green means the external agent is synced to the current revision.' },
    stress: {
      eyebrow: 'SUBJECT · 主体识别 CONFIDENCE 0.96',
      label: '这是一个很长的实拍标注标题 Long Label',
      detail: '标注卡片会自动选择画面中最大的留白区域放置，并从画面主色板中取强调色，保证不遮挡主体。',
      target: { x: 0.36, y: 0.16, width: 0.3, height: 0.62 },
    },
  },
};
