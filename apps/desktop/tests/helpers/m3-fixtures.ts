/**
 * M3 Sprint 1 frontend fixtures.
 *
 * The perception/variant documents are the *contract's own* v1.2 fixtures
 * (`packages/contracts/fixtures/`), loaded read-only, so the UI lane can never
 * invent a shape the contract does not accept. Only the desktop-side additions
 * (a demo project carrying an admitted run, a proposed anchor, a second
 * approved subject) are built here, and every one of them is a plain data
 * object: no clock, no random source.
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import type {
  CueSfxSuggestion,
  PerceptionCapabilities,
  PerceptionObservation,
  PerceptionRun,
  PerceptionRunResult,
  Project,
  SemanticAnchor,
  VariantMatrixResult,
  VariantSelection,
} from '@next-nle/contracts';
import { buildDemoProject } from '../../src/mock/demo-project';

const here = path.dirname(fileURLToPath(import.meta.url));
const FIXTURES = path.resolve(here, '../../../..', 'packages/contracts/fixtures');

/** Loads one contract fixture. Throws if it is missing: a fixture is evidence, not a default. */
export function contractFixture<T>(name: string): T {
  return JSON.parse(readFileSync(path.join(FIXTURES, name), 'utf8')) as T;
}

export const M3_PROJECT_ID = '11111111-1111-4111-8111-111111111114';
export const M3_CANVAS_16_9 = '22222222-2222-4222-8222-222222222222';
export const M3_RUN_ID = '44444444-4444-4444-8444-444444444444';
export const M3_OBS_SUBJECT = '44444444-4444-4444-8444-444444444445';
export const M3_OBS_SALIENCY = '44444444-4444-4444-8444-444444444446';
export const M3_ANCHOR_APPROVED = '55555555-5555-4555-8555-555555555555';
export const M3_ANCHOR_BEAT = '55555555-5555-4555-8555-555555555554';
export const M3_VARIANT_SAFE_AREA = 'aaaaaaaa-0000-4000-8000-000000000001';
export const M3_VARIANT_CAPTION = 'aaaaaaaa-0000-4000-8000-000000000002';
export const M3_SFX_ASSET = '33333333-3333-4333-8333-333333333334';
export const M3_HANDLE = 'handle-m3-sprint1-1';

