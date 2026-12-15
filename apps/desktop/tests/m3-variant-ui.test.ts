/**
 * M3 Sprint 1 · variant matrix UI (C01 §"Ordered variant matrix and atomic
 * rebase", C02 `VariantMatrixResult` discrimination).
 *
 * Acceptance intent:
 *
 *  1. A matrix selection is explicitly ordered; a one-element matrix is not a
 *     single-variant selection and an empty matrix is not a base selection.
 *  2. Comparison consumes the native `perception.variants.evaluate_matrix`
 *     answer as authoritative data (project + evaluationHash unchanged, same
 *     bytes on a repeat) — never a locally patched draft.
 *  3. The result is discriminated by `status`: `evaluated` carries a complete
 *     project and no conflicts, `conflict` carries typed conflicts and no
 *     project. Neither arm is representable in the other's shape.
 *  4. A conflict lists variantId / other / path / from / reason, and one atomic
 *     `variants.rebase` is sent only after the user explicitly asks for it.
 *  5. A revision failure refreshes from the authoritative snapshot.
 *  6. The M2 single-variant Program pin never receives a matrix.
 *
 * RED: `src/perception/{variant-matrix,native-perception}.ts` do not exist yet.
 */
import assert from 'node:assert/strict';
import { beforeEach, describe, it } from 'node:test';
import type { VariantMatrixConflict, VariantMatrixEvaluated } from '@next-nle/contracts';
import { rebaseVariantsBody } from '../src/perception/commands';
import { createPerceptionClient, PERCEPTION_COMMANDS } from '../src/perception/native-perception';
import { assertMatrixResult, BASE_SELECTION, matrixConflictRows, matrixRebaseIds, matrixSelection, programVariantIdFor, singleSelection } from '../src/perception/variant-matrix';
import { previewVariant } from '../src/preview/composition';
import { dispatch, startSession } from '../src/state/session';
import { app, playhead } from '../src/state/store';
import {
  M3_VARIANT_CAPTION,
  M3_VARIANT_SAFE_AREA,
  matrixConflict,
  matrixEvaluated,
  m3Project,
  m3Selection,
} from './helpers/m3-fixtures';
import { perceptionDouble } from './helpers/m3-perception-native';

const shell = (extra: Record<string, unknown> = {}) => ({ __TAURI_INTERNALS__: {}, __NLE_TITLEBAR__: 'overlay', ...extra });
const TARGET = { projectRoot: '/Users/test/Movies/m3', locator: 'project.json' };
const reset = () => {
  playhead.set({ micros: 0, playing: false });
  app.set((s) => ({ ...s, project: null, booting: true, bootIssue: null, conflict: null, external: null, jobs: [], notices: [], file: null, native: false, selection: null, variantId: null }));
};

const client = (double: ReturnType<typeof perceptionDouble>) =>
  createPerceptionClient({ invoke: double.invoke, sessionId: () => double.sessionId(), projectId: () => double.project().id });

describe('variant selection · explicit, ordered and tagged', () => {
  it('keeps the declared order and never collapses a one-element matrix into a single', () => {
    assert.deepEqual(matrixSelection([M3_VARIANT_SAFE_AREA, M3_VARIANT_CAPTION]), { kind: 'matrix', variantIds: [M3_VARIANT_SAFE_AREA, M3_VARIANT_CAPTION] });
    assert.deepEqual(matrixSelection([M3_VARIANT_CAPTION, M3_VARIANT_SAFE_AREA]), { kind: 'matrix', variantIds: [M3_VARIANT_CAPTION, M3_VARIANT_SAFE_AREA] }, 'order is the declared order, not a set');
    assert.deepEqual(singleSelection(M3_VARIANT_SAFE_AREA), { kind: 'single', variantId: M3_VARIANT_SAFE_AREA });
    assert.notDeepEqual(matrixSelection([M3_VARIANT_SAFE_AREA]), singleSelection(M3_VARIANT_SAFE_AREA), 'one-element matrix ≠ single');
    assert.deepEqual(BASE_SELECTION, { kind: 'base' });
    assert.notDeepEqual(matrixSelection([M3_VARIANT_SAFE_AREA]), BASE_SELECTION);
  });

  it('rejects an empty, duplicated or malformed matrix', () => {
    assert.throws(() => matrixSelection([]), 'an empty matrix is invalid, not base');
    assert.throws(() => matrixSelection([M3_VARIANT_SAFE_AREA, M3_VARIANT_SAFE_AREA]), 'duplicate ids are invalid');
    assert.throws(() => matrixSelection(['']), 'an empty id is invalid');
    assert.throws(() => matrixSelection(['not-a-uuid']), 'a non-uuid id is invalid');
    assert.throws(() => singleSelection(''), 'a single selection needs an id');
  });

  it('refuses to hand a matrix to the M2 single-variant Program pin', () => {
    assert.equal(programVariantIdFor(BASE_SELECTION), null);
    assert.equal(programVariantIdFor(singleSelection(M3_VARIANT_SAFE_AREA)), M3_VARIANT_SAFE_AREA);
    for (const matrix of [matrixSelection([M3_VARIANT_SAFE_AREA]), matrixSelection([M3_VARIANT_SAFE_AREA, M3_VARIANT_CAPTION])]) {
      assert.throws(
        () => programVariantIdFor(matrix),
        (e: { code?: string; message?: string }) => e.code === 'UNSUPPORTED' && /matrix/i.test(e.message ?? ''),
        'a matrix has no single-variant Program/QC/export identity',
      );
    }
  });
});

