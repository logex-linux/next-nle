/**
 * M3 Sprint 1 · anchor review UI (C01 §"Immutable perception truth versus
 * review state", C02 nested-review corrections).
 *
 * Acceptance intent — every point below is a *behaviour* the desktop lane owes
 * the frozen contract:
 *
 *  1. Raw observations, confidence and source provenance are displayed
 *     read-only; the only writable anchor fields are label / startMicros /
 *     endMicros / bbox.
 *  2. Proposal, approve, reject, override and cue acceptance are each exactly
 *     one explicit `EditorCommand` carrying an actor and the observed
 *     `expectedRevision`; undo/redo stay commands with their own revision check.
 *  3. Building or displaying them has no render, hover or selection side
 *     effect: no IPC, no store write, no pixel work.
 *  4. An override patch can only touch label/time/bbox — never raw run truth,
 *     confidence or the core-derived review journal.
 *  5. A missing revision or a backend RPC error is shown to the user; it never
 *     becomes a local success.
 *
 * RED: `src/perception/{commands,view}.ts` do not exist yet.
 */
import assert from 'node:assert/strict';
import { beforeEach, describe, it } from 'node:test';
import type { EditorCommand, Project } from '@next-nle/contracts';
import { anchorObservations, approvedSubjectAnchors } from '../src/perception/view';
import { acceptCueSuggestionBody, anchorOverridePatch, overrideAnchorBody, proposeAnchorBody, reviewAnchorBody } from '../src/perception/commands';
import { dispatch, redo, startSession, undo } from '../src/state/session';
import type { Invoke } from '../src/bridge/tauri-bridge';
import { app, playhead } from '../src/state/store';
import { nativeDouble } from './helpers/native-double';
import {
  cueSuggestionFixture,
  M3_ANCHOR_APPROVED,
  M3_CANVAS_16_9,
  M3_OBS_SUBJECT,
  M3_RUN_ID,
  m3Project,
  m3Selection,
  proposedAnchorProject,
  twoApprovedSubjectsProject,
  UUID_RE,
} from './helpers/m3-fixtures';

const shell = (extra: Record<string, unknown> = {}) => ({ __TAURI_INTERNALS__: {}, __NLE_TITLEBAR__: 'overlay', ...extra });
const reset = () => {
  playhead.set({ micros: 0, playing: false });
  app.set((s) => ({
    ...s,
    project: null,
    booting: true,
    bootIssue: null,
    conflict: null,
    external: null,
    assetTasks: [],
    assetHealth: {},
    jobs: [],
    notices: [],
    file: null,
    native: false,
    aspect: '16:9',
    variantId: null,
    selection: null,
    exportProfile: 'ffv1',
  }));
};

const TARGET = { projectRoot: '/Users/test/Movies/m3', locator: 'project.json' };

async function boot(project: Project = m3Project()) {
  const native = nativeDouble({ open: project, root: TARGET.projectRoot, openLocator: TARGET.locator });
  await startSession('', shell({ __NLE_PROJECT__: TARGET }), native);
  assert.equal(app.get().status?.kind, 'tauri', 'the anchor lane runs on the native bridge, not the mock');
  assert.equal(app.get().project?.id, project.id);
  return native;
}

const dispatchedCommands = (calls: Array<{ command: string; input: Record<string, unknown> }>) =>
  calls.filter((c) => c.command === 'dispatch_v12').map((c) => (c.input as { command: EditorCommand }).command);

const allBodies = () => [
  proposeAnchorBody({ runId: M3_RUN_ID, observationId: M3_OBS_SUBJECT, actor: 'editor' }),
  reviewAnchorBody({ anchorId: M3_ANCHOR_APPROVED, actor: 'editor', status: 'approved' }),
  reviewAnchorBody({ anchorId: M3_ANCHOR_APPROVED, actor: 'editor', status: 'rejected', rationale: 'not the speaker' }),
  overrideAnchorBody({ anchorId: M3_ANCHOR_APPROVED, actor: 'editor', patch: anchorOverridePatch([{ op: 'replace', path: '/bbox', value: { x: 0.2, y: 0.2, width: 0.2, height: 0.3 } }]) }),
  acceptCueSuggestionBody({ suggestion: cueSuggestionFixture(), actor: 'editor' }),
];

