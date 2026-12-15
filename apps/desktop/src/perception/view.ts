/**
 * M3 perception read model (C01 §"Immutable perception truth versus review
 * state", §"Approved subject consumption").
 *
 * The view separates **raw** run truth from **review** state and is deeply
 * frozen: a panel can display it but can never write through it, and building
 * it never mutates the project, never calls the backend and never renders a
 * pixel.
 *
 * `approvedSubjectAnchors` is the only listing a QC / motion consumer may use.
 * It offers every resolvable approved subject and never picks one by order: an
 * ambiguous result stays ambiguous until the caller names an anchor id.
 */
import {
  isPerceptionRect,
  parseI64Micros,
  type PerceptionAnchorField,
  type PerceptionObservation,
  type PerceptionRun,
  type Project,
  type SemanticAnchor,
  type VariantSelection,
} from '@next-nle/contracts';

/** The four reviewable anchor fields, in patch order. */
export const ANCHOR_EDITABLE_FIELDS: readonly PerceptionAnchorField[] = ['label', 'startMicros', 'endMicros', 'bbox'];

export interface AnchorSourceView {
  readonly runId: string;
  readonly observationId: string;
  /** `null` when the linked run is not present in this project. */
  readonly backend: string | null;
  readonly determinism: 'deterministic' | 'non_deterministic' | 'unverified' | null;
  readonly algorithmId: string | null;
  readonly algorithmVersion: string | null;
  readonly inputFingerprint: string | null;
  readonly canvasId: string | null;
  readonly selection: VariantSelection | null;
  readonly analysisMicros: string | null;
}

/** The immutable observation exactly as the run committed it. */
export interface AnchorRawView {
  readonly observationId: string;
  readonly kind: string;
  readonly label: string;
  readonly startMicros: string;
  readonly endMicros: string;
  readonly confidence: number;
  readonly bbox: { readonly x: number; readonly y: number; readonly width: number; readonly height: number } | null;
  readonly classification: string;
}

export interface AnchorReviewView {
  readonly status: string;
  readonly actor: string;
  readonly overriddenFields: readonly PerceptionAnchorField[];
}

export interface AnchorObservationView {
  readonly anchorId: string;
  readonly kind: string;
  readonly label: string;
  readonly startMicros: string;
  readonly endMicros: string;
  readonly bbox: { readonly x: number; readonly y: number; readonly width: number; readonly height: number } | null;
  /** The committed confidence. Never writable through any UI command. */
  readonly confidence: number;
  /** Always true: the view is display data, not an edit surface. */
  readonly readOnly: true;
  readonly editableFields: readonly PerceptionAnchorField[];
  readonly source: AnchorSourceView | null;
  readonly raw: AnchorRawView | null;
  readonly review: AnchorReviewView | null;
}

/** One immutable run as the panel displays it. */
export interface RunView {
  readonly runId: string;
  readonly projectId: string;
  readonly backend: string;
  readonly algorithmId: string;
  readonly algorithmVersion: string;
  readonly inputFingerprint: string;
  readonly sourceRevision: number;
  readonly canvasId: string;
  readonly analysisMicros: string;
  readonly selection: VariantSelection;
  readonly determinism: string;
  readonly trialCount: number;
  readonly cacheHitMatched: boolean | null;
  readonly platform: string;
  readonly observations: readonly AnchorRawView[];
}

/** Where an approved subject must be resolved (canvas + full selection + exact time). */
export interface SubjectScope {
  readonly micros: string;
  readonly canvasId: string;
  readonly selection: VariantSelection;
}

export type SubjectResolution =
  | { readonly ok: true; readonly view: AnchorObservationView }
  | { readonly ok: false; readonly code: string; readonly message: string };

function deepFreeze<T>(value: T): T {
  if (value !== null && typeof value === 'object' && !Object.isFrozen(value)) {
    Object.freeze(value);
    for (const key of Object.keys(value as object)) deepFreeze((value as Record<string, unknown>)[key]);
  }
  return value;
}

function rectOf(value: unknown): AnchorRawView['bbox'] {
  return isPerceptionRect(value) ? { x: value.x, y: value.y, width: value.width, height: value.height } : null;
}

function rawOf(observation: PerceptionObservation): AnchorRawView {
  return {
    observationId: observation.observationId,
    kind: observation.kind,
    label: observation.label,
    startMicros: observation.startMicros,
    endMicros: observation.endMicros,
    confidence: observation.confidence,
    bbox: rectOf(observation.bbox),
    classification: observation.classification,
  };
}

