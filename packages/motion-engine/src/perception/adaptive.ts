/**
 * Approved-perception → bounded motion props adapter (M3 Sprint 1, C01
 * §"Approved subject consumption and deterministic motion").
 *
 * Pure by construction: it reads no clock, no random source, no network, no
 * environment and no ambient state. The same declared inputs always produce the
 * same `inputHash`, and any *effective* difference changes it.
 *
 * Only an **approved**, sourced, semantic `subject` anchor that is inside its
 * own interval at the exact requested time may contribute. Raw, proposed,
 * rejected, heuristic (saliency) and unsourced anchors contribute nothing, and
 * an empty result is the empty props object `{}` — never a fabricated box and
 * never a "current time" default.
 *
 * The produced `avoidRect` is a normalized rectangle that lies inside the
 * viewport safe area, stays inside the unit square, has a positive size and
 * strictly avoids every applied subject bbox.
 */
import { canonicalJson, sha256 } from '../hash/sha256';
import { safeAreaOf, type SafeAreaInsets, type Viewport } from '../layout/viewport';

/** Tagged variant selection as the adapter needs it (ordered, unique ids). */
export type AdaptiveVariantSelection =
  | { kind: 'base' }
  | { kind: 'single'; variantId: string }
  | { kind: 'matrix'; variantIds: readonly string[] };

/** Immutable provenance of the run an approved anchor was proposed from. */
export interface AdaptiveAnchorSource {
  readonly runId: string;
  readonly observationId: string;
  readonly inputFingerprint: string;
}

/** Review state as committed by core; only `approved` is consumable. */
export interface AdaptiveAnchorReview {
  readonly status: string;
  readonly actor: string;
  readonly overriddenFields?: readonly string[];
}

/** Normalized measurement rectangle. */
export interface AdaptiveRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/**
 * One anchor with the raw / run / review context the adapter needs. It is a
 * read-only input: the adapter never rewrites it.
 */
export interface AdaptiveAnchorInput {
  readonly anchorId: string;
  readonly kind: string;
  readonly label: string;
  readonly startMicros: string;
  readonly endMicros: string;
  readonly bbox?: AdaptiveRect;
  readonly confidence: number;
  readonly review?: AdaptiveAnchorReview;
  readonly source?: AdaptiveAnchorSource;
  readonly canvasId?: string;
  readonly selection?: AdaptiveVariantSelection;
}

export interface AdaptivePropsInput {
  readonly anchors: readonly AdaptiveAnchorInput[];
  readonly viewport: Viewport;
  /** Exact analysis time, canonical i64 microseconds. */
  readonly micros: string;
  /** Optional explicit canvas scope; an anchor on another canvas is not applied. */
  readonly canvasId?: string;
  /** Optional explicit selection scope; an anchor on another selection is not applied. */
  readonly selection?: AdaptiveVariantSelection;
  /** Optional explicit anchor id; no anchor is ever picked by order. */
  readonly anchorId?: string;
}

/** Bounded avoidance props a declaring shot consumes. */
export interface AdaptiveAvoidance {
  avoidRect: AdaptiveRect;
  anchorIds: string[];
  inputHash: string;
}

export interface AdaptiveProps {
  adaptive?: AdaptiveAvoidance;
}

export interface AdaptivePropsResult {
  props: AdaptiveProps;
  appliedAnchorIds: string[];
  inputHash: string;
}

/** Bumped when the hashed input set changes. */
export const ADAPTIVE_PROPS_VERSION = 'next-nle.motion.adaptive/1';

/**
 * Smallest width/height the consuming shot schema accepts (`RECT_SCHEMA`). A free
 * strip below this extent is not a usable avoidance region, so no props are emitted
 * instead of persisting an avoidRect the shot renderer would reject as PROPS_INVALID.
 */
const MIN_AVOID_EXTENT = 0.01;

const CANONICAL_MICROS = /^(?:0|-?[1-9][0-9]*)$/;
const I64_MIN = -(1n << 63n);
const I64_MAX = (1n << 63n) - 1n;

function parseCanonicalMicros(value: unknown): bigint | null {
  if (typeof value !== 'string' || !CANONICAL_MICROS.test(value)) return null;
  let parsed: bigint;
  try {
    parsed = BigInt(value);
  } catch {
    return null;
  }
  return parsed < I64_MIN || parsed > I64_MAX ? null : parsed;
}

function isUnitInterval(value: unknown): value is number {
  return typeof value === 'number' && Number.isFinite(value) && value >= 0 && value <= 1;
}

function isNonEmptyString(value: unknown): value is string {
  return typeof value === 'string' && value.length > 0;
}

