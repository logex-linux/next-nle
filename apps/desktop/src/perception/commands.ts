/**
 * M3 perception command builders (C01 §"Immutable perception truth versus
 * review state", §"Cue-to-SFX recommendation and approval", §"Ordered variant
 * matrix and atomic rebase").
 *
 * Every perception mutation is exactly one serializable `EditorCommand` body
 * that travels through `session.dispatch` → `EditorBridge.apply`. The UI never
 * writes `project.perceptionRuns`, a run payload, a confidence, a source
 * identity or the core-derived review journal.
 *
 * `anchorOverridePatch` is the only writable surface of an anchor and it accepts
 * exactly `label`, `startMicros`, `endMicros` and `bbox`. Nothing here can
 * invent an approving actor: an actor is a non-empty string the caller supplies.
 */
import {
  assertConfidence,
  assertPerceptionRect,
  parseI64Micros,
  type AnchorOverrideOperation,
  type AnchorOverridePatch,
  type CommandBody,
  type CueSfxSuggestion,
  type PerceptionRun,
  type PerceptionRunResult,
  type VariantSelection,
} from '@next-nle/contracts';

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[1-8][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;

/** The four reviewable anchor fields. Nothing else is writable through an override. */
export const ANCHOR_OVERRIDE_FIELDS = ['label', 'startMicros', 'endMicros', 'bbox'] as const;
export type AnchorOverrideField = (typeof ANCHOR_OVERRIDE_FIELDS)[number];

/** Rejection raised before anything is dispatched. */
export class PerceptionCommandError extends Error {
  readonly code: string;

  constructor(code: string, message: string) {
    super(message);
    this.name = 'PerceptionCommandError';
    this.code = code;
  }
}

function fail(code: string, message: string): never {
  throw new PerceptionCommandError(code, message);
}

function requireActor(actor: unknown): string {
  if (typeof actor !== 'string' || actor.trim().length === 0) fail('ACTOR_REQUIRED', 'a perception command needs a non-empty actor');
  return actor.trim();
}

function requireUuid(value: unknown, field: string): string {
  if (typeof value !== 'string' || !UUID.test(value)) fail('VALIDATION_FAILED', `${field} must be a UUID`);
  return value;
}

function requireCanonicalMicros(value: unknown, field: string): string {
  if (typeof value !== 'string') fail('VALIDATION_FAILED', `${field} must be a canonical i64 microsecond string`);
  try {
    parseI64Micros(value);
  } catch {
    return fail('VALIDATION_FAILED', `${field} must be a canonical i64 microsecond string`);
  }
  return value;
}

/** Tag a variant selection defensively; the same rules the RPC surface enforces. */
export function assertVariantSelection(value: unknown, field = 'selection'): VariantSelection {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) return fail('VALIDATION_FAILED', `${field} must be base | single | matrix`);
  const selection = value as { kind?: unknown; variantId?: unknown; variantIds?: unknown };
  if (selection.kind === 'base') return { kind: 'base' };
  if (selection.kind === 'single') return { kind: 'single', variantId: requireUuid(selection.variantId, `${field}.variantId`) };
  if (selection.kind === 'matrix') {
    if (!Array.isArray(selection.variantIds) || selection.variantIds.length === 0) fail('VALIDATION_FAILED', `${field}.variantIds must be a non-empty ordered list`);
    const ids = selection.variantIds.map((id, i) => requireUuid(id, `${field}.variantIds[${i}]`));
    if (new Set(ids).size !== ids.length) fail('VALIDATION_FAILED', `${field}.variantIds must be unique`);
    return { kind: 'matrix', variantIds: ids as [string, ...string[]] };
  }
  return fail('VALIDATION_FAILED', `${field} must be base | single | matrix`);
}

function requireRationale(rationale: unknown): string | undefined {
  if (rationale === undefined || rationale === null) return undefined;
  if (typeof rationale !== 'string') fail('VALIDATION_FAILED', 'rationale must be a string when present');
  const trimmed = rationale.trim();
  return trimmed.length === 0 ? undefined : trimmed;
}