function sourceOf(anchor: SemanticAnchor, run: PerceptionRun | null): AnchorSourceView | null {
  if (!anchor.source) return null;
  return {
    runId: anchor.source.runId,
    observationId: anchor.source.observationId,
    backend: run ? run.backend : null,
    determinism: run ? run.determinism.status : null,
    algorithmId: run ? run.algorithmId : null,
    algorithmVersion: run ? run.algorithmVersion : null,
    inputFingerprint: run ? run.inputFingerprint : null,
    canvasId: run ? run.canvasId : null,
    selection: run ? structuredClone(run.selection) : null,
    analysisMicros: run ? run.analysisMicros : null,
  };
}

function reviewOf(anchor: SemanticAnchor): AnchorReviewView | null {
  if (!anchor.review) return null;
  return {
    status: anchor.review.status,
    actor: anchor.review.actor,
    overriddenFields: [...(anchor.review.overriddenFields ?? [])],
  };
}

function buildView(anchor: SemanticAnchor, run: PerceptionRun | null): AnchorObservationView {
  const observation = run?.observations.find((o) => o.observationId === anchor.source?.observationId) ?? null;
  return {
    anchorId: anchor.id,
    kind: anchor.kind,
    label: anchor.label,
    startMicros: anchor.startMicros,
    endMicros: anchor.endMicros,
    bbox: rectOf(anchor.bbox),
    confidence: anchor.confidence,
    readOnly: true,
    editableFields: [...ANCHOR_EDITABLE_FIELDS],
    source: sourceOf(anchor, run),
    raw: observation ? rawOf(observation) : null,
    review: reviewOf(anchor),
  };
}

function runsOf(project: Project): Map<string, PerceptionRun> {
  return new Map((project.perceptionRuns ?? []).map((run) => [run.id, run]));
}

/**
 * Every **sourced** anchor with its raw observation, provenance and review
 * state. Deeply frozen; building it never mutates the project.
 */
export function anchorObservations(project: Project): readonly AnchorObservationView[] {
  const runs = runsOf(project);
  const views: AnchorObservationView[] = [];
  for (const anchor of project.semanticAnchors) {
    if (!anchor.source) continue;
    views.push(buildView(anchor, runs.get(anchor.source.runId) ?? null));
  }
  return deepFreeze(views);
}

/**
 * Sourced anchors that belong to the exact Program scope: the run was made on
 * this canvas and tagged selection, its observation still exists in that run,
 * and the anchor's own interval covers the requested frame (inclusive start,
 * exclusive end). This is a read-only filter for the Program overlay; it never
 * selects an anchor for a consumer and never writes anything.
 */
export function overlayAnchorViews(project: Project, at: SubjectScope): readonly AnchorObservationView[] {
  const runs = runsOf(project);
  const wanted = selectionKey(at.selection);
  const now = microsOf(at.micros);
  if (wanted === null || now === null) return deepFreeze([]);
  const views: AnchorObservationView[] = [];
  for (const anchor of project.semanticAnchors) {
    if (!anchor.source) continue;
    const run = runs.get(anchor.source.runId);
    if (!run || run.canvasId !== at.canvasId || selectionKey(run.selection) !== wanted) continue;
    if (!run.observations.some((observation) => observation.observationId === anchor.source?.observationId)) continue;
    const start = microsOf(anchor.startMicros);
    const end = microsOf(anchor.endMicros);
    if (start === null || end === null || end <= start || now < start || now >= end) continue;
    views.push(buildView(anchor, run));
  }
  return deepFreeze(views);
}

/** Every immutable run with its observations, for read-only browsing. */
export function perceptionRuns(project: Project): readonly RunView[] {
  const views: RunView[] = (project.perceptionRuns ?? []).map((run) => ({
    runId: run.id,
    projectId: run.projectId,
    backend: run.backend,
    algorithmId: run.algorithmId,
    algorithmVersion: run.algorithmVersion,
    inputFingerprint: run.inputFingerprint,
    sourceRevision: run.sourceRevision,
    canvasId: run.canvasId,
    analysisMicros: run.analysisMicros,
    selection: structuredClone(run.selection),
    determinism: run.determinism.status,
    trialCount: run.determinism.trials.length,
    cacheHitMatched: run.determinism.cacheHit ? run.determinism.cacheHit.matched : null,
    platform: run.provenance.platform,
    observations: run.observations.map(rawOf),
  }));
  return deepFreeze(views);
}

