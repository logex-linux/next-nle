/**
 * M3 Sprint 1 · QC subject evidence (C01 §"Approved subject consumption",
 * C02 `SubjectEvidence` rect rules).
 *
 * Acceptance intent:
 *
 *  1. Approved-anchor mode sends **only** an anchor id. The UI never supplies a
 *     box in that mode, so an anchored bbox can never be impersonated by a box.
 *  2. Manual mode exists only as an explicitly chosen mode and carries a
 *     non-empty actor and rationale. The two modes are mutually exclusive.
 *  3. The legacy `subjectBox` call shape keeps working and is reported as
 *     `manual`, never as approved perception.
 *  4. A proposed / rejected / heuristic / orphan-run / out-of-bounds anchor is
 *     blocked; no audit is run and no box is substituted.
 *  5. Several approved anchors are offered to the user; none is auto-picked by
 *     order.
 *
 * Error codes the builder owes the UI (documented so the implementation can be
 * checked against them): `SUBJECT_EVIDENCE_CONFLICT`, `ANCHOR_ID_REQUIRED`,
 * `ANCHOR_NOT_SOURCED`, `ANCHOR_NOT_APPROVED`, `ANCHOR_NOT_SEMANTIC`,
 * `ANCHOR_RUN_MISSING`, `ANCHOR_CONTEXT_MISMATCH`, `ANCHOR_TIME_MISMATCH`,
 * `ANCHOR_BBOX_INVALID`, `MANUAL_EVIDENCE_INCOMPLETE`.
 *
 * RED: `src/qc/subject-evidence.ts` does not exist yet, `runNativeQc` has no
 * `subjectEvidence` input and its evidence carries no evidence class.
 */
import assert from 'node:assert/strict';
import { beforeEach, describe, it } from 'node:test';
import type { MgClip, Project } from '@next-nle/contracts';
import { clearProgramFrame, recordProgramFrame } from '../src/bridge/native-render';
import { approvedSubjectAnchors } from '../src/perception/view';
import { subjectEvidenceFor, subjectEvidenceMode } from '../src/qc/subject-evidence';
import { runNativeQc } from '../src/qc/native-audit';
import { qcFixture } from './helpers/m3-fixtures';
import { installQcNative, makeQcNative, QC_HEIGHT, QC_RGBA_HASH, QC_WIDTH, qcPin, type QcNative } from './helpers/m3-qc-native';

const fixture = qcFixture();
const project: Project = fixture.project;
const clip = project.tracks.flatMap((t) => t.clips).find((c): c is MgClip => c.type === 'mg' && c.startMicros === '0')!;
const canvasId = fixture.canvasId;
const selection = { kind: 'base' } as const;
const ctx = { project, canvasId, selection, micros: fixture.micros };
const MANUAL_BOX = { x: 0.3, y: 0.2, width: 0.4, height: 0.6 };

const args = (over: Partial<Parameters<typeof runNativeQc>[0]> = {}): Parameters<typeof runNativeQc>[0] => ({
  project,
  clip,
  canvasId,
  variantId: null,
  timeMicros: fixture.micros,
  ...over,
});

const codeOf = (value: unknown): unknown => (value as { code?: unknown } | null)?.code;

let native: QcNative;
beforeEach(() => {
  native = makeQcNative();
  installQcNative(native);
  clearProgramFrame();
  recordProgramFrame(qcPin(), fixture.micros, `sha256:${QC_RGBA_HASH}`, {
    canvasDigest: QC_RGBA_HASH,
    canvasMatchesNative: true,
    nativeOpaque: true,
    width: QC_WIDTH,
    height: QC_HEIGHT,
  });
});

