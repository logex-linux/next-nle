/**
 * Focused behavioural tests for the B2 review-repro fixes (C06).
 *
 * Each test pins one finding that can be proven without a GUI:
 *   1. `job_status` is the sole terminal authority in every mode — a terminal
 *      progress event never stands in for a job_status receipt.
 *   2. The QC export grid time must be exactly the Program time, or the run
 *      fails closed instead of attributing another frame's hash.
 *   3. Parity / job / audit echoes that the native code really emits are
 *      required, not optional.
 *   4. A non-opaque native frame whose canvas read-back differs is an
 *      unprovable premultiplied roundtrip (blocked); an opaque mismatch fails.
 *   5. The frozen revision log is project-filtered and copied at freeze time.
 *   6. The exact raw injected `__NLE_TITLEBAR__` string is exposed only when
 *      it validates.
 */
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { beforeEach, describe, it } from 'node:test';
import type { MgClip, Project } from '@next-nle/contracts';
import { buildDemoProject } from '../src/mock/demo-project';
import { clearProgramFrame, recordProgramFrame, type RenderPin } from '../src/bridge/native-render';
import { runNativeQc } from '../src/qc/native-audit';
import { startupSummary } from '../src/qc/receipt';
import { clearRevisionLog, freezeRevisionLog, readRevisionLog, recordRevisionEvent } from '../src/qc/revision-log';
import { rawInjection } from '../src/shell/native-env';

const sha256 = (bytes: Uint8Array): string => createHash('sha256').update(bytes).digest('hex');

const TOKEN = 'opaque-snapshot-token-c06-test';
const SNAPSHOT_HASH = `sha256:${'a'.repeat(64)}`;
const WIDTH = 4;
const HEIGHT = 2;
/** Fully opaque straight sRGB RGBA8. */
const RGBA = new Uint8Array(WIDTH * HEIGHT * 4).map((_, i) => (i * 7 + 3) % 256).map((v, i) => (i % 4 === 3 ? 255 : v));
const RGBA_HASH = sha256(RGBA);

const PIN: RenderPin = {
  snapshotToken: TOKEN,
  snapshotHash: SNAPSHOT_HASH,
  projectId: '11111111-0000-4000-8000-00000000000b',
  revision: 0,
  canvasId: '22222222-0000-4000-8000-000000000001',
  variantId: null,
};

/** 1 s on a 2 fps grid anchored at 0 — a grid time. */
const TIME = '1000000';
/** 1.25 s on the same grid — the export frame would be 1 s, not this time. */
const OFF_GRID_TIME = '1250000';

interface Handler {
  (event: { payload: unknown }): void;
}

interface ExportSpec {
  locator: string;
  startMicros: string;
  endMicros: string;
  canvasId: string;
  profile: string;
}

interface AuditInput {
  capture: { clipId: string; startMicros: string; endMicros: string; timesMicros: string[] };
  exportLocator: string;
  exportStartMicros: string;
  exportTimesMicros: string[];
}

const FRACTIONAL_FPS = { numerator: 30_000, denominator: 1_001 };

interface NativeOptions {
  /** Drop fields from the receipts the native code really emits. */
  omit?: { jobProjectId?: boolean; auditExportJobId?: boolean; paritySnapshotHash?: boolean; parityAligned?: boolean; parityPts?: boolean; exportRevision?: boolean; parityFrames?: boolean };
  /** Emit a terminal progress event as soon as the job is submitted. */
  terminalEvent?: boolean;
  jobStatusError?: { code: string; message: string } | null;
  decodedHash?: string;
  candidateFrameCount?: number;
  fps?: Project['timebase']['fps'];
  beforeAuditReceipt?: () => void;
}

