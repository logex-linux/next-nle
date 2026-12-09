/**
 * Handoff protocol — the continuous-space state carried from one MG clip to the
 * next. The required core (focusX, focusY, momentum) matches the v1 contract
 * fixtures; optional fields carry the focal object's geometry, camera, stage
 * drift and palette so the next shot can morph instead of resetting the stage.
 */
import { digestJson } from '../hash/sha256';
import { lerp } from '../math/easing';
import { mixHex, isHexColor } from '../math/color';
import type { Rect } from '../math/geometry';
import type { SchemaNode } from '../schema/validate';
import type { Viewport } from '../layout/viewport';

export interface Handoff {
  /** Focal object center, normalized to viewport width/height. */
  focusX: number;
  focusY: number;
  /** Energy carried into the next shot's entrance (0 calm … 1 kinetic). */
  momentum: number;
  /** Focal object size, normalized to viewport width/height. */
  focusW?: number;
  focusH?: number;
  /** Corner radius normalized to the viewport short side. */
  radius?: number;
  /** Direction of travel in degrees (0 = right, 90 = down). */
  heading?: number;
  /** Camera zoom at the end of the producing shot. */
  zoom?: number;
  /** Accumulated background drift in responsive units. */
  stageX?: number;
  stageY?: number;
  /** Color of the focal object. */
  accent?: string;
  paletteId?: string;
  /** Persistent object label (e.g. the noun being tracked across shots). */
  label?: string;
  /** Focal object fill opacity (0 = outline only). */
  focusFill?: number;
  /** Focal object stroke width, normalized to the viewport short side. */
  focusStroke?: number;
  /** Accent light position (normalized) and strength, so the stage light travels too. */
  glowX?: number;
  glowY?: number;
  glowStrength?: number;
  /** The producing clip, so the next shot can render its settled content as an exiting layer. */
  outgoing?: OutgoingClip;
  [key: string]: unknown;
}

/** Pure descriptor of the previous MG clip (its final frame is re-rendered, never cached state). */
export interface OutgoingClip {
  shotId: string;
  props: Record<string, unknown>;
  seed: number;
  durationInFrames: number;
  fpsNumerator: number;
  fpsDenominator: number;
}

export type ResolvedHandoff = Required<Pick<Handoff, 'focusX' | 'focusY' | 'momentum' | 'focusW' | 'focusH' | 'radius' | 'heading' | 'zoom' | 'stageX' | 'stageY' | 'focusFill' | 'focusStroke'>> &
  Pick<Handoff, 'accent' | 'paletteId' | 'label' | 'outgoing' | 'glowX' | 'glowY' | 'glowStrength'>;