describe('anchor display · raw truth is read-only', () => {
  it('shows the observation confidence, provenance and review state without any write path', () => {
    const project = m3Project();
    const views = anchorObservations(project);
    const approved = views.find((v) => v.anchorId === M3_ANCHOR_APPROVED);
    assert.ok(approved, 'the approved anchor is listed');
    assert.equal(approved.confidence, 0.91, 'confidence is the committed observation value');
    assert.equal(approved.source?.runId, M3_RUN_ID);
    assert.equal(approved.source?.observationId, M3_OBS_SUBJECT);
    assert.equal(approved.source?.backend, 'rgba-edge-saliency-v1');
    assert.equal(approved.source?.determinism, 'deterministic');
    assert.equal(approved.review?.status, 'approved');
    assert.equal(approved.readOnly, true);
    // Only the four reviewable fields are writable; confidence/source/kind are not.
    assert.deepEqual([...approved.editableFields].sort(), ['bbox', 'endMicros', 'label', 'startMicros']);
    // The view is frozen data: no setter, no shared reference into the project.
    assert.ok(Object.isFrozen(approved));
    assert.ok(Object.isFrozen(approved.source));
    assert.ok(Object.isFrozen(approved.raw));
    assert.throws(() => {
      (approved as { confidence: number }).confidence = 0.1;
    }, 'a view must not be editable');
    assert.throws(() => {
      (approved.source as { runId: string }).runId = 'forged';
    });
  });

  it('keeps the raw run bytes untouched and shows an override apart from the observation', () => {
    const project = m3Project();
    const before = structuredClone(project);
    const approved = anchorObservations(project).find((v) => v.anchorId === M3_ANCHOR_APPROVED)!;
    // The fixture anchor was overridden on label+bbox: the reviewed values differ from the run.
    assert.equal(approved.label, 'performer (approved)');
    assert.equal(approved.raw?.label, 'performer');
    assert.deepEqual(approved.review?.overriddenFields, ['label', 'bbox']);
    assert.equal(approved.raw?.classification, 'semantic');
    assert.deepEqual(project, before, 'building the view never mutates the project');
    assert.deepEqual(project.perceptionRuns, before.perceptionRuns);
    assert.deepEqual(project.perceptionReviewEvents, before.perceptionReviewEvents);
  });

  it('lists only approved, time-, canvas- and selection-matching subjects', () => {
    const project = twoApprovedSubjectsProject();
    const at = { micros: '1000000', canvasId: M3_CANVAS_16_9, selection: m3Selection() };
    const listed = approvedSubjectAnchors(project, at);
    assert.equal(listed.length, 2, 'both approved subjects are offered — neither is picked for the user');
    assert.deepEqual(listed.map((v) => v.anchorId).sort(), ['55555555-5555-4555-8555-555555555555', '55555555-5555-4555-8555-555555555556']);
    // A proposed anchor never appears as approved.
    assert.ok(!approvedSubjectAnchors(proposedAnchorProject(), at).some((v) => v.anchorId === M3_ANCHOR_APPROVED));
    // Outside the anchor interval, or on another canvas / selection, nothing matches.
    assert.deepEqual(approvedSubjectAnchors(project, { ...at, micros: '5000000' }), []);
    assert.deepEqual(approvedSubjectAnchors(project, { ...at, canvasId: '22222222-2222-4222-8222-222222222223' }), []);
    assert.deepEqual(approvedSubjectAnchors(project, { ...at, selection: { kind: 'base' } }), []);
  });
});

