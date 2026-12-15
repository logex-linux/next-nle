/**
 * Minimal strict native double for the M3 subject-evidence lane.
 *
 * It answers only the commands `runNativeQc` actually needs and records the
 * exact `quality_audit` input the UI submitted, so a test can prove what the
 * frontend sent (an anchor id, or an explicit manual box with actor and
 * rationale) rather than what a local helper claims. Every other command is
 * refused the way Tauri refuses an unknown command.
 */
import { createHash } from 'node:crypto';
import type { RenderPin } from '../../src/bridge/native-render';

const sha256 = (bytes: Uint8Array): string => createHash('sha256').update(bytes).digest('hex');

export const QC_TOKEN = 'opaque-snapshot-token-c06-test';
export const QC_SNAPSHOT_HASH = `sha256:${'a'.repeat(64)}`;
export const QC_WIDTH = 4;
export const QC_HEIGHT = 2;
/** Straight sRGB RGBA8, fully opaque. */
export const QC_RGBA = new Uint8Array(QC_WIDTH * QC_HEIGHT * 4).map((_, i) => (i * 7 + 3) % 256);
export const QC_RGBA_HASH = sha256(QC_RGBA);

export function qcPin(over: Partial<RenderPin> = {}): RenderPin {
  return {
    snapshotToken: QC_TOKEN,
    snapshotHash: QC_SNAPSHOT_HASH,
    projectId: '11111111-1111-4111-8111-111111111111',
    revision: 0,
    canvasId: '22222222-2222-4222-8222-222222222222',
    variantId: null,
    ...over,
  };
}

interface Handler {
  (event: { payload: unknown }): void;
}

export function makeQcNative() {
  const listeners = new Map<number, { event: string; handler: Handler }>();
  const callbacks = new Map<number, Handler>();
  let callbackId = 0;
  let listenerId = 0;
  const calls: string[] = [];
  const auditInputs: Array<Record<string, unknown>> = [];
  const auditEnvelopes: Array<Record<string, unknown>> = [];
  let exportLocator = '';
  let auditStatus: 'pass' | 'fail' | 'blocked' = 'pass';
  /** The evidence class the native check reports (authoritative, never the UI's claim). */
  let checkEvidence: 'approved_anchor' | 'manual' | 'heuristic' | 'missing' = 'approved_anchor';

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
      const input = args.input as { timeMicros: string };
      return {
        revision: 0,
        timeMicros: input.timeMicros,
        width: QC_WIDTH,
        height: QC_HEIGHT,
        rgbaHash: `sha256:${QC_RGBA_HASH}`,
        rgbaBase64: Buffer.from(QC_RGBA).toString('base64'),
        pipeline: 'preview-frame-export-shared',
        snapshotHash: QC_SNAPSHOT_HASH,
        snapshotToken: QC_TOKEN,
        colorSpace: 'sRGB',
        alphaMode: 'straight',
      };
    }
    if (command === 'start_exports') {
      exportLocator = String((args.input as { exports: Array<{ locator: string }> }).exports[0]!.locator);
      return { jobIds: ['job-1'], revision: 0, snapshotHash: QC_SNAPSHOT_HASH, snapshotToken: QC_TOKEN };
    }
    if (command === 'job_status') {
      return {
        jobId: 'job-1',
        projectId: qcPin().projectId,
        revision: 0,
        state: 'SUCCEEDED',
        phase: 'complete',
        locator: exportLocator,
        completedFrames: 9,
        totalFrames: 9,
        result: { relativePath: exportLocator },
      };
    }
    if (command === 'quality_audit') {
      auditInputs.push(structuredClone(args.input as Record<string, unknown>));
      auditEnvelopes.push(structuredClone(Object.fromEntries(Object.entries(args).filter(([k]) => k !== 'input'))));
      return {
        audit: {
          auditId: '30fc2297-7dd8-4d2b-8c07-ada28eb14629',
          projectId: qcPin().projectId,
          revision: 0,
          status: auditStatus,
          checks: [{ checkId: 'subject_occlusion-window-0-timeline', status: auditStatus, severity: 'error', message: 'ok', subjectEvidence: checkEvidence }],
        },
        capture: { candidateFrameCount: (args.input as { capture: { timesMicros: string[] } }).capture.timesMicros.length },
        exportParity: {
          snapshotHash: QC_SNAPSHOT_HASH,
          exportLocator,
          frames: [{ requestedTimeMicros: '1000000', alignedTimeMicros: '1000000', referenceHash: `sha256:${QC_RGBA_HASH}`, decodedHash: `sha256:${QC_RGBA_HASH}`, ptsWithinContainerTick: true }],
        },
        snapshotHash: QC_SNAPSHOT_HASH,
        exportJobId: 'job-1',
        exportLocator,
        exportSnapshotHash: QC_SNAPSHOT_HASH,
        relativePath: '.analysis/audit-30fc2297.json',
        snapshotToken: QC_TOKEN,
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
    auditInputs,
    auditEnvelopes,
    set auditStatus(v: 'pass' | 'fail' | 'blocked') {
      auditStatus = v;
    },
    set checkEvidence(v: 'approved_anchor' | 'manual' | 'heuristic' | 'missing') {
      checkEvidence = v;
    },
  };
}

export type QcNative = ReturnType<typeof makeQcNative>;

/** Installs the double the way the shell installs it (no app code is mocked out). */
export function installQcNative(native: QcNative, projectRoot = '/Users/test/Movies/launch'): void {
  (globalThis as { window?: unknown }).window = {
    __TAURI_INTERNALS__: { invoke: native.invoke, transformCallback: native.transformCallback },
    __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: () => {} },
    __NLE_PROJECT__: { projectRoot, locator: 'project.json' },
    __NLE_TITLEBAR__: 'overlay',
  };
}