function validateOverrideOperation(raw: unknown): AnchorOverrideOperation {
  if (raw === null || typeof raw !== 'object' || Array.isArray(raw)) fail('VALIDATION_FAILED', 'an override operation must be an object');
  const op = raw as { op?: unknown; path?: unknown; value?: unknown };
  const path = op.path;
  if (typeof path !== 'string') fail('VALIDATION_FAILED', 'an override operation needs a path');
  switch (path) {
    case '/label': {
      if (op.op !== 'replace') fail('VALIDATION_FAILED', '/label only supports replace');
      if (typeof op.value !== 'string' || op.value.trim().length === 0) fail('VALIDATION_FAILED', '/label must be a non-empty string');
      return { op: 'replace', path: '/label', value: op.value };
    }
    case '/startMicros':
    case '/endMicros': {
      if (op.op !== 'replace') fail('VALIDATION_FAILED', `${path} only supports replace`);
      return { op: 'replace', path, value: requireCanonicalMicros(op.value, `${path} value`) };
    }
    case '/bbox': {
      if (op.op === 'remove') return { op: 'remove', path: '/bbox' };
      if (op.op !== 'replace' && op.op !== 'add') fail('VALIDATION_FAILED', '/bbox supports replace, add or remove');
      let rect;
      try {
        rect = assertPerceptionRect(op.value, '/bbox value');
      } catch {
        return fail('VALIDATION_FAILED', '/bbox must be a positive, bounded normalized measurement rectangle');
      }
      return { op: op.op, path: '/bbox', value: rect };
    }
    default:
      return fail('VALIDATION_FAILED', `${path} is not a reviewable anchor field`);
  }
}

/**
 * Builds the typed override patch. Only `label`, `startMicros`, `endMicros`
 * and `bbox` are accepted; confidence, source identity, observation kind, run
 * data and the review journal are rejected before anything is dispatched.
 */
export function anchorOverridePatch(operations: readonly unknown[]): AnchorOverridePatch {
  if (!Array.isArray(operations) || operations.length === 0) fail('VALIDATION_FAILED', 'an override patch needs at least one operation');
  const validated = operations.map(validateOverrideOperation);
  return { operations: validated as [AnchorOverrideOperation, ...AnchorOverrideOperation[]] };
}

/** `anchors.propose` — copies one identified observation; core logs the proposal. */
export function proposeAnchorBody(input: { runId: string; observationId: string; actor: string; anchorId?: string }): CommandBody {
  const actor = requireActor(input.actor);
  const runId = requireUuid(input.runId, 'runId');
  const observationId = requireUuid(input.observationId, 'observationId');
  const anchorId = input.anchorId === undefined ? undefined : requireUuid(input.anchorId, 'anchorId');
  return { type: 'anchors.propose', runId, observationId, actor, ...(anchorId === undefined ? {} : { anchorId }) };
}

/** `anchors.review` — an explicit approve / reject with its own actor and event. */
export function reviewAnchorBody(input: { anchorId: string; actor: string; status: 'approved' | 'rejected'; rationale?: string }): CommandBody {
  const actor = requireActor(input.actor);
  const anchorId = requireUuid(input.anchorId, 'anchorId');
  if (input.status !== 'approved' && input.status !== 'rejected') {
    fail('VALIDATION_FAILED', 'a review may only approve or reject; `proposed` is the state a proposal creates');
  }
  const rationale = requireRationale(input.rationale);
  return { type: 'anchors.review', anchorId, actor, status: input.status, ...(rationale === undefined ? {} : { rationale }) };
}

/** `anchors.override` — re-validates the patch before it can reach a bridge. */
export function overrideAnchorBody(input: { anchorId: string; actor: string; patch: AnchorOverridePatch; rationale?: string }): CommandBody {
  const actor = requireActor(input.actor);
  const anchorId = requireUuid(input.anchorId, 'anchorId');
  const operations = input.patch === null || typeof input.patch !== 'object' ? [] : (input.patch as AnchorOverridePatch).operations;
  const patch = anchorOverridePatch(Array.isArray(operations) ? (operations as readonly unknown[]) : []);
  const rationale = requireRationale(input.rationale);
  return { type: 'anchors.override', anchorId, actor, patch, ...(rationale === undefined ? {} : { rationale }) };
}

function validateSuggestion(suggestion: unknown): CueSfxSuggestion {
  if (suggestion === null || typeof suggestion !== 'object' || Array.isArray(suggestion)) fail('VALIDATION_FAILED', 'a cue suggestion must be an object');
  const s = suggestion as Record<string, unknown>;
  for (const field of ['suggestionId', 'projectId', 'runId', 'observationId', 'anchorId', 'canvasId', 'sfxAssetId'] as const) {
    requireUuid(s[field], field);
  }
  if (typeof s.cueId !== 'string' || s.cueId.length === 0) fail('VALIDATION_FAILED', 'cueId must be a non-empty string');
  if (typeof s.reason !== 'string' || s.reason.length === 0) fail('VALIDATION_FAILED', 'reason must be a non-empty string');
  if (typeof s.suggestionHash !== 'string' || !/^sha256:[a-f0-9]{64}$/.test(s.suggestionHash)) fail('VALIDATION_FAILED', 'suggestionHash must be a sha256');
  if (!Number.isInteger(s.sourceRevision) || (s.sourceRevision as number) < 0) fail('VALIDATION_FAILED', 'sourceRevision must be a non-negative integer');
  requireCanonicalMicros(s.atMicros, 'atMicros');
  if (typeof s.gainDb !== 'number' || !Number.isFinite(s.gainDb) || s.gainDb < -60 || s.gainDb > 12) fail('VALIDATION_FAILED', 'gainDb must be a finite number in [-60, 12]');
  try {
    assertConfidence(s.confidence, 'confidence');
  } catch {
    fail('VALIDATION_FAILED', 'confidence must be a finite number in [0, 1]');
  }
  assertVariantSelection(s.selection, 'selection');
  return suggestion as CueSfxSuggestion;
}