describe('approved anchor · only an id leaves the UI', () => {
  it('sends the anchor id and no box at all', async () => {
    const evidence = subjectEvidenceFor({ mode: 'approved_anchor', anchorId: fixture.approvedA }, ctx);
    assert.deepEqual(evidence, { mode: 'approved_anchor', anchorId: fixture.approvedA }, 'approved mode is the id and nothing else');
    const result = await runNativeQc(args({ subjectEvidence: evidence }));
    assert.equal(result.status, 'pass', JSON.stringify(result.evidence));
    assert.equal(native.auditInputs.length, 1);
    const audit = native.auditInputs[0]!;
    assert.deepEqual(audit.subjectEvidence, { mode: 'approved_anchor', anchorId: fixture.approvedA });
    assert.equal('subjectBox' in audit, false, 'approved mode must never carry a UI box');
    assert.deepEqual(Object.keys(audit.subjectEvidence as object).sort(), ['anchorId', 'mode'], 'no box smuggled beside the id');
    assert.equal(result.evidence?.subjectEvidence, 'approved_anchor');
    assert.equal(result.evidence?.subjectEvidenceObserved, 'approved_anchor');
  });

  it('keeps the anchor bbox out of the audit input even when the anchor was overridden', async () => {
    const evidence = subjectEvidenceFor({ mode: 'approved_anchor', anchorId: fixture.approvedA }, ctx);
    await runNativeQc(args({ subjectEvidence: evidence }));
    const text = JSON.stringify(native.auditInputs[0]!.subjectEvidence);
    assert.doesNotMatch(text, /0\.1|0\.2|width|height/, 'no rectangle is serialized in approved mode');
  });
});

describe('manual evidence · explicit mode with actor and rationale', () => {
  it('sends the reviewed box, actor and rationale as manual evidence', async () => {
    const evidence = subjectEvidenceFor({ mode: 'manual', box: MANUAL_BOX, actor: 'editor', rationale: 'reviewed by hand on the still' }, ctx);
    assert.deepEqual(evidence, { mode: 'manual', box: MANUAL_BOX, actor: 'editor', rationale: 'reviewed by hand on the still' });
    const result = await runNativeQc(args({ subjectEvidence: evidence }));
    assert.equal(result.status, 'pass', JSON.stringify(result.evidence));
    const audit = native.auditInputs[0]!;
    assert.deepEqual(audit.subjectEvidence, evidence);
    assert.equal('subjectBox' in audit, false, 'the new manual form is not the legacy field');
    assert.equal(result.evidence?.subjectEvidence, 'manual', 'the report says manual, not approved perception');
  });

  it('requires an actor and a rationale and rejects an out-of-bounds box', () => {
    assert.throws(() => subjectEvidenceFor({ mode: 'manual', box: MANUAL_BOX, actor: ' ', rationale: 'x' }, ctx), (e) => codeOf(e) === 'MANUAL_EVIDENCE_INCOMPLETE');
    assert.throws(() => subjectEvidenceFor({ mode: 'manual', box: MANUAL_BOX, actor: 'editor', rationale: '  ' }, ctx), (e) => codeOf(e) === 'MANUAL_EVIDENCE_INCOMPLETE');
    assert.throws(
      () => subjectEvidenceFor({ mode: 'manual', box: { x: 0.7, y: 0.2, width: 0.5, height: 0.2 }, actor: 'editor', rationale: 'r' }, ctx),
      (e) => codeOf(e) === 'ANCHOR_BBOX_INVALID',
    );
    assert.throws(
      () => subjectEvidenceFor({ mode: 'manual', box: { x: 0.2, y: 0.2, width: 0, height: 0.2 }, actor: 'editor', rationale: 'r' }, ctx),
      (e) => codeOf(e) === 'ANCHOR_BBOX_INVALID',
    );
  });

  it('keeps the legacy subjectBox call shape and reports it as manual', async () => {
    const result = await runNativeQc(args({ subjectBox: MANUAL_BOX }));
    assert.equal(result.status, 'pass', JSON.stringify(result.evidence));
    const audit = native.auditInputs[0]!;
    assert.deepEqual(audit.subjectBox, MANUAL_BOX, 'the legacy call shape is preserved byte for byte');
    assert.equal('subjectEvidence' in audit, false, 'a legacy box does not become perception evidence');
    assert.equal(result.evidence?.subjectEvidence, 'manual', 'a hand-typed box is manual evidence');
    assert.equal(subjectEvidenceMode(undefined, MANUAL_BOX), 'manual');
    assert.equal(subjectEvidenceMode(undefined, undefined), 'missing');
  });

  it('refuses both evidence modes at once', async () => {
    const approved = subjectEvidenceFor({ mode: 'approved_anchor', anchorId: fixture.approvedA }, ctx);
    assert.throws(
      () => subjectEvidenceFor({ mode: 'approved_anchor', anchorId: fixture.approvedA, box: MANUAL_BOX } as never, ctx),
      (e) => codeOf(e) === 'SUBJECT_EVIDENCE_CONFLICT',
    );
    const result = await runNativeQc(args({ subjectBox: MANUAL_BOX, subjectEvidence: approved }));
    assert.equal(result.status, 'blocked');
    assert.equal(result.evidence?.code, 'SUBJECT_EVIDENCE_CONFLICT');
    assert.equal(native.auditInputs.length, 0, 'a contradictory evidence request never reaches the audit');
  });
});

