import type { ShotDefinition } from '@next-nle/contracts';
import type { Orientation, SchemaNode, ShotModule } from '@next-nle/motion-engine';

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

export const PLATE_COLORS_SCHEMA: SchemaNode = {
  type: 'array',
  title: 'Plate colors',
  description: 'Dominant colors sampled from the underlying footage frame',
  maxItems: 8,
  items: { type: 'string', pattern: '^#[a-fA-F0-9]{6}$' },
};
