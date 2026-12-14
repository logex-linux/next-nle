/**
 * Pure Program pin registry (`bridge/native-render.ts`): `getProgramPin` must
 * only ever hand out the pin that painted this exact project / revision /
 * canvas / variant at this exact time (C06). There is no fallback pin, no
 * base-variant coercion and no reuse after a clear.
 */
import assert from 'node:assert/strict';
import { beforeEach, describe, it } from 'node:test';
import { clearProgramFrame, getProgramPaintId, getProgramPin, pinNativeRender, recordProgramFrame, subscribeProgramFrame, type RenderPin } from '../src/bridge/native-render';

const pin = (over: Partial<RenderPin> = {}): RenderPin => ({
  snapshotToken: 'tok-a',
  snapshotHash: 'sha256:aaa',
  projectId: 'proj-1',
  revision: 7,
  canvasId: 'canvas-16x9',
  variantId: null,
  ...over,
});

const query = (over: Partial<Parameters<typeof getProgramPin>[0]> = {}) => ({
  projectId: 'proj-1',
  revision: 7,
  canvasId: 'canvas-16x9',
  variantId: null,
  timeMicros: '1000000',
  ...over,
});

const HASH_A = 'a'.repeat(64);
const HASH_B = 'b'.repeat(64);

beforeEach(() => {
  clearProgramFrame();
});

it('rejects a native pin for a different canvas or variant', async () => {
  const originalWindow = Object.getOwnPropertyDescriptor(globalThis, 'window');
  const context = { sessionId: 'session-a', project: {} as Parameters<typeof pinNativeRender>[0]['project'], projectId: 'proj-1', revision: 7 };
  let renderPin = pin();
  Object.defineProperty(globalThis, 'window', { configurable: true, value: { __TAURI_INTERNALS__: { invoke: async () => ({ renderPin }) } } });
  try {
    assert.deepEqual(await pinNativeRender(context, 'canvas-16x9'), pin());
    for (const wrong of [pin({ canvasId: 'canvas-9x16' }), pin({ variantId: 'var-a' })]) {
      renderPin = wrong;
      await assert.rejects(pinNativeRender(context, 'canvas-16x9'), { code: 'SNAPSHOT_MISMATCH' });
    }
  } finally {
    if (originalWindow) Object.defineProperty(globalThis, 'window', originalWindow);
    else Reflect.deleteProperty(globalThis, 'window');
  }
});

it('publishes distinct paint IDs for identical pins and pixels and clears immediately', () => {
  const ids: Array<number | null> = [];
  const unsubscribe = subscribeProgramFrame(() => ids.push(getProgramPaintId(query())));
  try {
    recordProgramFrame(pin(), '1000000', HASH_A);
    recordProgramFrame(pin(), '1000000', HASH_A);
    clearProgramFrame(pin());
    assert.equal(ids.length, 3);
    assert.ok(ids[0] !== null && ids[1] !== null && ids[0] !== ids[1]);
    assert.equal(ids[2], null);
  } finally {
    unsubscribe();
  }
});

