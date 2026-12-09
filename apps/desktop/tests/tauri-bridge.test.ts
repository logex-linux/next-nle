/** TauriNativeBridge against a strict double of Agent A's native commands (SYNC-20261208-A02). */
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import type { EditorCommand, Project } from '@next-nle/contracts';
import { MockBridge } from '../src/bridge/mock-bridge';
import { MAX_EXPORT_MICROS, TauriNativeBridge, nativeTarget, toCommandError, type Invoke, type Listen } from '../src/bridge/tauri-bridge';
import { buildDemoProject } from '../src/mock/demo-project';

const DTO_KEYS: Record<string, { required: string[]; optional?: string[] }> = {
  project_create: { required: ['projectRoot', 'project'] },
  project_open: { required: ['projectRoot', 'locator'] },
  get_snapshot: { required: [], optional: ['variantId'] },
  dispatch: { required: ['command'] },
  undo: { required: ['commandId', 'expectedRevision'] },
  redo: { required: ['commandId', 'expectedRevision'] },
  start_exports: { required: ['expectedRevision', 'exports'] },
  job_status: { required: ['jobId'] },
};
const EXPORT_KEYS = new Set(['locator', 'startMicros', 'endMicros', 'variantId', 'canvasId', 'voiceIntervals']);

const reject = (code: string, message: string, data: Record<string, unknown> = {}) => Promise.reject({ code, message, data, retryable: false });

/** Validates DTOs like serde(deny_unknown_fields) and delegates semantics to the mock kernel. */
function fakeNative(opts: { open?: Project } = {}) {
  let kernel: MockBridge | null = opts.open ? new MockBridge(opts.open) : null;
  const calls: Array<{ command: string; input: Record<string, unknown> }> = [];
  const handlers = new Map<string, (e: { payload: unknown }) => void>();
  let jobSeq = 0;
  const projectId = () => (kernel ? (kernel as unknown as { project: Project }).project.id : '');
  const snapshot = async () => {
    const project = await kernel!.getProject();
    return { project, revision: project.revision, projectId: project.id, projectRoot: '/tmp/root' };
  };
  const revisionEvent = (revision: number, commandId: string | null = null) =>
    handlers.get('nle://revision')?.({ payload: { projectId: projectId(), revision, commandId, reason: 'dispatch', event: null } });

  const invoke: Invoke = async (command, args) => {
    if (!args || typeof args !== 'object' || !('input' in args)) return reject('PROTOCOL', 'missing outer input');
    const input = args.input;
    calls.push({ command, input });
    const spec = DTO_KEYS[command];
    if (!spec) return reject('PROTOCOL', `command ${command} not found`);
    for (const key of Object.keys(input)) if (![...spec.required, ...(spec.optional ?? [])].includes(key)) return reject('VALIDATION_FAILED', `unknown field \`${key}\``);
    for (const key of spec.required) if (!(key in input)) return reject('VALIDATION_FAILED', `missing field \`${key}\``);
    switch (command) {
      case 'project_create':
        if (kernel) return reject('TRANSACTION_CONFLICT', 'save current project before replacing the active session');
        kernel = new MockBridge(input.project as Project);
        return { ...(await snapshot()), saved: null, revisionEventEmitted: true };
      case 'project_open':
        return reject('IO_ERROR', 'No such file or directory (os error 2)', { path: '/file' });
      case 'get_snapshot':
        if (!kernel) return reject('NOT_FOUND', 'no project open', { path: '/project' });
        return snapshot();
      case 'dispatch': {
        if (!kernel) return reject('NOT_FOUND', 'no project open');
        const result = kernel.applySync(input.command as EditorCommand);
        if (!result.ok) return Promise.reject({ ...result.error, data: result.error.data ?? {}, retryable: false });
        revisionEvent(result.revision, (input.command as EditorCommand).commandId);
        return { commandResult: { event: { commandId: (input.command as EditorCommand).commandId, revision: result.revision }, revision: result.revision }, revisionEventEmitted: true };
      }
      case 'undo':
      case 'redo': {
        const result = kernel!.applySync({ commandId: input.commandId as string, expectedRevision: input.expectedRevision as number, body: { type: command === 'undo' ? 'history.undo' : 'history.redo' } });
        if (!result.ok) return Promise.reject({ ...result.error, data: result.error.data ?? {}, retryable: false });
        revisionEvent(result.revision, input.commandId as string);
        return { commandResult: { event: null, revision: result.revision }, revisionEventEmitted: true };
      }
      case 'start_exports': {
        const exports = input.exports as Array<Record<string, unknown>>;
        for (const spec of exports) {
          for (const key of Object.keys(spec)) if (!EXPORT_KEYS.has(key)) return reject('VALIDATION_FAILED', `unknown field \`${key}\``);
          if (typeof spec.startMicros !== 'string' || typeof spec.endMicros !== 'string') return reject('VALIDATION_FAILED', 'times must be decimal strings');
          const span = Number(spec.endMicros) - Number(spec.startMicros);
          if (!String(spec.locator).endsWith('.mkv') || span <= 0 || span > MAX_EXPORT_MICROS) return reject('INVALID_EXPORT', 'invalid, existing or colliding matrix output/range');
        }
        return { jobIds: exports.map(() => `job-${++jobSeq}`), revision: input.expectedRevision };
      }
      default:
        return reject('UNSUPPORTED', command);
    }
  };
  const listen: Listen = async (event, handler) => {
    handlers.set(event, handler);
    return () => handlers.delete(event);
  };
  const progress = (payload: Record<string, unknown>) => handlers.get('nle://job-progress')?.({ payload: { projectId: projectId(), ...payload } });
  return { invoke, listen, calls, progress, revisionEvent };
}

