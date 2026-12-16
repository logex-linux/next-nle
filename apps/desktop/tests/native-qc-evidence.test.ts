/**
 * Native QC evidence lane (C06 proof gaps).
 *
 * Covers what the packaged acceptance run could not observe:
 *   1. Program evidence — SHA-256 of the canvas backing bytes read back with
 *      `getImageData` for the exact painted frame, recorded on the registry
 *      record QC then uses (same record, no second pin).
 *   2. Token evidence — only the SHA-256 digest of the opaque `snapshotToken`
 *      is ever compared across the authenticated native echoes
 *      (`render_frame`, `start_exports`, `quality_audit`); the token itself
 *      never leaves memory and never reaches a result, an error payload or
 *      the receipt.
 *   3. Diagnostic `仅轮询 job_status` — that run does not subscribe to
 *      `nle://job-progress` at all and never falls back to an event.
 *
 * The native side is an authenticated echo double installed the way the shell
 * installs it (`window.__TAURI_INTERNALS__`); no app code is mocked out.
 */
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { beforeEach, describe, it } from 'node:test';
import type { MgClip, Project } from '@next-nle/contracts';
import { buildDemoProject } from '../src/mock/demo-project';
import { clearProgramFrame, getProgramFrameRecord, getProgramPin, recordProgramFrame, renderPinnedFrame, tokenDigestOf, type RenderPin } from '../src/bridge/native-render';
import { buildReceipt } from '../src/qc/receipt';
import { clearRevisionLog, readRevisionLog, recordRevisionEvent } from '../src/qc/revision-log';
import { runNativeQc, type NativeQcEvidence } from '../src/qc/native-audit';

const sha256 = (bytes: Uint8Array): string => createHash('sha256').update(bytes).digest('hex');

/** The opaque token the native shell would hand out; it must never be surfaced. */
const TOKEN = 'opaque-snapshot-token-c06-test';
const SNAPSHOT_HASH = `sha256:${'a'.repeat(64)}`;
const WIDTH = 4;
const HEIGHT = 2;
/** Straight sRGB RGBA8, fully opaque — the bytes the canvas backing store holds. */
const RGBA = new Uint8Array(WIDTH * HEIGHT * 4).map((_, i) => (i * 7 + 3) % 256);
const RGBA_HASH = sha256(RGBA);

const PIN: RenderPin = {
  snapshotToken: TOKEN,
  snapshotHash: SNAPSHOT_HASH,
  projectId: '11111111-0000-4000-8000-00000000000b',
  revision: 0,
  canvasId: '22222222-0000-4000-8000-000000000001',
  variantId: null,
};

const QUERY = { projectId: PIN.projectId, revision: PIN.revision, canvasId: PIN.canvasId, variantId: null, timeMicros: '1000000' };

interface Handler {
  (event: { payload: unknown }): void;
}