export const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[1-8][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;

/** The contract's approved-and-overridden v1.2 project (revision 4, one deterministic run). */
export const m3Project = (): Project => contractFixture<Project>('project-v12.valid.json');
export const matrixEvaluated = (): VariantMatrixResult => contractFixture<VariantMatrixResult>('rpc-variant-matrix-v12.valid.json');
export const matrixConflict = (): VariantMatrixResult => contractFixture<VariantMatrixResult>('rpc-variant-matrix-conflict-v12.valid.json');
export const capabilitiesFixture = (): PerceptionCapabilities => contractFixture<PerceptionCapabilities>('rpc-capabilities-v12.valid.json');
export const runResultFixture = (): PerceptionRunResult => contractFixture<PerceptionRunResult>('rpc-run-result-v12.valid.json');
export const cueSuggestionFixture = (): CueSfxSuggestion => contractFixture<CueSfxSuggestion>('rpc-cue-suggestion-v12.valid.json');

/** The run/selection the contract fixtures use (matrix of the two fixture variants). */
export const m3Selection = (): VariantSelection => ({ kind: 'matrix', variantIds: [M3_VARIANT_SAFE_AREA, M3_VARIANT_CAPTION] });

/** Same project with the approved anchor still `proposed`: nothing may be approved locally. */
export function proposedAnchorProject(): Project {
  const project = m3Project();
  project.semanticAnchors = project.semanticAnchors.map((anchor) =>
    anchor.id === M3_ANCHOR_APPROVED ? { ...anchor, review: { status: 'proposed', actor: 'editor' } } : anchor,
  );
  project.perceptionReviewEvents = [];
  return project;
}

/** The same project before any perception run was recorded (revision 4, no runs, no sourced anchors). */
export function runlessProject(): Project {
  const project = m3Project();
  delete project.perceptionRuns;
  delete project.perceptionReviewEvents;
  project.semanticAnchors = project.semanticAnchors.map((anchor) => {
    const { source, review, ...rest } = anchor;
    void source;
    void review;
    return rest;
  });
  return project;
}

/** Same project with a second, equally applicable approved subject anchor (ambiguity case). */
export function twoApprovedSubjectsProject(): Project {
  const project = m3Project();
  const source = project.semanticAnchors.find((a) => a.id === M3_ANCHOR_APPROVED)!;
  project.semanticAnchors = [
    ...project.semanticAnchors,
    { ...structuredClone(source), id: '55555555-5555-4555-8555-555555555556', label: 'second performer', bbox: { x: 0.6, y: 0.2, width: 0.2, height: 0.4 } },
  ];
  return project;
}

export interface QcFixture {
  project: Project;
  /** 16:9 canvas of the project. */
  canvasId: string;
  /** Exact rendered Program time, on the 2 fps grid the QC lane samples. */
  micros: string;
  run: PerceptionRun;
  /** First approved subject anchor (bbox 0.1,0.2,0.3,0.4). */
  approvedA: string;
  /** Second approved subject anchor (bbox 0.6,0.2,0.2,0.4). */
  approvedB: string;
  /** Sourced but still `proposed`. */
  proposed: string;
  /** Legacy, hand-authored subject anchor with no source/review. */
  manualLegacy: string;
  /** An approved anchor whose bbox overflows the unit square. */
  overflowing: string;
  /** An approved "subject" sourced from a saliency (heuristic) observation. */
  heuristic: string;
  /** An approved anchor whose run is not in this project. */
  orphanRun: string;
}

const SHA = (fill: string) => `sha256:${fill.repeat(64)}`;

/**
 * The demo project plus one admitted deterministic run and three subject anchors.
 * The QC lane needs a real MG clip and a Program paint, so it uses the demo
 * project; the run and anchors are contract-shaped.
 */
export function qcFixture(): QcFixture {
  const project = buildDemoProject();
  project.timebase = { unit: 'microsecond', fps: { numerator: 2, denominator: 1 } };
  const canvasId = project.canvases[0]!.id;
  const selection: VariantSelection = { kind: 'base' };
  const observations: PerceptionObservation[] = [
    { observationId: M3_OBS_SUBJECT, kind: 'subject', label: 'performer', startMicros: '0', endMicros: '3000000', confidence: 0.91, bbox: { x: 0.1, y: 0.2, width: 0.3, height: 0.4 }, classification: 'semantic' },
    { observationId: '44444444-4444-4444-8444-444444444447', kind: 'subject', label: 'second performer', startMicros: '0', endMicros: '3000000', confidence: 0.72, bbox: { x: 0.6, y: 0.2, width: 0.2, height: 0.4 }, classification: 'semantic' },
    { observationId: M3_OBS_SALIENCY, kind: 'scene', label: 'salient region', startMicros: '0', endMicros: '3000000', confidence: 0.4, classification: 'saliency' },
  ];
  const run: PerceptionRun = {
    ...runResultFixture().run,
    id: M3_RUN_ID,
    projectId: project.id,
    sourceRevision: project.revision,
    canvasId,
    selection,
    analysisMicros: '1000000',
    observations,
  };
  const approved = (id: string, label: string, bbox: { x: number; y: number; width: number; height: number }, observationId: string, status: 'approved' | 'proposed' = 'approved'): SemanticAnchor => ({
    id,
    kind: 'subject',
    label,
    startMicros: '0',
    endMicros: '3000000',
    bbox,
    confidence: 0.91,
    source: { runId: M3_RUN_ID, observationId },
    review: { status, actor: 'editor' },
  });
  const approvedA = '55555555-5555-4555-8555-5555555555a1';
  const approvedB = '55555555-5555-4555-8555-5555555555a2';
  const proposed = '55555555-5555-4555-8555-5555555555a3';
  const overflowing = '55555555-5555-4555-8555-5555555555a4';
  const manualLegacy = '55555555-5555-4555-8555-5555555555a5';
  const heuristic = '55555555-5555-4555-8555-5555555555a6';
  const orphanRun = '55555555-5555-4555-8555-5555555555a7';
  project.perceptionRuns = [run];
  project.semanticAnchors = [
    ...project.semanticAnchors,
    approved(approvedA, 'performer A', { x: 0.1, y: 0.2, width: 0.3, height: 0.4 }, M3_OBS_SUBJECT),
    approved(approvedB, 'performer B', { x: 0.6, y: 0.2, width: 0.2, height: 0.4 }, '44444444-4444-4444-8444-444444444447'),
    approved(proposed, 'performer C (proposed)', { x: 0.3, y: 0.3, width: 0.2, height: 0.2 }, M3_OBS_SUBJECT, 'proposed'),
    approved(overflowing, 'performer D (overflow)', { x: 0.7, y: 0.3, width: 0.5, height: 0.2 }, M3_OBS_SUBJECT),
    approved(heuristic, 'salient region as subject', { x: 0.1, y: 0.1, width: 0.2, height: 0.2 }, M3_OBS_SALIENCY),
    { ...approved(orphanRun, 'performer from another project', { x: 0.2, y: 0.2, width: 0.2, height: 0.2 }, M3_OBS_SUBJECT), source: { runId: '44444444-4444-4444-8444-4444444444ff', observationId: M3_OBS_SUBJECT } },
    { id: manualLegacy, kind: 'subject', label: 'hand-drawn', startMicros: '0', endMicros: '3000000', bbox: { x: 0.2, y: 0.2, width: 0.2, height: 0.2 }, confidence: 1 },
  ];
  project.perceptionReviewEvents = [];
  return { project, canvasId, micros: '1000000', run, approvedA, approvedB, proposed, manualLegacy, overflowing, heuristic, orphanRun };
}

/** An approved anchor input for the motion adapter (approved review, real source fingerprint). */
export interface ApprovedAnchorFixture {
  anchorId: string;
  kind: 'subject';
  label: string;
  startMicros: string;
  endMicros: string;
  bbox: { x: number; y: number; width: number; height: number };
  confidence: number;
  review: { status: 'approved'; actor: string; overriddenFields?: string[] };
  source: { runId: string; observationId: string; inputFingerprint: string };
  canvasId: string;
  selection: VariantSelection;
}

export function approvedAnchor(over: Partial<ApprovedAnchorFixture> = {}): ApprovedAnchorFixture {
  return {
    anchorId: M3_ANCHOR_APPROVED,
    kind: 'subject',
    label: 'performer (approved)',
    startMicros: '0',
    endMicros: '2000000',
    bbox: { x: 0.1, y: 0.2, width: 0.3, height: 0.4 },
    confidence: 0.91,
    review: { status: 'approved', actor: 'editor', overriddenFields: ['label', 'bbox'] },
    source: { runId: M3_RUN_ID, observationId: M3_OBS_SUBJECT, inputFingerprint: SHA('b') },
    canvasId: M3_CANVAS_16_9,
    selection: { kind: 'matrix', variantIds: [M3_VARIANT_SAFE_AREA, M3_VARIANT_CAPTION] },
    ...over,
  };
}

/** Deterministic id factory (no `crypto.randomUUID`) for command-shape assertions. */
export function m3Ids(prefix = 'aaaa') {
  let n = 0;
  return () => `${prefix}aaaa-0000-4000-8000-${(++n).toString(16).padStart(12, '0')}`;
}

export const json = (value: unknown) => JSON.stringify(value);
