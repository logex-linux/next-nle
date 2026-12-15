/**
 * M3 Sprint 1 · native perception surface (C01 §"macOS capability, analysis and
 * trusted ingest", §"RPC/UI thinness").
 *
 * Acceptance intent:
 *
 *  1. Capabilities are reported with an explicit fallback; an unshipped backend
 *     stays `available:false` / `unverified`. Nothing is inferred locally.
 *  2. Every call is a session-confined, `1.2.0`-typed request envelope and the
 *     result envelope is typed (`{run, runHandle}`, suggestion list, matrix).
 *  3. A shell that does not register the perception commands produces an
 *     explicit `UNSUPPORTED`; a silent mock success is never evidence.
 *  4. Session / project / revision / canvas / selection mismatches fail closed.
 *  5. A run is recorded by exactly one `EditorCommand` carrying the admitted
 *     handle; a wrong handle, a tampered payload and a second consume are
 *     rejected, and a stale source is never silently re-analysed.
 *
 * RED: `src/perception/native-perception.ts` does not exist yet.
 */
import assert from 'node:assert/strict';
import { beforeEach, describe, it } from 'node:test';
import type { CommandError, EditorCommand, PerceptionRunResult } from '@next-nle/contracts';
import { recordRunBody } from '../src/perception/commands';
import { createPerceptionClient, PERCEPTION_COMMANDS } from '../src/perception/native-perception';
import { dispatch, retryConflict, startSession } from '../src/state/session';
import { app, playhead } from '../src/state/store';
import {
  capabilitiesFixture,
  cueSuggestionFixture,
  M3_CANVAS_16_9,
  M3_PROJECT_ID,
  M3_RUN_ID,
  m3Project,
  m3Selection,
  runlessProject,
  runResultFixture,
} from './helpers/m3-fixtures';
import { PERCEPTION_RECORD_COMMAND, perceptionDouble } from './helpers/m3-perception-native';

const shell = (extra: Record<string, unknown> = {}) => ({ __TAURI_INTERNALS__: {}, __NLE_TITLEBAR__: 'overlay', ...extra });
const TARGET = { projectRoot: '/Users/test/Movies/m3', locator: 'project.json' };
const reset = () => {
  playhead.set({ micros: 0, playing: false });
  app.set((s) => ({ ...s, project: null, booting: true, bootIssue: null, conflict: null, external: null, jobs: [], notices: [], file: null, native: false, selection: null, variantId: null }));
};

const ANALYZE = { expectedRevision: 4, analysisMicros: '1000000', canvasId: M3_CANVAS_16_9, selection: m3Selection() };

const client = (double: ReturnType<typeof perceptionDouble>, sessionId?: () => string | null) =>
  createPerceptionClient({ invoke: double.invoke, sessionId: sessionId ?? (() => double.sessionId()), projectId: () => double.project().id });

const nativeCodeOf = (error: CommandError | undefined): unknown => (error?.data as { nativeCode?: unknown } | undefined)?.nativeCode;

