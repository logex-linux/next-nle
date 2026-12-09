/** Ergonomic, pure builders for scene nodes. */
import type { Rect } from '../math/geometry';
import { baselineOffset, inkExtents, type TextBlock } from '../text/layout';
import type { CircleNode, GroupNode, Paint, PathNode, QcMeta, RectNode, SceneNode, TextNode, Transform } from './types';

export function group(children: Array<SceneNode | null | false | undefined>, options: Omit<GroupNode, 'kind' | 'children'> = {}): GroupNode {
  return { kind: 'group', ...options, children: children.filter(Boolean) as SceneNode[] };
}

export function rectNode(r: Rect, options: Omit<RectNode, 'kind' | 'x' | 'y' | 'width' | 'height'> = {}): RectNode {
  return { kind: 'rect', x: r.x, y: r.y, width: r.width, height: r.height, ...options };
}

export function circleNode(cx: number, cy: number, r: number, options: Omit<CircleNode, 'kind' | 'cx' | 'cy' | 'r'> = {}): CircleNode {
  return { kind: 'circle', cx, cy, r, ...options };
}

export function pathNode(d: string, options: Omit<PathNode, 'kind' | 'd'> = {}): PathNode {
  return { kind: 'path', d, ...options };
}

function n(v: number): string {
  return String(Math.round(v * 1000) / 1000);
}

/** Rounded rectangle as a single path, clockwise from top-left (trim-path friendly). */
export function roundedRectPath(r: Rect, radius: number): string {
  const rr = Math.max(0, Math.min(radius, r.width / 2, r.height / 2));
  const { x, y, width: w, height: h } = r;
  if (rr === 0) return `M${n(x)} ${n(y)}H${n(x + w)}V${n(y + h)}H${n(x)}Z`;
  return (
    `M${n(x + rr)} ${n(y)}H${n(x + w - rr)}A${n(rr)} ${n(rr)} 0 0 1 ${n(x + w)} ${n(y + rr)}` +
    `V${n(y + h - rr)}A${n(rr)} ${n(rr)} 0 0 1 ${n(x + w - rr)} ${n(y + h)}` +
    `H${n(x + rr)}A${n(rr)} ${n(rr)} 0 0 1 ${n(x)} ${n(y + h - rr)}` +
    `V${n(y + rr)}A${n(rr)} ${n(rr)} 0 0 1 ${n(x + rr)} ${n(y)}Z`
  );
}

export function circlePath(cx: number, cy: number, r: number): string {
  return `M${n(cx)} ${n(cy - r)}A${n(r)} ${n(r)} 0 1 1 ${n(cx)} ${n(cy + r)}A${n(r)} ${n(r)} 0 1 1 ${n(cx)} ${n(cy - r)}Z`;
}

export function linePath(x1: number, y1: number, x2: number, y2: number): string {
  return `M${n(x1)} ${n(y1)}L${n(x2)} ${n(y2)}`;
}

export function cubicPath(p0: { x: number; y: number }, p1: { x: number; y: number }, p2: { x: number; y: number }, p3: { x: number; y: number }): string {
  return `M${n(p0.x)} ${n(p0.y)}C${n(p1.x)} ${n(p1.y)} ${n(p2.x)} ${n(p2.y)} ${n(p3.x)} ${n(p3.y)}`;
}

export function polylinePath(points: Array<{ x: number; y: number }>): string {
  return points.map((p, i) => `${i === 0 ? 'M' : 'L'}${n(p.x)} ${n(p.y)}`).join('');
}