describe('blocked evidence · wrong review, run, class, time and bounds', () => {
  const cases: Array<[string, string, string]> = [
    ['proposed review', 'proposed', 'ANCHOR_NOT_APPROVED'],
    ['heuristic (saliency) observation', 'heuristic', 'ANCHOR_NOT_SEMANTIC'],
    ['run from another project', 'orphanRun', 'ANCHOR_RUN_MISSING'],
    ['bbox overflowing the frame', 'overflowing', 'ANCHOR_BBOX_INVALID'],
    ['hand-authored anchor without source', 'manualLegacy', 'ANCHOR_NOT_SOURCED'],
  ];

  for (const [label, key, code] of cases) {
    it(`blocks ${label}`, async () => {
      const anchorId = (fixture as unknown as Record<string, string>)[key]!;
      assert.throws(() => subjectEvidenceFor({ mode: 'approved_anchor', anchorId }, ctx), (e) => codeOf(e) === code);
      const result = await runNativeQc(args({ subjectEvidence: { mode: 'approved_anchor', anchorId } }));
      assert.equal(result.status, 'blocked', label);
      assert.equal(native.auditInputs.length, 0, `${label} must not reach the audit`);
      assert.notEqual(result.evidence?.subjectEvidence, 'approved_anchor', 'a blocked run claims no approved perception');
    });
  }

  it('blocks a context or time that does not match the approved run', () => {
    const anchorId = fixture.approvedA;
    assert.throws(
      () => subjectEvidenceFor({ mode: 'approved_anchor', anchorId }, { ...ctx, canvasId: '22222222-2222-4222-8222-222222222223' }),
      (e) => codeOf(e) === 'ANCHOR_CONTEXT_MISMATCH',
    );
    assert.throws(
      () => subjectEvidenceFor({ mode: 'approved_anchor', anchorId }, { ...ctx, selection: { kind: 'matrix', variantIds: [fixture.approvedA] } as never }),
      (e) => codeOf(e) === 'ANCHOR_CONTEXT_MISMATCH',
    );
    assert.throws(
      () => subjectEvidenceFor({ mode: 'approved_anchor', anchorId }, { ...ctx, micros: '9000000' }),
      (e) => codeOf(e) === 'ANCHOR_TIME_MISMATCH',
    );
  });

  it('never upgrades a heuristic native check to approved perception', async () => {
    native.checkEvidence = 'heuristic';
    const evidence = subjectEvidenceFor({ mode: 'approved_anchor', anchorId: fixture.approvedA }, ctx);
    const result = await runNativeQc(args({ subjectEvidence: evidence }));
    assert.equal(result.status, 'blocked', 'a heuristic verdict never clears the approved-anchor requirement');
    assert.equal(result.evidence?.subjectEvidenceObserved, 'heuristic');
  });
});

describe('selection · several approved anchors are never auto-picked', () => {
  it('offers every resolvable approved subject and requires an explicit id', () => {
    const listed = approvedSubjectAnchors(project, ctx).map((v) => v.anchorId).sort();
    assert.deepEqual(listed, [fixture.approvedA, fixture.approvedB].sort(), 'only the resolvable approved subjects are offered');
    assert.throws(() => subjectEvidenceFor({ mode: 'approved_anchor' } as never, ctx), (e) => codeOf(e) === 'ANCHOR_ID_REQUIRED');
    assert.deepEqual(subjectEvidenceFor({ mode: 'approved_anchor', anchorId: fixture.approvedB }, ctx), { mode: 'approved_anchor', anchorId: fixture.approvedB });
    assert.deepEqual(subjectEvidenceFor({ mode: 'approved_anchor', anchorId: fixture.approvedA }, ctx), { mode: 'approved_anchor', anchorId: fixture.approvedA });
  });
});
