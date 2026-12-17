/**
 * Director workbench (AI edit planning) contract proofs against the in-memory
 * `MockDirectorClient`: staged streaming → `proposal_ready` without a revision
 * move, consent-gated apply that advances the revision, atomic undo gated by
 * `currentRevision == turnEndRevision`, and abort of an in-flight turn.
 */
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';

import { MockDirectorClient } from '../src/director/director-client';
import type { DirectorTurn } from '../src/director/types';

const LATENCY_MS = 5;

/** Resolves on the first turn snapshot the mock emits that satisfies `predicate`. */
function waitForTurn(
  client: MockDirectorClient,
  predicate: (turn: DirectorTurn) => boolean,
  timeoutMs = 2_000,
): Promise<DirectorTurn> {
  return new Promise((resolve, reject) => {
    let off: () => void = () => {};
    const timer = setTimeout(() => {
      off();
      reject(new Error('timed out waiting for a director turn snapshot'));
    }, timeoutMs);
    off = client.subscribe((turn) => {
      if (!predicate(turn)) return;
      clearTimeout(timer);
      off();
      resolve(turn);
    });
  });
}

const sleep = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms));

describe('director workbench · MockDirectorClient', () => {
  it('stage 1 streams assistant text and reaches proposal_ready with zero revision change', async () => {
    const client = new MockDirectorClient(LATENCY_MS);
    const streamed: DirectorTurn[] = [];
    const off = client.subscribe((turn) => streamed.push(turn));

    const started = await client.startTurn({ prompt: '把开场压缩到两秒' });
    assert.equal(started.status, 'streaming');
    assert.equal(started.turnStartRevision, 0);

    const ready = await waitForTurn(client, (turn) => turn.status === 'proposal_ready');
    off();

    assert.equal(ready.turnId, started.turnId);
    assert.ok(ready.assistantText.length > 0, 'assistant text should stream before the proposal');
    assert.ok(streamed.some((turn) => turn.status === 'streaming' && turn.assistantText.length > 0));
    assert.ok(ready.proposal, 'proposal_ready must carry a proposal');
    assert.ok((ready.proposal?.beats.length ?? 0) > 0);
    assert.ok(ready.events.some((event) => event.kind === 'assistant_delta'));
    // Planning is read-only: nothing is applied until explicit consent.
    assert.equal(ready.turnStartRevision, 0);
    assert.equal(ready.turnEndRevision, undefined);
    assert.equal(ready.changeSummary, undefined);
    // The next turn still starts from revision 0.
    assert.equal((await client.startTurn({ prompt: '再给一版' })).turnStartRevision, 0);
  });

  it('approveTurn advances the revision from turnStartRevision to turnEndRevision', async () => {
    const client = new MockDirectorClient(LATENCY_MS);
    const started = await client.startTurn({ prompt: '收紧中段' });
    const ready = await waitForTurn(client, (turn) => turn.status === 'proposal_ready');

    assert.equal(ready.turnStartRevision, 0);
    const applied = await client.approveTurn(started.turnId);
    assert.equal(applied.status, 'applied');
    assert.equal(applied.turnStartRevision, 0);
    assert.equal(applied.turnEndRevision, 1);
    assert.ok(applied.changeSummary, 'apply must report a change summary');

    // The applied edit is visible to the following turn as its start revision.
    assert.equal((await client.startTurn({ prompt: '加个收尾' })).turnStartRevision, 1);
  });

  it('undoTurn succeeds while currentRevision == turnEndRevision and fails closed otherwise', async () => {
    const client = new MockDirectorClient(LATENCY_MS);

    const first = await client.startTurn({ prompt: '删掉停顿' });
    await waitForTurn(client, (turn) => turn.status === 'proposal_ready');
    const firstApplied = await client.approveTurn(first.turnId);
    assert.equal(firstApplied.turnEndRevision, 1);

    // currentRevision (1) == turnEndRevision (1) → undo is allowed.
    const undone = await client.undoTurn(first.turnId);
    assert.equal(undone.status, 'undone');
    assert.ok(undone.events.some((event) => event.kind === 'turn_undone'));
    // Already undone → fail closed, never a second undo.
    await assert.rejects(() => client.undoTurn(first.turnId), /undone/);

    // Two applied turns: the older one is stale once the revision moved on.
    const second = await client.startTurn({ prompt: '换机位' });
    await waitForTurn(client, (turn) => turn.turnId === second.turnId && turn.status === 'proposal_ready');
    const secondApplied = await client.approveTurn(second.turnId);
    const third = await client.startTurn({ prompt: '补字幕' });
    await waitForTurn(client, (turn) => turn.turnId === third.turnId && turn.status === 'proposal_ready');
    const thirdApplied = await client.approveTurn(third.turnId);
    assert.ok(secondApplied.turnEndRevision! > firstApplied.turnEndRevision);
    assert.ok(thirdApplied.turnEndRevision! > secondApplied.turnEndRevision!);

    await assert.rejects(() => client.undoTurn(second.turnId), /cannot undo|conflict/i);
    const afterConflict = (await client.listTurns()).find((turn) => turn.turnId === second.turnId);
    assert.equal(afterConflict?.status, 'applied', 'a rejected undo must not mutate the turn');
    // The head turn still matches currentRevision, so its undo stands.
    assert.equal((await client.undoTurn(third.turnId)).status, 'undone');
  });

  it('stopTurn aborts an in-flight turn and no proposal is ever produced', async () => {
    const client = new MockDirectorClient(60);
    const started = await client.startTurn({ prompt: '全部重剪', references: [] });
    assert.equal(started.status, 'streaming');

    const abortedSnapshot = waitForTurn(client, (turn) => turn.status === 'aborted');
    await client.stopTurn(started.turnId);
    assert.equal((await abortedSnapshot).turnId, started.turnId);

    // Give the cancelled streaming timers time to (not) fire.
    await sleep(260);
    const turn = (await client.listTurns()).find((candidate) => candidate.turnId === started.turnId);
    assert.equal(turn?.status, 'aborted');
    assert.equal(turn?.proposal, undefined);
    assert.equal(turn?.assistantText, '');
    assert.ok(turn?.events.some((event) => event.kind === 'turn_aborted'));
  });
});