describe('review mutations · one explicit EditorCommand each', () => {
  beforeEach(reset);

  it('constructs proposal, approve, reject, override and cue acceptance with actor + expectedRevision', async () => {
    const native = await boot();
    const bodies = allBodies();
    const submitted: EditorCommand[] = [];
    for (const body of bodies) {
      const revision = app.get().project!.revision;
      await dispatch(body);
      const sent = dispatchedCommands(native.calls);
      const command = sent[sent.length - 1]!;
      submitted.push(command);
      assert.deepEqual(command.body, body);
      assert.equal(command.expectedRevision, revision, 'every mutation carries the observed revision');
      assert.match(command.commandId, UUID_RE);
    }
    assert.equal(submitted.length, bodies.length);
    assert.equal(new Set(submitted.map((c) => c.commandId)).size, bodies.length, 'one action, one command id');
    // Each body names the actor the user acted as (cue acceptance carries it too).
    for (const command of submitted) {
      const body = command.body as { actor?: string };
      assert.equal(body.actor, 'editor');
    }
  });

  it('never writes raw run truth, confidence or the journal through a generic patch', async () => {
    const native = await boot();
    const bodies = [
      proposeAnchorBody({ runId: M3_RUN_ID, observationId: M3_OBS_SUBJECT, actor: 'editor' }),
      reviewAnchorBody({ anchorId: M3_ANCHOR_APPROVED, actor: 'editor', status: 'approved' }),
      overrideAnchorBody({ anchorId: M3_ANCHOR_APPROVED, actor: 'editor', patch: anchorOverridePatch([{ op: 'replace', path: '/label', value: 'speaker' }]) }),
    ];
    for (const body of bodies) await dispatch(body);
    for (const command of dispatchedCommands(native.calls)) {
      assert.notEqual(command.body.type, 'project.patch', 'no generic patch may carry review truth');
      const text = JSON.stringify(command.body);
      assert.doesNotMatch(text, /perceptionRuns|perceptionReviewEvents/, 'raw runs and the journal are core-derived only');
      assert.doesNotMatch(text, /"confidence"/, 'confidence is never re-written by the UI');
      assert.doesNotMatch(text, /"source"\s*:/, 'source identity is never re-written by the UI');
    }
    // The only backend calls a review action makes are the command and its snapshot.
    const commands = new Set(native.calls.map((c) => c.command));
    assert.ok([...commands].every((c) => ['dispatch_v12', 'get_snapshot'].includes(c)), `unexpected backend calls: ${[...commands].join(',')}`);
  });

  it('has no render, hover or selection side effect', async () => {
    const native = await boot();
    app.set((s) => ({ ...s, selection: 'clip-a', aspect: '9:16' }));
    const uiState = () => JSON.stringify({ selection: app.get().selection, aspect: app.get().aspect, variantId: app.get().variantId, playhead: playhead.get(), project: app.get().project });
    const before = uiState();
    const calls = native.calls.length;
    // Reading and constructing are pure: no IPC, no store write, no pixel work.
    anchorObservations(app.get().project!);
    approvedSubjectAnchors(app.get().project!, { micros: '1000000', canvasId: M3_CANVAS_16_9, selection: m3Selection() });
    for (const body of allBodies()) assert.ok(body);
    assert.equal(uiState(), before, 'the UI state is untouched by review construction');
    assert.equal(native.calls.length, calls, 'no backend call is made before the user commits');
    assert.ok(!native.calls.some((c) => ['render_frame', 'start_exports', 'quality_audit'].includes(c.command)));
  });

  it('undoes and redoes a review through history commands, not a local rollback', async () => {
    const native = await boot();
    const start = native.calls.length;
    await undo();
    await redo();
    const calls = native.calls.slice(start).filter((c) => c.command === 'undo' || c.command === 'redo');
    assert.deepEqual(calls.map((c) => c.command), ['undo', 'redo'], 'history travels as its own commands, followed by a snapshot');
    for (const call of calls) {
      assert.match(String(call.input.commandId), UUID_RE);
      assert.equal(typeof call.input.expectedRevision, 'number', 'undo/redo carry their own revision check');
    }
  });
});

describe('override patch · only label, time and bbox', () => {
  it('accepts the four reviewable fields and rejects everything else', () => {
    const ok = anchorOverridePatch([
      { op: 'replace', path: '/label', value: 'speaker' },
      { op: 'replace', path: '/startMicros', value: '0' },
      { op: 'replace', path: '/endMicros', value: '2000000' },
      { op: 'replace', path: '/bbox', value: { x: 0.2, y: 0.2, width: 0.2, height: 0.3 } },
    ]);
    assert.equal(ok.operations.length, 4);
    for (const path of ['/confidence', '/source', '/source/runId', '/review', '/review/status', '/kind', '/id', '/perceptionRuns', '/perceptionReviewEvents', '/runId']) {
      assert.throws(() => anchorOverridePatch([{ op: 'replace', path, value: 1 } as never]), `${path} must be rejected`);
      assert.throws(
        () => overrideAnchorBody({ anchorId: M3_ANCHOR_APPROVED, actor: 'editor', patch: { operations: [{ op: 'replace', path, value: 1 } as never] } }),
        `${path} must be rejected before dispatch`,
      );
    }
    // A bbox override is still a measurement: bounded, positive, canonical time.
    assert.throws(() => anchorOverridePatch([{ op: 'replace', path: '/bbox', value: { x: 0.7, y: 0.2, width: 0.5, height: 0.2 } }]), 'overflow must be rejected');
    assert.throws(() => anchorOverridePatch([{ op: 'replace', path: '/bbox', value: { x: 0.2, y: 0.2, width: 0, height: 0.2 } }]), 'zero size must be rejected');
    assert.throws(() => anchorOverridePatch([{ op: 'replace', path: '/startMicros', value: '01' }]), 'non-canonical micros must be rejected');
    assert.throws(() => anchorOverridePatch([{ op: 'replace', path: '/label', value: '' }]), 'an empty label must be rejected');
  });

  it('refuses an actorless command', () => {
    assert.throws(() => reviewAnchorBody({ anchorId: M3_ANCHOR_APPROVED, actor: '  ', status: 'approved' }), 'a review needs an actor');
    assert.throws(() => proposeAnchorBody({ runId: M3_RUN_ID, observationId: M3_OBS_SUBJECT, actor: '' }), 'a proposal needs an actor');
    assert.throws(() => acceptCueSuggestionBody({ suggestion: cueSuggestionFixture(), actor: '' }), 'an acceptance needs an actor');
    assert.throws(() => overrideAnchorBody({ anchorId: M3_ANCHOR_APPROVED, actor: '', patch: anchorOverridePatch([{ op: 'replace', path: '/label', value: 'x' }]) }));
    // `proposed` is not a review the user can set: it is the state a proposal creates.
    assert.throws(() => reviewAnchorBody({ anchorId: M3_ANCHOR_APPROVED, actor: 'editor', status: 'proposed' as never }));
  });
});