function makeNative(options: NativeOptions = {}) {
  const omit = options.omit ?? {};
  const fps = options.fps ?? { numerator: 2, denominator: 1 };
  const frameNumerator = BigInt(fps.numerator);
  const frameDenominator = 1_000_000n * BigInt(fps.denominator);
  const listeners = new Map<number, { event: string; handler: Handler }>();
  const callbacks = new Map<number, Handler>();
  let callbackId = 0;
  let listenerId = 0;
  const calls: string[] = [];
  const tokenReplayed = new Map<string, boolean>();
  let exportSpec: ExportSpec | undefined;
  let auditInput: AuditInput | undefined;
  let emitted = false;

  const emit = (event: string, payload: unknown) => {
    for (const entry of listeners.values()) if (entry.event === event) entry.handler({ payload });
  };

  const invoke = async (command: string, args: Record<string, unknown>): Promise<unknown> => {
    calls.push(command);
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
      tokenReplayed.set(command, args.snapshotToken === TOKEN);
      return {
        revision: PIN.revision,
        timeMicros: (args.input as { timeMicros: string }).timeMicros,
        width: WIDTH,
        height: HEIGHT,
        rgbaHash: `sha256:${RGBA_HASH}`,
        rgbaBase64: Buffer.from(RGBA).toString('base64'),
        pipeline: 'preview-frame-export-shared',
        snapshotHash: PIN.snapshotHash,
        snapshotToken: TOKEN,
        colorSpace: 'sRGB',
        alphaMode: 'straight',
      };
    }
    if (command === 'start_exports') {
      tokenReplayed.set(command, args.snapshotToken === TOKEN);
      exportSpec = (args.input as { exports: ExportSpec[] }).exports[0]!;
      return { jobIds: ['job-1'], ...(omit.exportRevision ? {} : { revision: PIN.revision }), snapshotHash: PIN.snapshotHash, snapshotToken: TOKEN };
    }
    const exportLocator = exportSpec?.locator;
    if (command === 'job_status' && exportSpec) {
      const duration = BigInt(exportSpec.endMicros) - BigInt(exportSpec.startMicros);
      const frameCount = Number((duration * frameNumerator + frameDenominator - 1n) / frameDenominator);
      if (options.terminalEvent && !emitted) {
        // A terminal event the job_status authority must ignore; emitted while the
        // subscription is live, right before the authority answers.
        emitted = true;
        emit('nle://job-progress', { jobId: 'job-1', projectId: PIN.projectId, revision: PIN.revision, state: 'SUCCEEDED', locator: exportLocator, result: { relativePath: exportLocator } });
      }
      if (options.jobStatusError) return Promise.reject(options.jobStatusError);
      return {
        jobId: 'job-1',
        ...(omit.jobProjectId ? {} : { projectId: PIN.projectId }),
        revision: PIN.revision,
        state: 'SUCCEEDED',
        phase: 'complete',
        locator: exportLocator,
        completedFrames: frameCount,
        totalFrames: frameCount,
        result: { relativePath: exportLocator, frameCount, snapshotHash: PIN.snapshotHash, contentHash: `sha256:${'b'.repeat(64)}` },
      };
    }
    if (command === 'quality_audit' && exportSpec) {
      tokenReplayed.set(command, args.snapshotToken === TOKEN);
      auditInput = args.input as AuditInput;
      const start = BigInt(exportSpec.startMicros);
      const end = BigInt(exportSpec.endMicros);
      assert.equal(auditInput.exportStartMicros, exportSpec.startMicros);
      assert.equal(args.exportJobId, 'job-1');
      const frames = auditInput.exportTimesMicros.map((time) => {
        const requested = BigInt(time);
        assert.ok(requested >= start && requested < end);
        const frame = ((requested - start) * frameNumerator) / frameDenominator;
        const aligned = start + (frame * frameDenominator + frameNumerator - 1n) / frameNumerator;
        return {
          requestedTimeMicros: time,
          ...(omit.parityAligned ? {} : { alignedTimeMicros: aligned.toString() }),
          referenceHash: `sha256:${RGBA_HASH}`,
          decodedHash: options.decodedHash ?? `sha256:${RGBA_HASH}`,
          ...(omit.parityPts ? {} : { ptsWithinContainerTick: true }),
        };
      });
      options.beforeAuditReceipt?.();
      return {
        audit: { auditId: 'x', projectId: PIN.projectId, revision: PIN.revision, status: 'pass', checks: [{ checkId: 'safe_area', status: 'pass', severity: 'info', message: 'ok' }] },
        capture: { candidateFrameCount: options.candidateFrameCount ?? new Set(auditInput.capture.timesMicros).size },
        exportParity: {
          ...(omit.paritySnapshotHash ? {} : { snapshotHash: PIN.snapshotHash }),
          exportLocator,
          frames: omit.parityFrames ? [] : frames,
        },
        snapshotHash: PIN.snapshotHash,
        ...(omit.auditExportJobId ? {} : { exportJobId: 'job-1' }),
        exportLocator,
        exportSnapshotHash: PIN.snapshotHash,
        relativePath: '.analysis/audit-x.json',
        snapshotToken: TOKEN,
      };
    }
    return Promise.reject(`command ${command} not found`);
  };

  return {
    invoke,
    transformCallback: (cb: Handler) => {
      const id = (callbackId += 1);
      callbacks.set(id, cb);
      return id;
    },
    calls,
    tokenReplayed,
    get exportSpec() { return exportSpec; },
    get auditInput() { return auditInput; },
  };
}