let n = 0;
const newId = () => `aaaaaaaa-0000-4000-8000-${(++n).toString(16).padStart(12, '0')}`;
const settle = () => new Promise((r) => setTimeout(r, 0));

describe('tauri native bridge', () => {
  it('stays offline with a clear reason when no project is open and no root is configured', async () => {
    const native = fakeNative();
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId });
    const status = await bridge.connect();
    assert.equal(status.state, 'offline');
    assert.match(status.message ?? '', /projectRoot/);
    assert.deepEqual(native.calls.map((c) => c.command), ['get_snapshot']);
  });

  it('creates a project from the seed under the configured root and attaches', async () => {
    const native = fakeNative();
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId, target: { projectRoot: '/tmp/root' }, seed: buildDemoProject });
    const status = await bridge.connect();
    assert.equal(status.state, 'connected', status.message ?? '');
    assert.equal(status.contractVersion, '1.1.0');
    assert.deepEqual(native.calls.map((c) => c.command), ['get_snapshot', 'project_create', 'get_snapshot']);
    assert.deepEqual(Object.keys(native.calls[1]!.input).sort(), ['project', 'projectRoot']);
  });

  it('reports native open failures with their native code', async () => {
    const native = fakeNative();
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId, target: { projectRoot: '/tmp/root', locator: 'missing.nle.json' } });
    const status = await bridge.connect();
    assert.equal(status.state, 'offline');
    assert.match(status.message ?? '', /^IO_ERROR:/);
  });

  it('dispatches EditorCommand envelopes, routes undo/redo to history commands, and returns the snapshot', async () => {
    const native = fakeNative({ open: buildDemoProject() });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId });
    await bridge.connect();
    const project = await bridge.getProject();
    const clip = project.tracks.find((t) => t.kind === 'subtitle')!.clips[0]!;
    const edit = await bridge.apply({ commandId: newId(), expectedRevision: project.revision, body: { type: 'timeline.update_clip', clipId: clip.id, patch: { op: 'replace', path: '/text', value: '原生后端' } } });
    assert.equal(edit.ok, true);
    assert.equal(edit.ok && edit.revision, 1);
    // Own revision events are not refetched: exactly dispatch + one snapshot.
    assert.deepEqual(native.calls.slice(-2).map((c) => c.command), ['dispatch', 'get_snapshot']);
    assert.deepEqual(Object.keys(native.calls.at(-2)!.input), ['command']);

    const undo = await bridge.apply({ commandId: newId(), expectedRevision: 1, body: { type: 'history.undo' } });
    assert.equal(undo.ok, true);
    const history = native.calls.find((c) => c.command === 'undo')!;
    assert.deepEqual(Object.keys(history.input).sort(), ['commandId', 'expectedRevision']);
    const restored = undo.ok ? undo.project.tracks.find((t) => t.kind === 'subtitle')!.clips[0]! : null;
    assert.equal(restored && restored.type === 'subtitle' && restored.text, clip.type === 'subtitle' ? clip.text : null);
  });

  it('preserves REVISION_CONFLICT data and never overwrites silently', async () => {
    const native = fakeNative({ open: buildDemoProject() });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId });
    await bridge.connect();
    const stale = await bridge.apply({ commandId: newId(), expectedRevision: 7, body: { type: 'history.redo' } });
    assert.equal(stale.ok, false);
    assert.equal(!stale.ok && stale.error.code, 'REVISION_CONFLICT');
    assert.deepEqual(!stale.ok && stale.error.code === 'REVISION_CONFLICT' && [stale.error.data.expectedRevision, stale.error.data.actualRevision], [7, 0]);
  });

  it('maps non-contract native codes to INTERNAL with nativeCode', () => {
    const err = toCommandError({ code: 'SOURCE_CHANGED', message: 'file changed', data: { path: '/file' }, retryable: false });
    assert.equal(err.code, 'INTERNAL');
    assert.equal((err.data as { nativeCode: string }).nativeCode, 'SOURCE_CHANGED');
    assert.equal(toCommandError({ code: 'NOT_FOUND', message: 'x', data: {} }).code, 'NOT_FOUND');
  });

  it('refreshes on revision events from other writers of the same project only', async () => {
    const native = fakeNative({ open: buildDemoProject() });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId });
    await bridge.connect();
    const seen: Project[] = [];
    bridge.subscribe((e) => e.type === 'project' && seen.push(e.project));
    native.revisionEvent(0); // stale: ignored
    await settle();
    assert.equal(seen.length, 0);
    native.revisionEvent(3); // newer: refetch
    await settle();
    await settle();
    assert.equal(seen.length, 1);
  });

  it('queues an FFV1 export with a strict ExportSpec and follows job-progress events', async () => {
    const native = fakeNative({ open: buildDemoProject() });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId });
    await bridge.connect();
    const job = bridge.startExport({ id: 'social-9x16', label: 'Social 9:16', orientation: '9:16', codec: 'FFV1', width: 1080, height: 1920 });
    assert.equal(job.state, 'queued');
    await settle();
    await settle();
    const call = native.calls.find((c) => c.command === 'start_exports')!;
    const spec = (call.input.exports as Array<Record<string, unknown>>)[0]!;
    assert.equal(spec.startMicros, '0');
    assert.equal(spec.endMicros, '41500000');
    assert.match(String(spec.locator), /^next-nle-export-social-9x16-r0-[0-9a-f]{8}\.mkv$/);
    assert.equal(spec.canvasId, buildDemoProject().canvases.find((c) => c.aspectRatio === '9:16')!.id);

    const [queued] = bridge.jobs();
    assert.equal(queued!.id, 'job-1');
    native.progress({ jobId: 'job-1', state: 'RUNNING', phase: 'render', locator: spec.locator, completedFrames: 311, totalFrames: 1244, renderProgress: 0.25 });
    assert.deepEqual([bridge.jobs()[0]!.state, bridge.jobs()[0]!.progress, bridge.jobs()[0]!.done], ['running', 0.25, 311]);
    native.progress({ jobId: 'job-1', state: 'SUCCEEDED', phase: 'complete', locator: spec.locator, completedFrames: 1244, totalFrames: 1244, renderProgress: 1 });
    assert.equal(bridge.jobs()[0]!.state, 'done');
  });

  it('fails the job visibly instead of truncating a programme longer than 300 s', async () => {
    const long = buildDemoProject();
    const vo = long.tracks.find((t) => t.kind === 'audio')!.clips[0]!;
    vo.durationMicros = '400000000';
    const native = fakeNative({ open: long });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId });
    await bridge.connect();
    bridge.startExport({ id: 'master-16x9', label: 'Master 16:9', orientation: '16:9', codec: 'FFV1', width: 1920, height: 1080 });
    await settle();
    await settle();
    assert.equal(bridge.jobs()[0]!.state, 'failed');
    assert.match(bridge.jobs()[0]!.message ?? '', /INVALID_EXPORT/);
    assert.equal(native.calls.some((c) => c.command === 'start_exports'), false);
  });

  it('resolves the native target from query, shell injection, then env', () => {
    assert.deepEqual(nativeTarget(new URLSearchParams('projectRoot=/a&locator=p.json'), { projectRoot: '/b' }, '/c'), { projectRoot: '/a', locator: 'p.json' });
    assert.deepEqual(nativeTarget(new URLSearchParams(''), { projectRoot: '/b', locator: 'x.json' }, '/c'), { projectRoot: '/b', locator: 'x.json' });
    assert.deepEqual(nativeTarget(new URLSearchParams(''), undefined, '/c'), { projectRoot: '/c' });
    assert.equal(nativeTarget(new URLSearchParams(''), undefined, undefined), null);
  });
});
