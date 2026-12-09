/** Launch orientations, canonical canvases, safe areas and responsive units. */
import type { Rect } from '../math/geometry';

export type Orientation = '16:9' | '9:16' | '1:1';
export const ORIENTATIONS: readonly Orientation[] = ['16:9', '9:16', '1:1'];

export interface SafeAreaInsets {
  top: number;
  right: number;
  bottom: number;
  left: number;
}

export interface Viewport {
  width: number;
  height: number;
  orientation: Orientation;
  /** Normalized insets; defaults to the orientation preset (matches project canvases). */
  safeArea?: SafeAreaInsets;
}

/** Mirrors the canvases in packages/contracts/fixtures/project.valid.json. */
export const SAFE_AREA_PRESETS: Record<Orientation, SafeAreaInsets> = {
  '16:9': { top: 0.05, right: 0.05, bottom: 0.05, left: 0.05 },
  '9:16': { top: 0.12, right: 0.08, bottom: 0.16, left: 0.08 },
  '1:1': { top: 0.08, right: 0.08, bottom: 0.08, left: 0.08 },
};

export const CANONICAL_SIZES: Record<Orientation, { width: number; height: number }> = {
  '16:9': { width: 1920, height: 1080 },
  '9:16': { width: 1080, height: 1920 },
  '1:1': { width: 1080, height: 1080 },
};

export function canonicalViewport(orientation: Orientation, scale = 1): Viewport {
  const size = CANONICAL_SIZES[orientation];
  return { width: Math.round(size.width * scale), height: Math.round(size.height * scale), orientation };
}

export function orientationOf(width: number, height: number): Orientation {
  const ratio = width / height;
  if (Math.abs(ratio - 1) < 0.08) return '1:1';
  return ratio > 1 ? '16:9' : '9:16';
}

export function safeAreaOf(viewport: Viewport): SafeAreaInsets {
  return viewport.safeArea ?? SAFE_AREA_PRESETS[viewport.orientation];
}

export function safeRect(viewport: Viewport): Rect {
  const s = safeAreaOf(viewport);
  const x = viewport.width * s.left;
  const y = viewport.height * s.top;
  return { x, y, width: viewport.width * (1 - s.left - s.right), height: viewport.height * (1 - s.top - s.bottom) };
}

/** Responsive unit: 1 at the canonical 1080-short-side canvases. */
export function unitOf(viewport: Viewport): number {
  return Math.min(viewport.width, viewport.height) / 1080;
}

/** Column grid inside the safe rect. */
export function columns(safe: Rect, count: number, gutter: number): Array<{ x: number; width: number }> {
  const width = (safe.width - gutter * (count - 1)) / count;
  return Array.from({ length: count }, (_, i) => ({ x: safe.x + i * (width + gutter), width }));
}

export function spanColumns(safe: Rect, count: number, gutter: number, start: number, span: number): { x: number; width: number } {
  const cols = columns(safe, count, gutter);
  const first = cols[Math.max(0, Math.min(count - 1, start))]!;
  const last = cols[Math.max(0, Math.min(count - 1, start + span - 1))]!;
  return { x: first.x, width: last.x + last.width - first.x };
}