describe('getProgramPin · exact match', () => {
  it('returns nothing before any frame was painted', () => {
    assert.equal(getProgramPin(query()), null);
  });

  it('returns the painted pin only for the exact time, project, revision, canvas and variant', () => {
    const painted = pin();
    recordProgramFrame(painted, '1000000', HASH_A);
    const got = getProgramPin(query());
    assert.ok(got);
    assert.deepEqual(got, painted);
    // A copy: the caller cannot mutate the registry entry.
    assert.notEqual(got, painted);
    got.snapshotToken = 'tampered';
    assert.equal(getProgramPin(query())?.snapshotToken, 'tok-a');
  });

  it('rejects any other time, including numeric and padded forms of the same value', () => {
    recordProgramFrame(pin(), '1000000', HASH_A);
    for (const timeMicros of ['0', '1000001', '1000000 ', ' 1000000', '01000000', '1000000.0', '1e6', '']) {
      assert.equal(getProgramPin(query({ timeMicros })), null, `time ${JSON.stringify(timeMicros)}`);
    }
    assert.equal(getProgramPin(query({ timeMicros: 1000000 as unknown as string })), null);
  });

  it('rejects another revision, project, canvas or variant', () => {
    recordProgramFrame(pin({ variantId: 'var-a' }), '1000000', HASH_A);
    assert.ok(getProgramPin(query({ variantId: 'var-a' })));
    assert.equal(getProgramPin(query({ revision: 6 })), null);
    assert.equal(getProgramPin(query({ revision: 8 })), null);
    assert.equal(getProgramPin(query({ projectId: 'proj-2' })), null);
    assert.equal(getProgramPin(query({ canvasId: 'canvas-9x16' })), null);
    assert.equal(getProgramPin(query({ variantId: 'var-b' })), null);
    // No coercion: a variant pin never answers a base query, and vice versa.
    assert.equal(getProgramPin(query({ variantId: null })), null);
    assert.equal(getProgramPin(query({ variantId: '' })), null);

    clearProgramFrame();
    recordProgramFrame(pin({ variantId: null }), '1000000', HASH_A);
    assert.ok(getProgramPin(query({ variantId: null })));
    assert.equal(getProgramPin(query({ variantId: 'var-a' })), null);
    assert.equal(getProgramPin(query({ variantId: '' })), null);
  });

  it('rejects malformed queries instead of guessing', () => {
    recordProgramFrame(pin(), '1000000', HASH_A);
    assert.equal(getProgramPin(null as unknown as Parameters<typeof getProgramPin>[0]), null);
    assert.equal(getProgramPin(undefined as unknown as Parameters<typeof getProgramPin>[0]), null);
    assert.equal(getProgramPin(query({ timeMicros: 1000000 as unknown as string })), null);
  });

  it('keeps only the newest painted frame', () => {
    recordProgramFrame(pin(), '1000000', HASH_A);
    const next = pin({ snapshotToken: 'tok-b', snapshotHash: 'sha256:bbb' });
    recordProgramFrame(next, '2000000', HASH_B);
    assert.equal(getProgramPin(query({ timeMicros: '1000000' })), null);
    assert.deepEqual(getProgramPin(query({ timeMicros: '2000000' })), next);
  });
});

describe('getProgramPin · clearing', () => {
  it('drops everything when cleared without a pin', () => {
    recordProgramFrame(pin(), '1000000', HASH_A);
    clearProgramFrame();
    assert.equal(getProgramPin(query()), null);
  });

  it('drops only the named pin, so a late cleanup of an older identity cannot erase a newer frame', () => {
    const old = pin({ revision: 7 });
    const fresh = pin({ revision: 8, snapshotToken: 'tok-b', snapshotHash: 'sha256:bbb' });
    recordProgramFrame(old, '1000000', HASH_A);
    recordProgramFrame(fresh, '1000000', HASH_B);
    clearProgramFrame(old);
    assert.deepEqual(getProgramPin(query({ revision: 8 })), fresh);
    clearProgramFrame(fresh);
    assert.equal(getProgramPin(query({ revision: 8 })), null);
  });

  it('ignores a clear whose token matches but whose hash does not', () => {
    const painted = pin();
    recordProgramFrame(painted, '1000000', HASH_A);
    clearProgramFrame(pin({ snapshotHash: 'sha256:other' }));
    assert.deepEqual(getProgramPin(query()), painted);
  });
});

describe('recordProgramFrame · refuses unproven pins', () => {
  it('records nothing for malformed pins, times or pixel hashes', () => {
    const bad: Array<[string, RenderPin, string, string]> = [
      ['empty token', pin({ snapshotToken: '' }), '1000000', HASH_A],
      ['empty snapshot hash', pin({ snapshotHash: '' }), '1000000', HASH_A],
      ['empty project', pin({ projectId: '' }), '1000000', HASH_A],
      ['empty canvas', pin({ canvasId: '' }), '1000000', HASH_A],
      ['fractional revision', pin({ revision: 7.5 }), '1000000', HASH_A],
      ['empty variant', pin({ variantId: '' }), '1000000', HASH_A],
      ['empty time', pin(), '', HASH_A],
      ['empty pixel hash', pin(), '1000000', ''],
    ];
    for (const [label, p, timeMicros, hash] of bad) {
      recordProgramFrame(p, timeMicros, hash);
      assert.equal(getProgramPin(query({ timeMicros: timeMicros || '1000000' })), null, label);
      clearProgramFrame();
    }
    recordProgramFrame(null as unknown as RenderPin, '1000000', HASH_A);
    assert.equal(getProgramPin(query()), null);
  });
});
