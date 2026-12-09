/**
 * ContinuousStage — every shot renders inside one continuous space:
 *  - the background field keeps its drift phase (stageX/stageY) across clips;
 *  - the incoming focal object (handoffIn) morphs into this shot's hero instead
 *    of a cut/fade-to-black ("PPT reset");
 *  - camera zoom and momentum carry over and settle;
 *  - a palette change crossfades from the previous shot's palette.
 */
import { compositeHex, mixHex } from '../math/color';
import { clamp, Easing, lerp } from '../math/easing';
import { lerpRect, rectCenter, type Rect } from '../math/geometry';
import { settledSpring } from '../math/spring';
import { focusFromRect, handoffFocusRect, handoffRadiusPx, serializeHandoff, type Handoff } from '../handoff/protocol';
import { group, rectNode } from '../scene/build';
import type { GroupNode, Paint, Scene, SceneDef, SceneNode } from '../scene/types';
import type { ShotContext } from '../runtime/shot';
import { getPalette, type MotionPalette } from './palettes';

export interface StageHero {
  id?: string;
  /** Target rect at this frame, screen px. */
  rect: Rect;
  radius: number;
  fill?: string;
  fillOpacity?: number;
  stroke?: string;
  strokeWidth?: number;
  opacity?: number;
  layer?: 'under' | 'over';
}

export interface StageCamera {
  zoom?: number;
  panX?: number;
  panY?: number;
  originX?: number;
  originY?: number;
}

export interface StageSpec {
  palette: MotionPalette;
  background: 'field' | 'solid' | 'transparent';
  camera?: StageCamera;
  hero?: StageHero | null;
  /** Stage drift this shot contributes over its active range, in responsive units. */
  drift?: { x: number; y: number };
  content: SceneNode[];
  /** Camera-space nodes drawn below the hero (e.g. a window the hero highlights). */
  underlay?: SceneNode[];
  overlay?: SceneNode[];
  defs?: SceneDef[];
  /** Frame-independent settled hero rect used to time the carry (defaults to hero.rect). */
  carryTarget?: Rect;
  /** Soft accent light position (normalized); defaults to the hero center. */
  glow?: { x: number; y: number; strength?: number } | null;
}

export interface StageOutput {
  scene: Scene;
  heroRect: Rect | null;
  /** 0 → 1 progress of the incoming-handoff carry window. */
  carry: number;
  stageX: number;
  stageY: number;
}

/** Largest per-frame hero travel the carry may produce, as a fraction of the short side. */
export const CARRY_MAX_STEP = 0.08;

/**
 * Frames over which the incoming focal object morphs into this shot's hero.
 * Momentum shortens the carry; travel distance lengthens it so the object never
 * moves more than ~CARRY_MAX_STEP of the short side per frame (no "teleport").
 * `target` must be frame-independent (the hero's settled rect).
 */
export function carryFrames(ctx: ShotContext<unknown>, target?: Rect | null): number {
  const base = ctx.sec(lerp(0.75, 0.42, clamp(ctx.handoffIn.momentum)));
  let needed = 0;
  if (target) {
    const from = handoffFocusRect(ctx.handoffIn, ctx.viewport);
    const a = rectCenter(from);
    const b = rectCenter(target);
    const travel = Math.max(Math.hypot(b.x - a.x, b.y - a.y), Math.abs(target.width - from.width) / 2, Math.abs(target.height - from.height) / 2);
    const short = Math.min(ctx.width, ctx.height);
    // The carry spring's peak speed is ~2.4x its average speed.
    needed = Math.ceil((2.4 * travel) / (CARRY_MAX_STEP * short));
  }
  return Math.max(1, Math.min(Math.max(base, needed), Math.max(1, ctx.settleFrame - 1)));
}

/** 0→1 carry progress: a time-scaled spring that lands exactly at carryFrames. */
export function carryProgress(ctx: ShotContext<unknown>, target?: Rect | null): number {
  const end = carryFrames(ctx, target);
  const nominal = ctx.sec(0.6);
  const k = nominal / end;
  return settledSpring({
    frame: ctx.frame * k,
    fps: ctx.fps,
    endFrame: end * k,
    config: { mass: 1, stiffness: 150, damping: 19 },
    velocity: ctx.handoffIn.momentum * 1.5,
  });
}

