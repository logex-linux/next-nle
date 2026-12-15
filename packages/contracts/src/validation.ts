import type { NormalizedRect, PerceptionRect } from './generated/project';

/**
 * Pure-data boundary checks shared by UI and Node consumers.
 *
 * These helpers implement the numeric semantics that JSON Schema draft-07 cannot express
 * (finite numbers, total bounds `x + width <= 1` and `y + height <= 1`, optional positive
 * size for measurement rectangles). They read no DOM, Node, network, environment, clock or
 * random source, and they never mutate their input. `nle-core` and the Rust boundary
 * enforce the same rules independently; generated TypeScript types alone are never
 * sufficient at a trust boundary.
 */

/** Options for {@link isNormalizedRect} and {@link assertNormalizedRect}. */
export interface NormalizedRectCheckOptions {
  /**
   * Reject zero-width or zero-height rectangles. Required for perception and subject
   * measurements; legacy `NormalizedRect` placements keep their zero-size semantics.
   */
  requirePositiveSize?: boolean;
  /** Property path used in the thrown error message. */
  path?: string;
}

/** Raised when a value violates a numeric contract boundary. */
export class ContractBoundaryError extends Error {
  readonly path: string;

  constructor(path: string, reason: string) {
    super(`${path}: ${reason}`);
    this.name = 'ContractBoundaryError';
    this.path = path;
  }
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

/** True when `value` is a finite number inside the closed unit interval `[0, 1]`. */
export function isUnitIntervalNumber(value: unknown): value is number {
  return typeof value === 'number' && Number.isFinite(value) && value >= 0 && value <= 1;
}

/** True when `value` is a valid contract confidence: a finite number in `[0, 1]`. */
export function isConfidence(value: unknown): value is number {
  return isUnitIntervalNumber(value);
}

/** Return `value` when it is a valid confidence, otherwise throw. */
export function assertConfidence(value: unknown, path = 'confidence'): number {
  if (!isConfidence(value)) {
    throw new ContractBoundaryError(path, 'expected a finite number in [0, 1]');
  }
  return value;
}

/**
 * True when `value` is a normalized rectangle: every coordinate is a finite number in
 * `[0, 1]`, the rectangle stays inside the unit square, and (when requested) it has a
 * positive width and height.
 */
export function isNormalizedRect(
  value: unknown,
  options: NormalizedRectCheckOptions = {}
): value is NormalizedRect {
  try {
    assertNormalizedRect(value, options);
    return true;
  } catch {
    return false;
  }
}

/** Return `value` when it is a normalized rectangle, otherwise throw. */
export function assertNormalizedRect(
  value: unknown,
  options: NormalizedRectCheckOptions = {}
): NormalizedRect {
  const path = options.path ?? 'rect';
  if (!isRecord(value)) {
    throw new ContractBoundaryError(path, 'expected an object with x, y, width and height');
  }
  const keys = Object.keys(value).sort();
  if (keys.length !== 4 || keys.join(',') !== 'height,width,x,y') {
    throw new ContractBoundaryError(path, 'expected exactly x, y, width and height');
  }
  for (const key of ['x', 'y', 'width', 'height']) {
    if (!isUnitIntervalNumber(value[key])) {
      throw new ContractBoundaryError(`${path}.${key}`, 'expected a finite number in [0, 1]');
    }
  }
  const rect = value as unknown as NormalizedRect;
  if (options.requirePositiveSize === true && (rect.width <= 0 || rect.height <= 0)) {
    throw new ContractBoundaryError(path, 'expected a positive width and height');
  }
  if (rect.x + rect.width > 1) {
    throw new ContractBoundaryError(`${path}.x`, 'x + width exceeds 1');
  }
  if (rect.y + rect.height > 1) {
    throw new ContractBoundaryError(`${path}.y`, 'y + height exceeds 1');
  }
  return { x: rect.x, y: rect.y, width: rect.width, height: rect.height };
}

/**
 * True when `value` is a valid perception measurement rectangle: every coordinate is a
 * finite number in `[0, 1]`, the rectangle has a positive width and height, and it stays
 * inside the unit square.
 *
 * Perception and subject rectangles are measurements, so positive size is always required.
 * Legacy placements keep using {@link isNormalizedRect} without that requirement.
 */
export function isPerceptionRect(value: unknown, path = 'rect'): value is PerceptionRect {
  try {
    assertPerceptionRect(value, path);
    return true;
  } catch {
    return false;
  }
}

/** Return `value` when it is a valid perception measurement rectangle, otherwise throw. */
export function assertPerceptionRect(value: unknown, path = 'rect'): PerceptionRect {
  return assertNormalizedRect(value, { requirePositiveSize: true, path });
}