/** `cue.accept_suggestion` — carries the complete suggestion and a non-empty actor. */
export function acceptCueSuggestionBody(input: { suggestion: CueSfxSuggestion; actor: string }): CommandBody {
  const actor = requireActor(input.actor);
  const suggestion = validateSuggestion(input.suggestion);
  return { type: 'cue.accept_suggestion', suggestion: structuredClone(suggestion), actor };
}

/** `variants.rebase` — one atomic, ordered, unique id list; never a partial rebase. */
export function rebaseVariantsBody(variantIds: readonly string[]): CommandBody {
  if (!Array.isArray(variantIds) || variantIds.length === 0) fail('VALIDATION_FAILED', 'variants.rebase needs at least one variant id');
  const ids = variantIds.map((id, i) => requireUuid(id, `variantIds[${i}]`));
  if (new Set(ids).size !== ids.length) fail('VALIDATION_FAILED', 'variants.rebase ids must be unique');
  return { type: 'variants.rebase', variantIds: ids as [string, ...string[]] };
}

function validateRun(run: unknown): PerceptionRun {
  if (run === null || typeof run !== 'object' || Array.isArray(run)) fail('VALIDATION_FAILED', 'a perception run must be an object');
  const r = run as Record<string, unknown>;
  requireUuid(r.id, 'run.id');
  requireUuid(r.projectId, 'run.projectId');
  if (typeof r.backend !== 'string' || r.backend.length === 0) fail('VALIDATION_FAILED', 'run.backend must be a non-empty string');
  for (const field of ['algorithmId', 'algorithmVersion', 'backendFingerprint', 'inputFingerprint'] as const) {
    if (typeof r[field] !== 'string' || (r[field] as string).length === 0) fail('VALIDATION_FAILED', `run.${field} must be a non-empty string`);
  }
  if (!Number.isInteger(r.sourceRevision) || (r.sourceRevision as number) < 0) fail('VALIDATION_FAILED', 'run.sourceRevision must be a non-negative integer');
  requireUuid(r.canvasId, 'run.canvasId');
  requireCanonicalMicros(r.analysisMicros, 'run.analysisMicros');
  assertVariantSelection(r.selection, 'run.selection');
  if (!Array.isArray(r.observations)) fail('VALIDATION_FAILED', 'run.observations must be an array');
  for (const [i, observation] of r.observations.entries()) {
    if (observation === null || typeof observation !== 'object') fail('VALIDATION_FAILED', `run.observations[${i}] must be an object`);
    const o = observation as Record<string, unknown>;
    requireUuid(o.observationId, `run.observations[${i}].observationId`);
    try {
      assertConfidence(o.confidence, `run.observations[${i}].confidence`);
    } catch {
      fail('VALIDATION_FAILED', `run.observations[${i}].confidence must be a finite number in [0, 1]`);
    }
    if (o.bbox !== undefined) {
      try {
        assertPerceptionRect(o.bbox, `run.observations[${i}].bbox`);
      } catch {
        fail('VALIDATION_FAILED', `run.observations[${i}].bbox must be a positive, bounded normalized rectangle`);
      }
    }
  }
  return run as PerceptionRun;
}

/**
 * `perception.runs.record` — the only command that adds a run. The admitted
 * handle is an opaque server receipt; the bridge checks it before the command
 * is emitted, so the UI can never self-assert a run.
 */
export function recordRunBody(result: PerceptionRunResult): CommandBody {
  if (result === null || typeof result !== 'object') fail('VALIDATION_FAILED', 'an admitted run result must be an object');
  if (typeof result.runHandle !== 'string' || result.runHandle.length === 0) fail('VALIDATION_FAILED', 'an admitted run result needs its server handle');
  const run = validateRun(result.run);
  return { type: 'perception.runs.record', run: structuredClone(run), runHandle: result.runHandle };
}
