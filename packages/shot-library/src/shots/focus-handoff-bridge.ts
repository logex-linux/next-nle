/**
 * focus-handoff-bridge — connective tissue between beats (handoff).
 * The incoming focus marker travels across the continuous stage with a short
 * seeded motion trail while the background parallax-drifts; it settles as a
 * labelled pill that the next shot picks up. No content is cleared.
 */
import {
  clamp,
  continuousStage,
  Easing,
  getPalette,
  HANDOFF_SCHEMA,
  lerp,
  PALETTE_SCHEMA,
  rectNode,
  stageBackdrop,
  stageHandoffOut,
  type SceneNode,
  type ShotContext,
  type ShotModule,
} from '@next-nle/motion-engine';
import { chip, chipMetrics, typeRamp } from '../design/kit';
import { ALL_ORIENTATIONS, DEFAULT_HANDOFF, STANDARD_QUALITY, type LibraryShot } from '../types';

export interface FocusHandoffBridgeProps {
  label: string;
  travel: 'right' | 'left' | 'up' | 'down';
  targetX: number;
  targetY: number;
  palette: string;
}

const DIRS = { right: [1, 0], left: [-1, 0], up: [0, -1], down: [0, 1] } as const;

function render(ctx: ShotContext<FocusHandoffBridgeProps>) {
  const p = ctx.props;
  const u = ctx.u;
  const R = typeRamp(ctx);
  const palette = getPalette(p.palette);
  const s = ctx.safe;
  const m = chipMetrics(p.label, R.label * 1.1, 'mono', 600);
  const w = Math.min(m.width, s.width);
  const h = m.height;
  const tx = clamp(s.x + p.targetX * s.width - w / 2, s.x, s.x + s.width - w);
  const ty = clamp(s.y + p.targetY * s.height - h / 2, s.y, s.y + s.height - h);
  const finalRect = { x: tx, y: ty, width: w, height: h };
  const [dx, dy] = DIRS[p.travel];
  const drift = { x: -dx * 90, y: -dy * 90 };
  const nodes: SceneNode[] = [];
  // Seeded motion trail: ghost copies behind the moving marker during the carry.
  const carryEnd = Math.max(2, Math.round(ctx.settleFrame * 0.7));
  for (let k = 1; k <= 4; k += 1) {
    const lagFrame = ctx.frame - k * 2;
    if (lagFrame <= 0 || ctx.frame >= carryEnd) continue;
    const t = Easing.inOutCubic(clamp(lagFrame / carryEnd));
    const jitter = (ctx.random('trail', k) - 0.5) * 6 * u;
    const gx = lerp(ctx.handoffIn.focusX * ctx.width, tx + w / 2, t) + jitter * dy;
    const gy = lerp(ctx.handoffIn.focusY * ctx.height, ty + h / 2, t) + jitter * dx;
    const gw = lerp(ctx.handoffIn.focusW * ctx.width, w, t) * (1 - k * 0.12);
    const gh = lerp(ctx.handoffIn.focusH * ctx.height, h, t) * (1 - k * 0.12);
    nodes.push(rectNode({ x: gx - gw / 2, y: gy - gh / 2, width: gw, height: gh }, { rx: gh / 2, fill: palette.accent, opacity: 0.16 / k }));
  }
  const t = Easing.inOutCubic(clamp(ctx.frame / carryEnd));
  const cur = {
    x: lerp(ctx.handoffIn.focusX * ctx.width - (ctx.handoffIn.focusW * ctx.width) / 2, tx, t),
    y: lerp(ctx.handoffIn.focusY * ctx.height - (ctx.handoffIn.focusH * ctx.height) / 2, ty, t),
    width: lerp(ctx.handoffIn.focusW * ctx.width, w, t),
    height: lerp(ctx.handoffIn.focusH * ctx.height, h, t),
  };
  const labelIn = Easing.outCubic(ctx.beat(0.62, 0.86));
  const c = chip({ text: p.label, x: tx, y: ty, size: R.label * 1.1, fill: palette.accent, ink: palette.accentInk, face: 'mono', weight: 600, id: 'label', opacity: labelIn });
  void stageBackdrop;
  const stage = continuousStage(ctx, {
    palette,
    background: 'field',
    hero: { rect: cur, radius: cur.height / 2, fill: palette.accent },
    carryTarget: finalRect,
    drift,
    content: nodes,
    overlay: c.nodes,
  });
  return {
    scene: stage.scene,
    heroRect: stage.heroRect,
    handoffOut: stageHandoffOut(ctx, { finalRect, finalRadius: h / 2, momentum: 0.8, heading: Math.atan2(dy, dx) * (180 / Math.PI), palette, label: p.label, drift }),
  };
}

export const focusHandoffBridgeModule: ShotModule<FocusHandoffBridgeProps> = {
  shotId: 'focus-handoff-bridge',
  // The carry window is the whole point of this shot, so it drives its own interpolation.
  render,
  keyMoments: (ctx) => ({ entry: ctx.at(0.15), peak: ctx.at(0.4), freeze: ctx.lastFrame }),
};

export const focusHandoffBridge: LibraryShot<FocusHandoffBridgeProps> = {
  definition: {
    shotId: 'focus-handoff-bridge',
    version: '1.0.0',
    title: 'Focus Handoff Bridge / 焦点接力过渡',
    category: 'transition',
    narrativeRole: 'handoff',
    semanticTags: ['handoff', 'transition', 'continuity', 'focus-travel', 'parallax', 'motion-trail', 'connective'],
    description:
      'Connective handoff between beats: the incoming focus marker travels across the continuous stage with a seeded trail and parallax drift, then settles as a labelled pill for the next shot to pick up — never a clear-and-fade.',
    propsSchema: {
      type: 'object',
      additionalProperties: false,
      required: ['label'],
      properties: {
        label: { type: 'string', minLength: 1, maxLength: 28, title: 'Label' },
        travel: { type: 'string', enum: ['right', 'left', 'up', 'down'], default: 'right', title: 'Travel direction' },
        targetX: { type: 'number', minimum: 0, maximum: 1, default: 0.72, title: 'Target X' },
        targetY: { type: 'number', minimum: 0, maximum: 1, default: 0.5, title: 'Target Y' },
        palette: { ...PALETTE_SCHEMA, default: 'ink' },
      },
    },
    handoffSchema: HANDOFF_SCHEMA as LibraryShot['definition']['handoffSchema'],
    supportedOrientations: ALL_ORIENTATIONS,
    defaultProps: { label: '同一对象 · 连续空间', travel: 'right', targetX: 0.72, targetY: 0.5, palette: 'ink' },
    defaultHandoff: { ...DEFAULT_HANDOFF, focusX: 0.24 },
    continuity: {
      resetPolicy: 'continuous',
      acceptsHandoff: true,
      producesHandoff: true,
      notes: 'Pure carrier: interpolates the incoming focus rect to a labelled pill with high momentum along the travel heading.',
    },
    renderHints: { defaultDurationMicros: '2000000', renderer: 'react-svg', motionStyle: 'spring', camera: 'pan', palette: ['#111522', '#5B8CFF'] },
    qualityRequirements: { ...STANDARD_QUALITY },
  },
  module: focusHandoffBridgeModule,
  samples: {
    zh: {},
    en: { label: 'SAME OBJECT · ONE SPACE' },
    stress: { label: '持续对象 CONTINUOUS OBJECT', travel: 'up', targetX: 0.5, targetY: 0.2 },
  },
};