function makeNative() {
  const listeners = new Map<number, { event: string; handler: Handler }>();
  const callbacks = new Map<number, Handler>();
  let callbackId = 0;
  let listenerId = 0;
  const calls: string[] = [];
  const callInputs: Array<{ command: string; args: Record<string, unknown> }> = [];
  let jobStatusPolls = 0;
  let exportLocator = '';
  let jobState: 'SUCCEEDED' | 'QUEUED' = 'SUCCEEDED';
  let jobStatusError: { code: string; message: string } | null = null;
  let auditEchoesToken = true;
  let exportEchoesToken = true;
  let frameToken = TOKEN;

  const emit = (event: string, payload: unknown) => {
    for (const entry of listeners.values()) if (entry.event === event) entry.handler({ payload });
  };

  const invoke = async (command: string, args: Record<string, unknown>): Promise<unknown> => {
    calls.push(command);
    callInputs.push({ command, args: structuredClone(args) });
    if (command === 'plugin:event|listen') {
      const id = (listenerId += 1);
      const handler = callbacks.get(Number(args.handler));
      if (handler) listeners.set(id, { event: String(args.event), handler });
      return id;
    }
    if (command === 'plugin:event|unlisten') {
      listeners.delete(Number(args.eventId));
      return null;
    }
    if (command === 'media_probe') return Promise.reject({ code: 'NOT_FOUND', message: 'no such file' });
    if (command === 'render_frame') {
      return {
        revision: PIN.revision,
        timeMicros: (args.input as { timeMicros: string }).timeMicros,
        width: WIDTH,
        height: HEIGHT,
        rgbaHash: `sha256:${RGBA_HASH}`,
        rgbaBase64: Buffer.from(RGBA).toString('base64'),
        pipeline: 'preview-frame-export-shared',
        snapshotHash: PIN.snapshotHash,
        snapshotToken: frameToken,
        colorSpace: 'sRGB',
        alphaMode: 'straight',
      };
    }
    if (command === 'start_exports') {
      exportLocator = String((args.input as { exports: Array<{ locator: string }> }).exports[0]!.locator);
      return { jobIds: ['job-1'], revision: PIN.revision, snapshotHash: PIN.snapshotHash, ...(exportEchoesToken ? { snapshotToken: TOKEN } : {}) };
    }
    if (command === 'job_status') {
      jobStatusPolls += 1;
      if (jobStatusError) return Promise.reject(jobStatusError);
      return {
        jobId: 'job-1',
        projectId: PIN.projectId,
        revision: PIN.revision,
        state: jobState,
        phase: jobState === 'SUCCEEDED' ? 'complete' : 'render',
        locator: exportLocator,
        completedFrames: jobState === 'SUCCEEDED' ? 9 : 1,
        totalFrames: 9,
        result: jobState === 'SUCCEEDED' ? { relativePath: exportLocator } : undefined,
      };
    }
    if (command === 'quality_audit') {
      return {
        audit: {
          auditId: '30fc2297-7dd8-4d2b-8c07-ada28eb14629',
          projectId: PIN.projectId,
          revision: PIN.revision,
          status: 'pass',
          checks: [{ checkId: 'safe_area-window-0-timeline', status: 'pass', severity: 'info', message: 'ok' }],
        },
        capture: { candidateFrameCount: (args.input as { capture: { timesMicros: string[] } }).capture.timesMicros.length },
        exportParity: {
          snapshotHash: PIN.snapshotHash,
          exportLocator,
          frames: [{ requestedTimeMicros: QUERY.timeMicros, alignedTimeMicros: QUERY.timeMicros, referenceHash: `sha256:${RGBA_HASH}`, decodedHash: `sha256:${RGBA_HASH}`, ptsWithinContainerTick: true }],
        },
        snapshotHash: PIN.snapshotHash,
        exportJobId: 'job-1',
        exportLocator,
        exportSnapshotHash: PIN.snapshotHash,
        relativePath: '.analysis/audit-30fc2297.json',
        ...(auditEchoesToken ? { snapshotToken: TOKEN } : {}),
      };
    }
    return Promise.reject(`command ${command} not found`);
  };

  const transformCallback = (cb: Handler) => {
    const id = (callbackId += 1);
    callbacks.set(id, cb);
    return id;
  };

  return {
    invoke,
    transformCallback,
    emit,
    calls,
    callInputs,
    listeners,
    get jobStatusPolls() {
      return jobStatusPolls;
    },
    set jobState(v: 'SUCCEEDED' | 'QUEUED') {
      jobState = v;
    },
    set jobStatusError(v: { code: string; message: string } | null) {
      jobStatusError = v;
    },
    set auditEchoesToken(v: boolean) {
      auditEchoesToken = v;
    },
    set exportEchoesToken(v: boolean) {
      exportEchoesToken = v;
    },
    set frameToken(v: string) {
      frameToken = v;
    },
  };
}

type Native = ReturnType<typeof makeNative>;
let native: Native;

