/**
 * Deterministic render determinant: the frame-independent identity of an MG
 * render, and the exact cache key formula Agent A's `MgKey::hash` uses
 * (crates/nle-media/src/mg.rs, MG_CACHE_EPOCH = 3).
 *
 * Both sides hash canonical JSON (recursively sorted keys, no whitespace), so
 * the same determinants produce the same key in the webview and in Rust. Emit
 * integers for integral numbers: Rust serializes an i64 as `1`, and an f64 as
 * `1.0`, so a determinant must never carry an integral value as a float.
 */
import { canonicalJson, sha256, sha256Bytes } from '../hash/sha256';
import type { Handoff } from '../handoff/protocol';
import type { Orientation, Viewport } from '../layout/viewport';
import type { RenderRequest } from '../core/input';
import { MOTION_ENGINE_VERSION, renderFrame, type ShotRegistry } from './render';

/** Bumped when the determinant field set changes (mirrors A's cache epoch). */
export const DETERMINANT_VERSION = 1;
export const MG_CACHE_EPOCH = 3;

export interface DeterminantViewport {
  width: number;
  height: number;
  orientation: Orientation;
  safeArea: { top: number; right: number; bottom: number; left: number };
}

export interface RenderDeterminant {
  format: 'next-nle.mg.determinant/1';
  determinantVersion: number;
  engine: string;
  shotId: string;
  shotVersion: string;
  props: Record<string, unknown>;
  viewport: DeterminantViewport;
  seed: number;
  fps: { numerator: number; denominator: number };
  durationInFrames: number;
  /** Whole microseconds of the clip (CLI `durationMicros`, decimal string). */
  durationMicros: string;
  handoffIn: Handoff;
  /** State the shot hands to the next clip, taken at its settled final frame. */
  handoffOut: Handoff;
  /** Frame the handoffOut freeze was evaluated at. */
  handoffFrame: number;
  /** sha256 of the canonical determinant tuple (frame-independent). */
  digest: string;
}

function microsOfFrame(frame: number, numerator: number, denominator: number): string {
  return String(Math.round((frame * 1_000_000 * denominator) / numerator));
}

/** `viewport` as the contract `CanvasSpec` fields the MG key validates. */
export function determinantViewport(viewport: Viewport): DeterminantViewport {
  const safeArea = viewport.safeArea ?? { top: 0, right: 0, bottom: 0, left: 0 };
  return {
    width: Math.round(viewport.width),
    height: Math.round(viewport.height),
    orientation: viewport.orientation,
    safeArea: { top: safeArea.top, right: safeArea.right, bottom: safeArea.bottom, left: safeArea.left },
  };
}

/**
 * The frame-independent determinant of one MG clip: props, viewport, seed,
 * handoffIn and the handoffOut produced at the final frame, plus fps/duration.
 *
 * `props` and `handoffIn` are the values *as stored on the clip* (the request's
 * own objects, before shot defaults are merged): Agent A compares `MgKey` field
 * by field against the clip with `bake_motion`, so an effective/merged value
 * would never match and would be rejected as stale.
 */
export function renderDeterminant(registry: ShotRegistry, request: Omit<RenderRequest, 'frame'>): RenderDeterminant {
  const lastFrame = Math.max(0, request.durationInFrames - 1);
  const last = renderFrame(registry, { ...request, frame: lastFrame });
  const head = renderFrame(registry, { ...request, frame: 0 });
  const inputs = {
    engine: MOTION_ENGINE_VERSION,
    shotId: head.shotId,
    shotVersion: head.shotVersion,
    props: request.props,
    viewport: determinantViewport(request.viewport),
    seed: request.seed,
    fps: { numerator: request.fpsNumerator, denominator: request.fpsDenominator },
    durationInFrames: request.durationInFrames,
    durationMicros: microsOfFrame(request.durationInFrames, request.fpsNumerator, request.fpsDenominator),
    handoffIn: request.handoff,
    handoffOut: last.handoffOut,
  };
  return {
    format: 'next-nle.mg.determinant/1',
    determinantVersion: DETERMINANT_VERSION,
    engine: inputs.engine,
    shotId: head.shotId,
    shotVersion: head.shotVersion,
    props: inputs.props,
    viewport: inputs.viewport,
    seed: request.seed,
    fps: inputs.fps,
    durationInFrames: request.durationInFrames,
    durationMicros: inputs.durationMicros,
    handoffIn: inputs.handoffIn,
    handoffOut: last.handoffOut,
    handoffFrame: lastFrame,
    digest: sha256(canonicalJson({ version: DETERMINANT_VERSION, determinants: inputs })),
  };
}

export type CodecProfile = 'preferred' | 'hevc-alpha' | 'prores4444' | 'ffv1' | 'lossless';

export interface MgKeyInputs {
  determinant: RenderDeterminant;
  /** `sha256:<64 hex>` of the baked MG source (`.rgba` or transparent provider video). */
  sourceHash: string;
  codec?: CodecProfile;
  /**
   * v1.3 structured clip overrides (`clip.overrides`), forwarded verbatim. Rust
   * `MgKey::overrides` is `skip_serializing_if` empty, so an empty/absent array
   * is omitted and every legacy key keeps its exact bytes.
   */
  overrides?: readonly unknown[];
  /** v1.3 Web Scene identity (`path` + scene/context/overrides digests). */
  webScene?: Record<string, unknown>;
}

/** The `MgKey` object `media.cache.ingest` expects (`deny_unknown_fields`). */
export function mgKeyOf({ determinant, sourceHash, codec = 'ffv1', overrides, webScene }: MgKeyInputs) {
  return {
    shotId: determinant.shotId,
    sourceHash,
    props: determinant.props,
    viewport: determinant.viewport,
    seed: determinant.seed,
    handoffIn: determinant.handoffIn,
    handoffOut: determinant.handoffOut,
    codec,
    fps: determinant.fps,
    durationMicros: determinant.durationMicros,
    // Mirrors `MgKey` in crates/nle-media/src/mg.rs: `overrides` is omitted when
    // empty and `webScene` when absent, so keys without v1.3 members are
    // byte-identical to their pre-v1.3 form.
    ...(overrides && overrides.length > 0 ? { overrides: [...overrides] } : {}),
    ...(webScene !== undefined ? { webScene } : {}),
  };
}

/**
 * `sha256(canonicalJson({version: MG_CACHE_EPOCH, determinants: MgKey}))`,
 * byte-identical to `MgKey::hash` (note `lossless` aliases to `ffv1`).
 */
export function mgCacheKey(inputs: MgKeyInputs): string {
  const key = mgKeyOf(inputs);
  if (key.codec === 'lossless') key.codec = 'ffv1';
  return sha256(canonicalJson({ version: MG_CACHE_EPOCH, determinants: key }));
}

/** Stable RGBA digest used for frame-parity evidence (`sha256:<hex>` of the raw bytes). */
export function rgbaDigest(rgba: Uint8Array): string {
  return `sha256:${sha256Bytes(rgba)}`;
}
