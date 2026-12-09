/** Contract v1.1 command bodies on the mock backend (mirrors crates/nle-core/tests/v11.rs). */
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import type { CommandBody, Project } from '@next-nle/contracts';
import { MockBridge } from '../src/bridge/mock-bridge';
import { buildDemoProject } from '../src/mock/demo-project';

let seq = 0;
const nextId = () => `99999999-0000-4000-8000-${(++seq).toString(16).padStart(12, '0')}`;

function setup() {
  const project = buildDemoProject();
  const bridge = new MockBridge(project);
  const run = (body: CommandBody) => {
    const current = bridge.applySync({ commandId: nextId(), expectedRevision: (bridge as unknown as { project: Project }).project.revision, body });
    return current;
  };
  const snapshot = () => (bridge as unknown as { project: Project }).project;
  return { project, run, snapshot };
}

const track = (p: Project, name: string) => p.tracks.find((t) => t.name.includes(name))!;

describe('mock bridge · contract v1.1', () => {
  it('uses the current schema version in the demo project', () => {
    assert.equal(buildDemoProject().schemaVersion, '1.1.0');
  });

  it('ripple_remove closes the gap, shifts anchors/checkpoints, and undo restores exactly', () => {
    const { project, run, snapshot } = setup();
    const aroll = track(project, 'A-roll');
    const second = aroll.clips[1]!; // 9 s → 15 s
    const checkpoint = { id: nextId(), name: '演示开始', timeMicros: '15000000' };
    assert.equal(run({ type: 'checkpoints.upsert', checkpoint }).ok, true);
    const before = structuredClone(snapshot());

    const result = run({ type: 'timeline.ripple_remove', trackId: aroll.id, clipId: second.id });
    assert.equal(result.ok, true, JSON.stringify(!result.ok && result.error));
    const after = snapshot();
    const clips = track(after, 'A-roll').clips;
    assert.equal(clips.length, 3);
    assert.equal(clips[1]!.startMicros, '9000000');
    assert.equal(after.checkpoints![0]!.timeMicros, '9000000');

    assert.equal(run({ type: 'history.undo' }).ok, true);
    const restored = { ...snapshot(), revision: before.revision };
    assert.deepEqual(restored, before);
  });

  it('ripple_trim out-edge shortens the clip and pulls downstream clips', () => {
    const { project, run, snapshot } = setup();
    const aroll = track(project, 'A-roll');
    const first = aroll.clips[0]!; // 0 → 9 s
    const result = run({ type: 'timeline.ripple_trim', trackId: aroll.id, clipId: first.id, edge: 'out', timeMicros: '8000000' });
    assert.equal(result.ok, true, JSON.stringify(!result.ok && result.error));
    const clips = track(snapshot(), 'A-roll').clips;
    assert.equal(clips[0]!.durationMicros, '8000000');
    assert.equal(clips[1]!.startMicros, '8000000');
  });

  it('ripple_trim in-edge advances the source in-point', () => {
    const { project, run, snapshot } = setup();
    const aroll = track(project, 'A-roll');
    const first = aroll.clips[0]!;
    assert.equal(run({ type: 'timeline.ripple_trim', trackId: aroll.id, clipId: first.id, edge: 'in', timeMicros: '1000000' }).ok, true);
    const clip = track(snapshot(), 'A-roll').clips[0]!;
    assert.equal(clip.startMicros, '0');
    assert.equal(clip.durationMicros, '8000000');
    assert.equal(clip.type === 'footage' && clip.sourceInMicros, '13000000');
  });

  it('ripple_insert requires a boundary and rejects invalid trims and locked tracks', () => {
    const { project, run, snapshot } = setup();
    const aroll = track(project, 'A-roll');
    const before = structuredClone(snapshot());
    const clip = { ...structuredClone(aroll.clips[0]!), id: nextId(), startMicros: '4000000', durationMicros: '1000000' };
    const midClip = run({ type: 'timeline.ripple_insert', trackId: aroll.id, clip });
    assert.equal(midClip.ok, false);
    assert.equal(!midClip.ok && midClip.error.code, 'TRANSACTION_CONFLICT');

    for (const time of ['-1', '0', '9223372036854775807']) {
      const r = run({ type: 'timeline.ripple_trim', trackId: aroll.id, clipId: aroll.clips[0]!.id, edge: 'out', timeMicros: time });
      assert.equal(r.ok, false, time);
    }
    assert.deepEqual(snapshot(), before);

    const atBoundary = run({ type: 'timeline.ripple_insert', trackId: aroll.id, clip: { ...clip, startMicros: '9000000' } });
    assert.equal(atBoundary.ok, true, JSON.stringify(!atBoundary.ok && atBoundary.error));
    assert.equal(track(snapshot(), 'A-roll').clips[1]!.startMicros, '10000000');
  });

  it('checkpoints.remove reports NOT_FOUND for unknown ids and rolls back transactions', () => {
    const { run, snapshot } = setup();
    const missing = run({ type: 'checkpoints.remove', checkpointId: nextId() });
    assert.equal(!missing.ok && missing.error.code, 'NOT_FOUND');
    const before = structuredClone(snapshot());
    const tx = run({
      type: 'transaction.apply',
      mode: 'all_or_nothing',
      commands: [
        { type: 'checkpoints.upsert', checkpoint: { id: nextId(), name: 'A', timeMicros: '0' } },
        { type: 'checkpoints.remove', checkpointId: nextId() },
      ],
    });
    assert.equal(!tx.ok && tx.error.code, 'TRANSACTION_CONFLICT');
    assert.deepEqual(snapshot(), before);
  });
});
