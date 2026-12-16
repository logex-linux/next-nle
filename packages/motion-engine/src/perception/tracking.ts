/**
 * Deterministic temporal anchor tracking (M4 Hybrid Fusion).
 *
 * Pure by construction: no clock, random source, network or ambient state. Samples are
 * canonical i64 microsecond strings; interpolation is linear inside a continuous segment and
 * stops at explicit low-confidence breakpoints. Invalid input throws instead of borrowing a
 * neighboring sample.
 */
export interface TrackingRect {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
}

export interface TrackingSample {
  readonly micros: string;
  readonly bbox: TrackingRect;
  readonly confidence: number;
  /** Explicit discontinuity before this sample; the previous segment never interpolates across it. */
  readonly breakBefore?: boolean;
}

export interface TrackingResult {
  readonly bbox: TrackingRect;
  readonly confidence: number;
  readonly segmentStartMicros: string;
  readonly segmentEndMicros: string;
  readonly interpolated: boolean;
  readonly lowConfidence: boolean;
}

const CANONICAL = /^(0|[1-9][0-9]*)$/;
const I64_MAX = 9223372036854775807n;
const RATIO_SCALE = 1_000_000_000_000n;
const EPSILON = 1e-9;

function canonicalMicros(value: string): bigint {
  if (typeof value !== 'string' || !CANONICAL.test(value)) throw new Error('TRACKING_INVALID_TIME');
  const parsed = BigInt(value);
  if (parsed > I64_MAX) throw new Error('TRACKING_INVALID_TIME');
  return parsed;
}

function validRect(rect: TrackingRect): void {
  if (!rect || ![rect.x, rect.y, rect.width, rect.height].every((v) => Number.isFinite(v)) || rect.width <= 0 || rect.height <= 0 || rect.x < 0 || rect.y < 0 || rect.x + rect.width > 1 + EPSILON || rect.y + rect.height > 1 + EPSILON) {
    throw new Error('TRACKING_INVALID_RECT');
  }
}

export function normalizeTrackingSamples(samples: readonly TrackingSample[]): readonly TrackingSample[] {
  const sorted = [...samples].sort((a, b) => {
    const ta = canonicalMicros(a.micros);
    const tb = canonicalMicros(b.micros);
    return ta < tb ? -1 : ta > tb ? 1 : 0;
  });
  let previous: bigint | null = null;
  for (const sample of sorted) {
    const time = canonicalMicros(sample.micros);
    if (previous !== null && time <= previous) throw new Error('TRACKING_DUPLICATE_TIME');
    if (!Number.isFinite(sample.confidence) || sample.confidence < 0 || sample.confidence > 1) throw new Error('TRACKING_INVALID_CONFIDENCE');
    validRect(sample.bbox);
    previous = time;
  }
  return sorted;
}

/** Clip-local tracking payload as stored on a template clip's props. */
export interface TrackingPayload {
  /** Clip start micros the samples are local to (must equal `clip.startMicros`). */
  readonly clipStartMicros: string;
  readonly samples: readonly TrackingSample[];
  readonly fallback?: 'static' | 'hold';
}

export interface ResolvedTrackedTarget {
  readonly bbox: TrackingRect;
  readonly source: 'tracking' | 'hold' | 'static';
  readonly lowConfidence: boolean;
}

/**
 * Resolve the tracked subject bbox at a clip-local microsecond time.
 *
 * - A clean interpolation is `source: 'tracking'`.
 * - A low-confidence interpolation is `hold` or `static` per `fallback`
 *   (default `static`), never silently trusted.
 * - Outside a continuous segment (gaps, `breakBefore`, before the first or
 *   after the last sample) `hold` keeps the latest sample at or before the
 *   requested time (BigInt comparison, no float precision loss); otherwise the
 *   caller's static rect is returned.
 */
export function resolveTrackedTarget(
  tracking: TrackingPayload | undefined,
  localMicros: string,
  fallback: TrackingRect,
): ResolvedTrackedTarget {
  const target = canonicalMicros(localMicros);
  const staticResult = (): ResolvedTrackedTarget => ({ bbox: { ...fallback }, source: 'static', lowConfidence: false });
  if (!tracking) return staticResult();
  canonicalMicros(tracking.clipStartMicros);
  if (tracking.samples.length === 0) return staticResult();
  const ordered = normalizeTrackingSamples(tracking.samples);
  const result = interpolateTracking(ordered, localMicros);
  const mode = tracking.fallback ?? 'static';
  if (result) {
    if (!result.lowConfidence) {
      return { bbox: { ...result.bbox }, source: 'tracking', lowConfidence: false };
    }
    if (mode === 'hold') return { bbox: { ...result.bbox }, source: 'hold', lowConfidence: true };
    return staticResult();
  }
  if (mode === 'hold') {
    let held: TrackingSample | null = null;
    for (const sample of ordered) {
      if (canonicalMicros(sample.micros) > target) break;
      held = sample;
    }
    if (held) {
      return { bbox: { ...held.bbox }, source: 'hold', lowConfidence: held.confidence < 0.5 };
    }
  }
  return staticResult();
}

/** Interpolate the subject bbox at an exact canonical microsecond time. */
export function interpolateTracking(samples: readonly TrackingSample[], micros: string): TrackingResult | null {
  const target = canonicalMicros(micros);
  const ordered = normalizeTrackingSamples(samples);
  if (ordered.length === 0) return null;
  let index = ordered.findIndex((sample) => canonicalMicros(sample.micros) > target);
  if (index === -1) index = ordered.length;
  // Find the segment containing target, never crossing a breakBefore boundary.
  const exact = ordered.findIndex((sample) => canonicalMicros(sample.micros) === target);
  if (exact !== -1) {
    const sample = ordered[exact]!;
    return { bbox: sample.bbox, confidence: sample.confidence, segmentStartMicros: sample.micros, segmentEndMicros: sample.micros, interpolated: false, lowConfidence: sample.confidence < 0.5 };
  }
  const leftIndex = index - 1;
  if (leftIndex < 0 || index >= ordered.length) return null;
  const left = ordered[leftIndex]!;
  const right = ordered[index]!;
  if (right.breakBefore === true) return null;
  const leftTime = canonicalMicros(left.micros);
  const rightTime = canonicalMicros(right.micros);
  const span = rightTime - leftTime;
  if (!(span > 0n) || target <= leftTime || target >= rightTime) return null;
  const t = Number(((target - leftTime) * RATIO_SCALE) / span) / Number(RATIO_SCALE);
  const mix = (a: number, b: number) => a + (b - a) * t;
  const bbox: TrackingRect = {
    x: mix(left.bbox.x, right.bbox.x),
    y: mix(left.bbox.y, right.bbox.y),
    width: mix(left.bbox.width, right.bbox.width),
    height: mix(left.bbox.height, right.bbox.height),
  };
  const confidence = Math.min(left.confidence, right.confidence);
  return { bbox, confidence, segmentStartMicros: left.micros, segmentEndMicros: right.micros, interpolated: true, lowConfidence: confidence < 0.5 };
}
