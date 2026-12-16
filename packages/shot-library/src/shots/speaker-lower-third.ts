/**
 * speaker-lower-third — restrained name strap with chapter progress capsule
 * (callout; requested contract role `lower_third`). Transparent background.
 * The carried focus marker becomes the vertical accent bar; the strap wipes in
 * behind it, name rises from a mask, role follows, chapter segments fill.
 */
import {
  clamp,
  continuousStage,
  compositeHex,
  Easing,
  fitText,
  getPalette,
  group,
  HANDOFF_SCHEMA,
  interpolateTracking,
  layoutText,
  lerp,
  PALETTE_SCHEMA,
  pickPlateAccent,
  ensureContrast,
  plateLuminance,
  rectNode,
  settledSpring,
  stageHandoffOut,
  textNodes,
  type Rect,
  type SceneNode,
  type ShotContext,
  type ShotModule,
  type TrackingSample,
} from '@next-nle/motion-engine';
import { caps, kineticText, revealLines, shadowDef, typeRamp } from '../design/kit';
import { ALL_ORIENTATIONS, DEFAULT_HANDOFF, DEPTH_LAYER_SCHEMA, PER_CANVAS_LAYOUT_SCHEMA, PLATE_COLORS_SCHEMA, RECT_SCHEMA, STANDARD_QUALITY, TRACKING_SCHEMA, type LibraryShot, type PerCanvasLayout } from '../types';

export interface SpeakerTracking {
  clipStartMicros: string;
  samples: TrackingSample[];
  fallback?: 'static' | 'hold';
}

export interface SpeakerLowerThirdProps {
  name: string;
  role: string;
  chapterIndex: number;
  chapterTotal: number;
  chapterLabel: string;
  side: 'left' | 'right';
  subject: { x: number; y: number; width: number; height: number };
  plateColors: string[];
  palette: string;
  depthLayer?: 'above_subject' | 'behind_subject';
  tracking?: SpeakerTracking;
  /** Per-canvas layout (M4 Sprint 2B); prefers this over `subject`/`tracking` for the active canvas. */
  canvasLayout?: PerCanvasLayout;
}

const STRAP_BG = '#0D1016';
const INK = '#F6F7F9';
const MUTED = '#BAC1CC';

