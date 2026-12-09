/** Deterministic easing curves and frame interpolation (no wall-clock, no CSS timing). */

export type EasingFn = (t: number) => number;

export function clamp(value: number, min = 0, max = 1): number {
  return value < min ? min : value > max ? max : value;
}

export function lerp(a: number, b: number, t: number): number {
  return a + (b - a) * t;
}

/** Normalized progress of `value` inside [start, end], clamped to [0, 1]. */
export function progress(value: number, start: number, end: number): number {
  if (end === start) return value >= end ? 1 : 0;
  return clamp((value - start) / (end - start));
}

/**
 * CSS-compatible cubic-bezier solver. Fixed iteration counts keep it deterministic.
 */
export function cubicBezier(x1: number, y1: number, x2: number, y2: number): EasingFn {
  const cx = 3 * x1;
  const bx = 3 * (x2 - x1) - cx;
  const ax = 1 - cx - bx;
  const cy = 3 * y1;
  const by = 3 * (y2 - y1) - cy;
  const ay = 1 - cy - by;
  const sampleX = (t: number) => ((ax * t + bx) * t + cx) * t;
  const sampleY = (t: number) => ((ay * t + by) * t + cy) * t;
  const sampleDX = (t: number) => (3 * ax * t + 2 * bx) * t + cx;
  const solve = (x: number) => {
    let t = x;
    for (let i = 0; i < 8; i += 1) {
      const err = sampleX(t) - x;
      if (Math.abs(err) < 1e-7) return t;
      const d = sampleDX(t);
      if (Math.abs(d) < 1e-6) break;
      t -= err / d;
    }
    let lo = 0;
    let hi = 1;
    t = x;
    for (let i = 0; i < 32; i += 1) {
      const v = sampleX(t);
      if (Math.abs(v - x) < 1e-7) return t;
      if (x > v) lo = t;
      else hi = t;
      t = (lo + hi) / 2;
    }
    return t;
  };
  return (t: number) => {
    if (t <= 0) return 0;
    if (t >= 1) return 1;
    return sampleY(solve(t));
  };
}

export const Easing = {
  linear: (t: number) => t,
  inQuad: (t: number) => t * t,
  outQuad: (t: number) => 1 - (1 - t) * (1 - t),
  inOutQuad: (t: number) => (t < 0.5 ? 2 * t * t : 1 - Math.pow(-2 * t + 2, 2) / 2),
  inCubic: (t: number) => t * t * t,
  outCubic: (t: number) => 1 - Math.pow(1 - t, 3),
  inOutCubic: (t: number) => (t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2),
  outQuart: (t: number) => 1 - Math.pow(1 - t, 4),
  outQuint: (t: number) => 1 - Math.pow(1 - t, 5),
  outExpo: (t: number) => (t >= 1 ? 1 : 1 - Math.pow(2, -10 * t)),
  inOutExpo: (t: number) =>
    t <= 0 ? 0 : t >= 1 ? 1 : t < 0.5 ? Math.pow(2, 20 * t - 10) / 2 : (2 - Math.pow(2, -20 * t + 10)) / 2,
  outBack: (t: number) => {
    const c1 = 1.70158;
    const c3 = c1 + 1;
    return 1 + c3 * Math.pow(t - 1, 3) + c1 * Math.pow(t - 1, 2);
  },
  /** Material-style emphasized deceleration: confident arrival. */
  emphasized: cubicBezier(0.05, 0.7, 0.1, 1),
  /** Standard product UI curve. */
  standard: cubicBezier(0.2, 0, 0, 1),
  /** Snappy expo-out, used for kinetic type. */
  snappy: cubicBezier(0.16, 1, 0.3, 1),
  /** Gentle in-out for camera moves. */
  camera: cubicBezier(0.45, 0, 0.2, 1),
} satisfies Record<string, EasingFn>;

export type EasingName = keyof typeof Easing;

export interface InterpolateOptions {
  easing?: EasingFn;
  extrapolateLeft?: 'clamp' | 'extend';
  extrapolateRight?: 'clamp' | 'extend';
}

/**
 * Piecewise interpolation over monotonically increasing input stops.
 * Defaults to clamping at both ends, the safe choice for frame-driven motion.
 */
export function interpolate(
  value: number,
  input: readonly number[],
  output: readonly number[],
  options: InterpolateOptions = {},
): number {
  if (input.length !== output.length || input.length < 2) {
    throw new Error('interpolate requires matching input/output stops (>= 2)');
  }
  for (let i = 1; i < input.length; i += 1) {
    if (!(input[i]! >= input[i - 1]!)) throw new Error('interpolate input stops must be non-decreasing');
  }
  const easing = options.easing ?? Easing.linear;
  const last = input.length - 1;
  if (value <= input[0]! && (options.extrapolateLeft ?? 'clamp') === 'clamp') return output[0]!;
  if (value >= input[last]! && (options.extrapolateRight ?? 'clamp') === 'clamp') return output[last]!;
  let seg = 0;
  while (seg < last - 1 && value > input[seg + 1]!) seg += 1;
  const a = input[seg]!;
  const b = input[seg + 1]!;
  const raw = b === a ? 1 : (value - a) / (b - a);
  const t = raw < 0 || raw > 1 ? raw : easing(raw);
  return lerp(output[seg]!, output[seg + 1]!, t);
}

/** Stagger helper: delay (in frames) for item `index` of `count` spread across `spread` frames. */
export function stagger(index: number, count: number, spread: number): number {
  if (count <= 1) return 0;
  return (index / (count - 1)) * spread;
}