function install(n: Native): void {
  (globalThis as { window?: unknown }).window = {
    __TAURI_INTERNALS__: { invoke: n.invoke, transformCallback: n.transformCallback },
    __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: () => {} },
    __NLE_PROJECT__: { projectRoot: '/Users/test/Movies/launch', locator: 'project.json' },
    __NLE_TITLEBAR__: 'overlay',
  };
}

/** A 2 fps project on a clip that starts at 0, so the export grid time equals the painted time. */
function fixture(): { project: Project; clip: MgClip } {
  const base = buildDemoProject();
  const project: Project = { ...base, id: PIN.projectId, revision: PIN.revision, timebase: { unit: 'microsecond', fps: { numerator: 2, denominator: 1 } } };
  const clip = project.tracks.flatMap((t) => t.clips).find((c): c is MgClip => c.type === 'mg' && c.startMicros === '0')!;
  return { project, clip };
}

const args = (over: Record<string, unknown> = {}) => {
  const { project, clip } = fixture();
  return {
    project,
    clip,
    canvasId: PIN.canvasId,
    variantId: null,
    timeMicros: QUERY.timeMicros,
    subjectBox: { x: 0.3, y: 0.2, width: 0.4, height: 0.6 },
    ...over,
  } as Parameters<typeof runNativeQc>[0];
};

beforeEach(() => {
  native = makeNative();
  install(native);
  clearProgramFrame();
  clearRevisionLog();
});

describe('program registry · canvas backing evidence', () => {
  it('keeps the exact painted record, including the canvas digest, for the same query', async () => {
    recordProgramFrame(PIN, QUERY.timeMicros, `sha256:${RGBA_HASH}`, { canvasDigest: RGBA_HASH, canvasMatchesNative: true, width: WIDTH, height: HEIGHT });
    const record = getProgramFrameRecord(QUERY);
    assert.ok(record);
    assert.equal(record.canvasDigest, RGBA_HASH);
    assert.equal(record.canvasMatchesNative, true);
    assert.deepEqual(record.pin, PIN);
    // The old export still answers, and still hands out only the pin.
    assert.deepEqual(getProgramPin(QUERY), PIN);
    // A record without the canvas evidence is refused: nothing unproven is stored.
    clearProgramFrame();
    recordProgramFrame(PIN, QUERY.timeMicros, `sha256:${RGBA_HASH}`, { canvasDigest: 'nope', canvasMatchesNative: true, width: WIDTH, height: HEIGHT });
    assert.equal(getProgramFrameRecord(QUERY), null);
    assert.equal(getProgramPin(QUERY), null);
  });
});

describe('renderPinnedFrame · token evidence is a digest only', () => {
  it('returns the digest of the echoed token and never the token itself', async () => {
    const decoded = await renderPinnedFrame(PIN, QUERY.timeMicros);
    assert.equal(decoded.tokenDigest, await tokenDigestOf(TOKEN));
    assert.ok(!JSON.stringify(decoded).includes(TOKEN), 'the decoded frame must never carry the opaque token');
  });

  it('fails with digests only when the echo carries another token', async () => {
    native.frameToken = 'another-opaque-token';
    await assert.rejects(renderPinnedFrame(PIN, QUERY.timeMicros), (e: unknown) => {
      const text = JSON.stringify(e);
      assert.ok(!text.includes(TOKEN) && !text.includes('another-opaque-token'), text);
      return (e as { code: string }).code === 'SNAPSHOT_MISMATCH';
    });
  });
});