function resolveTracking(
  tracking: SpeakerTracking | undefined,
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

function render(ctx: ShotContext<SpeakerLowerThirdProps>) {
  const p = ctx.props;
  const u = ctx.u;
  const R = typeRamp(ctx);
  const palette = getPalette(p.palette);
  const s = ctx.safe;
  const lightest = p.plateColors.reduce((best, c) => (plateLuminance([c]) > plateLuminance([best]) ? c : best), p.plateColors[0] ?? '#808080');
  const accent = ensureContrast(pickPlateAccent(p.plateColors, palette.accent), STRAP_BG, 3);
  const backdrop = compositeHex(STRAP_BG, lightest, 0.86);
  const behind = p.depthLayer === 'behind_subject';

  const maxW = ctx.isLandscape ? s.width * (behind ? 0.7 : 0.42) : s.width;
  const padX = 30 * u;
  const barW = 6 * u;
  const textX0 = barW + 22 * u;
  const nameSize = R.heading * (behind ? 1.3664 : 1.22);
  const nameBlock = fitText(p.name, { face: 'display', weight: behind ? 800 : 700, size: nameSize }, { maxWidth: maxW - textX0 - padX, maxLines: 1, minSize: R.heading * 0.7 });
  const roleBlock = p.role ? fitText(p.role, { face: 'text', weight: 500, size: R.caption * 1.05 }, { maxWidth: maxW - textX0 - padX, maxLines: 1, minSize: R.caption * 0.78 }) : null;
  const padY = 22 * u;
  const strapW = Math.min(maxW, textX0 + Math.max(nameBlock.width, roleBlock?.width ?? 0) + padX);
  const strapH = padY * 2 + nameBlock.height + (roleBlock ? 4 * u + roleBlock.height : 0);
  const capsuleH = R.label * 2.1;
  const gap = 14 * u;
  const total = capsuleH + gap + strapH;
  // Per-canvas layout first: the active canvas' own subject box and tracking replace the flat
  // props, so the two canvases may place the strap and pick a side independently.
  const canvasLayout = p.canvasLayout?.[ctx.orientation];
  const layoutTracking = canvasLayout?.tracking ?? p.tracking;
  const baseSubject = canvasLayout?.target ?? p.subject;
  let right = p.side === 'right';
  if (layoutTracking) {
    const resolved = resolveTracking(layoutTracking, localMicros(ctx), baseSubject);
    if (resolved.source !== 'static') {
      const centerX = resolved.bbox.x + resolved.bbox.width / 2;
      right = centerX < 0.5;
    }
  }
  const x0 = behind ? clamp(right ? s.x + s.width - strapW : s.x, s.x, s.x + s.width - strapW) : right ? s.x + s.width - strapW : s.x;
  const top = s.y + s.height - total;
  const strap: Rect = { x: x0, y: top + capsuleH + gap, width: strapW, height: strapH };

  // Chapter capsule.
  const nodes: SceneNode[] = [];
  const capIn = settledSpring({ frame: ctx.frame, fps: ctx.fps, delay: ctx.at(0.34), endFrame: ctx.settleFrame, config: { mass: 1, stiffness: 240, damping: 20 } });
  const idx = `${String(p.chapterIndex).padStart(2, '0')} / ${String(p.chapterTotal).padStart(2, '0')}`;
  const idxBlock = layoutText(idx, { face: 'mono', weight: 600, size: R.label, tracking: 0.06, tabular: true }, { maxWidth: 1000, maxLines: 1 });
  const segW = 18 * u;
  const segGap = 5 * u;
  const segsW = p.chapterTotal * segW + (p.chapterTotal - 1) * segGap;
  const chLabel = p.chapterLabel ? fitText(caps(p.chapterLabel), { face: 'mono', weight: 500, size: R.label, tracking: 0.1 }, { maxWidth: Math.max(60 * u, maxW - idxBlock.width - segsW - 90 * u), maxLines: 1, minSize: R.label * 0.75 }) : null;
  const capW = 18 * u + idxBlock.width + 16 * u + segsW + (chLabel ? 16 * u + chLabel.width : 0) + 18 * u;
  const rawCapX = right ? x0 + strapW - capW : x0;
  const capX = behind ? clamp(rawCapX, s.x, Math.max(s.x, s.x + s.width - capW)) : rawCapX;
  const capRect = { x: capX, y: top, width: capW, height: capsuleH };
  const capNodes: SceneNode[] = [rectNode(capRect, { rx: capsuleH / 2, fill: STRAP_BG, opacity: 0.86 }), rectNode(capRect, { rx: capsuleH / 2, fill: 'none', stroke: '#FFFFFF', strokeWidth: behind ? 1.25 * u * 1.5 : 1.25 * u, opacity: 0.14 })];
  const textTop = top + (capsuleH - idxBlock.lineHeightPx) / 2;
  capNodes.push(...textNodes(idxBlock, { x: capX + 18 * u, y: textTop, fill: INK, backdrop, id: 'chapter-index', container: capRect }));
  const segX = capX + 18 * u + idxBlock.width + 16 * u;
  for (let i = 0; i < p.chapterTotal; i += 1) {
    const fillP = clamp((ctx.frame / Math.max(1, ctx.settleFrame) - 0.42 - i * 0.03) / 0.08);
    const filled = i < p.chapterIndex;
    capNodes.push(rectNode({ x: segX + i * (segW + segGap), y: top + capsuleH / 2 - 2.5 * u, width: segW, height: 5 * u }, { rx: 2.5 * u, fill: '#FFFFFF', opacity: 0.22 }));
    if (filled) capNodes.push(rectNode({ x: segX + i * (segW + segGap), y: top + capsuleH / 2 - 2.5 * u, width: segW * Easing.outCubic(fillP), height: 5 * u }, { rx: 2.5 * u, fill: i === p.chapterIndex - 1 ? accent : '#FFFFFF', opacity: i === p.chapterIndex - 1 ? 1 : 0.7 }));
  }
  if (chLabel) capNodes.push(...textNodes(chLabel, { x: segX + segsW + 16 * u, y: textTop, fill: MUTED, backdrop, id: 'chapter-label', container: capRect }));
  nodes.push(group(capNodes, { opacity: clamp(capIn * 2), transform: { y: (1 - capIn) * 12 * u } }));

  // Strap wipes in from the bar side.
  const wipe = Easing.emphasized(ctx.beat(0.12, 0.36));
  const strapNodes: SceneNode[] = [
    rectNode({ x: strap.x, y: strap.y + 10 * u, width: strap.width, height: strap.height }, { rx: 14 * u, fill: '#000000', opacity: 0.3, filter: 'kit-shadow' }),
    rectNode(strap, { rx: 14 * u, fill: STRAP_BG, opacity: 0.86 }),
    rectNode(strap, { rx: 14 * u, fill: 'none', stroke: '#FFFFFF', strokeWidth: behind ? 1.25 * u * 1.5 : 1.25 * u, opacity: behind ? 0.24 : 0.12 }),
  ];
  const clipW = strap.width * wipe;
  nodes.push(group(strapNodes, { clip: right ? { x: strap.x + strap.width - clipW, y: strap.y - 20 * u, width: clipW, height: strap.height + 40 * u } : { x: strap.x, y: strap.y - 20 * u, width: clipW, height: strap.height + 40 * u } }));
  const nameX = right ? strap.x + padX : strap.x + textX0;
  const nameY = strap.y + padY;
  nodes.push(...kineticText({ block: nameBlock, x: nameX, y: nameY, fill: INK, backdrop, id: 'name', frame: ctx.frame, fps: ctx.fps, start: ctx.at(0.2), stagger: 1, config: { mass: 1, stiffness: 230, damping: 22 }, settleFrame: ctx.settleFrame }).nodes);
  if (roleBlock) nodes.push(...revealLines({ block: roleBlock, x: nameX, y: nameY + nameBlock.height + 4 * u, fill: MUTED, backdrop, id: 'role', progress: () => ctx.beat(0.32, 0.52), container: strap }).nodes);
  const subject: Rect = { x: baseSubject.x * ctx.width, y: baseSubject.y * ctx.height, width: baseSubject.width * ctx.width, height: baseSubject.height * ctx.height };
  nodes.push(rectNode(subject, { fill: 'none', qc: { id: 'subject', role: 'subject', critical: false, box: subject } }));

  const barX = right ? strap.x + strap.width - padX + 16 * u - barW : strap.x + 16 * u;
  const barFinal: Rect = { x: barX, y: strap.y + padY, width: barW, height: strap.height - padY * 2 };
  const barGrow = Easing.snappy(ctx.beat(0.06, 0.3));
  const bar: Rect = { x: barFinal.x, y: barFinal.y + barFinal.height * (1 - barGrow) * 0.5, width: barW, height: lerp(barW, barFinal.height, barGrow) };
  const stage = continuousStage(ctx, {
    palette,
    background: 'transparent',
    hero: { rect: bar, radius: barW / 2, fill: accent, layer: 'over' },
    content: nodes,
    defs: [shadowDef(ctx)],
    glow: null,
  });
  return {
    scene: stage.scene,
    heroRect: stage.heroRect,
    handoffOut: stageHandoffOut(ctx, { finalRect: barFinal, finalRadius: barW / 2, momentum: 0.25, heading: right ? 180 : 0, accent, palette, label: p.name, glow: null }),
  };
}

export const speakerLowerThirdModule: ShotModule<SpeakerLowerThirdProps> = {
  shotId: 'speaker-lower-third',
  // Overlay on a live-action plate: clip the final scene (incl. the transition's outgoing layer) to the safe rect.
  clipToSafeArea: true,
  render,
  keyMoments: (ctx) => ({ entry: ctx.at(0.2), peak: ctx.at(0.45), freeze: ctx.lastFrame }),
};

export const speakerLowerThird: LibraryShot<SpeakerLowerThirdProps> = {
  definition: {
    shotId: 'speaker-lower-third',
    version: '1.0.0',
    title: 'Speaker Lower Third / 人名条与章节胶囊',
    category: 'people',
    narrativeRole: 'callout',
    semanticTags: ['lower-third', 'callout', 'speaker', 'name-strap', 'chapter-progress', 'a-roll', 'transparent', 'restrained'],
    description:
      'Restrained name strap for interviews: carried marker becomes the vertical accent bar, the strap wipes in, the name rises from a mask, role follows, and a chapter capsule fills its progress segments. Avoids the declared subject box.',
    propsSchema: {
      type: 'object',
      additionalProperties: false,
      required: ['name'],
      properties: {
        name: { type: 'string', minLength: 1, maxLength: 24, title: 'Name' },
        role: { type: 'string', maxLength: 48, default: '', title: 'Role' },
        chapterIndex: { type: 'integer', minimum: 1, maximum: 12, default: 1, title: 'Chapter' },
        chapterTotal: { type: 'integer', minimum: 1, maximum: 12, default: 5, title: 'Chapters' },
        chapterLabel: { type: 'string', maxLength: 20, default: '', title: 'Chapter label' },
        side: { type: 'string', enum: ['left', 'right'], default: 'left', title: 'Side' },
        subject: { ...RECT_SCHEMA, title: 'Subject box (normalized)', default: { x: 0.42, y: 0.1, width: 0.3, height: 0.62 } },
        depthLayer: DEPTH_LAYER_SCHEMA,
        tracking: TRACKING_SCHEMA,
        canvasLayout: PER_CANVAS_LAYOUT_SCHEMA,
        plateColors: { ...PLATE_COLORS_SCHEMA, default: [] },
        palette: { ...PALETTE_SCHEMA, default: 'ink' },
      },
    },
    handoffSchema: HANDOFF_SCHEMA as LibraryShot['definition']['handoffSchema'],
    supportedOrientations: ALL_ORIENTATIONS,
    defaultProps: {
      name: '林知远',
      role: 'next-nle 首席架构师',
      chapterIndex: 2,
      chapterTotal: 5,
      chapterLabel: '系统反应',
      side: 'left',
      subject: { x: 0.42, y: 0.1, width: 0.3, height: 0.62 },
      plateColors: ['#2B3A4A', '#C8A27A', '#6E7F8F', '#E9E4DC', '#3E5C76'],
      palette: 'ink',
    },
    defaultHandoff: { ...DEFAULT_HANDOFF },
    continuity: {
      resetPolicy: 'continuous',
      acceptsHandoff: true,
      producesHandoff: true,
      notes: 'Incoming focus marker condenses into the vertical accent bar of the strap; hands off that bar.',
    },
    renderHints: { defaultDurationMicros: '4000000', renderer: 'react-svg', motionStyle: 'spring', camera: 'static', palette: ['#0D1016', '#F6F7F9', '#5B8CFF'] },
    qualityRequirements: { ...STANDARD_QUALITY },
  },
  module: speakerLowerThirdModule,
  samples: {
    zh: {},
    en: { name: 'Lin Zhiyuan', role: 'Chief Architect, next-nle', chapterLabel: 'System response' },
    stress: { name: '欧阳·Alexandra Montgomery', role: '跨平台渲染与媒体管线负责人 · Head of Media Pipeline', chapterIndex: 12, chapterTotal: 12, chapterLabel: '双平台发布 RELEASE', side: 'right' },
  },
};
