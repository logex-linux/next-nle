/**
 * M3 ordered variant matrix (C01 §"Ordered variant matrix and atomic rebase",
 * C02 `VariantMatrixResult` discrimination).
 *
 * The three selections are distinct identities: a one-element matrix is not a
 * single-variant selection and an empty matrix is invalid rather than another
 * spelling of base. A matrix has no single-variant Program / QC / export
 * identity, so it is refused instead of being collapsed.
 *
 * Comparison consumes the native `perception.variants.evaluate_matrix` answer
 * as authoritative data. Nothing here patches a project locally.
 */
import type { VariantConflict, VariantMatrixConflict, VariantMatrixEvaluated, VariantMatrixLayer, VariantMatrixResult, VariantSelection } from '@next-nle/contracts';

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[1-8][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;

const CONFLICT_REASONS = new Set([
  'missing_variant',
  'missing_base',
  'stale_base',
  'value_mismatch',
  'array_index_drift',
  'immutable_target',
  'cross_layer_overlap',
  'duplicate_variant_id',
  'unprovable_identity',
]);

const PATCH_OPS = new Set(['add', 'remove', 'replace', 'move', 'copy', 'test']);

export class VariantMatrixError extends Error {
  readonly code: string;

  constructor(code: string, message: string) {
    super(message);
    this.name = 'VariantMatrixError';
    this.code = code;
  }
}

/** The base selection: no overlay at all. */
export const BASE_SELECTION: VariantSelection = { kind: 'base' };

function requireUuid(value: unknown, field: string): string {
  if (typeof value !== 'string' || !UUID.test(value)) throw new VariantMatrixError('VALIDATION_FAILED', `${field} must be a UUID`);
  return value;
}

/** An explicitly ordered matrix. Order is the declared order, never a set. */
export function matrixSelection(variantIds: readonly string[]): VariantSelection {
  if (!Array.isArray(variantIds) || variantIds.length === 0) {
    throw new VariantMatrixError('VALIDATION_FAILED', 'a matrix needs at least one variant id; an empty matrix is invalid, not base');
  }
  const ids = variantIds.map((id, i) => requireUuid(id, `variantIds[${i}]`));
  if (new Set(ids).size !== ids.length) throw new VariantMatrixError('VALIDATION_FAILED', 'matrix variant ids must be unique');
  return { kind: 'matrix', variantIds: ids as [string, ...string[]] };
}

/** The M2 single-variant selection. */
export function singleSelection(variantId: string): VariantSelection {
  return { kind: 'single', variantId: requireUuid(variantId, 'variantId') };
}

/**
 * The M2 Program / QC / export identity of a selection. A matrix has none, so
 * it is refused rather than silently aliased to one of its members.
 */
export function programVariantIdFor(selection: VariantSelection): string | null {
  if (selection.kind === 'base') return null;
  if (selection.kind === 'single') return selection.variantId;
  throw new VariantMatrixError('UNSUPPORTED', 'a matrix selection has no single-variant Program / QC / export identity');
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function assertSelection(value: unknown): VariantSelection {
  if (!isRecord(value)) throw new VariantMatrixError('VALIDATION_FAILED', 'selection must be base | single | matrix');
  if (value.kind === 'base') return { kind: 'base' };
  if (value.kind === 'single') return { kind: 'single', variantId: requireUuid(value.variantId, 'selection.variantId') };
  if (value.kind === 'matrix' && Array.isArray(value.variantIds) && value.variantIds.length > 0) {
    return matrixSelection(value.variantIds as string[]);
  }
  throw new VariantMatrixError('VALIDATION_FAILED', 'selection must be base | single | matrix');
}

function assertLayers(value: unknown): VariantMatrixLayer[] {
  if (!Array.isArray(value)) throw new VariantMatrixError('VALIDATION_FAILED', 'appliedLayers must be an array');
  return value.map((layer, i) => {
    if (!isRecord(layer)) throw new VariantMatrixError('VALIDATION_FAILED', `appliedLayers[${i}] must be an object`);
    requireUuid(layer.variantId, `appliedLayers[${i}].variantId`);
    if (typeof layer.enabled !== 'boolean') throw new VariantMatrixError('VALIDATION_FAILED', `appliedLayers[${i}].enabled must be a boolean`);
    return layer as unknown as VariantMatrixLayer;
  });
}

function assertConflict(value: unknown, index: number): VariantConflict {
  if (!isRecord(value)) throw new VariantMatrixError('VALIDATION_FAILED', `conflicts[${index}] must be an object`);
  requireUuid(value.variantId, `conflicts[${index}].variantId`);
  if (value.otherVariantId !== undefined) requireUuid(value.otherVariantId, `conflicts[${index}].otherVariantId`);
  if (!Number.isInteger(value.baseRevision) || !Number.isInteger(value.targetRevision)) {
    throw new VariantMatrixError('VALIDATION_FAILED', `conflicts[${index}] needs integer base and target revisions`);
  }
  if (typeof value.op !== 'string' || !PATCH_OPS.has(value.op)) throw new VariantMatrixError('VALIDATION_FAILED', `conflicts[${index}].op is not a JSON Patch operation`);
  const isPointer = (pointer: unknown): pointer is string => typeof pointer === 'string' && (pointer === '' || pointer.startsWith('/'));
  if (!isPointer(value.path)) throw new VariantMatrixError('VALIDATION_FAILED', `conflicts[${index}].path must be an RFC 6901 pointer`);
  if (value.from !== undefined && !isPointer(value.from)) {
    throw new VariantMatrixError('VALIDATION_FAILED', `conflicts[${index}].from must be an RFC 6901 pointer`);
  }
  if (typeof value.reason !== 'string' || !CONFLICT_REASONS.has(value.reason)) {
    throw new VariantMatrixError('VALIDATION_FAILED', `conflicts[${index}].reason is not a typed conflict reason`);
  }
  return value as unknown as VariantConflict;
}

/**
 * Validates a `VariantMatrixResult` at the trust boundary. Neither arm is
 * representable in the other's shape: `evaluated` carries a complete project,
 * an evaluation hash and an empty conflict list; `conflict` carries one or more
 * typed conflicts and forbids `project` and `evaluationHash`.
 */
export function assertMatrixResult(value: unknown): VariantMatrixResult {
  if (!isRecord(value)) throw new VariantMatrixError('VALIDATION_FAILED', 'a matrix result must be an object');
  const status = value.status;
  if (status !== 'evaluated' && status !== 'conflict') throw new VariantMatrixError('VALIDATION_FAILED', `unknown matrix status ${String(status)}`);
  requireUuid(value.projectId, 'projectId');
  if (!Number.isInteger(value.inputRevision)) throw new VariantMatrixError('VALIDATION_FAILED', 'inputRevision must be an integer');
  assertSelection(value.selection);
  assertLayers(value.appliedLayers);
  const hasProject = Object.prototype.hasOwnProperty.call(value, 'project');
  const hasHash = Object.prototype.hasOwnProperty.call(value, 'evaluationHash');
  if (status === 'evaluated') {
    if (!Array.isArray(value.conflicts) || value.conflicts.length !== 0) {
      throw new VariantMatrixError('VALIDATION_FAILED', 'an evaluated matrix carries an empty conflict list');
    }
    if (!hasProject || !isRecord(value.project)) throw new VariantMatrixError('VALIDATION_FAILED', 'an evaluated matrix carries the complete evaluated project');
    if (!hasHash || typeof value.evaluationHash !== 'string' || value.evaluationHash.length === 0) {
      throw new VariantMatrixError('VALIDATION_FAILED', 'an evaluated matrix carries its evaluation hash');
    }
    return value as unknown as VariantMatrixEvaluated;
  }
  if (hasProject) throw new VariantMatrixError('VALIDATION_FAILED', 'a conflict arm must not carry a project');
  if (hasHash) throw new VariantMatrixError('VALIDATION_FAILED', 'a conflict arm must not claim an evaluation hash');
  if (!Array.isArray(value.conflicts) || value.conflicts.length === 0) {
    throw new VariantMatrixError('VALIDATION_FAILED', 'a conflict arm carries at least one typed conflict');
  }
  value.conflicts.forEach(assertConflict);
  return value as unknown as VariantMatrixConflict;
}

/** One conflict as the UI lists it. `from` and `otherVariantId` are explicit `null` when absent. */
export interface MatrixConflictRow {
  variantId: string;
  otherVariantId: string | null;
  op: string;
  path: string;
  from: string | null;
  reason: string;
  baseRevision: number;
  targetRevision: number;
}

export function matrixConflictRows(result: VariantMatrixResult): MatrixConflictRow[] {
  const checked = assertMatrixResult(result);
  if (checked.status !== 'conflict') return [];
  return checked.conflicts.map((conflict) => ({
    variantId: conflict.variantId,
    otherVariantId: conflict.otherVariantId ?? null,
    op: conflict.op,
    path: conflict.path,
    from: conflict.from ?? null,
    reason: conflict.reason,
    baseRevision: conflict.baseRevision,
    targetRevision: conflict.targetRevision,
  }));
}

/** Ordered, unique variant ids for one atomic `variants.rebase`. */
export function matrixRebaseIds(result: VariantMatrixResult): string[] {
  const checked = assertMatrixResult(result);
  if (checked.status !== 'conflict') return [];
  const ids: string[] = [];
  for (const conflict of checked.conflicts) {
    if (!ids.includes(conflict.variantId)) ids.push(conflict.variantId);
    if (conflict.otherVariantId !== undefined && !ids.includes(conflict.otherVariantId)) ids.push(conflict.otherVariantId);
  }
  return ids;
}

/**
 * Layer diagnostics. A disabled variant still participates in the identity and
 * is still listed; it simply contributes no patch.
 */
export function matrixLayers(result: VariantMatrixResult): VariantMatrixLayer[] {
  const checked = assertMatrixResult(result);
  return [...checked.appliedLayers];
}
