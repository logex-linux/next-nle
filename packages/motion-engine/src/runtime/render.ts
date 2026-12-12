/**
 * The single shared render entry. Preview, single-frame inspection, contact
 * sheets, and export all call renderFrame / renderFrameSvg — there is no second
 * renderer. Inputs are validated against the shot's schemas before rendering.
 */
import { assertDeterministicRenderInput, frameToMicros, type RenderRequest } from '../core/input';
import { canonicalJson, digestJson, sha256 } from '../hash/sha256';
import { resolveHandoff, type Handoff } from '../handoff/protocol';
import type { Rect } from '../math/geometry';
import { safeAreaOf, safeRect, type Orientation, type Viewport } from '../layout/viewport';
import { applyDefaults, formatSchemaErrors, validateSchema } from '../schema/validate';
import { group } from '../scene/build';
import { sceneToSvg, type SvgOptions } from '../scene/svg';
import type { Scene } from '../scene/types';
import { createShotContext, type KeyMoments, type ShotContext, type ShotDefinitionLike, type ShotModule } from './shot';

export const MOTION_ENGINE_VERSION = '0.2.0';

export type MotionErrorCode = 'SHOT_NOT_FOUND' | 'INPUT_INVALID' | 'PROPS_INVALID' | 'HANDOFF_INVALID' | 'ORIENTATION_UNSUPPORTED';

export class MotionRenderError extends Error {
  readonly code: MotionErrorCode;
  readonly details: unknown;
  constructor(code: MotionErrorCode, message: string, details?: unknown) {
    super(message);
    this.name = 'MotionRenderError';
    this.code = code;
    this.details = details;
  }
}

export interface RegisteredShot {
  definition: ShotDefinitionLike;
  module: ShotModule<any>;
}

export interface ShotRegistry {
  get(shotId: string): RegisteredShot | undefined;
  list(): RegisteredShot[];
}

export function createShotRegistry(entries: RegisteredShot[]): ShotRegistry {
  const map = new Map<string, RegisteredShot>();
  for (const entry of entries) {
    if (entry.definition.shotId !== entry.module.shotId) {
      throw new Error(`Shot module ${entry.module.shotId} does not match definition ${entry.definition.shotId}`);
    }
    if (map.has(entry.definition.shotId)) throw new Error(`Duplicate shot ${entry.definition.shotId}`);
    map.set(entry.definition.shotId, entry);
  }
  return {
    get: (id) => map.get(id),
    list: () => [...map.values()],
  };
}

export interface ResolvedRender {
  entry: RegisteredShot;
  props: Record<string, unknown>;
  handoff: Handoff;
  ctx: ShotContext<Record<string, unknown>>;
  renderKey: string;
}

export interface RenderResult {
  shotId: string;
  shotVersion: string;
  frame: number;
  timeMicros: string;
  durationInFrames: number;
  /** sha256 of the canonical determinant tuple. */
  renderKey: string;
  scene: Scene;
  /** sha256 of the canonical scene JSON. */
  sceneDigest: string;
  props: Record<string, unknown>;
  handoffIn: Handoff;
  handoffOut: Handoff;
  heroRect: Rect | null;
}

export interface SvgRenderResult extends RenderResult {
  svg: string;
  /** sha256 of the SVG bytes (the export artifact). */
  digest: string;
}

const outgoingCache = new Map<string, Scene | null>();

/**
 * Guard added inside the pixel-snapped safe rect. SVG clip-paths are antialiased, so a
 * clip edge that lands on a fractional pixel leaves partial coverage on the pixel just
 * outside it; a quarter pixel keeps that coverage at zero without visibly shaving the
 * titles and straps that sit flush against the safe edge.
 */
const CLIP_GUARD_PX = 0.25;

