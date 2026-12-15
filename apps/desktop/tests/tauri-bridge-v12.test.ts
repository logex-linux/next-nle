/**
 * M3 Sprint 1 · native v1.2 mutation routing.
 *
 * The legacy `dispatch` lane stays frozen on the omitted-version 1.1 surface.
 * Every v1.2 body (anchors/cue/rebase, including nested transactions) must use
 * the session-confined, explicitly versioned `dispatch_v12` command instead of
 * failing on the legacy lane.
 */
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import type { CommandBody } from '@next-nle/contracts';
import { TauriNativeBridge, type Invoke } from '../src/bridge/tauri-bridge';
import { buildDemoProject } from '../src/mock/demo-project';
import { ids, nativeDouble } from './helpers/native-double';

function shell() {
  const native = nativeDouble({ open: buildDemoProject() });
  const calls: Array<{ command: string; args: Record<string, unknown> }> = [];
  const invoke: Invoke = async (command, args) => {
    if (command === 'dispatch_v12') {
      calls.push({ command, args: structuredClone(args) as Record<string, unknown> });
      const commandValue = (args.input as { command: { commandId: string; body: CommandBody } }).command;
      return {
        commandResult: { event: { commandId: commandValue.commandId, revision: 1, commandType: commandValue.body.type }, revision: 1 },
        revisionEventEmitted: true,
      };
    }
    return native.invoke(command, args);
  };
  const bridge = new TauriNativeBridge({ invoke, listen: native.listen, newId: ids() });
  return { bridge, calls, native };
}

const command = (commandId: string, body: CommandBody) => ({ commandId, expectedRevision: 0, body });

describe('tauri native bridge · v1.2 mutation lane', () => {
  it('routes anchors, cue acceptance and variant rebase through dispatch_v12', async () => {
    const { bridge, calls } = shell();
    await bridge.connect();
    const bodies: CommandBody[] = [
      { type: 'anchors.review', anchorId: '55555555-5555-4555-8555-555555555555', actor: 'editor', status: 'approved' },
      { type: 'variants.rebase', variantIds: ['aaaaaaaa-0000-4000-8000-000000000001'] },
    ];
    for (const [index, body] of bodies.entries()) {
      const result = await bridge.apply(command(`aaaaaaaa-0000-4000-8000-00000000000${index}`, body));
      assert.equal(result.ok, true, `${body.type}: ${JSON.stringify(result)}`);
      assert.equal(calls.length, index + 1);
      assert.equal(calls[index]!.command, 'dispatch_v12');
      assert.equal(calls[index]!.args.expectedSessionId, bridge.sessionIdentity());
      assert.equal(calls[index]!.args.contractVersion, '1.2.0');
      assert.deepEqual((calls[index]!.args.input as { command: unknown }).command, command(`aaaaaaaa-0000-4000-8000-00000000000${index}`, body));
    }
  });

  it('routes a nested transaction containing a v1.2 body through the versioned lane', async () => {
    const { bridge, calls } = shell();
    await bridge.connect();
    const body: CommandBody = {
      type: 'transaction.apply',
      mode: 'all_or_nothing',
      commands: [
        { type: 'timeline.update_clip', clipId: 'clip-a', patch: { op: 'replace', path: '/name', value: 'x' } },
        { type: 'anchors.review', anchorId: '55555555-5555-4555-8555-555555555555', actor: 'editor', status: 'approved' },
      ],
    };
    const result = await bridge.apply(command('aaaaaaaa-0000-4000-8000-000000000010', body));
    assert.equal(result.ok, true, JSON.stringify(result));
    assert.equal(calls.length, 1);
    assert.equal(calls[0]!.command, 'dispatch_v12');
    assert.deepEqual((calls[0]!.args.input as { command: unknown }).command, command('aaaaaaaa-0000-4000-8000-000000000010', body));
  });

  it('refuses a v1.2 body without an active session and sends nothing', async () => {
    const { bridge, calls, native } = shell();
    const before = native.calls.length;
    const result = await bridge.apply(command('aaaaaaaa-0000-4000-8000-000000000011', { type: 'anchors.review', anchorId: '55555555-5555-4555-8555-555555555555', actor: 'editor', status: 'approved' }));
    assert.equal(result.ok, false);
    assert.deepEqual(calls, []);
    assert.equal(native.calls.length, before);
  });
});