/** Smooth monotone-ish curve through points (Catmull-Rom → cubic, tension 0.5). */
export function smoothPath(points: Array<{ x: number; y: number }>): string {
  if (points.length < 3) return polylinePath(points);
  let d = `M${n(points[0]!.x)} ${n(points[0]!.y)}`;
  for (let i = 0; i < points.length - 1; i += 1) {
    const p0 = points[i - 1] ?? points[i]!;
    const p1 = points[i]!;
    const p2 = points[i + 1]!;
    const p3 = points[i + 2] ?? p2;
    const c1 = { x: p1.x + (p2.x - p0.x) / 6, y: p1.y + (p2.y - p0.y) / 6 };
    const c2 = { x: p2.x - (p3.x - p1.x) / 6, y: p2.y - (p3.y - p1.y) / 6 };
    d += `C${n(c1.x)} ${n(c1.y)} ${n(c2.x)} ${n(c2.y)} ${n(p2.x)} ${n(p2.y)}`;
  }
  return d;
}

export interface TextPlacement {
  /** Left edge of the block box. */
  x: number;
  /** Top edge of the block box. */
  y: number;
  /** Width of the block box used for alignment (defaults to block.width). */
  width?: number;
  align?: 'start' | 'center' | 'end';
  fill: Paint;
  /** Opaque color behind this text, for contrast QC. */
  backdrop: string;
  id: string;
  critical?: boolean;
  opacity?: number;
  container?: Rect;
  /** Per-line opacity / y-offset hooks for staggered reveals. */
  lineStyle?: (index: number) => { opacity?: number; dy?: number; dx?: number };
}

/** Position of every line (x of line start, baseline y) for a placed block. */
export function lineOrigins(block: TextBlock, placement: Pick<TextPlacement, 'x' | 'y' | 'width' | 'align'>) {
  const boxWidth = placement.width ?? block.width;
  const base = baselineOffset(block);
  return block.lines.map((line, i) => {
    const offset = placement.align === 'center' ? (boxWidth - line.width) / 2 : placement.align === 'end' ? boxWidth - line.width : 0;
    return { x: placement.x + offset, baseline: placement.y + i * block.lineHeightPx + base, width: line.width };
  });
}

/** Ink box (layout-measured) of a placed block. */
export function textBlockBox(block: TextBlock, placement: Pick<TextPlacement, 'x' | 'y' | 'width' | 'align'>): Rect {
  const origins = lineOrigins(block, placement);
  const ink = inkExtents(block.style.size);
  if (origins.length === 0) return { x: placement.x, y: placement.y, width: 0, height: 0 };
  const left = Math.min(...origins.map((o) => o.x));
  const right = Math.max(...origins.map((o) => o.x + o.width));
  const top = origins[0]!.baseline - ink.above;
  const bottom = origins[origins.length - 1]!.baseline + ink.below;
  return { x: left, y: top, width: right - left, height: bottom - top };
}

/** Text block → one TextNode per line, each carrying QC metadata. */
export function textNodes(block: TextBlock, placement: TextPlacement): TextNode[] {
  const origins = lineOrigins(block, placement);
  const ink = inkExtents(block.style.size);
  return block.lines.map((line, i) => {
    const o = origins[i]!;
    const style = placement.lineStyle?.(i) ?? {};
    const x = o.x + (style.dx ?? 0);
    const y = o.baseline + (style.dy ?? 0);
    const qc: QcMeta = {
      id: `${placement.id}:l${i}`,
      role: 'text',
      critical: placement.critical ?? true,
      box: { x, y: y - ink.above, width: line.width, height: ink.above + ink.below },
      text: line.text,
      fontSize: block.style.size,
      fill: placement.fill,
      backdrop: placement.backdrop,
      overflow: block.overflow,
      missingGlyphs: block.missingGlyphs,
      container: placement.container,
      slack: Math.abs(line.runs[line.runs.length - 1]?.letterSpacing ?? 0),
    };
    const opacity = (placement.opacity ?? 1) * (style.opacity ?? 1);
    return { kind: 'text', x, y, size: block.style.size, fill: placement.fill, runs: line.runs, opacity, qc } satisfies TextNode;
  });
}

export function withTransform(node: GroupNode, transform: Transform): GroupNode {
  return { ...node, transform: { ...node.transform, ...transform } };
}