describe('native command surface · typed and versioned', () => {
  it('uses the documented command names', () => {
    assert.deepEqual(PERCEPTION_COMMANDS, {
      capabilities: 'perception_capabilities_get',
      analyzeRun: 'perception_runs_analyze',
      suggestCues: 'perception_cues_suggest',
      evaluateMatrix: 'perception_variants_evaluate_matrix',
    });
  });

  it('reports capability fallback without inventing availability', async () => {
    const double = perceptionDouble({ project: m3Project(), capabilities: capabilitiesFixture() });
    const caps = await client(double).capabilities();
    assert.equal(caps.contractVersion, '1.2.0');
    const vision = caps.capabilities.find((c) => c.backend === 'apple-vision')!;
    assert.equal(vision.available, false, 'no binding is shipped in Sprint 1');
    assert.equal(vision.determinism, 'unverified');
    assert.equal(vision.fallback?.backend, 'rgba-edge-saliency-v1', 'the fallback is explicit');
    assert.equal(caps.capabilities.find((c) => c.backend === 'coreml')!.available, false);
    assert.equal(caps.capabilities.find((c) => c.backend === 'rgba-edge-saliency-v1')!.determinism, 'deterministic');
    const call = double.calls.find((c) => c.command === PERCEPTION_COMMANDS.capabilities)!;
    assert.deepEqual(call.input, {}, 'capabilities takes no arguments');
    assert.equal(call.envelope.contractVersion, '1.2.0');
    assert.equal(call.envelope.expectedSessionId, double.sessionId());
  });

  it('returns an explicit unsupported failure when the shell has no perception lane', async () => {
    // `runlessProject()` (not `m3Project()`): the project must start with no committed run, so
    // "no run appears from a failed command" is actually observable. `m3Project()` already
    // carries one admitted run, which would make that assertion unsatisfiable for any
    // frontend implementation.
    const double = perceptionDouble({ project: runlessProject(), run: runResultFixture(), unregistered: [PERCEPTION_COMMANDS.analyzeRun] });
    await assert.rejects(client(double).analyzeRun(ANALYZE), (e: { code?: string; message?: string }) => {
      assert.equal(e.code, 'UNSUPPORTED');
      assert.match(e.message ?? '', /perception|analyze/i);
      return true;
    });
    assert.equal(double.calls.filter((c) => c.command === 'dispatch').length, 0, 'no local inference is applied');
    assert.equal(double.project().perceptionRuns, undefined, 'no run appears from a failed command');
  });

  it('refuses to call the shell without an active session', async () => {
    const double = perceptionDouble({ project: m3Project(), run: runResultFixture() });
    const before = double.calls.length;
    await assert.rejects(client(double, () => null).analyzeRun(ANALYZE), (e: { code?: string }) => e.code === 'UNSUPPORTED');
    assert.equal(double.calls.length, before, 'an unavailable session sends nothing');
  });

  it('surfaces SESSION_CONFLICT instead of retargeting another activation', async () => {
    const double = perceptionDouble({ project: m3Project(), run: runResultFixture() });
    await assert.rejects(client(double, () => 'session-somebody-else').analyzeRun(ANALYZE), (e: { code?: string }) => e.code === 'SESSION_CONFLICT');
    assert.equal(double.calls.filter((c) => c.command === 'dispatch').length, 0);
  });
});