/** Extra stage drift injected by incoming momentum (continues the previous camera travel). */
export function momentumDrift(ctx: ShotContext<unknown>): { x: number; y: number } {
  const heading = (ctx.handoffIn.heading * Math.PI) / 180;
  const k = 70 * clamp(ctx.handoffIn.momentum);
  return { x: Math.cos(heading) * k, y: Math.sin(heading) * k };
}

/** Eased 0→1 drift progress across the active (pre-hold) range. */
export function driftProgress(ctx: ShotContext<unknown>): number {
  return Easing.inOutCubic(clamp(ctx.frame / Math.max(1, ctx.settleFrame)));
}

function heroNodes(rect: Rect, radius: number, fill: string | undefined, fillOpacity: number, stroke: string | undefined, strokeWidth: number, opacity: number, id: string): SceneNode[] {
  const nodes: SceneNode[] = [];
  if (fill && fillOpacity > 0.001) {
    nodes.push(rectNode(rect, { rx: radius, fill, opacity: opacity * fillOpacity, qc: { id, role: 'hero', critical: false, box: rect } }));
  }
  if (stroke && strokeWidth > 0) {
    nodes.push(rectNode(rect, { rx: radius, fill: 'none', stroke, strokeWidth, opacity }));
  }
  return nodes;
}