/** Shared handoff schema used by every shot in the library. */
export const HANDOFF_SCHEMA: SchemaNode = {
  type: 'object',
  additionalProperties: false,
  required: ['focusX', 'focusY', 'momentum'],
  properties: {
    focusX: { type: 'number', minimum: 0, maximum: 1, title: 'Focus X' },
    focusY: { type: 'number', minimum: 0, maximum: 1, title: 'Focus Y' },
    momentum: { type: 'number', minimum: 0, maximum: 1, title: 'Momentum' },
    focusW: { type: 'number', minimum: 0, maximum: 1, title: 'Focus width' },
    focusH: { type: 'number', minimum: 0, maximum: 1, title: 'Focus height' },
    radius: { type: 'number', minimum: 0, maximum: 0.5, title: 'Focus radius' },
    heading: { type: 'number', minimum: -360, maximum: 360, title: 'Heading (deg)' },
    zoom: { type: 'number', minimum: 0.25, maximum: 4, title: 'Camera zoom' },
    stageX: { type: 'number', minimum: -10000, maximum: 10000, title: 'Stage drift X' },
    stageY: { type: 'number', minimum: -10000, maximum: 10000, title: 'Stage drift Y' },
    accent: { type: 'string', pattern: '^#[a-fA-F0-9]{6}$', title: 'Focus color' },
    paletteId: { type: 'string', minLength: 1, maxLength: 32, title: 'Palette' },
    label: { type: 'string', maxLength: 48, title: 'Persistent label' },
    focusFill: { type: 'number', minimum: 0, maximum: 1, title: 'Focus fill opacity' },
    focusStroke: { type: 'number', minimum: 0, maximum: 0.05, title: 'Focus stroke width' },
    glowX: { type: 'number', minimum: 0, maximum: 1, title: 'Light X' },
    glowY: { type: 'number', minimum: 0, maximum: 1, title: 'Light Y' },
    glowStrength: { type: 'number', minimum: 0, maximum: 2, title: 'Light strength' },
    outgoing: {
      type: 'object',
      title: 'Outgoing clip',
      additionalProperties: false,
      required: ['shotId', 'props', 'seed', 'durationInFrames', 'fpsNumerator', 'fpsDenominator'],
      properties: {
        shotId: { type: 'string', pattern: '^[a-z][a-z0-9]*(?:-[a-z0-9]+)*$' },
        props: { type: 'object' },
        seed: { type: 'integer', minimum: 0, maximum: 4294967295 },
        durationInFrames: { type: 'integer', minimum: 1, maximum: 1000000 },
        fpsNumerator: { type: 'integer', minimum: 1 },
        fpsDenominator: { type: 'integer', minimum: 1 },
      },
    },
  },
};

export const NEUTRAL_HANDOFF: ResolvedHandoff = {
  focusX: 0.5,
  focusY: 0.5,
  momentum: 0,
  focusW: 0.08,
  focusH: 0.006,
  radius: 0.003,
  heading: 0,
  zoom: 1,
  stageX: 0,
  stageY: 0,
  focusFill: 1,
  focusStroke: 0,
};

export function resolveHandoff(h: Partial<Handoff> | undefined): ResolvedHandoff {
  const src = h ?? {};
  const num = (v: unknown, d: number) => (typeof v === 'number' && Number.isFinite(v) ? v : d);
  return {
    focusX: num(src.focusX, NEUTRAL_HANDOFF.focusX),
    focusY: num(src.focusY, NEUTRAL_HANDOFF.focusY),
    momentum: num(src.momentum, NEUTRAL_HANDOFF.momentum),
    focusW: num(src.focusW, NEUTRAL_HANDOFF.focusW),
    focusH: num(src.focusH, NEUTRAL_HANDOFF.focusH),
    radius: num(src.radius, NEUTRAL_HANDOFF.radius),
    heading: num(src.heading, NEUTRAL_HANDOFF.heading),
    zoom: num(src.zoom, NEUTRAL_HANDOFF.zoom),
    stageX: num(src.stageX, 0),
    stageY: num(src.stageY, 0),
    focusFill: num(src.focusFill, 1),
    focusStroke: num(src.focusStroke, 0),
    accent: isHexColor(src.accent) ? src.accent : undefined,
    paletteId: typeof src.paletteId === 'string' ? src.paletteId : undefined,
    label: typeof src.label === 'string' ? src.label : undefined,
    outgoing: src.outgoing && typeof src.outgoing === 'object' ? (src.outgoing as OutgoingClip) : undefined,
    glowX: typeof src.glowX === 'number' ? src.glowX : undefined,
    glowY: typeof src.glowY === 'number' ? src.glowY : undefined,
    glowStrength: typeof src.glowStrength === 'number' ? src.glowStrength : undefined,
  };
}

/** Focal rect in viewport pixels. */
export function handoffFocusRect(h: ResolvedHandoff, viewport: Viewport): Rect {
  const w = h.focusW * viewport.width;
  const hh = h.focusH * viewport.height;
  return { x: h.focusX * viewport.width - w / 2, y: h.focusY * viewport.height - hh / 2, width: w, height: hh };
}