type Native = ReturnType<typeof makeNative>;
let native: Native;

function install(n: Native, titlebar: unknown = 'overlay'): void {
  (globalThis as { window?: unknown }).window = {
    __TAURI_INTERNALS__: { invoke: n.invoke, transformCallback: n.transformCallback },
    __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: () => {} },
    __NLE_PROJECT__: { projectRoot: '/Users/test/Movies/launch', locator: 'project.json' },
    __NLE_TITLEBAR__: titlebar,
  };
}

/** A 2 fps project on a clip that starts at 0. */
function fixture(): { project: Project; clip: MgClip } {
  const base = buildDemoProject();
  const project: Project = { ...base, id: PIN.projectId, revision: PIN.revision, timebase: { unit: 'microsecond', fps: { numerator: 2, denominator: 1 } } };
  const clip = project.tracks.flatMap((t) => t.clips).find((c): c is MgClip => c.type === 'mg' && c.startMicros === '0')!;
  return { project, clip };
}

function args(over: Record<string, unknown> = {}) {
  const { project, clip } = fixture();
  return {
    project,
    clip,
    canvasId: PIN.canvasId,
    variantId: null,
    timeMicros: TIME,
    subjectBox: { x: 0.3, y: 0.2, width: 0.4, height: 0.6 },
    ...over,
  } as Parameters<typeof runNativeQc>[0];
}

const paint = (time = TIME, canvas: Record<string, unknown> = {}) =>
  recordProgramFrame(PIN, time, `sha256:${RGBA_HASH}`, { canvasDigest: RGBA_HASH, canvasMatchesNative: true, nativeOpaque: true, width: WIDTH, height: HEIGHT, ...canvas });

beforeEach(() => {
  native = makeNative();
  install(native);
  clearProgramFrame();
  clearRevisionLog();
});

describe('job_status is the sole terminal authority', () => {
  it('never lets a terminal progress event stand in for a failing job_status', async () => {
    paint();
    native = makeNative({ terminalEvent: true, jobStatusError: { code: 'NOT_FOUND', message: 'unknown or expired job' } });
    install(native);
    const result = await runNativeQc(args());
    assert.equal(result.status, 'blocked');
    const ev = result.evidence!;
    assert.equal(ev.jobTerminalSource, 'none');
    assert.equal(ev.jobTerminalState, '');
    assert.ok(ev.progressSubscribed, 'the normal run does subscribe');
    assert.ok(ev.progressEvents >= 1, 'the terminal event was observed as progress');
    // A rejected job_status is not a successful receipt, so no poll is counted.
    assert.equal(ev.jobStatusPolls, 0);
  });

  it('does not subscribe at all in the poll-only diagnostic', async () => {
    paint();
    native = makeNative({ terminalEvent: true });
    install(native);
    const result = await runNativeQc(args({ pollOnly: true }));
    assert.equal(result.status, 'pass');
    assert.equal(result.evidence!.progressSubscribed, false);
    assert.equal(result.evidence!.progressEvents, 0);
    assert.equal(result.evidence!.jobTerminalSource, 'job_status');
    assert.ok(!native.calls.includes('plugin:event|listen'));
  });
});