/** A normalized measurement rectangle: finite, inside the unit square, positive size. */
export function isAdaptiveRect(value: unknown): value is AdaptiveRect {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) return false;
  const keys = Object.keys(value as object).sort();
  if (keys.length !== 4 || keys.join(',') !== 'height,width,x,y') return false;
  const rect = value as AdaptiveRect;
  return (
    isUnitInterval(rect.x) &&
    isUnitInterval(rect.y) &&
    isUnitInterval(rect.width) &&
    isUnitInterval(rect.height) &&
    rect.width > 0 &&
    rect.height > 0 &&
    rect.x + rect.width <= 1 &&
    rect.y + rect.height <= 1
  );
}

/** Strict interior overlap; edge-touching rectangles do not overlap. */
export function rectsOverlap(a: AdaptiveRect, b: AdaptiveRect): boolean {
  return a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;
}

function sameSelection(a: AdaptiveVariantSelection | undefined, b: AdaptiveVariantSelection | undefined): boolean {
  if (a === undefined || b === undefined) return a === b;
  return canonicalJson(a) === canonicalJson(b);
}

function isEligible(anchor: AdaptiveAnchorInput, input: AdaptivePropsInput, at: bigint): boolean {
  if (anchor === null || typeof anchor !== 'object') return false;
  if (!isNonEmptyString(anchor.anchorId)) return false;
  if (anchor.kind !== 'subject') return false;
  if (!isUnitInterval(anchor.confidence)) return false;
  const review = anchor.review;
  if (!review || review.status !== 'approved' || !isNonEmptyString(review.actor)) return false;
  const source = anchor.source;
  if (!source || !isNonEmptyString(source.runId) || !isNonEmptyString(source.observationId) || !isNonEmptyString(source.inputFingerprint)) return false;
  if (!isAdaptiveRect(anchor.bbox)) return false;
  const start = parseCanonicalMicros(anchor.startMicros);
  const end = parseCanonicalMicros(anchor.endMicros);
  if (start === null || end === null || end <= start) return false;
  // Inclusive start, exclusive end — an anchor never leaks past its own interval.
  if (at < start || at >= end) return false;
  if (input.anchorId !== undefined && anchor.anchorId !== input.anchorId) return false;
  if (input.canvasId !== undefined && anchor.canvasId !== input.canvasId) return false;
  // An explicit selection scope is fail-closed: an anchor without its own selection
  // identity cannot prove it was approved under the requested selection.
  if (input.selection !== undefined && (anchor.selection === undefined || !sameSelection(anchor.selection, input.selection))) return false;
  return true;
}

function sortedUnique(values: number[]): number[] {
  const seen = new Set<number>();
  for (const value of values) if (Number.isFinite(value)) seen.add(value);
  return [...seen].sort((a, b) => (a < b ? -1 : a > b ? 1 : 0));
}

/**
 * Largest axis-aligned rectangle inside `safe` that strictly avoids every
 * obstacle. Deterministic: ties break on smaller x, then smaller y, then wider
 * width. Returns `null` when the safe area has no interior or nothing is free.
 */
export function largestFreeRect(safe: AdaptiveRect, obstacles: readonly AdaptiveRect[]): AdaptiveRect | null {
  if (!isAdaptiveRect(safe)) return null;
  const x0 = safe.x;
  const x1 = safe.x + safe.width;
  const y0 = safe.y;
  const y1 = safe.y + safe.height;
  if (!(x1 > x0) || !(y1 > y0)) return null;

  const cutsX = sortedUnique([x0, x1, ...obstacles.flatMap((o) => [o.x, o.x + o.width]).filter((v) => v > x0 && v < x1)]);
  const cutsY = sortedUnique([y0, y1, ...obstacles.flatMap((o) => [o.y, o.y + o.height]).filter((v) => v > y0 && v < y1)]);
  const nx = cutsX.length - 1;
  const ny = cutsY.length - 1;
  if (nx <= 0 || ny <= 0) return null;

  const free: boolean[][] = [];
  for (let i = 0; i < nx; i += 1) {
    const column: boolean[] = [];
    const cell: AdaptiveRect = { x: cutsX[i]!, y: 0, width: cutsX[i + 1]! - cutsX[i]!, height: 0 };
    for (let j = 0; j < ny; j += 1) {
      const rect: AdaptiveRect = { x: cell.x, y: cutsY[j]!, width: cell.width, height: cutsY[j + 1]! - cutsY[j]! };
      column.push(rect.width > 0 && rect.height > 0 && !obstacles.some((o) => rectsOverlap(rect, o)));
    }
    free.push(column);
  }

  let best: AdaptiveRect | null = null;
  let bestArea = 0;
  const consider = (rect: AdaptiveRect) => {
    if (!(rect.width > 0) || !(rect.height > 0)) return;
    const area = rect.width * rect.height;
    if (!Number.isFinite(area) || area <= 0) return;
    if (best === null) {
      best = rect;
      bestArea = area;
      return;
    }
    if (area > bestArea) {
      best = rect;
      bestArea = area;
      return;
    }
    if (area < bestArea) return;
    if (rect.x < best.x || (rect.x === best.x && (rect.y < best.y || (rect.y === best.y && rect.width > best.width)))) {
      best = rect;
    }
  };

  for (let i0 = 0; i0 < nx; i0 += 1) {
    for (let i1 = i0; i1 < nx; i1 += 1) {
      let runStart = -1;
      for (let j = 0; j <= ny; j += 1) {
        let rowFree = false;
        if (j < ny) {
          rowFree = true;
          for (let i = i0; i <= i1; i += 1) {
            if (!free[i]![j]) {
              rowFree = false;
              break;
            }
          }
        }
        if (rowFree && runStart < 0) runStart = j;
        if (!rowFree && runStart >= 0) {
          consider({ x: cutsX[i0]!, y: cutsY[runStart]!, width: cutsX[i1 + 1]! - cutsX[i0]!, height: cutsY[j]! - cutsY[runStart]! });
          runStart = -1;
        }
      }
    }
  }
  return best;
}

