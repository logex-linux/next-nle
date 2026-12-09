/**
 * Physical spring evaluated in closed form (damped harmonic oscillator).
 * No numeric integration, so value(frame) never depends on previously rendered frames.
 */

export interface SpringConfig {
  mass: number;
  stiffness: number;
  damping: number;
}

export const SpringPresets = {
  /** Quick, no overshoot: UI panels, chips. */
  snappy: { mass: 1, stiffness: 260, damping: 32 },
  /** Gentle overshoot: kinetic type, cards. */
  bouncy: { mass: 1, stiffness: 180, damping: 14 },
  /** Heavy and smooth: camera, hero objects. */
  heavy: { mass: 1.6, stiffness: 120, damping: 26 },
  /** Critically damped feel for numeric counters. */
  settle: { mass: 1, stiffness: 140, damping: 24 },
} satisfies Record<string, SpringConfig>;

export interface SpringInput {
  frame: number;
  fps: number;
  config?: SpringConfig;
  /** Frames to wait before the spring starts. */
  delay?: number;
  from?: number;
  to?: number;
  /** Initial velocity in (to - from) units per second. */
  velocity?: number;
}

/** Normalized displacement (0 -> 1) at time t seconds. */
export function springProgress(t: number, config: SpringConfig, velocity = 0): number {
  if (t <= 0) return 0;
  const { mass, stiffness, damping } = config;
  const omega0 = Math.sqrt(stiffness / mass);
  const zeta = damping / (2 * Math.sqrt(stiffness * mass));
  // x(t) is the offset from target; x(0) = -1, x'(0) = velocity.
  const x0 = -1;
  const v0 = velocity;
  let x: number;
  if (zeta < 1) {
    const omegaD = omega0 * Math.sqrt(1 - zeta * zeta);
    const envelope = Math.exp(-zeta * omega0 * t);
    x = envelope * (x0 * Math.cos(omegaD * t) + ((v0 + zeta * omega0 * x0) / omegaD) * Math.sin(omegaD * t));
  } else if (zeta === 1) {
    x = Math.exp(-omega0 * t) * (x0 + (v0 + omega0 * x0) * t);
  } else {
    const s = omega0 * Math.sqrt(zeta * zeta - 1);
    const r1 = -zeta * omega0 + s;
    const r2 = -zeta * omega0 - s;
    const c2 = (v0 - r1 * x0) / (r2 - r1);
    const c1 = x0 - c2;
    x = c1 * Math.exp(r1 * t) + c2 * Math.exp(r2 * t);
  }
  return 1 + x;
}

export function spring(input: SpringInput): number {
  const config = input.config ?? SpringPresets.snappy;
  const from = input.from ?? 0;
  const to = input.to ?? 1;
  const local = input.frame - (input.delay ?? 0);
  if (local <= 0) return from;
  const p = springProgress(local / input.fps, config, input.velocity ?? 0);
  return from + (to - from) * p;
}

/**
 * First frame (relative to spring start) after which the spring stays within
 * `threshold` of its target. Deterministic frame stepping, capped at 30 s.
 */
export function springSettleFrames(fps: number, config: SpringConfig = SpringPresets.snappy, threshold = 0.001): number {
  const limit = Math.ceil(fps * 30);
  let settledSince = -1;
  for (let f = 0; f <= limit; f += 1) {
    const v = springProgress(f / fps, config);
    if (Math.abs(1 - v) <= threshold) {
      if (settledSince < 0) settledSince = f;
    } else {
      settledSince = -1;
    }
    if (settledSince >= 0 && f - settledSince >= Math.ceil(fps / 4)) return settledSince;
  }
  return limit;
}

/**
 * Spring that is guaranteed to land exactly on `to` by `endFrame`: the residual
 * error is blended away over the last quarter of the window. Used so final freeze
 * frames are pixel-stable.
 */
export function settledSpring(input: SpringInput & { endFrame: number }): number {
  const from = input.from ?? 0;
  const to = input.to ?? 1;
  if (input.frame >= input.endFrame) return to;
  const raw = spring(input);
  const start = input.delay ?? 0;
  const span = input.endFrame - start;
  if (span <= 0) return to;
  const blendStart = start + span * 0.75;
  if (input.frame <= blendStart) return raw;
  const t = (input.frame - blendStart) / (input.endFrame - blendStart);
  const smoothT = t * t * (3 - 2 * t);
  return raw + (to - raw) * smoothT;
}