export function handoffRadiusPx(h: ResolvedHandoff, viewport: Viewport): number {
  return h.radius * Math.min(viewport.width, viewport.height);
}

const round = (v: number, digits = 5) => Math.round(v * 10 ** digits) / 10 ** digits;
const clamp01 = (v: number) => Math.min(1, Math.max(0, v));

/** Encode a pixel rect as normalized handoff focus fields (rounded for stable JSON). */
export function focusFromRect(r: Rect, viewport: Viewport, radiusPx = 0) {
  return {
    focusX: round(clamp01((r.x + r.width / 2) / viewport.width)),
    focusY: round(clamp01((r.y + r.height / 2) / viewport.height)),
    focusW: round(clamp01(r.width / viewport.width)),
    focusH: round(clamp01(r.height / viewport.height)),
    radius: round(Math.min(0.5, radiusPx / Math.min(viewport.width, viewport.height))),
  };
}

export function interpolateHandoff(a: ResolvedHandoff, b: ResolvedHandoff, t: number): ResolvedHandoff {
  return {
    focusX: lerp(a.focusX, b.focusX, t),
    focusY: lerp(a.focusY, b.focusY, t),
    momentum: lerp(a.momentum, b.momentum, t),
    focusW: lerp(a.focusW, b.focusW, t),
    focusH: lerp(a.focusH, b.focusH, t),
    radius: lerp(a.radius, b.radius, t),
    heading: lerp(a.heading, b.heading, t),
    zoom: lerp(a.zoom, b.zoom, t),
    stageX: lerp(a.stageX, b.stageX, t),
    stageY: lerp(a.stageY, b.stageY, t),
    focusFill: lerp(a.focusFill, b.focusFill, t),
    focusStroke: lerp(a.focusStroke, b.focusStroke, t),
    outgoing: t < 0.5 ? a.outgoing : b.outgoing,
    glowX: t < 0.5 ? a.glowX : b.glowX,
    glowY: t < 0.5 ? a.glowY : b.glowY,
    glowStrength: t < 0.5 ? a.glowStrength : b.glowStrength,
    accent: a.accent && b.accent ? mixHex(a.accent, b.accent, t) : (t < 0.5 ? a.accent : b.accent),
    paletteId: t < 0.5 ? a.paletteId : b.paletteId,
    label: t < 0.5 ? a.label : b.label,
  };
}

/** Compact, schema-valid handoff (drops undefined, rounds numbers). */
export function serializeHandoff(h: ResolvedHandoff): Handoff {
  const out: Handoff = {
    focusX: round(clamp01(h.focusX)),
    focusY: round(clamp01(h.focusY)),
    momentum: round(clamp01(h.momentum), 3),
    focusW: round(clamp01(h.focusW)),
    focusH: round(clamp01(h.focusH)),
    radius: round(Math.min(0.5, Math.max(0, h.radius))),
    heading: round(Math.max(-360, Math.min(360, h.heading)), 2),
    zoom: round(Math.max(0.25, Math.min(4, h.zoom)), 4),
    stageX: round(h.stageX, 3),
    stageY: round(h.stageY, 3),
  };
  if (h.focusFill !== 1) out.focusFill = round(clamp01(h.focusFill), 3);
  if (h.focusStroke > 0) out.focusStroke = round(Math.min(0.05, h.focusStroke), 5);
  if (h.glowX !== undefined && h.glowY !== undefined) {
    out.glowX = round(clamp01(h.glowX), 4);
    out.glowY = round(clamp01(h.glowY), 4);
    out.glowStrength = round(Math.min(2, Math.max(0, h.glowStrength ?? 1)), 3);
  }
  if (h.outgoing) out.outgoing = h.outgoing;
  if (h.accent) out.accent = h.accent.toUpperCase();
  if (h.paletteId) out.paletteId = h.paletteId;
  if (h.label) out.label = h.label.slice(0, 48);
  return out;
}

export function handoffDigest(h: Handoff): string {
  return digestJson(h);
}