/** The safe area as a normalized rectangle inside the unit square. */
export function safeRectNormalized(insets: SafeAreaInsets): AdaptiveRect | null {
  for (const side of ['top', 'right', 'bottom', 'left'] as const) {
    if (!isUnitInterval(insets[side])) return null;
  }
  if (insets.left + insets.right >= 1 || insets.top + insets.bottom >= 1) return null;
  return {
    x: insets.left,
    y: insets.top,
    width: 1 - insets.left - insets.right,
    height: 1 - insets.top - insets.bottom,
  };
}

function hashedAnchor(anchor: AdaptiveAnchorInput) {
  return {
    anchorId: anchor.anchorId,
    kind: anchor.kind,
    label: anchor.label,
    startMicros: anchor.startMicros,
    endMicros: anchor.endMicros,
    bbox: anchor.bbox,
    confidence: anchor.confidence,
    source: anchor.source ? { runId: anchor.source.runId, observationId: anchor.source.observationId, inputFingerprint: anchor.source.inputFingerprint } : null,
    review: anchor.review ? { status: anchor.review.status, actor: anchor.review.actor, overriddenFields: anchor.review.overriddenFields ?? null } : null,
    canvasId: anchor.canvasId ?? null,
    selection: anchor.selection ?? null,
  };
}

/**
 * Derives bounded, safe-area-respecting avoidance props from **approved**
 * anchors only. With no applicable anchor the result is the empty props object,
 * so every existing shot keeps its own defaults byte for byte.
 */
export function deriveApprovedPerceptionProps(input: AdaptivePropsInput): AdaptivePropsResult {
  const at = parseCanonicalMicros(input.micros);
  const insets = safeAreaOf(input.viewport);
  const eligible =
    at === null
      ? []
      : [...input.anchors].filter((anchor): anchor is AdaptiveAnchorInput => isEligible(anchor, input, at)).sort((a, b) => (a.anchorId < b.anchorId ? -1 : a.anchorId > b.anchorId ? 1 : 0));

  const inputHash = sha256(
    canonicalJson({
      version: ADAPTIVE_PROPS_VERSION,
      viewport: {
        width: input.viewport.width,
        height: input.viewport.height,
        orientation: input.viewport.orientation,
        safeArea: { top: insets.top, right: insets.right, bottom: insets.bottom, left: insets.left },
      },
      micros: input.micros,
      canvasId: input.canvasId ?? null,
      selection: input.selection ?? null,
      anchorId: input.anchorId ?? null,
      anchors: eligible.map(hashedAnchor),
    }),
  );

  const safe = safeRectNormalized(insets);
  if (eligible.length === 0 || safe === null) return { props: {}, appliedAnchorIds: [], inputHash };

  const avoid = largestFreeRect(
    safe,
    eligible.map((anchor) => anchor.bbox as AdaptiveRect),
  );
  if (avoid === null || !isAdaptiveRect(avoid) || avoid.width < MIN_AVOID_EXTENT || avoid.height < MIN_AVOID_EXTENT) {
    return { props: {}, appliedAnchorIds: [], inputHash };
  }

  const anchorIds = eligible.map((anchor) => anchor.anchorId);
  return {
    props: { adaptive: { avoidRect: { x: avoid.x, y: avoid.y, width: avoid.width, height: avoid.height }, anchorIds: [...anchorIds], inputHash } },
    appliedAnchorIds: [...anchorIds],
    inputHash,
  };
}
