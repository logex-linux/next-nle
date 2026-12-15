/**
 * Authoritative variant project for the native Program / QC / export lane.
 *
 * Acceptance intent:
 *
 *  1. The base Program (`variantId === null`) is the caller's project: no backend call.
 *  2. A client failure, a conflict or a missing native lane is a typed rejection — never a
 *     local `previewVariant` patch, never a mock project, never a retry.
 *  3. Only an `evaluated` answer is returned, and it is the complete native project.
 *  4. An answer whose identity no longer matches the request, and an aborted call, reject;
 *     a stale answer is never returned as current authoritative data.
 */
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import type { Project, VariantMatrixEvaluated, VariantMatrixResult } from '@next-nle/contracts';
import { PerceptionRpcError, type EvaluateMatrixParams, type PerceptionClient } from '../src/perception/native-perception';
import { loadAuthoritativeVariantProject } from '../src/perception/variant-project';
import { previewVariant } from '../src/preview/composition';
import { startSession } from '../src/state/session';
import { M3_VARIANT_SAFE_AREA, matrixConflict, matrixEvaluated, m3Project } from './helpers/m3-fixtures';

const OTHER_PROJECT = '11111111-1111-4111-8111-111111111199';
const codeOf = (e: unknown): unknown => (e as { code?: unknown } | null)?.code;

function fakeClient(evaluate: (params: EvaluateMatrixParams) => Promise<unknown>) {
  const calls: EvaluateMatrixParams[] = [];
  const unused = () => Promise.reject(new Error('not part of this step'));
  const client: PerceptionClient = {
    capabilities: unused,
    analyzeRun: unused,
    suggestCues: unused,
    async evaluateMatrix(params) {
      calls.push(structuredClone(params));
      return (await evaluate(params)) as VariantMatrixResult;
    },
  };
  return { client, calls };
}

/** The native answer for one `single` selection: a complete project no local patch could produce. */
function nativeEvaluated(): VariantMatrixEvaluated {
  const project = structuredClone(m3Project());
  project.canvases[0]!.safeArea.bottom = 0.2;
  project.name = 'native evaluated';
  const fixture = matrixEvaluated() as VariantMatrixEvaluated;
  return {
    ...fixture,
    projectId: project.id,
    inputRevision: project.revision,
    selection: { kind: 'single', variantId: M3_VARIANT_SAFE_AREA },
    project,
    appliedLayers: [{ variantId: M3_VARIANT_SAFE_AREA, enabled: true, appliedOperationCount: 1 }],
    conflicts: [],
  };
}

describe('authoritative variant project · native answer or nothing', () => {
  it('returns the base project without asking the backend', async () => {
    const project = m3Project();
    const { client, calls } = fakeClient(async () => nativeEvaluated());
    const result = await loadAuthoritativeVariantProject({ project, variantId: null, client });
    assert.equal(result, project, 'the base Program is the caller project itself');
    assert.equal(calls.length, 0);
  });

  it('rejects a client failure without falling back to a local patch', async () => {
    const project = m3Project();
    const before = structuredClone(project);
    const { client, calls } = fakeClient(async () => {
      throw new PerceptionRpcError('REVISION_CONFLICT', 'stale matrix evaluation', { expectedRevision: 4, actualRevision: 5 });
    });
    await assert.rejects(loadAuthoritativeVariantProject({ project, variantId: M3_VARIANT_SAFE_AREA, client }), (e) => codeOf(e) === 'REVISION_CONFLICT');
    assert.equal(calls.length, 1, 'no retry');
    assert.deepEqual(project, before, 'the input project is untouched');
  });

  it('rejects a conflict arm and an answer that is not the requested single identity', async () => {
    const project = m3Project();
    const conflict = fakeClient(async () => matrixConflict());
    await assert.rejects(loadAuthoritativeVariantProject({ project, variantId: M3_VARIANT_SAFE_AREA, client: conflict.client }), (e) => codeOf(e) === 'VARIANT_MATRIX_CONFLICT');

    const evaluated = nativeEvaluated();
    const stale = [
      { ...evaluated, inputRevision: 5, project: { ...evaluated.project, revision: 5 } },
      { ...evaluated, projectId: OTHER_PROJECT, project: { ...evaluated.project, id: OTHER_PROJECT } },
      { ...evaluated, selection: { kind: 'matrix', variantIds: [M3_VARIANT_SAFE_AREA] } },
    ];
    for (const answer of stale) {
      const { client } = fakeClient(async () => answer);
      await assert.rejects(loadAuthoritativeVariantProject({ project, variantId: M3_VARIANT_SAFE_AREA, client }), (e) => codeOf(e) === 'RUN_IDENTITY_MISMATCH');
    }
  });

  it('returns the complete native project, not a local previewVariant draft', async () => {
    const project = m3Project();
    const before = structuredClone(project);
    const answer = nativeEvaluated();
    const { client, calls } = fakeClient(async () => answer);
    const result: Project = await loadAuthoritativeVariantProject({ project, variantId: M3_VARIANT_SAFE_AREA, client });
    assert.deepEqual(calls, [{ expectedRevision: 4, selection: { kind: 'single', variantId: M3_VARIANT_SAFE_AREA } }]);
    assert.deepEqual(result, answer.project, 'byte for byte the native evaluation');
    assert.deepEqual(result.perceptionRuns, before.perceptionRuns, 'immutable perception truth is carried through');
    assert.notDeepEqual(result, previewVariant(project, M3_VARIANT_SAFE_AREA).project, 'the local draft is never the answer');
    assert.deepEqual(project, before, 'the input project is untouched');
  });

  it('rejects before sending and after receiving when the signal aborted', async () => {
    const project = m3Project();
    const answer = nativeEvaluated();
    const pre = new AbortController();
    pre.abort();
    const early = fakeClient(async () => answer);
    await assert.rejects(loadAuthoritativeVariantProject({ project, variantId: M3_VARIANT_SAFE_AREA, client: early.client, signal: pre.signal }), (e) => codeOf(e) === 'ABORTED');
    assert.equal(early.calls.length, 0, 'an aborted request never leaves the renderer');

    const late = new AbortController();
    const inFlight = fakeClient(async () => {
      late.abort();
      return answer;
    });
    await assert.rejects(loadAuthoritativeVariantProject({ project, variantId: M3_VARIANT_SAFE_AREA, client: inFlight.client, signal: late.signal }), (e) => codeOf(e) === 'ABORTED');
    assert.equal(inFlight.calls.length, 1);
  });

  it('refuses to answer without a native perception lane', async () => {
    const project = m3Project();
    await startSession('', {});
    await assert.rejects(loadAuthoritativeVariantProject({ project, variantId: M3_VARIANT_SAFE_AREA }), (e) => codeOf(e) === 'UNSUPPORTED', 'the mock bridge has no authoritative variant');
  });
});
