/**
 * M3 QC subject evidence (C01 §"Approved subject consumption", C02
 * `SubjectEvidence` rect rules).
 *
 * Two mutually exclusive modes:
 *  - `approved_anchor` sends **only** an anchor id. The UI never supplies a
 *    box, so an approved bbox can never be impersonated by a UI rectangle.
 *  - `manual` is an explicitly chosen mode and carries a reviewed human box
 *    with a non-empty actor and rationale.
 *
 * An unresolvable anchor stays blocked; no heuristic or zero box is ever
 * substituted, and nothing here creates or changes an anchor or a run.
 */
import { isPerceptionRect, type Project, type SubjectBox, type SubjectEvidence, type SubjectEvidenceMode, type VariantSelection } from '@next-nle/contracts';
import { resolveApprovedSubjectAnchor } from '../perception/view';

export class SubjectEvidenceError extends Error {
  readonly code: string;

  constructor(code: string, message: string) {
    super(message);
    this.name = 'SubjectEvidenceError';
    this.code = code;
  }
}

export interface SubjectEvidenceContext {
  readonly project: Project;
  readonly canvasId: string;
  readonly selection: VariantSelection;
  /** Exact Program time, canonical i64 microseconds. */
  readonly micros: string;
}

export interface SubjectEvidenceRequest {
  readonly mode: string;
  readonly anchorId?: string;
  readonly box?: SubjectBox;
  readonly actor?: string;
  readonly rationale?: string;
}

const APPROVED_KEYS = new Set(['mode', 'anchorId']);
const MANUAL_KEYS = new Set(['mode', 'box', 'actor', 'rationale']);

/**
 * Builds the discriminated evidence the native audit consumes. Throws a typed
 * `{code}` for every unusable request; the caller reports it as `blocked`.
 */
export function subjectEvidenceFor(request: SubjectEvidenceRequest, ctx: SubjectEvidenceContext): SubjectEvidence {
  if (request === null || typeof request !== 'object') {
    throw new SubjectEvidenceError('SUBJECT_EVIDENCE_INVALID', 'subject evidence must be an object');
  }
  const keys = Object.keys(request);
  if (request.mode === 'approved_anchor') {
    if (keys.some((key) => !APPROVED_KEYS.has(key))) {
      throw new SubjectEvidenceError('SUBJECT_EVIDENCE_CONFLICT', 'approved-anchor evidence carries only an anchor id');
    }
    const resolved = resolveApprovedSubjectAnchor(ctx.project, request.anchorId, { micros: ctx.micros, canvasId: ctx.canvasId, selection: ctx.selection });
    if (!resolved.ok) throw new SubjectEvidenceError(resolved.code, resolved.message);
    return { mode: 'approved_anchor', anchorId: resolved.view.anchorId };
  }
  if (request.mode === 'manual') {
    if (keys.some((key) => !MANUAL_KEYS.has(key))) {
      throw new SubjectEvidenceError('SUBJECT_EVIDENCE_CONFLICT', 'manual evidence carries only a box, an actor and a rationale');
    }
    const actor = typeof request.actor === 'string' ? request.actor.trim() : '';
    const rationale = typeof request.rationale === 'string' ? request.rationale.trim() : '';
    if (actor.length === 0 || rationale.length === 0) {
      throw new SubjectEvidenceError('MANUAL_EVIDENCE_INCOMPLETE', 'manual evidence needs a non-empty actor and rationale');
    }
    if (!isPerceptionRect(request.box)) {
      throw new SubjectEvidenceError('ANCHOR_BBOX_INVALID', 'the reviewed box must be a positive, bounded normalized rectangle');
    }
    return { mode: 'manual', box: { x: request.box.x, y: request.box.y, width: request.box.width, height: request.box.height }, actor, rationale };
  }
  throw new SubjectEvidenceError('SUBJECT_EVIDENCE_INVALID', `unknown subject evidence mode ${String(request.mode)}`);
}

/**
 * The evidence class a request represents. A legacy `subjectBox` is a reviewed
 * human measurement, so it is reported as `manual` — never as approved
 * perception.
 */
export function subjectEvidenceMode(subjectEvidence: SubjectEvidence | undefined, subjectBox: SubjectBox | undefined): SubjectEvidenceMode {
  if (subjectEvidence) return subjectEvidence.mode === 'approved_anchor' ? 'approved_anchor' : 'manual';
  if (subjectBox) return 'manual';
  return 'missing';
}