describe('runNativeQc · same registry record, identities and token digests', () => {
  const paint = () => recordProgramFrame(PIN, QUERY.timeMicros, `sha256:${RGBA_HASH}`, { canvasDigest: RGBA_HASH, canvasMatchesNative: true, width: WIDTH, height: HEIGHT });

  it('passes only with the painted record, and reports the evidence the receipt needs', async () => {
    paint();
    const result = await runNativeQc(args());
    assert.equal(result.status, 'pass');
    const ev = result.evidence as NativeQcEvidence;
    assert.ok(ev, 'a pass must carry evidence');
    assert.equal(ev.canvasDigest, RGBA_HASH);
    assert.equal(ev.nativeFrameHash, `sha256:${RGBA_HASH}`);
    assert.equal(ev.decodedHash, `sha256:${RGBA_HASH}`);
    assert.equal(ev.referenceHash, `sha256:${RGBA_HASH}`);
    assert.equal(ev.snapshotHash, PIN.snapshotHash);
    assert.equal(ev.auditSnapshotHash, PIN.snapshotHash);
    assert.equal(ev.tokenDigest, await tokenDigestOf(TOKEN));
    assert.deepEqual(ev.tokenEchoes, { frame: true, export: true, audit: true });
    assert.equal(ev.jobTerminalState, 'SUCCEEDED');
    assert.equal(ev.jobTerminalSource, 'job_status');
    assert.equal(ev.auditLocator, '.analysis/audit-30fc2297.json');
    assert.equal(ev.exportLocator, result.evidence?.exportLocator);
    assert.ok(!JSON.stringify(result).includes(TOKEN), 'the result must never carry the opaque token');
  });

  it('blocks when the Program never proved its canvas bytes', async () => {
    recordProgramFrame(PIN, QUERY.timeMicros, `sha256:${RGBA_HASH}`);
    const result = await runNativeQc(args());
    assert.equal(result.status, 'blocked');
  });

  it('fails when the canvas backing bytes are not the native frame bytes', async () => {
    recordProgramFrame(PIN, QUERY.timeMicros, `sha256:${RGBA_HASH}`, { canvasDigest: 'c'.repeat(64), canvasMatchesNative: false, width: WIDTH, height: HEIGHT });
    const result = await runNativeQc(args());
    assert.equal(result.status, 'fail');
  });

  it('blocks when an authenticated echo does not repeat the token', async () => {
    paint();
    native.auditEchoesToken = false;
    assert.equal((await runNativeQc(args())).status, 'blocked');
    native.auditEchoesToken = true;
    native.exportEchoesToken = false;
    assert.equal((await runNativeQc(args())).status, 'blocked');
  });

  it('blocks when the registry belongs to another snapshot', async () => {
    recordProgramFrame({ ...PIN, snapshotHash: `sha256:${'d'.repeat(64)}` }, QUERY.timeMicros, `sha256:${RGBA_HASH}`, { canvasDigest: RGBA_HASH, canvasMatchesNative: true, width: WIDTH, height: HEIGHT });
    const result = await runNativeQc(args());
    assert.notEqual(result.status, 'pass');
  });
});

describe('runNativeQc · waveform opt-in (v1.3)', () => {
  const paint = () => recordProgramFrame(PIN, QUERY.timeMicros, `sha256:${RGBA_HASH}`, { canvasDigest: RGBA_HASH, canvasMatchesNative: true, width: WIDTH, height: HEIGHT });

  it('omits the waveform field by default and forwards waveform:true only when requested', async () => {
    paint();
    const legacy = await runNativeQc(args());
    assert.equal(legacy.status, 'pass');
    const legacyAudit = native.callInputs.filter((c) => c.command === 'quality_audit').at(-1)!;
    const legacyCapture = (legacyAudit.args.input as { capture: Record<string, unknown> }).capture;
    assert.ok(!('waveform' in legacyCapture), 'the default wire shape stays legacy');

    paint();
    const withWave = await runNativeQc(args({ waveform: true }));
    assert.equal(withWave.status, 'pass');
    const waveAudit = native.callInputs.filter((c) => c.command === 'quality_audit').at(-1)!;
    const waveCapture = (waveAudit.args.input as { capture: Record<string, unknown> }).capture;
    assert.equal(waveCapture.waveform, true);
  });
});

