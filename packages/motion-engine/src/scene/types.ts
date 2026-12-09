/**
 * Serializable scene graph. A rendered frame is pure data: it can be hashed,
 * diffed for golden regression, analyzed for QC, and serialized to SVG by the
 * single shared serializer used for preview, single-frame inspection, and export.
 */
import type { Rect } from '../math/geometry';
import type { GlyphRun } from '../text/layout';

/** '#RRGGBB', 'none', or 'url(#defId)'. */
export type Paint = string;

export interface Transform {
  x?: number;
  y?: number;
  scale?: number;
  scaleX?: number;
  scaleY?: number;
  /** Degrees, clockwise. */
  rotate?: number;
  /** Pivot for rotate/scale, in local coordinates. */
  originX?: number;
  originY?: number;
}

export type QcRole = 'text' | 'shape' | 'subject' | 'hero' | 'decor';

export interface QcMeta {
  /** Stable id used to track the element across frames (layout-jump QC). */
  id: string;
  role: QcRole;
  /** Safety-critical content must stay inside the safe area when fully visible. */
  critical: boolean;
  /** Local-space box (pre-transform). */
  box: Rect;
  text?: string;
  fontSize?: number;
  /** Text color, for contrast QC. */
  fill?: string;
  /** Declared opaque color directly behind the element, for contrast QC. */
  backdrop?: string;
  overflow?: boolean;
  missingGlyphs?: string[];
  /** Local-space region the element must stay inside (e.g. its card). */
  container?: Rect;
  /** Renderer-dependent extent tolerance in px (e.g. trailing letter-spacing in glyph boxes). */
  slack?: number;
}

interface NodeBase {
  opacity?: number;
  qc?: QcMeta;
  blend?: 'normal' | 'screen' | 'multiply' | 'overlay';
  /** Id of a filter def. */
  filter?: string;
}

export type StageLayer = 'background' | 'outgoing' | 'underlay' | 'hero' | 'content' | 'overlay';

export interface GroupNode extends NodeBase {
  kind: 'group';
  /** Stage layer tag (set by ContinuousStage) so a later shot can reuse this shot's content. */
  layer?: StageLayer;
  transform?: Transform;
  clip?: { x: number; y: number; width: number; height: number; rx?: number };
  children: SceneNode[];
}

export interface RectNode extends NodeBase {
  kind: 'rect';
  x: number;
  y: number;
  width: number;
  height: number;
  rx?: number;
  fill?: Paint;
  stroke?: Paint;
  strokeWidth?: number;
  dash?: number[];
}

export interface CircleNode extends NodeBase {
  kind: 'circle';
  cx: number;
  cy: number;
  r: number;
  fill?: Paint;
  stroke?: Paint;
  strokeWidth?: number;
}

export interface PathNode extends NodeBase {
  kind: 'path';
  d: string;
  fill?: Paint;
  stroke?: Paint;
  strokeWidth?: number;
  cap?: 'butt' | 'round' | 'square';
  join?: 'miter' | 'round' | 'bevel';
  /** Trim path window on normalized length [0, 1]. */
  trim?: { start: number; end: number };
  dash?: number[];
}

export interface TextNode extends NodeBase {
  kind: 'text';
  /** Left edge of the line. */
  x: number;
  /** Baseline. */
  y: number;
  size: number;
  fill: Paint;
  runs: GlyphRun[];
}

export type SceneNode = GroupNode | RectNode | CircleNode | PathNode | TextNode;

export interface GradientStop {
  offset: number;
  color: string;
  opacity?: number;
}

export interface LinearGradientDef {
  kind: 'linearGradient';
  id: string;
  units: 'objectBoundingBox' | 'userSpaceOnUse';
  x1: number;
  y1: number;
  x2: number;
  y2: number;
  stops: GradientStop[];
}

export interface RadialGradientDef {
  kind: 'radialGradient';
  id: string;
  units: 'objectBoundingBox' | 'userSpaceOnUse';
  cx: number;
  cy: number;
  r: number;
  stops: GradientStop[];
}

export interface BlurFilterDef {
  kind: 'blur';
  id: string;
  stdDeviation: number;
}

/** Repeating dot lattice (userSpaceOnUse), offset for continuous stage drift. */
export interface DotGridDef {
  kind: 'dotGrid';
  id: string;
  spacing: number;
  radius: number;
  color: string;
  opacity: number;
  offsetX: number;
  offsetY: number;
}

export type SceneDef = LinearGradientDef | RadialGradientDef | BlurFilterDef | DotGridDef;

export interface Scene {
  width: number;
  height: number;
  /** null renders a transparent (alpha) frame. */
  background: Paint | null;
  defs: SceneDef[];
  root: GroupNode;
}