describe('analyze + suggest · typed request and result envelopes', () => {
  it('sends the analyze request as declared and returns the admitted run with its handle', async () => {
    const double = perceptionDouble({ project: m3Project(), run: runResultFixture() });
    const analyzed = await client(double).analyzeRun(ANALYZE);
    assert.equal(analyzed.run.projectId, M3_PROJECT_ID);
    assert.equal(analyzed.run.sourceRevision, ANALYZE.expectedRevision);
    assert.equal(analyzed.run.canvasId, ANALYZE.canvasId);
    assert.deepEqual(analyzed.run.selection, ANALYZE.selection);
    assert.equal(analyzed.run.analysisMicros, ANALYZE.analysisMicros);
    assert.ok(analyzed.runHandle.length > 0, 'the handle is an opaque server receipt');
    assert.ok(!JSON.stringify(analyzed.run).includes(analyzed.runHandle), 'the handle never leaks into the run payload');
    const call = double.calls.find((c) => c.command === PERCEPTION_COMMANDS.analyzeRun)!;
    assert.deepEqual(call.input, ANALYZE);
    assert.equal(call.envelope.contractVersion, '1.2.0');
    assert.equal(call.envelope.expectedSessionId, double.sessionId());
    assert.equal(double.calls.filter((c) => c.command === 'dispatch').length, 0, 'analysis is read-only');
  });

  it('rejects a run whose identity does not match the request', async () => {
    const project = { ...m3Project(), id: '11111111-1111-4111-8111-111111111999' };
    const double = perceptionDouble({ project, run: runResultFixture() });
    await assert.rejects(client(double).analyzeRun(ANALYZE), (e: { code?: string }) => e.code === 'RUN_IDENTITY_MISMATCH');
  });

  it('validates the typed request before anything reaches the shell', async () => {
    const double = perceptionDouble({ project: m3Project(), run: runResultFixture() });
    const before = double.calls.length;
    const bad: Array<[string, Promise<unknown>]> = [
      ['non-canonical time', client(double).analyzeRun({ ...ANALYZE, analysisMicros: '01' })],
      ['negative time', client(double).analyzeRun({ ...ANALYZE, analysisMicros: '-1' })],
      ['empty matrix', client(double).analyzeRun({ ...ANALYZE, selection: { kind: 'matrix', variantIds: [] } as never })],
      ['duplicate matrix', client(double).analyzeRun({ ...ANALYZE, selection: { kind: 'matrix', variantIds: [M3_RUN_ID, M3_RUN_ID] } as never })],
      ['negative revision', client(double).analyzeRun({ ...ANALYZE, expectedRevision: -1 })],
    ];
    for (const [label, promise] of bad) {
      await assert.rejects(promise, (e: { code?: string }) => e.code === 'VALIDATION_FAILED', label);
    }
    assert.equal(double.calls.length, before, 'invalid requests never leave the renderer');
  });

  it('fails closed on stale revision, unknown canvas and unknown run', async () => {
    const stale = perceptionDouble({ project: m3Project(), run: runResultFixture() });
    await assert.rejects(client(stale).analyzeRun({ ...ANALYZE, expectedRevision: 3 }), (e: { code?: string }) => e.code === 'REVISION_CONFLICT');

    const canvas = perceptionDouble({ project: m3Project(), run: runResultFixture() });
    await assert.rejects(client(canvas).analyzeRun({ ...ANALYZE, canvasId: '22222222-2222-4222-8222-2222222222ff' }), (e: { code?: string }) => e.code === 'NOT_FOUND');

    const run = perceptionDouble({ project: m3Project(), suggestions: [] });
    await assert.rejects(
      client(run).suggestCues({ expectedRevision: 4, runId: '44444444-4444-4444-8444-4444444444ff', canvasId: M3_CANVAS_16_9, selection: m3Selection() }),
      (e: { code?: string }) => e.code === 'NOT_FOUND',
    );
  });

  it('asks for cue suggestions with the run identity and returns them unchanged', async () => {
    const suggestion = cueSuggestionFixture();
    const double = perceptionDouble({ project: m3Project(), suggestions: [suggestion] });
    const params = { expectedRevision: 4, runId: M3_RUN_ID, canvasId: M3_CANVAS_16_9, selection: m3Selection() };
    const list = await client(double).suggestCues(params);
    assert.deepEqual(list, [suggestion], 'a suggestion is data: the UI binds nothing by itself');
    const call = double.calls.find((c) => c.command === PERCEPTION_COMMANDS.suggestCues)!;
    assert.deepEqual(call.input, params);
    assert.equal(call.envelope.contractVersion, '1.2.0');
  });
});

