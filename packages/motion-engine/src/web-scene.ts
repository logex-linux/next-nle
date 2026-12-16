// Adapted from OpenFilm (MIT License, Copyright (c) 2026 OpenFilm contributors); see THIRD_PARTY_NOTICES.md.
/**
 * Web Scene (M4 Sprint 2A) — deterministic frame context, override validation and
 * the host-side sandbox/override helpers.
 *
 * A Web Scene is a single self-contained HTML document; this module never touches
 * the network or the file system. Everything here is pure: the frame context is a
 * function of canvas/fps/frame/seed/props/overrides/approved anchors only.
 */
import { canonicalJson, sha256 } from './hash/sha256';
import { safeRect, type Orientation, type SafeAreaInsets, type Viewport } from './layout/viewport';
import type { Rect } from './math/geometry';
import {
  interpolateTracking,
  normalizeTrackingSamples,
  type TrackingRect,
  type TrackingResult,
  type TrackingSample,
} from './perception/tracking';
import { formatSchemaErrors, validateSchema, type SchemaNode } from './schema/validate';

export type WebSceneDepthLayer = 'above_subject' | 'behind_subject';

export const WEB_SCENE_OVERRIDE_PROPERTIES = [
  'value',
  'text',
  'x',
  'y',
  'width',
  'height',
  'fontSize',
  'color',
  'opacity',
  'rotation',
  'scale',
  'visible',
] as const;

export type WebSceneOverrideProperty = (typeof WEB_SCENE_OVERRIDE_PROPERTIES)[number];

export interface WebSceneOverride {
  readonly target: 'template' | 'scene';
  readonly key: string;
  readonly property: WebSceneOverrideProperty;
  readonly value: string | number | boolean;
}

/** Shot prop keys the Web Scene override surface must never touch. */
const STRUCTURAL_TEMPLATE_KEYS = new Set(['depthLayer', 'tracking', 'adaptive']);

export class WebSceneError extends Error {
  readonly code: string;
  constructor(code: string, message: string) {
    super(`${code}: ${message}`);
    this.name = 'WebSceneError';
    this.code = code;
  }
}

function fail(code: string, message: string): never {
  throw new WebSceneError(code, message);
}

function codePointLength(value: string): number {
  let n = 0;
  for (const _ of value) n += 1;
  return n;
}

