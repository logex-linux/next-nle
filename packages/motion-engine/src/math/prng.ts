/**
 * Seeded, stateless pseudo-randomness. Every value derives from an explicit seed
 * plus stable keys, so seeking to any frame reproduces the exact same output.
 * Uses only 32-bit integer ops (Math.imul, >>>), which are exact in every JS engine.
 */

const UINT32 = 0x1_0000_0000;

/** FNV-1a over UTF-16 code units, then avalanche. Stable across engines. */
export function hashString(value: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < value.length; i += 1) {
    h ^= value.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return fmix32(h);
}

/** Murmur3 finalizer. */
export function fmix32(input: number): number {
  let h = input >>> 0;
  h ^= h >>> 16;
  h = Math.imul(h, 0x85ebca6b);
  h ^= h >>> 13;
  h = Math.imul(h, 0xc2b2ae35);
  h ^= h >>> 16;
  return h >>> 0;
}

/** Combine a seed with integer or string keys into one uint32. */
export function hash32(seed: number, ...keys: Array<number | string>): number {
  let h = fmix32((seed >>> 0) ^ 0x9e3779b9);
  for (const key of keys) {
    const k = typeof key === 'string' ? hashString(key) : fmix32(Math.trunc(key) | 0);
    h = fmix32(Math.imul(h ^ k, 0x27d4eb2d) + 0x165667b1);
  }
  return h >>> 0;
}

/** Uniform float in [0, 1) for (seed, keys). */
export function random01(seed: number, ...keys: Array<number | string>): number {
  return hash32(seed, ...keys) / UINT32;
}

/** Uniform float in [min, max). */
export function randomRange(seed: number, min: number, max: number, ...keys: Array<number | string>): number {
  return min + (max - min) * random01(seed, ...keys);
}

/** Sequential generator (mulberry32) for loops that need many draws from one key. */
export function createRng(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / UINT32;
  };
}

function smooth(t: number): number {
  return t * t * (3 - 2 * t);
}

/**
 * Seeded 1D value noise in [-1, 1]. Lattice values come from hash32, so the
 * curve is continuous in x and identical for identical (seed, channel, x).
 */
export function valueNoise1D(seed: number, channel: number | string, x: number): number {
  const i = Math.floor(x);
  const f = x - i;
  const a = random01(seed, channel, i) * 2 - 1;
  const b = random01(seed, channel, i + 1) * 2 - 1;
  return a + (b - a) * smooth(f);
}

/** Two-octave fractal noise in roughly [-1, 1]. */
export function fractalNoise1D(seed: number, channel: number | string, x: number): number {
  return valueNoise1D(seed, channel, x) * 0.67 + valueNoise1D(seed, `${channel}:o2`, x * 2.03) * 0.33;
}