describe('failures · shown to the user, never applied locally', () => {
  beforeEach(reset);

  it('surfaces a stale revision as a conflict and leaves the anchor untouched', async () => {
    const project = proposedAnchorProject();
    const native = await boot(project);
    // Another writer commits r5 while our view is still r4.
    native.external({ type: 'anchors.upsert', anchor: { ...project.semanticAnchors[0]!, id: '55555555-5555-4555-8555-5555555555f0', label: 'agent beat' } });
    app.set((s) => ({ ...s, project: { ...s.project!, revision: 4 }, external: null }));

    const result = await dispatch(reviewAnchorBody({ anchorId: M3_ANCHOR_APPROVED, actor: 'editor', status: 'approved' }));
    assert.equal(result.ok, false);
    assert.equal(!result.ok && result.error.code, 'REVISION_CONFLICT');
    const conflict = app.get().conflict;
    assert.ok(conflict, 'the rejected review is kept for an explicit retry');
    assert.deepEqual([conflict.expected, conflict.actual], [4, 5]);
    const anchor = app.get().project!.semanticAnchors.find((a) => a.id === M3_ANCHOR_APPROVED)!;
    assert.equal(anchor.review?.status, 'proposed', 'nothing was approved locally');
    assert.deepEqual(app.get().project!.perceptionReviewEvents, [], 'no journal entry is invented by the UI');
  });

  it('shows a backend RPC error and applies nothing', async () => {
    const project = proposedAnchorProject();
    const native = nativeDouble({ open: project, root: TARGET.projectRoot, openLocator: TARGET.locator });
    const invoke: Invoke = async (command, args) =>
      command === 'dispatch_v12' ? Promise.reject({ code: 'NOT_FOUND', message: `run ${M3_RUN_ID} 未登记`, data: {} }) : native.invoke(command, args);
    const transport = { invoke, listen: native.listen };
    await startSession('', shell({ __NLE_PROJECT__: TARGET }), transport);
    const anchorsBefore = structuredClone(app.get().project!.semanticAnchors);

    const result = await dispatch(proposeAnchorBody({ runId: M3_RUN_ID, observationId: M3_OBS_SUBJECT, actor: 'editor' }));
    assert.equal(result.ok, false);
    const notice = app.get().notices.find((n) => n.tone === 'error');
    assert.ok(notice, 'an RPC error must be visible');
    assert.match(notice.text, /run 4444|未登记/, 'the backend message is shown, not swallowed');
    assert.equal(app.get().project!.revision, 4);
    assert.deepEqual(app.get().project!.semanticAnchors, anchorsBefore, 'no optimistic local anchor');
    assert.equal(app.get().conflict, null, 'a non-conflict error is not turned into a retry state');
  });

  it('never turns a missing revision into a local success', async () => {
    await boot();
    const body = reviewAnchorBody({ anchorId: M3_ANCHOR_APPROVED, actor: 'editor', status: 'approved' });
    app.set((s) => ({ ...s, project: { ...s.project!, revision: undefined as unknown as number } }));
    const result = await dispatch(body);
    assert.equal(result.ok, false, 'a command without a revision is never reported as applied');
    assert.ok(app.get().notices.some((n) => n.tone === 'error'), 'the rejection is visible');
    assert.equal(app.get().conflict, null);
  });
});