describe('admitted run · one command, one consume', () => {
  beforeEach(reset);

  async function bootWithRun(run: PerceptionRunResult = runResultFixture()) {
    const double = perceptionDouble({ project: runlessProject(), run });
    await startSession('', shell({ __NLE_PROJECT__: TARGET }), { invoke: double.invoke, listen: double.listen });
    assert.equal(app.get().project?.revision, 4);
    return { double, analyzed: await client(double).analyzeRun(ANALYZE) };
  }

  it('records the admitted run through exactly one EditorCommand carrying the handle', async () => {
    const { double, analyzed } = await bootWithRun();
    const body = recordRunBody(analyzed);
    assert.deepEqual(body, { type: 'perception.runs.record', run: analyzed.run, runHandle: analyzed.runHandle });
    const result = await dispatch(body);
    assert.equal(result.ok, true, JSON.stringify(!result.ok && result.error));
    // The admitted run travels on the dedicated v1.2 record lane, never the legacy `dispatch` route.
    const sent = double.calls.filter((c) => c.command === PERCEPTION_RECORD_COMMAND);
    assert.equal(sent.length, 1, 'the run is recorded through exactly one perception_runs_record call');
    const record = sent[0]!;
    assert.deepEqual(Object.keys(record.input), ['command'], 'the lane carries exactly the one EditorCommand');
    assert.deepEqual(record.envelope, { expectedSessionId: double.sessionId(), contractVersion: '1.2.0' });
    const command = (record.input as { command: EditorCommand }).command;
    assert.deepEqual(command, { commandId: command.commandId, expectedRevision: 4, body: recordRunBody(analyzed) }, 'the whole EditorCommand travels unmodified');
    assert.equal(command.body.type, 'perception.runs.record');
    assert.equal((command.body as { runHandle?: string }).runHandle, analyzed.runHandle);
    assert.equal(command.expectedRevision, 4);
    assert.equal(double.calls.filter((c) => c.command === 'dispatch').length, 0, 'the legacy dispatch route never records a run');
    assert.equal(app.get().project!.perceptionRuns!.length, 1);
    assert.equal(app.get().project!.revision, 5);
  });

  it('rejects a wrong handle and a tampered payload without recording anything', async () => {
    const { double, analyzed } = await bootWithRun();
    const wrong = await dispatch(recordRunBody({ ...analyzed, runHandle: 'handle-forged' }));
    assert.equal(wrong.ok, false);
    assert.equal(nativeCodeOf(!wrong.ok ? wrong.error : undefined), 'RUN_HANDLE_UNKNOWN');

    const tampered: PerceptionRunResult = structuredClone(analyzed);
    tampered.run.observations[0]!.confidence = 0.01;
    const forged = await dispatch(recordRunBody(tampered));
    assert.equal(forged.ok, false);
    assert.equal(nativeCodeOf(!forged.ok ? forged.error : undefined), 'RUN_PAYLOAD_MISMATCH');

    assert.equal(app.get().project!.perceptionRuns, undefined, 'no run is admitted from a forged payload');
    assert.equal(app.get().project!.revision, 4);
    assert.equal(double.project().perceptionRuns, undefined);
  });

  it('consumes the handle exactly once', async () => {
    const { analyzed } = await bootWithRun();
    assert.equal((await dispatch(recordRunBody(analyzed))).ok, true);
    const again = await dispatch(recordRunBody(analyzed));
    assert.equal(again.ok, false);
    assert.equal(nativeCodeOf(!again.ok ? again.error : undefined), 'RUN_HANDLE_CONSUMED');
    assert.equal(app.get().project!.perceptionRuns!.length, 1, 'the same handle never records twice');
    assert.equal(app.get().project!.revision, 5);
  });

  it('never silently re-analyses a stale run', async () => {
    const { double, analyzed } = await bootWithRun();
    double.advanceRevision(6);
    const stale = await dispatch(recordRunBody(analyzed));
    assert.equal(stale.ok, false);
    assert.equal(!stale.ok && stale.error.code, 'REVISION_CONFLICT', 'the stale revision is reported first');
    assert.equal(app.get().project!.revision, 6, 'the view refreshed to the authoritative revision');

    const retried = await retryConflict();
    assert.equal(retried?.ok, false);
    assert.equal(nativeCodeOf(retried && !retried.ok ? retried.error : undefined), 'RUN_STALE_SOURCE');
    assert.equal(double.calls.filter((c) => c.command === PERCEPTION_COMMANDS.analyzeRun).length, 1, 'no silent re-analysis');
    assert.equal(app.get().project!.perceptionRuns, undefined, 'a stale run is never rebound to the new revision');
  });
});
