/** Geometry primitives shared by layout, stage, and QC. Rects are in viewport pixels. */

export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface Point {
  x: number;
  y: number;
}

export function rect(x: number, y: number, width: number, height: number): Rect {
  return { x, y, width, height };
}

export function rectRight(r: Rect): number {
  return r.x + r.width;
}

export function rectBottom(r: Rect): number {
  return r.y + r.height;
}

export function rectCenter(r: Rect): Point {
  return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
}

export function insetRect(r: Rect, dx: number, dy = dx): Rect {
  return { x: r.x + dx, y: r.y + dy, width: Math.max(0, r.width - dx * 2), height: Math.max(0, r.height - dy * 2) };
}

export function lerpRect(a: Rect, b: Rect, t: number): Rect {
  return {
    x: a.x + (b.x - a.x) * t,
    y: a.y + (b.y - a.y) * t,
    width: a.width + (b.width - a.width) * t,
    height: a.height + (b.height - a.height) * t,
  };
}

export function intersectRect(a: Rect, b: Rect): Rect | null {
  const x = Math.max(a.x, b.x);
  const y = Math.max(a.y, b.y);
  const r = Math.min(rectRight(a), rectRight(b));
  const btm = Math.min(rectBottom(a), rectBottom(b));
  if (r <= x || btm <= y) return null;
  return { x, y, width: r - x, height: btm - y };
}

export function rectArea(r: Rect | null): number {
  return r ? Math.max(0, r.width) * Math.max(0, r.height) : 0;
}

export function containsRect(outer: Rect, inner: Rect, tolerance = 0.5): boolean {
  return (
    inner.x >= outer.x - tolerance &&
    inner.y >= outer.y - tolerance &&
    rectRight(inner) <= rectRight(outer) + tolerance &&
    rectBottom(inner) <= rectBottom(outer) + tolerance
  );
}

export function unionRect(a: Rect, b: Rect): Rect {
  const x = Math.min(a.x, b.x);
  const y = Math.min(a.y, b.y);
  return { x, y, width: Math.max(rectRight(a), rectRight(b)) - x, height: Math.max(rectBottom(a), rectBottom(b)) - y };
}

/** Affine matrix [a, b, c, d, e, f] in SVG order. */
export type Matrix = readonly [number, number, number, number, number, number];

export const IDENTITY: Matrix = [1, 0, 0, 1, 0, 0];

export function multiply(m: Matrix, n: Matrix): Matrix {
  return [
    m[0] * n[0] + m[2] * n[1],
    m[1] * n[0] + m[3] * n[1],
    m[0] * n[2] + m[2] * n[3],
    m[1] * n[2] + m[3] * n[3],
    m[0] * n[4] + m[2] * n[5] + m[4],
    m[1] * n[4] + m[3] * n[5] + m[5],
  ];
}

export function applyMatrix(m: Matrix, p: Point): Point {
  return { x: m[0] * p.x + m[2] * p.y + m[4], y: m[1] * p.x + m[3] * p.y + m[5] };
}

/** Axis-aligned bounds of a rect after transformation. */
export function transformRect(m: Matrix, r: Rect): Rect {
  const pts = [
    applyMatrix(m, { x: r.x, y: r.y }),
    applyMatrix(m, { x: r.x + r.width, y: r.y }),
    applyMatrix(m, { x: r.x, y: r.y + r.height }),
    applyMatrix(m, { x: r.x + r.width, y: r.y + r.height }),
  ];
  const xs = pts.map((p) => p.x);
  const ys = pts.map((p) => p.y);
  const x = Math.min(...xs);
  const y = Math.min(...ys);
  return { x, y, width: Math.max(...xs) - x, height: Math.max(...ys) - y };
}

/** Cubic bezier point. */
export function bezierPoint(p0: Point, p1: Point, p2: Point, p3: Point, t: number): Point {
  const u = 1 - t;
  const a = u * u * u;
  const b = 3 * u * u * t;
  const c = 3 * u * t * t;
  const d = t * t * t;
  return { x: a * p0.x + b * p1.x + c * p2.x + d * p3.x, y: a * p0.y + b * p1.y + c * p2.y + d * p3.y };
}

/**
 * Point at normalized arc length `s` along a cubic bezier, using a fixed
 * 64-sample length table (deterministic, sub-pixel accurate at 1080p).
 */
export function bezierPointAtLength(p0: Point, p1: Point, p2: Point, p3: Point, s: number): Point {
  const samples = 64;
  const lengths = [0];
  let prev = p0;
  for (let i = 1; i <= samples; i += 1) {
    const pt = bezierPoint(p0, p1, p2, p3, i / samples);
    lengths.push(lengths[i - 1]! + Math.hypot(pt.x - prev.x, pt.y - prev.y));
    prev = pt;
  }
  const total = lengths[samples]!;
  const target = Math.min(1, Math.max(0, s)) * total;
  let i = 1;
  while (i < samples && lengths[i]! < target) i += 1;
  const segStart = lengths[i - 1]!;
  const segLen = lengths[i]! - segStart || 1;
  const t = (i - 1 + (target - segStart) / segLen) / samples;
  return bezierPoint(p0, p1, p2, p3, t);
}
