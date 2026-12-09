/**
 * Proxy waveform peaks. Real peaks require decoded audio from Agent A's media
 * pipeline (requested in docs/SYNC.md); until then peaks are a deterministic,
 * seeded envelope keyed by asset hash so the timeline is stable and honest
 * (labelled "proxy" in the track header).
 */
import { fractalNoise1D, hashString } from '@next-nle/motion-engine';

const cache = new Map<string, Float32Array>();
export const PEAKS_PER_SECOND = 50;

export function proxyPeaks(assetKey: string, seconds: number, speech: boolean): Float32Array {
  const n = Math.max(1, Math.ceil(seconds * PEAKS_PER_SECOND));
  const key = `${assetKey}|${n}|${speech ? 1 : 0}`;
  const hit = cache.get(key);
  if (hit) return hit;
  const seed = hashString(assetKey);
  const peaks = new Float32Array(n);
  for (let i = 0; i < n; i += 1) {
    const t = i / PEAKS_PER_SECOND;
    const body = 0.5 + 0.5 * fractalNoise1D(seed, 'env', t * (speech ? 2.2 : 0.6));
    const grain = 0.5 + 0.5 * fractalNoise1D(seed, 'grain', t * 18);
    // Speech: syllabic gating with pauses; music: steadier bed.
    const gate = speech ? Math.max(0, fractalNoise1D(seed, 'gate', t * 3.1) + 0.25) : 1;
    peaks[i] = Math.min(1, (speech ? 0.18 : 0.32) + body * 0.5 * gate + grain * 0.22 * gate);
  }
  if (cache.size > 64) cache.clear();
  cache.set(key, peaks);
  return peaks;
}
