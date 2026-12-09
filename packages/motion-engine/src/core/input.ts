/**
 * Render input model and its validation. A frame is uniquely determined by
 * frame + fps + durationInFrames + props + viewport + seed + handoff (+ shot id/version).
 */
import type { Handoff } from '../handoff/protocol';
import type { Viewport } from '../layout/viewport';

export type { Viewport } from '../layout/viewport';

/** Backwards-compatible alias for the M0 handoff shape. */
export type MotionHandoff = Handoff;

export interface RenderInput {
  frame: number;
  fpsNumerator: number;
  fpsDenominator: number;
  /** Total frames of the clip; part of the determinant set (timing scales with it). */
  durationInFrames?: number;
  props: Record<string, unknown>;
  viewport: Viewport;
  seed: number;
  handoff: MotionHandoff;
}

export interface RenderRequest extends RenderInput {
  shotId: string;
  durationInFrames: number;
  /** Force an alpha (transparent background) frame for cache baking. */
  transparent?: boolean;
}

function assertNormalized(value: unknown, label: string): void {
  if (typeof value !== 'number' || !Number.isFinite(value) || value < 0 || value > 1) {
    throw new Error(`${label} must be normalized`);
  }
}

export function assertDeterministicRenderInput(input: RenderInput): void {
  if (!Number.isSafeInteger(input.frame) || input.frame < 0) {
    throw new Error('frame must be a non-negative safe integer');
  }
  if (!Number.isSafeInteger(input.fpsNumerator) || input.fpsNumerator <= 0) {
    throw new Error('fpsNumerator must be a positive safe integer');
  }
  if (!Number.isSafeInteger(input.fpsDenominator) || input.fpsDenominator <= 0) {
    throw new Error('fpsDenominator must be a positive safe integer');
  }
  if (input.durationInFrames !== undefined) {
    if (!Number.isSafeInteger(input.durationInFrames) || input.durationInFrames <= 0) {
      throw new Error('durationInFrames must be a positive safe integer');
    }
    if (input.frame >= input.durationInFrames) {
      throw new Error('frame must be < durationInFrames');
    }
  }
  if (!Number.isSafeInteger(input.seed) || input.seed < 0 || input.seed > 0xffffffff) {
    throw new Error('seed must be an unsigned 32-bit integer');
  }
  if (!Number.isSafeInteger(input.viewport.width) || input.viewport.width <= 0) {
    throw new Error('viewport.width must be a positive safe integer');
  }
  if (!Number.isSafeInteger(input.viewport.height) || input.viewport.height <= 0) {
    throw new Error('viewport.height must be a positive safe integer');
  }
  if (!['16:9', '9:16', '1:1'].includes(input.viewport.orientation)) {
    throw new Error('viewport.orientation must be 16:9, 9:16 or 1:1');
  }
  if (input.viewport.safeArea) {
    const s = input.viewport.safeArea;
    for (const side of ['top', 'right', 'bottom', 'left'] as const) assertNormalized(s[side], `viewport.safeArea.${side}`);
    if (s.left + s.right >= 1 || s.top + s.bottom >= 1) throw new Error('viewport.safeArea has no interior');
  }
  if (!input.props || typeof input.props !== 'object' || Array.isArray(input.props)) {
    throw new Error('props must be an object');
  }
  if (!input.handoff || typeof input.handoff !== 'object') throw new Error('handoff must be an object');
  assertNormalized(input.handoff.focusX, 'handoff focus coordinates');
  assertNormalized(input.handoff.focusY, 'handoff focus coordinates');
  assertNormalized(input.handoff.momentum, 'handoff momentum');
}

/** Stable JSON key of the raw determinant tuple (M0-compatible). */
export function createRenderKey(input: RenderInput): string {
  assertDeterministicRenderInput(input);
  return JSON.stringify([
    input.frame,
    input.fpsNumerator,
    input.fpsDenominator,
    input.props,
    input.viewport,
    input.seed,
    input.handoff,
    input.durationInFrames ?? null,
  ]);
}

/** Exact frame → i64 microsecond string: floor(frame * 1e6 * den / num). */
export function frameToMicros(frame: number, fpsNumerator: number, fpsDenominator: number): string {
  const value = (BigInt(frame) * 1_000_000n * BigInt(fpsDenominator)) / BigInt(fpsNumerator);
  return value.toString(10);
}

/** Frame index containing `micros` (floor). */
export function microsToFrame(micros: bigint | string, fpsNumerator: number, fpsDenominator: number): number {
  const m = typeof micros === 'bigint' ? micros : BigInt(micros);
  return Number((m * BigInt(fpsNumerator)) / (1_000_000n * BigInt(fpsDenominator)));
}

/** Number of whole frames a clip of `micros` spans (at least 1). */
export function durationInFramesFromMicros(micros: bigint | string, fpsNumerator: number, fpsDenominator: number): number {
  const m = typeof micros === 'bigint' ? micros : BigInt(micros);
  const frames = (m * BigInt(fpsNumerator) + 1_000_000n * BigInt(fpsDenominator) - 1n) / (1_000_000n * BigInt(fpsDenominator));
  return Math.max(1, Number(frames));
}
