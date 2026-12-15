/**
 * Focused lane: `apply` must route `perception.runs.record` to the dedicated
 * v1.2 command `perception_runs_record` (session-confined, `1.2.0` envelope,
 * canonical snapshot receipt) and keep every other body on the legacy
 * `dispatch` / `undo` / `redo` surface.
 *
 * The double is `helpers/native-double.ts` (unchanged); the record receipt is a
 * local stub of the native answer and is returned verbatim, so the assertions
 * can prove the bridge never re-reads `get_snapshot` for this body.
 */
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import type { EditorCommand, PerceptionRun, Project } from '@next-nle/contracts';
import { TauriNativeBridge, type Invoke } from '../src/bridge/tauri-bridge';
import { buildDemoProject } from '../src/mock/demo-project';
import { recordRunBody } from '../src/perception/commands';
import { runResultFixture } from './helpers/m3-fixtures';
import { ids, nativeDouble } from './helpers/native-double';

const ROOT = '/Users/test/Movies/launch';

/** Stub of `perception_runs_record`'s answer: the authoritative native snapshot. */
function recordReceipt(base: Project, run: PerceptionRun, revision: number, commandId: string) {
  return {
    commandResult: { event: { commandId, revision, commandType: 'perception.runs.record' }, revision },
    revisionEventEmitted: true,
    project: { ...structuredClone(base), revision, perceptionRuns: [...(base.perceptionRuns ?? []), structuredClone(run)] },
    revision,
    projectId: base.id,
    projectRoot: ROOT,
  };
}

function shell(open?: Project) {
  const native = nativeDouble(open ? { open } : {});
  const records: Array<{ input: Record<string, unknown>; envelope: Record<string, unknown> }> = [];
  const invoke: Invoke = async (command, args) => {
    if (command !== 'perception_runs_record') return native.invoke(command, args);
    const { input, ...envelope } = args;
    records.push({ input: structuredClone(input), envelope: structuredClone(envelope) });
    const cmd = (input as { command: EditorCommand }).command;
    const body = cmd.body as { type: string; run: PerceptionRun };
    if (body.type !== 'perception.runs.record') return Promise.reject({ code: 'VALIDATION_FAILED', message: 'perception_runs_record only accepts perception.runs.record', data: {}, retryable: false });
    return recordReceipt(native.project()!, body.run, cmd.expectedRevision + 1, cmd.commandId);
  };
  return { native, invoke, records };
}

const recordCommand = (commandId: string, expectedRevision: number): EditorCommand => ({
  commandId,
  expectedRevision,
  body: recordRunBody(runResultFixture()) as EditorCommand['body'],
});

describe('tauri native bridge · perception.runs.record lane', () => {
  it('records through perception_runs_record and answers from its own snapshot receipt', async () => {
    const { native, invoke, records } = shell(buildDemoProject());
    const newId = ids();
    const bridge = new TauriNativeBridge({ invoke, listen: native.listen, newId });
    await bridge.connect();
    const before = native.calls.length;
    const commandId = newId();

    const result = await bridge.apply(recordCommand(commandId, 0));

    assert.equal(result.ok, true);
    assert.deepEqual(native.calls.slice(before).map((c) => c.command), [], 'no dispatch and no second get_snapshot for this body');
    assert.equal(records.length, 1);
    assert.deepEqual(records[0]!.envelope, { expectedSessionId: native.sessionId(), contractVersion: '1.2.0' });
    assert.deepEqual(records[0]!.input, { command: { commandId, expectedRevision: 0, body: recordRunBody(runResultFixture()) } });

    const receipt = recordReceipt(buildDemoProject(), runResultFixture().run, 1, commandId);
    assert.equal(result.ok && result.revision, receipt.revision, 'the revision comes from the record receipt');
    assert.deepEqual(result.ok && result.project, receipt.project, 'the project comes from the record receipt');
    assert.equal(bridge.status().revision, receipt.revision);
    assert.equal(bridge.status().applied, 1);
  });

  it('refuses a record without an active session instead of sending an unknown session id', async () => {
    const { native, invoke, records } = shell();
    const bridge = new TauriNativeBridge({ invoke, listen: native.listen, newId: ids() });

    const result = await bridge.apply(recordCommand('aaaaaaaa-0000-4000-8000-00000000aaaa', 0));

    assert.equal(result.ok, false);
    assert.deepEqual(records, [], 'nothing is sent on the record lane');
    assert.deepEqual(native.calls, [], 'nothing is sent on the legacy lane either');
    const error = !result.ok ? result.error : null;
    assert.equal(error?.code, 'INTERNAL');
    assert.equal((error?.data as { nativeCode?: string } | undefined)?.nativeCode, 'SESSION_CONFLICT');
  });

  it('keeps every other body on dispatch / history unchanged', async () => {
    const { native, invoke, records } = shell(buildDemoProject());
    const newId = ids();
    const bridge = new TauriNativeBridge({ invoke, listen: native.listen, newId });
    await bridge.connect();
    const clip = (await bridge.getProject()).tracks.find((t) => t.kind === 'subtitle')!.clips[0]!;

    const edit = await bridge.apply({ commandId: newId(), expectedRevision: 0, body: { type: 'timeline.update_clip', clipId: clip.id, patch: { op: 'replace', path: '/text', value: '原生后端' } } });
    assert.equal(edit.ok && edit.revision, 1);
    assert.deepEqual(native.calls.slice(-2).map((c) => c.command), ['dispatch', 'get_snapshot']);
    const dispatched = (native.calls.find((c) => c.command === 'dispatch')!.input as { command: EditorCommand }).command;
    assert.equal(dispatched.expectedRevision, 0);
    assert.deepEqual(dispatched.body, { type: 'timeline.update_clip', clipId: clip.id, patch: { op: 'replace', path: '/text', value: '原生后端' } });

    const undo = await bridge.apply({ commandId: newId(), expectedRevision: 1, body: { type: 'history.undo' } });
    assert.equal(undo.ok, true);
    assert.deepEqual(Object.keys(native.calls.find((c) => c.command === 'undo')!.input).sort(), ['commandId', 'expectedRevision']);
    assert.deepEqual(records, [], 'the record lane is never used for legacy bodies');
  });
});