describe('export grid time must be the exact Program time', () => {
  it('fails closed when the paint time is off the global grid', async () => {
    paint(OFF_GRID_TIME);
    const result = await runNativeQc(args({ timeMicros: OFF_GRID_TIME }));
    assert.equal(result.status, 'blocked');
    assert.equal(result.evidence!.code, 'GRID_TIME_MISMATCH');
    assert.ok(!native.calls.includes('render_frame'));
    assert.ok(!native.calls.includes('quality_audit'));
  });

  it('anchors FFV1 at the Program time and audits adjacent global frames', async () => {
    paint();
    assert.equal((await runNativeQc(args())).status, 'pass');
    assert.equal(native.exportSpec?.startMicros, TIME);
    assert.equal(native.auditInput?.exportStartMicros, TIME);
    assert.deepEqual(native.auditInput?.exportTimesMicros, [TIME]);
    assert.deepEqual(native.auditInput?.capture.timesMicros, ['500000', TIME, '1500000']);
    assert.deepEqual([...native.tokenReplayed], [['render_frame', true], ['start_exports', true], ['quality_audit', true]]);
  });

  it('aligns 30000/1001 parity even when two rounded global times differ by less than a local frame', async () => {
    const { project, clip } = fixture();
    project.timebase.fps = FRACTIONAL_FPS;
    // Both are grid boundaries, but 100100 - 33367 = 66733 falls before
    // local frame 2 at 66734µs when the export starts at the clip start.
    clip.startMicros = '33367';
    const timeMicros = '100100';
    native = makeNative({ fps: FRACTIONAL_FPS });
    install(native);
    paint(timeMicros);
    const result = await runNativeQc(args({ project, clip, timeMicros }));
    assert.equal(result.status, 'pass');
    assert.equal(native.exportSpec?.startMicros, timeMicros);
    assert.equal(native.auditInput?.capture.startMicros, clip.startMicros);
    assert.deepEqual(native.auditInput?.capture.timesMicros, ['66734', timeMicros, '133467']);
    assert.deepEqual(native.auditInput?.exportTimesMicros, [timeMicros]);
  });
});

it('blocks when a fractional clip contains only one global frame start', async () => {
  const { project, clip } = fixture();
  project.timebase.fps = FRACTIONAL_FPS;
  clip.startMicros = '33368';
  clip.durationMicros = '66732';
  paint('66734');
  const result = await runNativeQc(args({ project, clip, timeMicros: '66734' }));
  assert.equal(result.status, 'blocked');
  assert.equal(result.evidence?.code, 'INSUFFICIENT_CAPTURE_SAMPLES');
  assert.deepEqual(native.calls, []);
});

it('blocks when native reports fewer candidates than requested', async () => {
  paint();
  install(makeNative({ candidateFrameCount: 1 }));
  const result = await runNativeQc(args());
  assert.equal(result.status, 'blocked');
  assert.equal(result.evidence?.code, 'INSUFFICIENT_CAPTURE_SAMPLES');
});

it('blocks an outdated clip range before using the current paint', async () => {
  const { project, clip } = fixture();
  paint();
  const result = await runNativeQc(args({ project, clip: { ...clip, startMicros: '1' } }));
  assert.equal(result.status, 'blocked');
  assert.equal(result.evidence?.code, 'CLIP_UNAVAILABLE');
  assert.deepEqual(native.calls, []);
});

describe('QC is bound to the current Program paint', () => {
  it('blocks a delayed receipt after a same-tuple repin', async () => {
    paint();
    native = makeNative({ beforeAuditReceipt: () => {
      clearProgramFrame(PIN);
      recordProgramFrame({ ...PIN, snapshotToken: 'replacement-pin' }, TIME, `sha256:${RGBA_HASH}`, { canvasDigest: RGBA_HASH, canvasMatchesNative: true, width: WIDTH, height: HEIGHT });
    } });
    install(native);
    const result = await runNativeQc(args());
    assert.equal(result.status, 'blocked');
    assert.equal(result.evidence?.code, 'PROGRAM_PAINT_CHANGED');
  });
});