const CONTROL_CHARS = /[\u0000-\u001f\u007f]/;
const COLOR_CHARS = /^[A-Za-z0-9#(),.% -]{1,64}$/;

function assertScalarValue(value: unknown, label: string): asserts value is string | number | boolean {
  if (typeof value === 'string') {
    if (codePointLength(value) > 2000) fail('OVERRIDE_INVALID', `${label} string must be at most 2000 characters`);
    return;
  }
  if (typeof value === 'number') {
    if (!Number.isFinite(value)) fail('OVERRIDE_INVALID', `${label} number must be finite`);
    return;
  }
  if (typeof value === 'boolean') return;
  fail('OVERRIDE_INVALID', `${label} must be a string, finite number or boolean`);
}

function assertNumber(value: unknown, label: string): asserts value is number {
  if (typeof value !== 'number' || !Number.isFinite(value)) fail('OVERRIDE_INVALID', `${label} must be a finite number`);
}

function validateSceneValue(property: WebSceneOverrideProperty, value: string | number | boolean, label: string): void {
  switch (property) {
    case 'text':
      if (typeof value !== 'string') fail('OVERRIDE_INVALID', `${label} text must be a string`);
      return;
    case 'visible':
      if (typeof value !== 'boolean') fail('OVERRIDE_INVALID', `${label} visible must be a boolean`);
      return;
    case 'color':
      if (typeof value !== 'string' || !COLOR_CHARS.test(value)) {
        fail('OVERRIDE_INVALID', `${label} color must be a safe CSS color (at most 64 characters)`);
      }
      return;
    case 'opacity':
      assertNumber(value, label);
      if (value < 0 || value > 1) fail('OVERRIDE_INVALID', `${label} opacity must be within 0..1`);
      return;
    case 'scale':
      assertNumber(value, label);
      if (value < 0.01 || value > 10) fail('OVERRIDE_INVALID', `${label} scale must be within 0.01..10`);
      return;
    case 'x':
    case 'y':
    case 'width':
    case 'height':
    case 'fontSize':
      assertNumber(value, label);
      if (value < 0) fail('OVERRIDE_INVALID', `${label} ${property} must be >= 0`);
      return;
    case 'rotation':
      assertNumber(value, label);
      return;
    case 'value':
      // Scene `value` is applied as text content, so any scalar is acceptable.
      return;
    default:
      fail('OVERRIDE_INVALID', `${label} unknown property`);
  }
}

/**
 * Validate the raw `overrides` array from the clip. Throws `OVERRIDE_INVALID` on
 * the first problem and returns a normalized copy (unknown keys dropped).
 */
export function validateWebSceneOverrides(overrides: unknown): WebSceneOverride[] {
  if (overrides === undefined || overrides === null) return [];
  if (!Array.isArray(overrides)) fail('OVERRIDE_INVALID', 'overrides must be an array');
  if (overrides.length > 64) fail('OVERRIDE_INVALID', 'overrides must have at most 64 items');
  const seen = new Set<string>();
  const out: WebSceneOverride[] = [];
  overrides.forEach((raw, index) => {
    const label = `overrides[${index}]`;
    if (!raw || typeof raw !== 'object' || Array.isArray(raw)) fail('OVERRIDE_INVALID', `${label} must be an object`);
    const item = raw as Record<string, unknown>;
    const target = item.target;
    if (target !== 'template' && target !== 'scene') fail('OVERRIDE_INVALID', `${label}.target must be template or scene`);
    const key = item.key;
    if (typeof key !== 'string') fail('OVERRIDE_INVALID', `${label}.key must be a string`);
    const keyLength = codePointLength(key);
    if (keyLength < 1 || keyLength > 128) fail('OVERRIDE_INVALID', `${label}.key must be 1..128 characters`);
    if (CONTROL_CHARS.test(key)) fail('OVERRIDE_INVALID', `${label}.key must not contain control characters`);
    const property = item.property;
    if (typeof property !== 'string' || !(WEB_SCENE_OVERRIDE_PROPERTIES as readonly string[]).includes(property)) {
      fail('OVERRIDE_INVALID', `${label}.property is not a supported override property`);
    }
    const prop = property as WebSceneOverrideProperty;
    const value = item.value;
    assertScalarValue(value, `${label}.value`);
    if (target === 'template') {
      if (prop !== 'value') fail('OVERRIDE_INVALID', `${label} template overrides may only set property "value"`);
      if (STRUCTURAL_TEMPLATE_KEYS.has(key)) fail('OVERRIDE_INVALID', `${label}.key "${key}" is not overridable`);
    } else {
      validateSceneValue(prop, value, label);
      if (typeof value === 'boolean' && prop !== 'visible') {
        fail('OVERRIDE_INVALID', `${label} boolean values are only valid for property "visible"`);
      }
    }
    const identity = `${target}\u0000${key}\u0000${prop}`;
    if (seen.has(identity)) fail('OVERRIDE_INVALID', `${label} duplicates (${target}, ${key}, ${prop})`);
    seen.add(identity);
    out.push({ target, key, property: prop, value });
  });
  return out;
}

/**
 * Apply `target: 'template'` value overrides to a shot's props. The merged props
 * are validated against the shot's `propsSchema`; the input object is not mutated.
 */
export function applyTemplateOverrides<P extends Record<string, unknown>>(
  props: P,
  overrides: readonly WebSceneOverride[] | undefined,
  propsSchema: SchemaNode,
): P {
  const merged: Record<string, unknown> = { ...props };
  const list = overrides ?? [];
  if (list.length === 0) return merged as P;
  const declared = propsSchema.properties ?? {};
  let applied = false;
  for (const override of list) {
    if (override.target !== 'template' || override.property !== 'value') continue;
    if (STRUCTURAL_TEMPLATE_KEYS.has(override.key)) {
      fail('OVERRIDE_INVALID', `template prop "${override.key}" is not overridable`);
    }
    if (!(override.key in declared)) {
      fail('OVERRIDE_INVALID', `template prop "${override.key}" is not declared by the shot propsSchema`);
    }
    merged[override.key] = override.value;
    applied = true;
  }
  if (!applied) return merged as P;
  const errors = validateSchema(propsSchema, merged);
  if (errors.length) fail('OVERRIDE_INVALID', `merged props are invalid: ${formatSchemaErrors(errors)}`);
  return merged as P;
}

/**
 * Effective props of a template clip (Sprint 2B P1-07): `rawProps` with every
 * `target: 'template'` override applied and the merged result validated against
 * the shot's `propsSchema`. `target: 'scene'` overrides address the Web Scene
 * DOM and are ignored here — they never change template props.
 *
 * Without a template override the input is returned as a shallow copy and
 * nothing is validated, so a legacy clip keeps its exact previous props bytes
 * (and therefore its determinant/cache key). With overrides the array is
 * validated strictly first (key, structural field, property, duplicate) and the
 * merged props must satisfy `propsSchema`; every failure throws
 * `WebSceneError('OVERRIDE_INVALID')`. The input object is never mutated.
 */
export function resolveTemplateEffectiveProps<P extends Record<string, unknown>>(
  rawProps: P,
  overrides: unknown,
  propsSchema: SchemaNode,
): P {
  if (rawProps === null || typeof rawProps !== 'object' || Array.isArray(rawProps)) {
    fail('OVERRIDE_INVALID', 'rawProps must be an object');
  }
  if (overrides === undefined || overrides === null) return { ...rawProps };
  if (!Array.isArray(overrides)) fail('OVERRIDE_INVALID', 'overrides must be an array');
  // Scene overrides are validated/applied by the admitted host frame, not here;
  // everything else is validated as a template override (so a non-object entry
  // or an unknown target still fails).
  const templateEntries = overrides.filter(
    (item) => !(item && typeof item === 'object' && !Array.isArray(item) && (item as Record<string, unknown>).target === 'scene'),
  );
  if (templateEntries.length === 0) return { ...rawProps };
  return applyTemplateOverrides(rawProps, validateWebSceneOverrides(templateEntries), propsSchema);
}

const CANONICAL_MICROS = /^(0|[1-9][0-9]*)$/;
const I64_MAX = 9223372036854775807n;

function parseMicros(value: unknown, label: string): bigint {
  if (typeof value !== 'string' || !CANONICAL_MICROS.test(value)) fail('WEB_SCENE_INVALID_TIME', `${label} must be canonical microseconds`);
  const parsed = BigInt(value);
  if (parsed > I64_MAX) fail('WEB_SCENE_INVALID_TIME', `${label} exceeds i64 microseconds`);
  return parsed;
}

function assertPositiveInt(value: unknown, label: string): asserts value is number {
  if (!Number.isSafeInteger(value) || (value as number) <= 0) fail('WEB_SCENE_INVALID_INPUT', `${label} must be a positive safe integer`);
}

function microsOfFrame(frame: number, numerator: number, denominator: number): string {
  return ((BigInt(frame) * 1_000_000n * BigInt(denominator)) / BigInt(numerator)).toString(10);
}

function deriveOrientation(width: number, height: number): Orientation {
  if (width === height) return '1:1';
  if (width * 9 === height * 16) return '16:9';
  if (height * 9 === width * 16) return '9:16';
  return fail('WEB_SCENE_ORIENTATION_UNSUPPORTED', `${width}x${height} is not an exact 16:9, 9:16 or 1:1 canvas`);
}

function clone<T>(value: T): T {
  if (Array.isArray(value)) return value.map((item) => clone(item)) as unknown as T;
  if (value && typeof value === 'object') {
    const out: Record<string, unknown> = {};
    for (const [key, item] of Object.entries(value as Record<string, unknown>)) out[key] = clone(item);
    return out as T;
  }
  return value;
}

function deepFreeze<T>(value: T): T {
  if (value && typeof value === 'object' && !Object.isFrozen(value)) {
    Object.freeze(value);
    for (const item of Object.values(value as Record<string, unknown>)) deepFreeze(item);
  }
  return value;
}

export interface WebSceneApprovedAnchor {
  readonly anchorId: string;
  readonly label?: string;
  readonly startMicros: string;
  readonly endMicros: string;
  readonly bbox: TrackingRect;
  readonly confidence: number;
  readonly runId?: string;
  readonly observationId?: string;
  readonly observationStartMicros?: string;
  readonly observationEndMicros?: string;
  readonly breakBefore?: boolean;
}

export interface WebSceneContextInput {
  width: number;
  height: number;
  orientation?: Orientation;
  fps: { numerator: number; denominator: number };
  frameInClip: number;
  durationInFrames?: number;
  durationMicros?: string;
  seed: number;
  props: Record<string, unknown>;
  overrides?: WebSceneOverride[];
  depthLayer?: WebSceneDepthLayer;
  safeArea?: SafeAreaInsets;
  approvedAnchors?: readonly WebSceneApprovedAnchor[];
  clipStartMicros?: string;
  /** Identity of the scene HTML bytes; only used by the context hash. */
  sceneSha256?: string;
}

export interface WebSceneSubject {
  readonly anchorId: string;
  readonly box: TrackingRect;
  readonly confidence: number;
}

export interface WebSceneTracking {
  readonly bbox: TrackingRect;
  readonly confidence: number;
  readonly interpolated: boolean;
  readonly lowConfidence: boolean;
}

export interface WebSceneAnchorSummary {
  readonly anchorId: string;
  readonly startMicros: string;
  readonly endMicros: string;
  readonly bbox: TrackingRect;
  readonly confidence: number;
  readonly runId: string | null;
  readonly observationId: string | null;
}

export interface WebSceneContext {
  readonly width: number;
  readonly height: number;
  readonly fps: { readonly numerator: number; readonly denominator: number };
  readonly orientation: Orientation;
  readonly frameInClip: number;
  readonly timeMicros: string;
  readonly timeSeconds: number;
  readonly durationMicros: string;
  readonly safeArea: SafeAreaInsets;
  readonly safeRect: Rect;
  readonly seed: number;
  readonly props: Record<string, unknown>;
  readonly overrides: readonly WebSceneOverride[];
  readonly depthLayer: WebSceneDepthLayer;
  readonly subject: WebSceneSubject | null;
  readonly tracking: WebSceneTracking | null;
  readonly approvedAnchors: readonly WebSceneAnchorSummary[];
  readonly clipStartMicros: string;
  readonly sceneSha256?: string;
}

function cloneRect(rect: TrackingRect): TrackingRect {
  return { x: rect.x, y: rect.y, width: rect.width, height: rect.height };
}

function validateAnchor(anchor: WebSceneApprovedAnchor, index: number): void {
  const label = `approvedAnchors[${index}]`;
  if (!anchor || typeof anchor !== 'object') fail('WEB_SCENE_ANCHOR_INVALID', `${label} must be an object`);
  if (typeof anchor.anchorId !== 'string' || anchor.anchorId.length === 0) {
    fail('WEB_SCENE_ANCHOR_INVALID', `${label}.anchorId must be a non-empty string`);
  }
  parseMicros(anchor.startMicros, `${label}.startMicros`);
  parseMicros(anchor.endMicros, `${label}.endMicros`);
  if (BigInt(anchor.endMicros) <= BigInt(anchor.startMicros)) fail('WEB_SCENE_ANCHOR_INVALID', `${label} has an empty interval`);
  const bbox = anchor.bbox;
  if (!bbox || ![bbox.x, bbox.y, bbox.width, bbox.height].every((v) => Number.isFinite(v))) {
    fail('WEB_SCENE_ANCHOR_INVALID', `${label}.bbox must contain finite numbers`);
  }
  if (typeof anchor.confidence !== 'number' || !Number.isFinite(anchor.confidence) || anchor.confidence < 0 || anchor.confidence > 1) {
    fail('WEB_SCENE_ANCHOR_INVALID', `${label}.confidence must be within 0..1`);
  }
  if (anchor.observationStartMicros !== undefined) parseMicros(anchor.observationStartMicros, `${label}.observationStartMicros`);
  if (anchor.observationEndMicros !== undefined) parseMicros(anchor.observationEndMicros, `${label}.observationEndMicros`);
}

function anchorSummary(anchor: WebSceneApprovedAnchor): WebSceneAnchorSummary {
  return {
    anchorId: anchor.anchorId,
    startMicros: anchor.startMicros,
    endMicros: anchor.endMicros,
    bbox: cloneRect(anchor.bbox),
    confidence: anchor.confidence,
    runId: anchor.runId ?? null,
    observationId: anchor.observationId ?? null,
  };
}

/**
 * Build the immutable `frame(t, ctx)` context for one Web Scene frame.
 * The returned object (including props/overrides) is deep-frozen and detached
 * from the caller's inputs.
 */
export function buildWebSceneContext(input: WebSceneContextInput): WebSceneContext {
  assertPositiveInt(input.width, 'width');
  assertPositiveInt(input.height, 'height');
  assertPositiveInt(input.fps?.numerator, 'fps.numerator');
  assertPositiveInt(input.fps?.denominator, 'fps.denominator');
  if (!Number.isSafeInteger(input.frameInClip) || input.frameInClip < 0) {
    fail('WEB_SCENE_INVALID_INPUT', 'frameInClip must be a non-negative safe integer');
  }
  if (!Number.isSafeInteger(input.seed) || input.seed < 0 || input.seed > 0xffffffff) {
    fail('WEB_SCENE_INVALID_INPUT', 'seed must be an unsigned 32-bit integer');
  }
  if (!input.props || typeof input.props !== 'object' || Array.isArray(input.props)) {
    fail('WEB_SCENE_INVALID_INPUT', 'props must be an object');
  }
  if (input.durationInFrames !== undefined) {
    if (!Number.isSafeInteger(input.durationInFrames) || input.durationInFrames <= 0) {
      fail('WEB_SCENE_INVALID_INPUT', 'durationInFrames must be a positive safe integer');
    }
  }
  const orientation = input.orientation ?? deriveOrientation(input.width, input.height);
  if (orientation !== '16:9' && orientation !== '9:16' && orientation !== '1:1') {
    fail('WEB_SCENE_ORIENTATION_UNSUPPORTED', `unsupported orientation ${String(orientation)}`);
  }
  const safeArea: SafeAreaInsets = {
    top: input.safeArea?.top ?? 0,
    right: input.safeArea?.right ?? 0,
    bottom: input.safeArea?.bottom ?? 0,
    left: input.safeArea?.left ?? 0,
  };
  for (const side of ['top', 'right', 'bottom', 'left'] as const) {
    const inset = safeArea[side];
    if (typeof inset !== 'number' || !Number.isFinite(inset) || inset < 0 || inset > 1) {
      fail('WEB_SCENE_INVALID_INPUT', `safeArea.${side} must be normalized`);
    }
  }
  if (safeArea.left + safeArea.right >= 1 || safeArea.top + safeArea.bottom >= 1) {
    fail('WEB_SCENE_INVALID_INPUT', 'safeArea has no interior');
  }
  const viewport: Viewport = { width: input.width, height: input.height, orientation, safeArea };
  const localMicros = microsOfFrame(input.frameInClip, input.fps.numerator, input.fps.denominator);
  let durationMicros: string;
  if (input.durationMicros !== undefined) {
    durationMicros = parseMicros(input.durationMicros, 'durationMicros').toString(10);
  } else if (input.durationInFrames !== undefined) {
    durationMicros = microsOfFrame(input.durationInFrames, input.fps.numerator, input.fps.denominator);
  } else {
    durationMicros = '0';
  }
  const clipStartMicros = parseMicros(input.clipStartMicros ?? '0', 'clipStartMicros').toString(10);
  const clipStart = BigInt(clipStartMicros);
  const globalMicros = clipStart + BigInt(localMicros);

  const anchors = input.approvedAnchors ?? [];
  anchors.forEach(validateAnchor);
  const summaries = anchors.map(anchorSummary).sort((a, b) => (a.anchorId < b.anchorId ? -1 : a.anchorId > b.anchorId ? 1 : 0));

  const matches: WebSceneApprovedAnchor[] = [];
  for (const anchor of anchors) {
    const anchorStart = BigInt(anchor.startMicros);
    const anchorEnd = BigInt(anchor.endMicros);
    const observationStart = anchor.observationStartMicros !== undefined ? BigInt(anchor.observationStartMicros) : anchorStart;
    const observationEnd = anchor.observationEndMicros !== undefined ? BigInt(anchor.observationEndMicros) : anchorEnd;
    const start = anchorStart > observationStart ? anchorStart : observationStart;
    const end = anchorEnd < observationEnd ? anchorEnd : observationEnd;
    if (start < end && globalMicros >= start && globalMicros < end) matches.push(anchor);
  }
  matches.sort((a, b) => (a.anchorId < b.anchorId ? -1 : a.anchorId > b.anchorId ? 1 : 0));
  const matched = matches[0];
  const subject: WebSceneSubject | null = matched
    ? { anchorId: matched.anchorId, box: cloneRect(matched.bbox), confidence: matched.confidence }
    : null;

  let tracking: WebSceneTracking | null = null;
  if (matched && matched.runId !== undefined) {
    const sameRun = anchors.filter((anchor) => anchor.runId === matched.runId);
    if (sameRun.length > 1) {
      try {
        const samples: TrackingSample[] = [];
        for (const anchor of sameRun) {
          const micros = BigInt(anchor.startMicros) - clipStart;
          if (micros < 0n) continue;
          samples.push({
            micros: micros.toString(10),
            bbox: cloneRect(anchor.bbox),
            confidence: anchor.confidence,
            ...(anchor.breakBefore === true ? { breakBefore: true } : {}),
          });
        }
        const result: TrackingResult | null = samples.length > 0 ? interpolateTracking(samples, localMicros) : null;
        if (result) {
          tracking = {
            bbox: cloneRect(result.bbox),
            confidence: result.confidence,
            interpolated: result.interpolated,
            lowConfidence: result.lowConfidence,
          };
        }
      } catch {
        tracking = null;
      }
    }
  }

  const overrides = deepFreeze(validateWebSceneOverrides(input.overrides));
  const context: WebSceneContext = {
    width: input.width,
    height: input.height,
    fps: { numerator: input.fps.numerator, denominator: input.fps.denominator },
    orientation,
    frameInClip: input.frameInClip,
    timeMicros: localMicros,
    timeSeconds: Number(localMicros) / 1e6,
    durationMicros,
    safeArea: { ...safeArea },
    safeRect: { ...safeRect(viewport) },
    seed: input.seed,
    props: deepFreeze(clone(input.props)),
    overrides,
    depthLayer: input.depthLayer ?? 'above_subject',
    subject: subject ? deepFreeze(subject) : null,
    tracking: tracking ? deepFreeze(tracking) : null,
    approvedAnchors: deepFreeze(summaries),
    clipStartMicros,
    ...(input.sceneSha256 !== undefined ? { sceneSha256: input.sceneSha256 } : {}),
  };
  return deepFreeze(context);
}

/**
 * Hash the deterministic fields of a Web Scene context. This is a front-end
 * local digest used for cache identity/parity evidence; it is intentionally
 * computed from canonical JSON and is *not* claimed to be byte-identical with
 * the Rust `MgKey`/`scene hash` implementation.
 */
export function hashWebSceneContext(ctx: WebSceneContext): string {
  return sha256(
    canonicalJson({
      version: 1,
      sceneSha256: ctx.sceneSha256 ?? null,
      width: ctx.width,
      height: ctx.height,
      fps: { numerator: ctx.fps.numerator, denominator: ctx.fps.denominator },
      durationMicros: ctx.durationMicros,
      seed: ctx.seed,
      props: ctx.props,
      overrides: ctx.overrides ?? [],
      depthLayer: ctx.depthLayer,
      orientation: ctx.orientation,
      safeArea: ctx.safeArea,
      safeRect: ctx.safeRect,
      approvedSubjects: [...(ctx.approvedAnchors ?? [])].sort((a, b) => (a.anchorId < b.anchorId ? -1 : a.anchorId > b.anchorId ? 1 : 0)),
      subject: ctx.subject,
      tracking: ctx.tracking,
    }),
  );
}

/** Build a context and hash it in one call. */
export function computeWebSceneContextHash(input: WebSceneContextInput): string {
  return hashWebSceneContext(buildWebSceneContext(input));
}

// ---------------------------------------------------------------------------
// Host-side sandbox + DOM overrides
// ---------------------------------------------------------------------------

export interface WebSceneSandbox {
  readonly forbiddenApis: string[];
  restore(): void;
}

const SANDBOX_KEY = '__nleWebSceneSandbox';

function recordForbidden(name: string, forbidden: string[]): never {
  if (!forbidden.includes(name)) forbidden.push(name);
  throw new WebSceneError('WEB_SCENE_NONDETERMINISTIC', `${name} is not available inside a Web Scene`);
}

function patchProperty(target: Record<string, unknown>, key: string, value: unknown, restore: Array<() => void>): void {
  const had = Object.prototype.hasOwnProperty.call(target, key);
  const previous = target[key];
  try {
    target[key] = value;
    restore.push(() => {
      try {
        if (had) target[key] = previous;
        else delete target[key];
      } catch {
        /* frozen host: nothing to restore */
      }
    });
  } catch {
    /* read-only property: skip */
  }
}

function patchAccessor(target: Record<string, unknown>, key: string, name: string, forbidden: string[], restore: Array<() => void>): void {
  const descriptor = Object.getOwnPropertyDescriptor(target, key);
  try {
    Object.defineProperty(target, key, {
      configurable: true,
      enumerable: descriptor?.enumerable ?? true,
      get() {
        recordForbidden(name, forbidden);
      },
    });
    restore.push(() => {
      try {
        if (descriptor) Object.defineProperty(target, key, descriptor);
        else delete target[key];
      } catch {
        /* ignore */
      }
    });
  } catch {
    /* ignore */
  }
}

/**
 * Install fail-closed stubs for every non-deterministic / network API into the
 * given host object (a real `window` or a Node test double). Each call records
 * the API name and throws `WEB_SCENE_NONDETERMINISTIC`.
 */
export function installWebSceneSandbox(win: any, options: { width?: number; height?: number } = {}): WebSceneSandbox {
  const forbidden: string[] = [];
  const restore: Array<() => void> = [];
  if (!win || typeof win !== 'object') fail('WEB_SCENE_UNAVAILABLE', 'a window object is required');

  if (options.width !== undefined) patchProperty(win, 'innerWidth', options.width, restore);
  if (options.height !== undefined) patchProperty(win, 'innerHeight', options.height, restore);

  const deny = (name: string) => () => recordForbidden(name, forbidden);

  // Date: keep parse/UTC (pure), deny now() and construction.
  const RealDate = win.Date ?? Date;
  const ForbiddenDate = function ForbiddenDate(): never {
    return recordForbidden('Date', forbidden);
  } as unknown as Record<string, unknown>;
  ForbiddenDate.parse = RealDate.parse;
  ForbiddenDate.UTC = RealDate.UTC;
  ForbiddenDate.now = deny('Date.now');
  patchProperty(win, 'Date', ForbiddenDate, restore);

  const math = win.Math ?? (win.Math = {});
  patchProperty(math, 'random', deny('Math.random'), restore);

  const performance = win.performance ?? (win.performance = {});
  patchProperty(performance, 'now', deny('performance.now'), restore);

  const crypto = win.crypto ?? (win.crypto = {});
  patchProperty(crypto, 'getRandomValues', deny('crypto.getRandomValues'), restore);
  patchProperty(crypto, 'randomUUID', deny('crypto.randomUUID'), restore);

  for (const name of ['requestAnimationFrame', 'setTimeout', 'setInterval', 'setImmediate', 'queueMicrotask']) {
    patchProperty(win, name, deny(name), restore);
  }
  for (const name of ['fetch', 'XML' + 'HttpRequest', 'WebSocket', 'EventSource', 'Worker', 'SharedWorker', 'open']) {
    patchProperty(win, name, deny(name), restore);
  }

  const navigator = win.navigator;
  if (navigator && typeof navigator === 'object') {
    patchProperty(navigator, 'sendBeacon', deny('navigator.sendBeacon'), restore);
  }
  patchAccessor(win, 'localStorage', 'localStorage', forbidden, restore);
  patchAccessor(win, 'sessionStorage', 'sessionStorage', forbidden, restore);

  const sandbox: WebSceneSandbox = {
    forbiddenApis: forbidden,
    restore() {
      for (const undo of restore.reverse()) undo();
    },
  };
  try {
    Object.defineProperty(win, SANDBOX_KEY, { configurable: true, enumerable: false, value: sandbox });
  } catch {
    /* non-extensible host: the caller keeps the returned controller */
  }
  return sandbox;
}

function existingSandbox(win: any): WebSceneSandbox | undefined {
  return win && typeof win === 'object' ? (win[SANDBOX_KEY] as WebSceneSandbox | undefined) : undefined;
}

export interface WebSceneFrameHost {
  frame(t: number, ctx: unknown): void | Promise<void>;
}

function escapeAttribute(value: string): string {
  return value.replace(/\\/g, '\\\\').replace(/"/g, '\\"');
}

function applySceneOverride(doc: any, override: WebSceneOverride): void {
  if (typeof doc?.querySelectorAll !== 'function') {
    fail('WEB_SCENE_OVERRIDE_INVALID', 'document.querySelectorAll is required for scene overrides');
  }
  const nodes = doc.querySelectorAll(`[data-nle-id="${escapeAttribute(override.key)}"]`);
  const count = typeof nodes?.length === 'number' ? nodes.length : 0;
  if (count !== 1) {
    fail('WEB_SCENE_OVERRIDE_INVALID', `[data-nle-id="${override.key}"] matched ${count} elements (expected exactly 1)`);
  }
  const el = nodes[0] ?? (typeof nodes.item === 'function' ? nodes.item(0) : undefined);
  if (!el) fail('WEB_SCENE_OVERRIDE_INVALID', `[data-nle-id="${override.key}"] is not an element`);
  if (!el.style) el.style = {};
  const style = el.style;
  const value = override.value;
  switch (override.property) {
    case 'text':
    case 'value':
      el.textContent = String(value);
      return;
    case 'visible':
      style.visibility = value === true ? 'visible' : 'hidden';
      return;
    case 'x':
      style.left = `${Number(value)}px`;
      return;
    case 'y':
      style.top = `${Number(value)}px`;
      return;
    case 'width':
      style.width = `${Number(value)}px`;
      return;
    case 'height':
      style.height = `${Number(value)}px`;
      return;
    case 'fontSize':
      style.fontSize = `${Number(value)}px`;
      return;
    case 'opacity':
      style.opacity = String(value);
      return;
    case 'rotation':
      style.transform = `rotate(${Number(value)}deg)`;
      return;
    case 'scale':
      style.transform = `scale(${Number(value)})`;
      return;
    case 'color':
      style.color = String(value);
      return;
    default:
      fail('WEB_SCENE_OVERRIDE_INVALID', `unsupported scene override property ${String(override.property)}`);
  }
}

/**
 * Run one Web Scene frame against a host document. The sandbox is installed on
 * `win` (or reused if already installed), `ctx` is deep-frozen, CSS/WAAPI
 * animations are paused at `t`, and scene overrides are applied in array order.
 */
export async function runWebSceneFrame(
  scene: WebSceneFrameHost,
  t: number,
  ctx: WebSceneContext,
  doc?: any,
  win?: any,
): Promise<{ forbiddenApis: string[] }> {
  const hostWindow = win ?? (globalThis as any).window;
  const hostDoc = doc ?? hostWindow?.document;
  const sandbox = hostWindow ? existingSandbox(hostWindow) ?? installWebSceneSandbox(hostWindow) : undefined;
  const frozen = deepFreeze(ctx);
  await scene.frame(t, frozen);

  if (hostDoc && typeof hostDoc.getAnimations === 'function') {
    for (const animation of hostDoc.getAnimations()) {
      try {
        if (typeof animation?.pause === 'function') animation.pause();
        animation.currentTime = t * 1000;
      } catch {
        /* a finished/removed animation cannot be seeked */
      }
    }
  }

  if (frozen.overrides?.length) {
    for (const override of frozen.overrides) {
      if (override.target === 'scene') applySceneOverride(hostDoc, override);
    }
  }

  const forbiddenApis = sandbox ? [...sandbox.forbiddenApis] : [];
  if (forbiddenApis.length > 0) {
    fail('WEB_SCENE_NONDETERMINISTIC', `forbidden API used: ${forbiddenApis.join(', ')}`);
  }
  return { forbiddenApis };
}

const FORBIDDEN_TAGS = 'canvas,video,audio,iframe,object,embed';

function insideRect(inner: { left: number; top: number; right: number; bottom: number }, outer: { left: number; top: number; right: number; bottom: number }, tolerance = 1): boolean {
  return inner.left >= outer.left - tolerance && inner.top >= outer.top - tolerance && inner.right <= outer.right + tolerance && inner.bottom <= outer.bottom + tolerance;
}

function isOverflowHidden(el: any, win: any): boolean {
  try {
    const style = win?.getComputedStyle ? win.getComputedStyle(el) : el?.style;
    const overflow = style?.overflow;
    return overflow === 'hidden' || overflow === 'clip';
  } catch {
    return false;
  }
}

/**
 * Detect visible DOM text that leaves the canvas or a clipping ancestor.
 * Returns human-readable errors (empty array = OK).
 */
export function checkTextOverflow(doc: any, viewport: { width: number; height: number }): string[] {
  const errors: string[] = [];
  const win = doc?.defaultView;
  const bounds = { left: 0, top: 0, right: viewport.width, bottom: viewport.height };
  if (!doc) return errors;

  if (typeof doc.createTreeWalker === 'function' && typeof doc.createRange === 'function') {
    const walker = doc.createTreeWalker(doc.body ?? doc.documentElement ?? doc, 4);
    let node = typeof walker.nextNode === 'function' ? walker.nextNode() : null;
    while (node) {
      const text = typeof node.textContent === 'string' ? node.textContent : '';
      if (text.trim().length > 0) {
        try {
          const range = doc.createRange();
          range.selectNodeContents(node);
          const rect = range.getBoundingClientRect();
          if (rect && (rect.width > 0 || rect.height > 0)) {
            if (!insideRect(rect, bounds)) {
              errors.push(`WEB_SCENE_TEXT_OVERFLOW: text "${text.slice(0, 40)}" leaves the ${viewport.width}x${viewport.height} viewport`);
            }
            let ancestor = node.parentElement;
            while (ancestor) {
              if (isOverflowHidden(ancestor, win) && typeof ancestor.getBoundingClientRect === 'function') {
                const box = ancestor.getBoundingClientRect();
                if (box && (box.width > 0 || box.height > 0) && !insideRect(rect, box)) {
                  errors.push(`WEB_SCENE_TEXT_OVERFLOW: text "${text.slice(0, 40)}" overflows a hidden ancestor`);
                  break;
                }
              }
              ancestor = ancestor.parentElement;
            }
          }
        } catch {
          /* an unmeasurable node is not evidence of overflow */
        }
      }
      node = typeof walker.nextNode === 'function' ? walker.nextNode() : null;
    }
  }

  if (typeof doc.querySelectorAll === 'function') {
    let elements: any[] = [];
    try {
      elements = Array.from(doc.querySelectorAll('*'));
    } catch {
      elements = [];
    }
    for (const el of elements) {
      const scrollWidth = el?.scrollWidth;
      const clientWidth = el?.clientWidth;
      const scrollHeight = el?.scrollHeight;
      const clientHeight = el?.clientHeight;
      if (typeof scrollWidth === 'number' && typeof clientWidth === 'number' && scrollWidth > clientWidth + 1) {
        errors.push(`WEB_SCENE_TEXT_OVERFLOW: <${String(el.tagName ?? 'node').toLowerCase()}> scrollWidth ${scrollWidth} exceeds clientWidth ${clientWidth}`);
      } else if (typeof scrollHeight === 'number' && typeof clientHeight === 'number' && scrollHeight > clientHeight + 1) {
        errors.push(`WEB_SCENE_TEXT_OVERFLOW: <${String(el.tagName ?? 'node').toLowerCase()}> scrollHeight ${scrollHeight} exceeds clientHeight ${clientHeight}`);
      }
    }
  }
  return errors;
}

/**
 * Detect unsupported content (canvas/media/embedded objects) and generated
 * `::before`/`::after` text. Returns errors (empty array = OK).
 */
export function verifySceneDocument(doc: any): string[] {
  const errors: string[] = [];
  if (!doc) return ['WEB_SCENE_UNAVAILABLE: document is missing'];
  if (typeof doc.querySelectorAll === 'function') {
    let nodes: any[] = [];
    try {
      nodes = Array.from(doc.querySelectorAll(FORBIDDEN_TAGS));
    } catch {
      nodes = [];
    }
    for (const node of nodes) {
      errors.push(`WEB_SCENE_UNSUPPORTED_CONTENT: <${String(node?.tagName ?? 'unknown').toLowerCase()}> is not allowed`);
    }
  }
  const win = doc.defaultView;
  if (win && typeof win.getComputedStyle === 'function' && typeof doc.querySelectorAll === 'function') {
    let elements: any[] = [];
    try {
      elements = Array.from(doc.querySelectorAll('*'));
    } catch {
      elements = [];
    }
    for (const el of elements) {
      for (const pseudo of ['::before', '::after']) {
        try {
          const content = win.getComputedStyle(el, pseudo)?.content;
          if (typeof content === 'string' && content !== '' && content !== 'none' && content !== 'normal') {
            errors.push(`WEB_SCENE_UNSUPPORTED_CONTENT: generated ${pseudo} text is not allowed`);
          }
        } catch {
          /* ignore an unqueryable pseudo element */
        }
      }
    }
  }
  return errors;
}