describe('matrix comparison · the RPC answer is authoritative', () => {
  it('returns the evaluated project and hash unchanged, deterministically', async () => {
    const double = perceptionDouble({ project: m3Project(), matrix: matrixEvaluated() });
    const params = { expectedRevision: 4, selection: matrixSelection([M3_VARIANT_CAPTION, M3_VARIANT_SAFE_AREA]) };
    const first = await client(double).evaluateMatrix(params);
    const second = await client(double).evaluateMatrix(params);
    assert.deepEqual(first, second, 'the same request yields the same bytes: no clock, no random source');
    assert.equal(first.status, 'evaluated');
    const evaluated = first as VariantMatrixEvaluated;
    assert.deepEqual(evaluated.project, (matrixEvaluated() as VariantMatrixEvaluated).project, 'the project is the native evaluation, byte for byte');
    assert.equal(evaluated.evaluationHash, (matrixEvaluated() as VariantMatrixEvaluated).evaluationHash);
    assert.deepEqual(evaluated.conflicts, []);
    // The declared order reached the shell unchanged.
    const calls = double.calls.filter((c) => c.command === PERCEPTION_COMMANDS.evaluateMatrix);
    assert.equal(calls.length, 2);
    assert.deepEqual(calls[0]!.input, params);
    assert.deepEqual(calls[0]!.input.selection, { kind: 'matrix', variantIds: [M3_VARIANT_CAPTION, M3_VARIANT_SAFE_AREA] });
    assert.equal(calls[0]!.envelope.expectedSessionId, double.sessionId());
    assert.equal(calls[0]!.envelope.contractVersion, '1.2.0');
    // Comparison is read-only: no command, no project write.
    assert.equal(double.calls.filter((c) => c.command === 'dispatch').length, 0);
  });

  it('never substitutes a local previewVariant patch for the native answer', async () => {
    const project = m3Project();
    // The local draft API happily patches the overlay even though its base is stale…
    const draft = previewVariant(project, M3_VARIANT_SAFE_AREA);
    assert.equal(draft.project.canvases[0]!.safeArea.bottom, 0.2, 'the local draft patched the canvas');
    assert.match(draft.error ?? '', /基于修订 3/, 'and it admits the base is stale');

    // …while the authoritative RPC refuses to produce a project at all.
    const double = perceptionDouble({ project, matrix: matrixConflict() });
    const result = await client(double).evaluateMatrix({ expectedRevision: 4, selection: m3Selection() });
    assert.equal(result.status, 'conflict');
    assert.equal('project' in result, false, 'a conflict arm carries no project');
    assert.equal('evaluationHash' in result, false, 'a conflict arm claims no evaluation');
    assert.deepEqual(result.selection, m3Selection(), 'the comparison reports the requested selection, never the draft variant');
  });

  it('accepts the RFC 6901 root pointer in typed conflicts', () => {
    const conflict = matrixConflict();
    if (conflict.status !== 'conflict') throw new Error('fixture must be a conflict');
    const root = {
      ...conflict,
      conflicts: [{ ...conflict.conflicts[0]!, path: '', from: '' }],
    };
    assert.equal(assertMatrixResult(root).status, 'conflict');
    for (const bad of [{ ...conflict.conflicts[0]!, path: 'anchors/0' }, { ...conflict.conflicts[0]!, from: 'anchors/0' }]) {
      assert.throws(() => assertMatrixResult({ ...conflict, conflicts: [bad] }), 'a pointer without a leading slash is rejected');
    }
  });

  it('rejects a malformed or self-contradicting matrix answer', () => {
    const evaluated = matrixEvaluated() as VariantMatrixEvaluated;
    const conflict = matrixConflict() as VariantMatrixConflict;
    assert.equal(assertMatrixResult(evaluated).status, 'evaluated');
    assert.equal(assertMatrixResult(conflict).status, 'conflict');
    const cases: Array<[string, unknown]> = [
      ['unknown status', { ...evaluated, status: 'ok' }],
      ['evaluated with conflicts', { ...evaluated, conflicts: conflict.conflicts }],
      ['evaluated without hash', { ...evaluated, evaluationHash: undefined }],
      ['conflict with a project', { ...conflict, project: evaluated.project }],
      ['conflict with no conflicts', { ...conflict, conflicts: [] }],
      ['conflict with an untyped reason', { ...conflict, conflicts: [{ ...conflict.conflicts[0]!, reason: 'whatever' }] }],
      ['not an object', 'evaluated'],
    ];
    for (const [label, value] of cases) assert.throws(() => assertMatrixResult(value), `${label} must be rejected`);
  });
});