/** Stable key of a tagged selection; `null` when the shape is not a selection. */
function selectionKey(value: unknown): string | null {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) return null;
  const s = value as { kind?: unknown; variantId?: unknown; variantIds?: unknown };
  if (s.kind === 'base') return 'base';
  if (s.kind === 'single' && typeof s.variantId === 'string') return `single:${s.variantId}`;
  if (s.kind === 'matrix' && Array.isArray(s.variantIds) && s.variantIds.every((id) => typeof id === 'string')) {
    return `matrix:${(s.variantIds as string[]).join(' ')}`;
  }
  return null;
}

function microsOf(value: unknown): bigint | null {
  if (typeof value !== 'string') return null;
  try {
    return parseI64Micros(value);
  } catch {
    return null;
  }
}

/**
 * Resolves one anchor id to an applicable approved semantic subject.
 *
 * The order of the checks is part of the contract: a missing source beats a
 * missing approval, an unapproved anchor beats a missing run, a missing run
 * beats a non-semantic observation, a wrong canvas/selection beats a wrong
 * time, and a wrong time beats an unusable rectangle.
 */
export function resolveApprovedSubjectAnchor(project: Project, anchorId: unknown, at: SubjectScope): SubjectResolution {
  if (typeof anchorId !== 'string' || anchorId.length === 0) {
    return { ok: false, code: 'ANCHOR_ID_REQUIRED', message: 'approved-anchor evidence needs an explicit anchor id' };
  }
  const anchor = project.semanticAnchors.find((candidate) => candidate.id === anchorId);
  if (!anchor || !anchor.source || !anchor.source.runId || !anchor.source.observationId) {
    return { ok: false, code: 'ANCHOR_NOT_SOURCED', message: `anchor ${anchorId} is not a sourced perception anchor` };
  }
  if (anchor.review?.status !== 'approved') {
    return { ok: false, code: 'ANCHOR_NOT_APPROVED', message: `anchor ${anchorId} has no explicit approval` };
  }
  const run = (project.perceptionRuns ?? []).find((candidate) => candidate.id === anchor.source!.runId);
  if (!run) {
    return { ok: false, code: 'ANCHOR_RUN_MISSING', message: `the run behind anchor ${anchorId} is not in this project` };
  }
  const observation = run.observations.find((candidate) => candidate.observationId === anchor.source!.observationId);
  if (!observation) {
    return { ok: false, code: 'ANCHOR_RUN_MISSING', message: `the observation behind anchor ${anchorId} is not in run ${run.id}` };
  }
  if (anchor.kind !== 'subject' || observation.kind !== 'subject' || observation.classification !== 'semantic') {
    return { ok: false, code: 'ANCHOR_NOT_SEMANTIC', message: `anchor ${anchorId} is not an approved semantic subject` };
  }
  const wanted = selectionKey(at.selection);
  if (run.canvasId !== at.canvasId || wanted === null || selectionKey(run.selection) !== wanted) {
    return { ok: false, code: 'ANCHOR_CONTEXT_MISMATCH', message: `anchor ${anchorId} was approved on another canvas or selection` };
  }
  const now = microsOf(at.micros);
  const start = microsOf(anchor.startMicros);
  const end = microsOf(anchor.endMicros);
  if (now === null || start === null || end === null || end <= start || now < start || now >= end) {
    return { ok: false, code: 'ANCHOR_TIME_MISMATCH', message: `anchor ${anchorId} does not cover ${at.micros}µs` };
  }
  if (!isPerceptionRect(anchor.bbox)) {
    return { ok: false, code: 'ANCHOR_BBOX_INVALID', message: `anchor ${anchorId} has no usable bounded subject rectangle` };
  }
  return { ok: true, view: deepFreeze(buildView(anchor, run)) };
}

/**
 * Every approved, semantic, run-backed subject that matches the requested
 * canvas, full selection and exact time. Several results stay several results:
 * nothing here picks one for the user.
 */
export function approvedSubjectAnchors(project: Project, at: SubjectScope): readonly AnchorObservationView[] {
  const listed: AnchorObservationView[] = [];
  for (const anchor of project.semanticAnchors) {
    if (!anchor.source) continue;
    const resolved = resolveApprovedSubjectAnchor(project, anchor.id, at);
    if (resolved.ok) listed.push(resolved.view);
  }
  return deepFreeze(listed);
}