/** Safe rect snapped *inward* to whole pixels (+ guard): no paintable pixel lies outside it. */
function safeClipRect(viewport: Viewport): Rect {
  const s = safeRect(viewport);
  const x = Math.ceil(s.x) + CLIP_GUARD_PX;
  const y = Math.ceil(s.y) + CLIP_GUARD_PX;
  const right = Math.floor(s.x + s.width) - CLIP_GUARD_PX;
  const bottom = Math.floor(s.y + s.height) - CLIP_GUARD_PX;
  return { x, y, width: Math.max(0, right - x), height: Math.max(0, bottom - y) };
}

/**
 * Final-scene safe clip, applied only for modules that opt in with `clipToSafeArea`
 * (overlay shots on live-action plates: everything they paint — shadows, focus rings,
 * the outgoing layer of the previous clip — must stay inside the canvas safe rect).
 * The wrapper carries no transform of its own, so its clip stays in stage coordinates
 * while every layer below it (including the transition's transformed outgoing group)
 * is clipped *after* the transition has been applied. Shots without the flag keep their
 * intentional full-bleed background field.
 */
function applySafeClip(scene: Scene, module: ShotModule<any>, viewport: Viewport): Scene {
  if (module.clipToSafeArea !== true) return scene;
  return { ...scene, root: { ...scene.root, children: [group(scene.root.children, { clip: safeClipRect(viewport) })] } };
}

/**
 * Settled final frame of the outgoing clip, rendered through the same entry with
 * its default (neutral) handoff. Content at a settled final frame never depends on
 * the clip's own handoffIn, so this is exact and non-recursive. Memoized (pure).
 */
function outgoingResolver(registry: ShotRegistry, handoff: Handoff, viewport: RenderRequest['viewport']): () => Scene | null {
  const og = handoff.outgoing;
  if (!og) return () => null;
  const key = canonicalJson({ og, viewport });
  return () => {
    if (outgoingCache.has(key)) return outgoingCache.get(key)!;
    let scene: Scene | null = null;
    const entry = registry.get(og.shotId);
    if (entry && entry.definition.supportedOrientations.includes(viewport.orientation)) {
      const { outgoing: _drop, ...neutral } = entry.definition.defaultHandoff as Handoff;
      void _drop;
      try {
        // Raw layer source through the same entry, minus the final safe clip: this scene
        // feeds the next clip, and the clip that matters is the one applied to the final
        // scene after the transition transform. Transparent default kept as in renderFrame.
        const resolved = resolveRender(registry, {
          shotId: og.shotId,
          frame: og.durationInFrames - 1,
          fpsNumerator: og.fpsNumerator,
          fpsDenominator: og.fpsDenominator,
          durationInFrames: og.durationInFrames,
          props: og.props,
          viewport,
          seed: og.seed,
          handoff: neutral as Handoff,
        });
        const raw = resolved.entry.module.render(resolved.ctx).scene;
        scene = resolved.ctx.transparent ? { ...raw, background: null } : raw;
      } catch (error) {
        throw new MotionRenderError('HANDOFF_INVALID', `handoff.outgoing (${og.shotId}) cannot be rendered: ${(error as Error).message}`);
      }
    }
    if (outgoingCache.size > 256) outgoingCache.clear();
    outgoingCache.set(key, scene);
    return scene;
  };
}