describe('native echoes are required, not optional', () => {
  it('blocks when job_status omits an accountable field', async () => {
    paint();
    native = makeNative({ omit: { jobProjectId: true } });
    install(native);
    const result = await runNativeQc(args());
    assert.equal(result.status, 'blocked');
    assert.equal(result.evidence!.code, 'JOB_RECEIPT_INCOMPLETE');
  });

  it('blocks when start_exports does not echo the revision', async () => {
    paint();
    native = makeNative({ omit: { exportRevision: true } });
    install(native);
    const result = await runNativeQc(args());
    assert.equal(result.status, 'blocked');
    assert.equal(result.evidence!.code, 'EXPORT_RECEIPT_INCOMPLETE');
  });

  it('blocks when the audit receipt omits the job it verified', async () => {
    paint();
    native = makeNative({ omit: { auditExportJobId: true } });
    install(native);
    const result = await runNativeQc(args());
    assert.equal(result.status, 'blocked');
    assert.equal(result.evidence!.code, 'AUDIT_UNAVAILABLE');
  });

  it('blocks when the parity report omits its snapshot or frame coordinates', async () => {
    paint();
    native = makeNative({ omit: { paritySnapshotHash: true } });
    install(native);
    assert.equal((await runNativeQc(args())).evidence!.code, 'PARITY_UNAVAILABLE');

    native = makeNative({ omit: { parityAligned: true } });
    install(native);
    assert.equal((await runNativeQc(args())).evidence!.code, 'PARITY_FRAME_UNKNOWN');

    native = makeNative({ omit: { parityPts: true } });
    install(native);
    assert.equal((await runNativeQc(args())).evidence!.code, 'PARITY_FRAME_UNKNOWN');
  });

  it('still fails on a decoded hash that is not the native frame', async () => {
    paint();
    native = makeNative({ decodedHash: `sha256:${'e'.repeat(64)}` });
    install(native);
    assert.equal((await runNativeQc(args())).status, 'fail');
  });
});

describe('canvas read-back mismatch: unprovable vs contradictory', () => {
  it('blocks a non-opaque native frame (premultiplied roundtrip is lossy)', async () => {
    recordProgramFrame(PIN, TIME, `sha256:${RGBA_HASH}`, { canvasDigest: 'c'.repeat(64), canvasMatchesNative: false, nativeOpaque: false, width: WIDTH, height: HEIGHT });
    const result = await runNativeQc(args());
    assert.equal(result.status, 'blocked');
    assert.equal(result.evidence!.code, 'CANVAS_PROOF_UNAVAILABLE');
  });

  it('fails an opaque native frame whose bytes differ', async () => {
    recordProgramFrame(PIN, TIME, `sha256:${RGBA_HASH}`, { canvasDigest: 'c'.repeat(64), canvasMatchesNative: false, nativeOpaque: true, width: WIDTH, height: HEIGHT });
    const result = await runNativeQc(args());
    assert.equal(result.status, 'fail');
    assert.equal(result.evidence!.code, 'CANVAS_DIGEST_MISMATCH');
  });

  it('keeps an exact match useful even for a non-opaque frame', async () => {
    recordProgramFrame(PIN, TIME, `sha256:${RGBA_HASH}`, { canvasDigest: RGBA_HASH, canvasMatchesNative: true, nativeOpaque: false, width: WIDTH, height: HEIGHT });
    assert.equal((await runNativeQc(args())).status, 'pass');
  });
});

describe('frozen revision log', () => {
  it('is project-filtered and copied at freeze time', () => {
    recordRevisionEvent({ projectId: PIN.projectId, revision: 1, commandId: 'cmd-1', reason: 'dispatch' });
    recordRevisionEvent({ projectId: 'other-project', revision: 9, commandId: 'cmd-x', reason: 'dispatch' });
    const frozen = freezeRevisionLog(PIN.projectId);
    assert.equal(frozen.length, 1);
    assert.equal(frozen[0]!.revision, 1);
    // A later event never rewrites the frozen receipt view.
    recordRevisionEvent({ projectId: PIN.projectId, revision: 2, commandId: 'cmd-2', reason: 'dispatch' });
    assert.equal(frozen.length, 1);
    assert.equal(readRevisionLog().length, 3);
    assert.equal(freezeRevisionLog('').length, 0);
  });
});

describe('raw injected titlebar string', () => {
  it('exposes the exact string when it validates', () => {
    assert.deepEqual(rawInjection('overlay'), { ok: true, text: 'overlay' });
    assert.equal(rawInjection(undefined), null);
    assert.equal(rawInjection(null), null);
    assert.equal(rawInjection({ style: 'overlay' })?.ok, false);
    assert.equal(rawInjection('a'.repeat(65))?.ok, false);
    assert.equal(rawInjection('over\u0000lay')?.ok, false);
    assert.equal(rawInjection('')?.ok, false);
  });

  it('reaches the read-only receipt verbatim, and refuses unsafe input', () => {
    install(native, 'overlay');
    assert.ok(startupSummary().includes('__NLE_TITLEBAR__ 原始注入="overlay"'));
    install(native, { style: 'overlay' });
    const refused = startupSummary();
    assert.ok(refused.includes('原始注入=被拒绝'), refused);
    assert.ok(!refused.includes('trafficLights'));
  });
});