export function continuousStage(ctx: ShotContext<unknown>, spec: StageSpec): StageOutput {
  const { width, height, u, handoffIn } = ctx;
  const c = carryProgress(ctx, spec.carryTarget ?? spec.hero?.rect ?? null);
  const cClamped = clamp(c);
  const prevPalette = handoffIn.paletteId ? getPalette(handoffIn.paletteId) : spec.palette;
  const bg0 = mixHex(prevPalette.bg0, spec.palette.bg0, cClamped);
  const bg1 = mixHex(prevPalette.bg1, spec.palette.bg1, cClamped);
  const grid = mixHex(prevPalette.grid, spec.palette.grid, cClamped);

  const drift = spec.drift ?? { x: 0, y: 0 };
  const dp = driftProgress(ctx);
  const md = momentumDrift(ctx);
  const stageX = handoffIn.stageX + drift.x * dp + md.x * clamp(c);
  const stageY = handoffIn.stageY + drift.y * dp + md.y * clamp(c);

  // Camera: a carried push-in continues as content growing into place (scale <= 1,
  // so carried camera energy can never push safety-critical content outward).
  const cam = spec.camera ?? {};
  const overlay = ctx.transparent || spec.background === 'transparent';
  // Overlays stay locked to the footage underneath: no carried camera scale.
  const carried = overlay ? 1 : 1 - Math.min(0.08, Math.abs(handoffIn.zoom - 1) + 0.02 * handoffIn.momentum);
  const carryScale = lerp(carried, 1, cClamped);
  const zoom = (cam.zoom ?? 1) * carryScale;
  const panX = cam.panX ?? 0;
  const panY = cam.panY ?? 0;

  const ox = cam.originX ?? width / 2;
  const oy = cam.originY ?? height / 2;
  // Hero targets are given in screen space under the shot's own camera; apply the carried scale too.
  const carryScaled = (r: Rect): Rect => ({ x: ox + (r.x - ox) * carryScale, y: oy + (r.y - oy) * carryScale, width: r.width * carryScale, height: r.height * carryScale });

  // Incoming focal object → this shot's hero.
  const incoming = handoffFocusRect(handoffIn, ctx.viewport);
  const incomingRadius = handoffRadiusPx(handoffIn, ctx.viewport);
  const incomingColor = handoffIn.accent ?? spec.palette.accent;
  let heroRect: Rect | null = null;
  let heroLayer: SceneNode[] = [];
  let heroOver = false;
  const short = Math.min(width, height);
  const inFill = handoffIn.focusFill;
  const inStroke = handoffIn.focusStroke * short;
  if (spec.hero) {
    const h = spec.hero;
    heroRect = lerpRect(incoming, carryScaled(h.rect), c);
    const radius = lerp(incomingRadius, h.radius, cClamped);
    const fill = h.fill ? mixHex(incomingColor, h.fill, cClamped) : incomingColor;
    const fillOpacity = lerp(inFill, h.fill ? (h.fillOpacity ?? 1) : 0, cClamped);
    const stroke = mixHex(incomingColor, h.stroke ?? incomingColor, cClamped);
    const strokeWidth = lerp(inStroke, h.stroke ? (h.strokeWidth ?? 2 * u) : 0, cClamped);
    heroLayer = heroNodes(heroRect, radius, fill, fillOpacity, stroke, strokeWidth, h.opacity ?? 1, h.id ?? 'stage:hero');
    heroOver = h.layer === 'over';
  } else if (c < 1) {
    // No hero in this shot: the incoming object recedes in place instead of popping.
    const center = rectCenter(incoming);
    const k = 1 - cClamped;
    heroRect = { x: center.x - (incoming.width * k) / 2, y: center.y - (incoming.height * k) / 2, width: incoming.width * k, height: incoming.height * k };
    heroLayer = heroNodes(heroRect, incomingRadius * k, incomingColor, inFill, incomingColor, inStroke * k, k, 'stage:hero-out');
  }

  const defs: SceneDef[] = [...(spec.defs ?? [])];
  const layers: SceneNode[] = [];
  const transparent = overlay;
  if (!transparent) {
    const target = spec.glow === null ? null : spec.glow ?? (heroRect ? { x: rectCenter(heroRect).x / width, y: rectCenter(heroRect).y / height } : { x: 0.5, y: 0.45 });
    const ic = rectCenter(incoming);
    const from = { x: handoffIn.glowX ?? ic.x / width, y: handoffIn.glowY ?? ic.y / height, strength: handoffIn.glowStrength ?? 1 };
    // The stage light travels with the scene instead of jumping at the cut.
    const glowAt = target ? { x: lerp(from.x, target.x, cClamped), y: lerp(from.y, target.y, cClamped), strength: lerp(from.strength, target.strength ?? 1, cClamped) } : null;
    defs.push({
      kind: 'radialGradient',
      id: 'stage-field',
      units: 'userSpaceOnUse',
      cx: width * 0.5,
      cy: height * 0.42,
      r: Math.hypot(width, height) * 0.62,
      stops: [
        { offset: 0, color: bg0 },
        { offset: 1, color: bg1 },
      ],
    });
    layers.push(rectNode({ x: 0, y: 0, width, height }, { fill: 'url(#stage-field)' }));
    if (spec.background === 'field') {
      const dark = spec.palette.mode === 'dark';
      defs.push({
        kind: 'dotGrid',
        id: 'stage-dots',
        spacing: 40 * u,
        radius: 1.3 * u,
        color: grid,
        opacity: dark ? 0.16 : 0.22,
        offsetX: stageX * u,
        offsetY: stageY * u,
      });
      layers.push(rectNode({ x: 0, y: 0, width, height }, { fill: 'url(#stage-dots)' }));
      if (glowAt) {
        const accent = mixHex(incomingColor, spec.palette.accent, cClamped);
        defs.push({
          kind: 'radialGradient',
          id: 'stage-glow',
          units: 'userSpaceOnUse',
          cx: glowAt.x * width,
          cy: glowAt.y * height,
          r: Math.min(width, height) * 0.7,
          stops: [
            { offset: 0, color: accent, opacity: (dark ? 0.16 : 0.1) * (glowAt.strength ?? 1) },
            { offset: 1, color: accent, opacity: 0 },
          ],
        });
        layers.push(rectNode({ x: 0, y: 0, width, height }, { fill: 'url(#stage-glow)' }));
      }
    }
  }

  // Outgoing layer: the previous clip's settled content continues and exits along the
  // carried heading while this shot enters — frame 0 matches the previous last frame.
  // Outgoing underlay stays below the continuing hero; outgoing content/overlay stay above it,
  // preserving the previous shot's stacking order exactly at frame 0.
  let outgoingUnder: GroupNode | null = null;
  let outgoingOver: GroupNode | null = null;
  const outScene = c < 0.999 ? ctx.outgoingScene() : null;
  if (outScene) {
    const ex = clamp(c / 0.9);
    const travel = Easing.inCubic(ex);
    const heading = (handoffIn.heading * Math.PI) / 180;
    const dist = 0.16 * Math.max(width, height) * (0.6 + 0.4 * clamp(handoffIn.momentum));
    const pick = (layers: string[]) =>
      outScene.root.children.filter((n): n is GroupNode => n.kind === 'group' && layers.includes(n.layer ?? '')).map((k) => retagOutgoing(k) as GroupNode);
    const style = {
      layer: 'outgoing' as const,
      opacity: 1 - Easing.inOutCubic(clamp((ex - 0.08) / 0.62)),
      transform: { x: -Math.cos(heading) * dist * travel, y: -Math.sin(heading) * dist * travel, scale: 1 - 0.05 * travel, originX: width / 2, originY: height / 2 },
    };
    outgoingUnder = group(pick(['underlay']), style);
    outgoingOver = group(pick(['content', 'overlay']), style);
    for (const d of outScene.defs) if (!d.id.startsWith('stage-') && !defs.some((e) => e.id === d.id)) defs.push(d);
  }

  const cameraTransform = { x: panX, y: panY, scale: zoom, originX: ox, originY: oy };
  const underlay = spec.underlay?.length ? group(spec.underlay, { transform: cameraTransform, layer: 'underlay' }) : null;
  const content = group(spec.content, { transform: cameraTransform, layer: 'content' });
  const root = group([
    group(layers, { layer: 'background' }),
    outgoingUnder,
    underlay,
    heroOver ? null : group(heroLayer, { layer: 'hero' }),
    outgoingOver,
    content,
    heroOver ? group(heroLayer, { layer: 'hero' }) : null,
    group(spec.overlay ?? [], { layer: 'overlay' }),
  ]);
  return {
    scene: { width, height, background: transparent ? null : bg1, defs, root },
    heroRect,
    carry: c,
    stageX,
    stageY,
  };
}