describe('conflicts · listed, then rebased only on an explicit action', () => {
  beforeEach(reset);

  it('lists variantId, other, path, from and reason for every conflict', async () => {
    const double = perceptionDouble({ project: m3Project(), matrix: matrixConflict() });
    const result = await client(double).evaluateMatrix({ expectedRevision: 4, selection: m3Selection() });
    const rows = matrixConflictRows(result);
    assert.equal(rows.length, 2);
    assert.deepEqual(rows[0], {
      variantId: M3_VARIANT_CAPTION,
      otherVariantId: M3_VARIANT_SAFE_AREA,
      op: 'replace',
      path: '/canvases/0/safeArea/bottom',
      from: null,
      reason: 'value_mismatch',
      baseRevision: 3,
      targetRevision: 4,
    });
    assert.equal(rows[1]!.from, '/tracks/1/clips/0', 'the `from` pointer of a move is surfaced');
    assert.equal(rows[1]!.reason, 'array_index_drift');
    assert.deepEqual(matrixConflictRows(matrixEvaluated()), [], 'an evaluated matrix has nothing to rebase');
    assert.deepEqual(matrixRebaseIds(result), [M3_VARIANT_CAPTION, M3_VARIANT_SAFE_AREA], 'ordered, unique ids for the atomic rebase');
    assert.deepEqual(matrixRebaseIds(matrixEvaluated()), []);
    // Merely reading the conflict sends nothing.
    assert.equal(double.calls.filter((c) => c.command === 'dispatch').length, 0);
  });

  it('sends exactly one atomic variants.rebase after the user asks for it', async () => {
    const double = perceptionDouble({ project: m3Project(), matrix: matrixConflict() });
    await startSession('', shell({ __NLE_PROJECT__: TARGET }), { invoke: double.invoke, listen: double.listen });
    const result = await client(double).evaluateMatrix({ expectedRevision: 4, selection: m3Selection() });
    const body = rebaseVariantsBody(matrixRebaseIds(result));
    assert.deepEqual(body, { type: 'variants.rebase', variantIds: [M3_VARIANT_CAPTION, M3_VARIANT_SAFE_AREA] });
    await dispatch(body);
    const sent = double.calls.filter((c) => c.command === 'dispatch_v12');
    assert.equal(sent.length, 1, 'one click, one command');
    const command = (sent[0]!.input as { command: { body: { type: string; variantIds: string[] }; expectedRevision: number } }).command;
    assert.equal(command.body.type, 'variants.rebase');
    assert.deepEqual(command.body.variantIds, [M3_VARIANT_CAPTION, M3_VARIANT_SAFE_AREA]);
    assert.equal(command.expectedRevision, 4);
  });
});

describe('revision failure · refresh before anything is rebased', () => {
  it('re-reads the authoritative snapshot instead of trusting the error payload', async () => {
    const double = perceptionDouble({
      project: m3Project(),
      matrix: { reject: { code: 'REVISION_CONFLICT', message: 'stale matrix', data: { expectedRevision: 3, actualRevision: 99 } } },
    });
    const matrixCall = double.calls.length;
    await assert.rejects(
      client(double).evaluateMatrix({ expectedRevision: 3, selection: m3Selection() }),
      (e: { code?: string; data?: { expectedRevision?: number; actualRevision?: number } }) => {
        assert.equal(e.code, 'REVISION_CONFLICT');
        assert.equal(e.data?.expectedRevision, 3);
        assert.equal(e.data?.actualRevision, 4, 'the refreshed snapshot revision, not the payload number');
        return true;
      },
    );
    const commands = double.calls.slice(matrixCall).map((c) => c.command);
    assert.deepEqual(commands, [PERCEPTION_COMMANDS.evaluateMatrix, 'get_snapshot'], 'the failed evaluation is followed by a snapshot refresh');
    assert.equal(double.calls.filter((c) => c.command === 'dispatch').length, 0, 'a stale comparison rebases nothing');
  });
});