describe('runNativeQc · diagnostic 仅轮询 job_status', () => {
  const paint = () => recordProgramFrame(PIN, QUERY.timeMicros, `sha256:${RGBA_HASH}`, { canvasDigest: RGBA_HASH, canvasMatchesNative: true, width: WIDTH, height: HEIGHT });

  it('does not subscribe to progress for that run and still reaches a terminal job_status', async () => {
    paint();
    const result = await runNativeQc(args({ pollOnly: true }));
    assert.equal(result.status, 'pass');
    const ev = result.evidence as NativeQcEvidence;
    assert.equal(ev.pollOnly, true);
    assert.equal(ev.progressSubscribed, false);
    assert.equal(ev.progressEvents, 0);
    assert.equal(ev.jobStatusPolls, native.jobStatusPolls);
    assert.ok(ev.jobStatusPolls >= 1);
    assert.equal(ev.jobTerminalSource, 'job_status');
    assert.ok(!native.calls.includes('plugin:event|listen'), 'poll-only must not subscribe at all');
  });

  it('never falls back to an event when job_status fails', async () => {
    paint();
    native.jobStatusError = { code: 'NOT_FOUND', message: 'unknown or expired job' };
    const result = await runNativeQc(args({ pollOnly: true }));
    assert.equal(result.status, 'blocked');
    assert.notEqual(result.evidence?.jobTerminalSource, 'event');
  });

  it('still subscribes in the normal run, where progress stays advisory', async () => {
    paint();
    const result = await runNativeQc(args());
    const ev = result.evidence as NativeQcEvidence;
    assert.equal(ev.pollOnly, false);
    assert.equal(ev.progressSubscribed, true);
    assert.equal(ev.jobTerminalSource, 'job_status');
  });
});

describe('receipt · 原生验收回执', () => {
  it('is plain text with every required field and no opaque token', async () => {
    recordProgramFrame(PIN, QUERY.timeMicros, `sha256:${RGBA_HASH}`, { canvasDigest: RGBA_HASH, canvasMatchesNative: true, width: WIDTH, height: HEIGHT });
    const result = await runNativeQc(args({ pollOnly: true }));
    const text = buildReceipt(result.evidence as NativeQcEvidence, readRevisionLog());
    assert.ok(text.includes(RGBA_HASH), 'full canvas digest');
    assert.ok(text.includes(`sha256:${RGBA_HASH}`), 'native frame / decoded / reference hashes');
    assert.ok(text.includes(PIN.projectId) && text.includes('r0'));
    assert.ok(text.includes(PIN.canvasId));
    assert.ok(text.includes(QUERY.timeMicros));
    assert.ok(text.includes(PIN.snapshotHash));
    assert.ok(text.includes(await tokenDigestOf(TOKEN)), 'token hash');
    assert.ok(text.includes('job_status') && text.includes('SUCCEEDED'));
    assert.ok(text.includes('.analysis/audit-30fc2297.json'), 'audit locator');
    assert.ok(text.includes('/Users/test/Movies/launch') && text.includes('project.json'), 'startup injected values');
    assert.ok(!text.includes(TOKEN), 'the receipt must never carry the opaque token');
  });
});

describe('revision log · bounded and read-only', () => {
  it('keeps only the newest entries and exposes only the public fields', () => {
    for (let i = 1; i <= 12; i += 1) recordRevisionEvent({ projectId: PIN.projectId, revision: i, commandId: `cmd-${i}`, reason: 'dispatch', token: TOKEN });
    const log = readRevisionLog();
    assert.ok(log.length <= 8);
    assert.equal(log[log.length - 1]?.revision, 12);
    assert.ok(!JSON.stringify(log).includes(TOKEN));
    // Anything malformed is dropped instead of being guessed.
    recordRevisionEvent({ revision: 'x' });
    assert.equal(readRevisionLog().length, log.length);
  });
});
