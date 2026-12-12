/** Shot authoring model: a shot is a pure function of its ShotContext. */
import { clamp, Easing, type EasingFn } from '../math/easing';
import type { Rect } from '../math/geometry';
import { random01 } from '../math/prng';
import type { Handoff, ResolvedHandoff } from '../handoff/protocol';
import { safeRect, unitOf, type Orientation, type Viewport } from '../layout/viewport';
import type { SchemaNode } from '../schema/validate';
import type { Scene } from '../scene/types';

export interface FpsRational {
  numerator: number;
  denominator: number;
}

export interface ShotContext<P = Record<string, unknown>> {
  readonly shotId: string;
  readonly frame: number;
  /** Frames per second as a number (derived from the rational; internal timing only). */
  readonly fps: number;
  readonly fpsRational: FpsRational;
  readonly durationInFrames: number;
  readonly lastFrame: number;
  /** All motion must be settled at or after this frame (final-freeze hold zone). */
  readonly settleFrame: number;
  readonly props: P;
  readonly viewport: Viewport;
  readonly width: number;
  readonly height: number;
  readonly safe: Rect;
  /** Responsive unit (1 at 1080 short side). */
  readonly u: number;
  readonly orientation: Orientation;
  readonly isPortrait: boolean;
  readonly isSquare: boolean;
  readonly isLandscape: boolean;
  readonly seed: number;
  readonly handoffIn: ResolvedHandoff;
  /** Render with a transparent background (alpha bake). */
  readonly transparent: boolean;
  /** Settled final-frame scene of the previous clip (from handoffIn.outgoing), or null. */
  outgoingScene(): Scene | null;
  /** Seconds since the start of the shot. */
  readonly time: number;
  /** Frame index at a fraction of the active (pre-hold) range. */
  at(fraction: number): number;
  /** Progress of the current frame through [startFrac, endFrac] of the active range. */
  beat(startFrac: number, endFrac: number, easing?: EasingFn): number;
  /** Whole frames for a duration in seconds. */
  sec(seconds: number): number;
  /** Seeded uniform random in [0, 1). */
  random(...keys: Array<number | string>): number;
}

export interface KeyMoments {
  entry: number;
  peak: number;
  freeze: number;
}

export interface ShotRenderResult {
  scene: Scene;
  handoffOut: Handoff;
  /** Focal object rect at this frame (screen px), used by continuity QC. */
  heroRect: Rect | null;
}

export interface ShotModule<P = Record<string, unknown>> {
  readonly shotId: string;
  render(ctx: ShotContext<P>): ShotRenderResult;
  /**
   * Internal opt-in: the shot is an overlay on a live-action plate, so the runtime clips
   * its final scene (including the transition's transformed outgoing layer) to the canvas
   * safe rect. Omitted / false keeps the default full-bleed behaviour.
   */
  readonly clipToSafeArea?: boolean;
  /** Representative frames for contact sheets (entry / action peak / final freeze). */
  keyMoments?(ctx: ShotContext<P>): KeyMoments;
}

/** The subset of the contract ShotDefinition the runtime needs. */
export interface ShotDefinitionLike {
  shotId: string;
  version: string;
  title: string;
  narrativeRole: string;
  supportedOrientations: readonly string[];
  propsSchema: SchemaNode;
  handoffSchema: SchemaNode;
  defaultProps: Record<string, unknown>;
  defaultHandoff: Record<string, unknown>;
  continuity: { resetPolicy: 'continuous'; acceptsHandoff: boolean; producesHandoff: boolean; notes?: string };
  renderHints: { defaultDurationMicros: string; renderer: string; [key: string]: unknown };
}

export interface CreateContextInput<P> {
  shotId: string;
  frame: number;
  fpsNumerator: number;
  fpsDenominator: number;
  durationInFrames: number;
  props: P;
  viewport: Viewport;
  seed: number;
  handoffIn: ResolvedHandoff;
  transparent?: boolean;
  outgoing?: () => Scene | null;
}

export function createShotContext<P>(input: CreateContextInput<P>): ShotContext<P> {
  const fps = input.fpsNumerator / input.fpsDenominator;
  const lastFrame = Math.max(0, input.durationInFrames - 1);
  const hold = Math.min(Math.max(Math.round(fps * 0.4), Math.round(input.durationInFrames * 0.12)), Math.floor(lastFrame / 3));
  const settleFrame = Math.max(1, lastFrame - hold);
  const safe = safeRect(input.viewport);
  const { width, height } = input.viewport;
  const orientation = input.viewport.orientation;
  return {
    shotId: input.shotId,
    frame: input.frame,
    fps,
    fpsRational: { numerator: input.fpsNumerator, denominator: input.fpsDenominator },
    durationInFrames: input.durationInFrames,
    lastFrame,
    settleFrame,
    props: input.props,
    viewport: input.viewport,
    width,
    height,
    safe,
    u: unitOf(input.viewport),
    orientation,
    isPortrait: orientation === '9:16',
    isSquare: orientation === '1:1',
    isLandscape: orientation === '16:9',
    seed: input.seed,
    handoffIn: input.handoffIn,
    transparent: input.transparent ?? false,
    outgoingScene: input.outgoing ?? (() => null),
    time: input.frame / fps,
    at(fraction: number) {
      return Math.round(clamp(fraction) * settleFrame);
    },
    beat(startFrac: number, endFrac: number, easing: EasingFn = Easing.linear) {
      const a = startFrac * settleFrame;
      const b = endFrac * settleFrame;
      if (b <= a) return input.frame >= b ? 1 : 0;
      return easing(clamp((input.frame - a) / (b - a)));
    },
    sec(seconds: number) {
      return Math.max(1, Math.round(seconds * fps));
    },
    random(...keys: Array<number | string>) {
      return random01(input.seed, input.shotId, ...keys);
    },
  };
}