export function resolveRender(registry: ShotRegistry, request: RenderRequest): ResolvedRender {
  try {
    assertDeterministicRenderInput(request);
  } catch (error) {
    throw new MotionRenderError('INPUT_INVALID', (error as Error).message);
  }
  const entry = registry.get(request.shotId);
  if (!entry) throw new MotionRenderError('SHOT_NOT_FOUND', `Unknown shot ${request.shotId}`);
  const def = entry.definition;
  if (!def.supportedOrientations.includes(request.viewport.orientation as Orientation)) {
    throw new MotionRenderError('ORIENTATION_UNSUPPORTED', `${def.shotId} does not support ${request.viewport.orientation}`);
  }
  const props = applyDefaults(def.propsSchema, { ...def.defaultProps, ...request.props });
  const propErrors = validateSchema(def.propsSchema, props);
  if (propErrors.length) throw new MotionRenderError('PROPS_INVALID', `${def.shotId} props invalid: ${formatSchemaErrors(propErrors)}`, propErrors);
  const handoff = { ...def.defaultHandoff, ...request.handoff } as Handoff;
  const handoffErrors = validateSchema(def.handoffSchema, handoff);
  if (handoffErrors.length) {
    throw new MotionRenderError('HANDOFF_INVALID', `${def.shotId} handoff invalid: ${formatSchemaErrors(handoffErrors)}`, handoffErrors);
  }
  const viewport = { ...request.viewport, safeArea: safeAreaOf(request.viewport) };
  const renderKey = sha256(
    canonicalJson({
      engine: MOTION_ENGINE_VERSION,
      shotId: def.shotId,
      shotVersion: def.version,
      frame: request.frame,
      fps: [request.fpsNumerator, request.fpsDenominator],
      durationInFrames: request.durationInFrames,
      props,
      viewport,
      seed: request.seed,
      handoff,
      transparent: request.transparent ?? false,
    }),
  );
  const ctx = createShotContext({
    shotId: def.shotId,
    frame: request.frame,
    fpsNumerator: request.fpsNumerator,
    fpsDenominator: request.fpsDenominator,
    durationInFrames: request.durationInFrames,
    props,
    viewport,
    seed: request.seed,
    handoffIn: resolveHandoff(handoff),
    transparent: request.transparent ?? false,
    outgoing: outgoingResolver(registry, handoff, viewport),
  });
  return { entry, props, handoff, ctx, renderKey };
}

export function renderFrame(registry: ShotRegistry, request: RenderRequest): RenderResult {
  const resolved = resolveRender(registry, request);
  const out = resolved.entry.module.render(resolved.ctx);
  const viewport = { ...request.viewport, safeArea: safeAreaOf(request.viewport) };
  const unclipped = request.transparent ? { ...out.scene, background: null } : out.scene;
  const scene = applySafeClip(unclipped, resolved.entry.module, viewport);
  return {
    shotId: resolved.entry.definition.shotId,
    shotVersion: resolved.entry.definition.version,
    frame: request.frame,
    timeMicros: frameToMicros(request.frame, request.fpsNumerator, request.fpsDenominator),
    durationInFrames: request.durationInFrames,
    renderKey: resolved.renderKey,
    scene,
    sceneDigest: digestJson(scene),
    props: resolved.props,
    handoffIn: resolved.handoff,
    handoffOut: out.handoffOut,
    heroRect: out.heroRect,
  };
}

export function renderFrameSvg(registry: ShotRegistry, request: RenderRequest, options: SvgOptions = {}): SvgRenderResult {
  const result = renderFrame(registry, request);
  const svg = sceneToSvg(result.scene, options);
  return { ...result, svg, digest: sha256(svg) };
}

/** Representative frames (entry / action peak / final freeze) for a request's clip. */
export function keyMomentsFor(registry: ShotRegistry, request: Omit<RenderRequest, 'frame'>): KeyMoments {
  const resolved = resolveRender(registry, { ...request, frame: 0 });
  const ctx = resolved.ctx;
  const fallback: KeyMoments = { entry: ctx.at(0.18), peak: ctx.at(0.6), freeze: ctx.lastFrame };
  const moments = resolved.entry.module.keyMoments?.(ctx) ?? fallback;
  const clampFrame = (f: number) => Math.max(0, Math.min(ctx.lastFrame, Math.round(f)));
  return { entry: clampFrame(moments.entry), peak: clampFrame(moments.peak), freeze: ctx.lastFrame };
}

/** The handoff produced at the clip's final frame (what the next clip should receive). */
export function resolveHandoffOut(registry: ShotRegistry, request: Omit<RenderRequest, 'frame'>): Handoff {
  return renderFrame(registry, { ...request, frame: request.durationInFrames - 1 }).handoffOut;
}
