import type { ShotDefinition } from '@next-nle/contracts';
import type { Orientation, SchemaNode, ShotModule, TrackingSample } from '@next-nle/motion-engine';

export type ObjectSchema = SchemaNode & { type: 'object'; properties: Record<string, SchemaNode> };

/** Contract ShotDefinition with schemas typed for the runtime validator. */
export type LibraryShotDefinition = Omit<ShotDefinition, 'propsSchema' | 'handoffSchema' | 'supportedOrientations'> & {
  propsSchema: ObjectSchema;
  handoffSchema: SchemaNode & { type: 'object' };
  supportedOrientations: Orientation[];
};

export interface ShotSamples<P> {
  /** Chinese copy (default props are Chinese-first). */
  zh: Partial<P>;
  /** English copy for bilingual QC. */
  en: Partial<P>;
  /** Long-copy stress case: must still fit without overflow. */
  stress: Partial<P>;
}

export interface LibraryShot<P = Record<string, unknown>> {
  definition: LibraryShotDefinition;
  module: ShotModule<P>;
  samples: ShotSamples<P>;
}

export const ALL_ORIENTATIONS: Orientation[] = ['16:9', '9:16', '1:1'];

export const STANDARD_QUALITY = {
  representativeFrames: 3,
  motionWindows: 1,
  contactSheet: true,
  finalFreezeFrame: true,
} as const;

/** Default incoming focus marker: a short accent rule near the stage center. */
export const DEFAULT_HANDOFF = {
  focusX: 0.5,
  focusY: 0.5,
  momentum: 0.5,
  focusW: 0.06,
  focusH: 0.008,
  radius: 0.004,
  heading: 0,
  zoom: 1,
  stageX: 0,
  stageY: 0,
} as const;

export const RECT_SCHEMA: SchemaNode = {
  type: 'object',
  additionalProperties: false,
  required: ['x', 'y', 'width', 'height'],
  properties: {
    x: { type: 'number', minimum: 0, maximum: 1 },
    y: { type: 'number', minimum: 0, maximum: 1 },
    width: { type: 'number', minimum: 0.01, maximum: 1 },
    height: { type: 'number', minimum: 0.01, maximum: 1 },
  },
};

/**
 * Optional bounded avoidance props produced by
 * `deriveApprovedPerceptionProps` (M3 Sprint 1). Deliberately declared without a
 * `default`: a shot that receives no approved anchor must keep its own defaults
 * byte for byte, so an absent key must stay absent after `applyDefaults`.
 */
export const ADAPTIVE_SCHEMA: SchemaNode = {
  type: 'object',
  title: 'Approved-subject avoidance (derived, read-only)',
  description: 'Bounded avoid rectangle inside the safe area, derived from approved anchors only',
  additionalProperties: false,
  required: ['avoidRect', 'anchorIds', 'inputHash'],
  properties: {
    avoidRect: { ...RECT_SCHEMA, title: 'Avoid rect (normalized)' },
    anchorIds: { type: 'array', minItems: 1, uniqueItems: true, items: { type: 'string', minLength: 1 } },
    inputHash: { type: 'string', pattern: '^sha256:[0-9a-f]{64}$' },
  },
};

export const DEPTH_LAYER_SCHEMA: SchemaNode = {
  type: 'string',
  enum: ['above_subject', 'behind_subject'],
  title: 'Depth layer',
  description: 'Optional template composition variant; clip.depthLayer remains the compositing authority.',
};

export const TRACKING_SCHEMA: SchemaNode = {
  type: 'object',
  title: 'Subject tracking (derived, read-only)',
  additionalProperties: false,
  required: ['clipStartMicros', 'samples'],
  properties: {
    clipStartMicros: { type: 'string', pattern: '^-?(0|[1-9][0-9]*)$', maxLength: 20 },
    samples: {
      type: 'array',
      minItems: 1,
      maxItems: 256,
      items: {
        type: 'object',
        additionalProperties: false,
        required: ['micros', 'bbox', 'confidence'],
        properties: {
          micros: { type: 'string', pattern: '^(0|[1-9][0-9]*)$', maxLength: 20 },
          bbox: RECT_SCHEMA,
          confidence: { type: 'number', minimum: 0, maximum: 1 },
          breakBefore: { type: 'boolean' },
        },
      },
    },
    fallback: { enum: ['static', 'hold'] },
  },
};

/** Clip-local tracking payload for one canvas (same shape as the shared tracking prop). */
export interface CanvasTracking {
  clipStartMicros: string;
  samples: TrackingSample[];
  fallback?: 'static' | 'hold';
}

/** One orientation's derived layout override: the subject box and/or its tracking samples. */
export interface CanvasLayoutEntry {
  target?: { x: number; y: number; width: number; height: number };
  tracking?: CanvasTracking;
}

/** Layout overrides keyed by canvas aspect ratio. Absent keeps the legacy single layout. */
export type PerCanvasLayout = Partial<Record<Orientation, CanvasLayoutEntry>>;

/**
 * One CanvasLayoutEntry: optional subject box and/or tracking samples. Declared without a
 * `default` so a shot that receives no per-canvas layout keeps its own props byte for byte.
 */
export const CANVAS_LAYOUT_ENTRY_SCHEMA: SchemaNode = {
  type: 'object',
  title: 'Per-canvas layout entry (derived, read-only)',
  additionalProperties: false,
  properties: {
    target: { ...RECT_SCHEMA, title: 'Subject box for this canvas (normalized)' },
    tracking: { ...TRACKING_SCHEMA },
  },
};

/**
 * Optional per-canvas layout map (M4 Sprint 2B). 16:9 and 9:16 (and 1:1) carry their own
 * derived subject box / tracking samples so the two canvases never share one layout.
 * Deliberately declared without a `default`: absent keys stay absent after `applyDefaults`.
 */
export const PER_CANVAS_LAYOUT_SCHEMA: SchemaNode = {
  type: 'object',
  title: 'Per-canvas layout (derived, read-only)',
  description: 'Layout overrides keyed by canvas aspect ratio; templates prefer this over the flat target/tracking props',
  additionalProperties: false,
  properties: {
    '16:9': CANVAS_LAYOUT_ENTRY_SCHEMA,
    '9:16': CANVAS_LAYOUT_ENTRY_SCHEMA,
    '1:1': CANVAS_LAYOUT_ENTRY_SCHEMA,
  },
};

export const PLATE_COLORS_SCHEMA: SchemaNode = {
  type: 'array',
  title: 'Plate colors',
  description: 'Dominant colors sampled from the underlying footage frame',
  maxItems: 8,
  items: { type: 'string', pattern: '^#[a-fA-F0-9]{6}$' },
};