/** Re-id outgoing QC metadata ("out:" prefix, non-critical) so QC can track it across the cut. */
function retagOutgoing(node: SceneNode): SceneNode {
  const qc = node.qc ? { ...node.qc, id: `out:${node.qc.id}`, critical: false } : undefined;
  if (node.kind === 'group') return { ...node, qc, children: node.children.map(retagOutgoing) };
  return { ...node, qc } as SceneNode;
}

export interface HandoffOutSpec {
  /** Settled hero rect at the final frame (screen px). */
  finalRect: Rect;
  finalRadius: number;
  momentum: number;
  heading?: number;
  zoom?: number;
  accent?: string;
  palette: MotionPalette;
  label?: string;
  drift?: { x: number; y: number };
  /** Settled hero style. */
  fillOpacity?: number;
  strokeWidth?: number;
  /** Settled stage light (same value passed to continuousStage), default: hero center. */
  glow?: { x: number; y: number; strength?: number } | null;
}

/** The handoff this shot produces at its final frame (frame-independent). */
export function stageHandoffOut(ctx: ShotContext<unknown>, spec: HandoffOutSpec): Handoff {
  const focus = focusFromRect(spec.finalRect, ctx.viewport, spec.finalRadius);
  return serializeHandoff({
    ...focus,
    momentum: clamp(spec.momentum),
    heading: spec.heading ?? 0,
    zoom: spec.zoom ?? 1,
    stageX: ctx.handoffIn.stageX + (spec.drift?.x ?? 0) + momentumDrift(ctx).x,
    stageY: ctx.handoffIn.stageY + (spec.drift?.y ?? 0) + momentumDrift(ctx).y,
    focusFill: spec.fillOpacity ?? 1,
    focusStroke: (spec.strokeWidth ?? 0) / Math.min(ctx.width, ctx.height),
    glowX: spec.glow === null ? undefined : spec.glow?.x ?? (spec.finalRect.x + spec.finalRect.width / 2) / ctx.width,
    glowY: spec.glow === null ? undefined : spec.glow?.y ?? (spec.finalRect.y + spec.finalRect.height / 2) / ctx.height,
    glowStrength: spec.glow === null ? undefined : spec.glow?.strength ?? 1,
    accent: spec.accent ?? spec.palette.accent,
    paletteId: spec.palette.id,
    label: spec.label ?? ctx.handoffIn.label,
    outgoing: {
      shotId: ctx.shotId,
      props: ctx.props as Record<string, unknown>,
      seed: ctx.seed,
      durationInFrames: ctx.durationInFrames,
      fpsNumerator: ctx.fpsRational.numerator,
      fpsDenominator: ctx.fpsRational.denominator,
    },
  });
}

/**
 * Worst-case opaque color behind text placed directly on the stage field
 * (field center + accent glow for dark palettes, field edge for light ones),
 * used as the declared backdrop for contrast QC.
 */
export function stageBackdrop(palette: MotionPalette): string {
  return palette.mode === 'dark' ? compositeHex(palette.accent, palette.bg0, 0.16) : compositeHex(palette.accent, palette.bg1, 0.1);
}

export type { Paint };
