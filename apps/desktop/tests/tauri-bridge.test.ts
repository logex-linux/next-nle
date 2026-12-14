/** TauriNativeBridge against the strict native double (SYNC-A02 + M2). */
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import type { Project } from '@next-nle/contracts';
import { MOCK_INBOX } from '../src/bridge/mock-bridge';
import { TauriNativeBridge, toCommandError } from '../src/bridge/tauri-bridge';
import { buildDemoProject } from '../src/mock/demo-project';
import { canvasFor, projectDuration } from '../src/preview/composition';
import { admitRenderPin, ids, nativeDouble, settle } from './helpers/native-double';

const preset = (orientation: '16:9' | '9:16' | '1:1' = '16:9') => ({ id: `p-${orientation.replace(':', 'x')}`, label: `P ${orientation}`, orientation, codec: 'x', width: 1920, height: 1080 });
const captionEdit = (project: Project, value: string) => {
  const clip = project.tracks.find((t) => t.kind === 'subtitle')!.clips[0]!;
  return { type: 'timeline.update_clip' as const, clipId: clip.id, patch: { op: 'replace' as const, path: '/text', value } };
};
const projectB = (): Project => ({ ...buildDemoProject(), id: 'bbbbbbbb-0000-4000-8000-00000000000b', name: 'B 工程' });
const PROXY_SOURCE = 'media/inbox/screen-capture.mkv';

async function exportProgram(native: ReturnType<typeof nativeDouble>, orientation: '16:9' | '9:16' | '1:1' = '16:9') {
  const project = native.project()!;
  const canvas = canvasFor(project, orientation);
  return { pin: await admitRenderPin(native, canvas.id), durationMicros: projectDuration(project) };
}

describe('tauri native bridge · session attach', () => {
  it('attaches to the session the shell opened at startup without calling open/create', async () => {
    const native = nativeDouble({ open: buildDemoProject() });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids(), target: { projectRoot: '/Users/test/Movies/launch', locator: 'project.json' } });
    const status = await bridge.connect();
    assert.equal(status.state, 'connected');
    assert.equal(status.contractVersion, '1.1.0');
    assert.deepEqual(native.calls.map((c) => c.command), ['get_snapshot']);
    assert.deepEqual(native.calls[0]!.input, { includeSessionId: true }, 'the snapshot opt-in belongs inside input');
    assert.deepEqual(bridge.fileInfo(), { projectRoot: '/Users/test/Movies/launch', locator: 'project.json', savedRevision: 0, contentHash: null });
    assert.equal(native.listenerCount('nle://revision'), 1);
    assert.equal(native.listenerCount('nle://job-progress'), 1);
  });

  it('opens the injected target when no session is active', async () => {
    const native = nativeDouble({ projectFiles: { 'cut.json': buildDemoProject() } });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids(), target: { projectRoot: '/Volumes/Edit/launch', locator: 'cut.json' } });
    const status = await bridge.connect();
    assert.equal(status.state, 'connected');
    assert.deepEqual(native.calls.map((c) => c.command), ['get_snapshot', 'project_open', 'get_snapshot']);
    assert.deepEqual(native.calls[1], { command: 'project_open', input: { projectRoot: '/Volumes/Edit/launch', locator: 'cut.json' }, envelope: { includeSessionId: true } });
    assert.equal(bridge.fileInfo()?.contentHash, native.diskHash('cut.json'));
  });

  it('stays offline with the reason when nothing is injected — it never creates a demo project', async () => {
    const native = nativeDouble();
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids() });
    const status = await bridge.connect();
    assert.equal(status.state, 'offline');
    assert.match(status.message ?? '', /__NLE_PROJECT__/);
    assert.deepEqual(native.calls.map((c) => c.command), ['get_snapshot']);
  });

  it('reports a missing project file with the native code', async () => {
    const native = nativeDouble();
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids(), target: { projectRoot: '/x', locator: 'missing.json' } });
    assert.match((await bridge.connect()).message ?? '', /^IO_ERROR:/);
  });
});

describe('tauri native bridge · edits and history', () => {
  it('dispatches EditorCommand envelopes and routes undo/redo to history commands', async () => {
    const native = nativeDouble({ open: buildDemoProject() });
    const newId = ids();
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId });
    await bridge.connect();
    const project = await bridge.getProject();
    const clip = project.tracks.find((t) => t.kind === 'subtitle')!.clips[0]!;
    const edit = await bridge.apply({ commandId: newId(), expectedRevision: 0, body: { type: 'timeline.update_clip', clipId: clip.id, patch: { op: 'replace', path: '/text', value: '原生后端' } } });
    assert.equal(edit.ok && edit.revision, 1);
    assert.deepEqual(native.calls.slice(-2).map((c) => c.command), ['dispatch', 'get_snapshot'], 'own revision event must not trigger a second refetch');
    const undo = await bridge.apply({ commandId: newId(), expectedRevision: 1, body: { type: 'history.undo' } });
    assert.equal(undo.ok, true);
    assert.deepEqual(Object.keys(native.calls.find((c) => c.command === 'undo')!.input).sort(), ['commandId', 'expectedRevision']);
    const redo = await bridge.apply({ commandId: newId(), expectedRevision: 2, body: { type: 'history.redo' } });
    assert.ok(redo.ok);
    const caption = redo.project.tracks.find((t) => t.kind === 'subtitle')!.clips[0]!;
    assert.equal(caption.type === 'subtitle' && caption.text, '原生后端');
  });

  it('preserves REVISION_CONFLICT coordinates', async () => {
    const native = nativeDouble({ open: buildDemoProject() });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids() });
    await bridge.connect();
    const stale = await bridge.apply({ commandId: 'aaaaaaaa-0000-4000-8000-00000000ffff', expectedRevision: 7, body: { type: 'history.redo' } });
    assert.equal(!stale.ok && stale.error.code, 'REVISION_CONFLICT');
    assert.deepEqual(!stale.ok && stale.error.code === 'REVISION_CONFLICT' && [stale.error.data.expectedRevision, stale.error.data.actualRevision], [7, 0]);
  });

  it('maps native and Tauri protocol errors', () => {
    assert.deepEqual(toCommandError({ code: 'SOURCE_CHANGED', message: 'm', data: { path: '/f' } }).data, { path: '/f', nativeCode: 'SOURCE_CHANGED' });
    assert.equal(toCommandError({ code: 'NOT_FOUND', message: 'x', data: {} }).code, 'NOT_FOUND');
    const missing = toCommandError('command quality_audit not found');
    assert.equal(missing.code, 'UNSUPPORTED');
    assert.equal((missing.data as { nativeCode: string }).nativeCode, 'COMMAND_NOT_FOUND');
  });

  it('emits external revisions as origin=external and ignores stale or foreign events', async () => {
    const native = nativeDouble({ open: buildDemoProject() });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids() });
    await bridge.connect();
    const seen: Array<{ revision: number; origin?: string }> = [];
    bridge.subscribe((e) => {
      if (e.type === 'project') seen.push({ revision: e.project.revision, origin: e.origin });
    });
    native.emit('nle://revision', { projectId: 'other-project', revision: 9, commandId: null });
    native.emit('nle://revision', { projectId: buildDemoProject().id, revision: 0, commandId: null });
    await settle();
    assert.equal(seen.length, 0);
    const clip = buildDemoProject().tracks.find((t) => t.kind === 'subtitle')!.clips[0]!;
    native.external({ type: 'timeline.update_clip', clipId: clip.id, patch: { op: 'replace', path: '/text', value: 'Agent 改写' } });
    await settle();
    assert.deepEqual(seen, [{ revision: 1, origin: 'external' }]);
  });
});

describe('tauri native bridge · project files', () => {
  it('saves with expectedRevision and the last content hash, and surfaces SOURCE_CHANGED', async () => {
    const native = nativeDouble({ projectFiles: { 'cut.json': buildDemoProject() } });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids(), target: { projectRoot: '/p', locator: 'cut.json' } });
    await bridge.connect();
    const info = await bridge.saveProject();
    assert.deepEqual(native.calls.at(-1)!.input, { locator: 'cut.json', expectedRevision: 0, expectedContentHash: native.diskHash('cut.json') });
    assert.equal(info.savedRevision, 0);
    // Another program rewrote the file: the remembered hash no longer matches.
    native.externalWrite('cut.json');
    await assert.rejects(bridge.saveProject(), (e: { code: string }) => e.code === 'SOURCE_CHANGED');
  });

  it('refuses to replace an unsaved session, then creates and saves a new project', async () => {
    const native = nativeDouble({ open: buildDemoProject() });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids() });
    await bridge.connect();
    await bridge.apply({ commandId: 'aaaaaaaa-0000-4000-8000-0000000000f1', expectedRevision: 0, body: { type: 'variants.remove', variantId: buildDemoProject().variants[0]!.id } });
    await assert.rejects(bridge.openProject({ projectRoot: '/p', locator: 'other.json' }), (e: { code: string }) => e.code === 'TRANSACTION_CONFLICT');
    await bridge.saveProject('current.json');
    const fresh = { ...buildDemoProject(), id: '99999999-0000-4000-8000-000000000001', name: '新工程' };
    await bridge.createProject({ projectRoot: '/p/new', locator: 'new.json' }, fresh);
    assert.equal(native.project()!.name, '新工程');
    assert.ok(native.disk['new.json']);
    assert.equal(bridge.fileInfo()?.locator, 'new.json');
    assert.equal(bridge.fileInfo()?.savedRevision, 0);
  });
});

describe('tauri native bridge · media and frames', () => {
  it('probes and imports a project-relative asset atomically', async () => {
    const native = nativeDouble({ open: buildDemoProject(), files: MOCK_INBOX });
    const newId = ids();
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId });
    await bridge.connect();
    const probe = await bridge.probeMedia('media/inbox/room-tone.wav');
    assert.equal(probe.probeBackend, 'ffprobe');
    const receipt = await bridge.importAsset({ locator: 'media/inbox/room-tone.wav', assetId: '12345678-0000-4000-8000-000000000001', kind: 'audio', commandId: newId(), expectedRevision: 0 });
    assert.equal(receipt.revision, 1);
    assert.equal(receipt.project.assets.at(-1)!.relativePath, 'media/inbox/room-tone.wav');
    assert.deepEqual(Object.keys(native.calls.find((c) => c.command === 'media_import_probe')!.input).sort(), ['assetId', 'commandId', 'expectedRevision', 'kind', 'locator']);
    await assert.rejects(bridge.probeMedia('media/nowhere.mov'), (e: { code: string }) => e.code === 'IO_ERROR');
  });

  it('renders a frame through render_frame with a decimal-string time and optional selectors only', async () => {
    const native = nativeDouble({ open: buildDemoProject() });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids() });
    await bridge.connect();
    const canvasId = buildDemoProject().canvases[1]!.id;
    const frame = await bridge.renderFrame('2500000', { canvasId });
    assert.equal(frame.pipeline, 'preview-frame-export-shared');
    assert.equal(Buffer.from(frame.rgbaBase64, 'base64').length, frame.width * frame.height * 4);
    assert.deepEqual(native.calls.at(-1)!.input, { timeMicros: '2500000', canvasId });
  });

  it('turns a capability off when the shell does not register the command', async () => {
    const native = nativeDouble({ open: buildDemoProject(), unregistered: ['render_frame'] });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids() });
    await bridge.connect();
    await assert.rejects(bridge.renderFrame('0'));
    assert.equal(bridge.status().capabilities.renderFrame, false);
  });
});

describe('tauri native bridge · saved-file identity (C06)', () => {
  it('keeps the opened file after repeated connects and saves it without touching the startup file', async () => {
    const native = nativeDouble({ open: buildDemoProject(), root: '/A', openLocator: 'a.json', projectFiles: { 'b.json': projectB() } });
    const newId = ids();
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId, target: { projectRoot: '/A', locator: 'a.json' } });
    await bridge.connect();
    const aBefore = structuredClone(native.disk['a.json']);
    const aHash = native.diskHash('a.json');

    await bridge.openProject({ projectRoot: '/B', locator: 'b.json' });
    await bridge.connect();
    await bridge.connect();
    const bHash = native.diskHash('b.json');
    assert.deepEqual(bridge.fileInfo(), { projectRoot: '/B', locator: 'b.json', savedRevision: 0, contentHash: bHash });

    const edit = await bridge.apply({ commandId: newId(), expectedRevision: 0, body: captionEdit(await bridge.getProject(), 'B 的修改') });
    assert.equal(edit.ok, true);
    const info = await bridge.saveProject();
    assert.deepEqual([info.projectRoot, info.locator, info.savedRevision], ['/B', 'b.json', 1]);
    assert.deepEqual(
      native.calls.filter((c) => c.command === 'project_save').map((c) => c.input),
      [{ locator: 'b.json', expectedRevision: 1, expectedContentHash: bHash }],
      'the save pairs B locator with B hash only',
    );
    assert.deepEqual(native.disk['a.json'], aBefore, 'the startup file is untouched');
    assert.equal(native.diskHash('a.json'), aHash);
    assert.equal(native.disk['b.json']!.revision, 1);
  });

  it('creates a project in another root, reconnects and saves it without touching the startup file', async () => {
    const native = nativeDouble({ open: buildDemoProject(), root: '/A', openLocator: 'a.json' });
    const newId = ids();
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId, target: { projectRoot: '/A', locator: 'a.json' } });
    await bridge.connect();
    const aBefore = structuredClone(native.disk['a.json']);

    await bridge.createProject({ projectRoot: '/B', locator: 'b.json' }, projectB());
    await bridge.connect();
    assert.deepEqual(bridge.fileInfo(), { projectRoot: '/B', locator: 'b.json', savedRevision: 0, contentHash: native.diskHash('b.json') });

    await bridge.apply({ commandId: newId(), expectedRevision: 0, body: captionEdit(await bridge.getProject(), '新建后修改') });
    const info = await bridge.saveProject();
    assert.deepEqual([info.projectRoot, info.locator, info.savedRevision], ['/B', 'b.json', 1]);
    assert.deepEqual(native.disk['a.json'], aBefore);
    assert.equal(native.disk['b.json']!.revision, 1);
  });

  it('still refuses a save whose file changed on disk, keeping the recorded identity', async () => {
    const native = nativeDouble({ open: buildDemoProject(), root: '/A', openLocator: 'a.json', projectFiles: { 'b.json': projectB() } });
    const newId = ids();
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId, target: { projectRoot: '/A', locator: 'a.json' } });
    await bridge.connect();
    await bridge.openProject({ projectRoot: '/B', locator: 'b.json' });
    await bridge.connect();
    await bridge.saveProject();
    const recorded = structuredClone(bridge.fileInfo());
    native.externalWrite('b.json');
    await assert.rejects(bridge.saveProject(), (e: { code: string }) => e.code === 'SOURCE_CHANGED');
    assert.deepEqual(bridge.fileInfo(), recorded);
  });

  it('never pairs the injected startup locator with a session in another root', async () => {
    const native = nativeDouble({ open: projectB(), root: '/C' });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids(), target: { projectRoot: '/A', locator: 'a.json' } });
    await bridge.connect();
    assert.deepEqual(bridge.fileInfo(), { projectRoot: '/C', locator: null, savedRevision: null, contentHash: null });
    await assert.rejects(bridge.saveProject(), (e: { code: string }) => e.code === 'VALIDATION_FAILED');
    assert.equal(native.calls.some((c) => c.command === 'project_save'), false);
  });
});

describe('tauri native bridge · proxy preparation (C06)', () => {
  const proxyBridge = (options: Parameters<typeof nativeDouble>[0] = {}) => {
    const native = nativeDouble({ open: buildDemoProject(), files: MOCK_INBOX, ...options });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids(), target: { projectRoot: '/Users/test/Movies/launch', locator: 'project.json' } });
    return { native, bridge };
  };

  it('reads the activation id, prepares a width-limited proxy and leaves the project untouched', async () => {
    const { native, bridge } = proxyBridge();
    await bridge.connect();
    assert.equal(bridge.status().capabilities.proxyPrepare, true);
    const before = await bridge.getProject();
    const phases: string[] = [];
    const receipt = await bridge.prepareProxy!(PROXY_SOURCE, (p) => phases.push(p.phase));
    const call = native.calls.at(-1)!;
    assert.equal(call.command, 'media_proxy_prepare');
    assert.deepEqual(call.input, { locator: PROXY_SOURCE, maxWidth: 960 });
    assert.equal(call.envelope.expectedSessionId, native.sessionId());
    assert.deepEqual(Object.keys(receipt).sort(), ['contentHash', 'encoder', 'fallbacks', 'relativePath']);
    assert.match(receipt.relativePath, /^\.proxies\//);
    assert.ok(native.calls.some((c) => c.command === 'get_snapshot' && c.input.includeSessionId === true));
    const after = await bridge.getProject();
    assert.equal(after.revision, before.revision, 'a proxy is a derived artifact, not a project change');
    assert.deepEqual(after.assets, before.assets, 'no asset identity rewrite');
    assert.equal(native.calls.some((c) => c.command === 'dispatch'), false);
    assert.deepEqual(phases, ['transcoding', 'proxying']);
  });

  it('turns the capability off and surfaces the failure when the shell does not register the command', async () => {
    const { bridge } = proxyBridge({ unregistered: ['media_proxy_prepare'] });
    await bridge.connect();
    await assert.rejects(bridge.prepareProxy!(PROXY_SOURCE, () => {}), (e: { code: string }) => e.code === 'COMMAND_NOT_FOUND');
    assert.equal(bridge.status().capabilities.proxyPrepare, false, 'no silent fallback');
  });

  it('refuses a receipt that is not a project-relative derived artifact', async () => {
    const { bridge } = proxyBridge({ proxy: { receipt: { relativePath: '/tmp/evil.mp4', contentHash: `sha256:${'c'.repeat(64)}`, encoder: 'libx264', fallbacks: [] } } });
    await bridge.connect();
    await assert.rejects(bridge.prepareProxy!(PROXY_SOURCE, () => {}), (e: { code: string }) => e.code === 'PROXY_RECEIPT_INVALID');
  });

  it('refuses to prepare a proxy for a source bound to another session context', async () => {
    const { native, bridge } = proxyBridge();
    await bridge.connect();
    const foreign = { projectId: 'cccccccc-0000-4000-8000-00000000000c' };
    await assert.rejects(bridge.prepareProxy!(PROXY_SOURCE, () => {}, foreign), (e: { code: string }) => e.code === 'SESSION_CONFLICT');
    assert.equal(native.calls.some((c) => c.command === 'media_proxy_prepare'), false);
  });

  it('native double refuses a foreign activation envelope and a missing source', async () => {
    const { native } = proxyBridge();
    await assert.rejects(native.invoke('media_proxy_prepare', { expectedSessionId: 'session-999', input: { locator: PROXY_SOURCE, maxWidth: 960 } }), (e: { code: string }) => e.code === 'SESSION_CONFLICT');
    await assert.rejects(native.invoke('media_proxy_prepare', { input: { locator: PROXY_SOURCE, maxWidth: 960 } }), (e: { code: string }) => e.code === 'VALIDATION_FAILED');
    await assert.rejects(native.invoke('media_proxy_prepare', { expectedSessionId: native.sessionId(), input: { locator: 'media/inbox/nope.mkv', maxWidth: 960 } }), (e: { code: string }) => e.code === 'IO_ERROR');
  });
});

describe('tauri native bridge · nle://revision receipt', () => {
  it('records the last event identity, including own commands, without tokens or inputs', async () => {
    const native = nativeDouble({ open: buildDemoProject() });
    const newId = ids();
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId });
    await bridge.connect();
    assert.equal(bridge.status().lastRevision, null);
    const own = newId();
    await bridge.apply({ commandId: own, expectedRevision: 0, body: captionEdit(await bridge.getProject(), '本地修改') });
    await settle();
    assert.deepEqual(bridge.status().lastRevision, {
      projectId: buildDemoProject().id, revision: 1, commandId: own, reason: 'dispatch', origin: 'local',
      event: { commandId: own, revision: 1, commandType: 'timeline.update_clip' },
    });
    native.external({ type: 'timeline.remove_clip', clipId: buildDemoProject().tracks.find((t) => t.kind === 'subtitle')!.clips[1]!.id });
    await settle();
    const last = bridge.status().lastRevision!;
    assert.equal(last.origin, 'external');
    assert.equal(last.revision, 2);
    assert.deepEqual(last.event, { commandId: last.commandId, revision: 2, commandType: 'timeline.remove_clip' });
    assert.deepEqual(Object.keys(last).sort(), ['commandId', 'event', 'origin', 'projectId', 'reason', 'revision']);
  });
});

describe('tauri native bridge · exports', () => {
  it('submits the full programme with no front-end duration cap and follows progress events', async () => {
    const native = nativeDouble({ open: buildDemoProject() });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids() });
    await bridge.connect();
    const program = await exportProgram(native, '9:16');
    bridge.startExport(preset('9:16'), { profile: 'h264', program });
    await settle();
    const spec = (native.calls.find((c) => c.command === 'start_exports')!.input.exports as Array<Record<string, unknown>>)[0]!;
    assert.deepEqual(Object.keys(spec).sort(), ['canvasId', 'endMicros', 'locator', 'profile', 'startMicros']);
    assert.equal(spec.endMicros, '41500000');
    assert.match(String(spec.locator), /\.mp4$/);
    assert.equal(bridge.jobs()[0]!.id, 'job-1');
    native.progress('job-1', { state: 'RUNNING', phase: 'encode', completedFrames: 600, totalFrames: 1244, renderProgress: 600 / 1244 });
    assert.equal(bridge.jobs()[0]!.message, '编码');
    native.progress('job-1', { state: 'SUCCEEDED', phase: 'complete', completedFrames: 1244, totalFrames: 1244, renderProgress: 1, result: { relativePath: spec.locator, contentHash: `sha256:${'c'.repeat(64)}`, frameCount: 1244 } });
    assert.deepEqual([bridge.jobs()[0]!.state, bridge.jobs()[0]!.result?.frameCount], ['done', 1244]);
  });

  it('omits profile for FFV1 so the request stays valid on shells without delivery profiles', async () => {
    const native = nativeDouble({ open: buildDemoProject() });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids() });
    await bridge.connect();
    bridge.startExport(preset(), { program: await exportProgram(native) });
    await settle();
    const spec = (native.calls.find((c) => c.command === 'start_exports')!.input.exports as Array<Record<string, unknown>>)[0]!;
    assert.equal('profile' in spec, false);
    assert.match(String(spec.locator), /\.mkv$/);
  });

  it('passes a long programme to the backend and shows its structured refusal verbatim', async () => {
    const long = buildDemoProject();
    long.tracks.find((t) => t.kind === 'audio')!.clips[0]!.durationMicros = '400000000';
    const native = nativeDouble({ open: long, maxExportSeconds: 300 });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids() });
    await bridge.connect();
    bridge.startExport(preset(), { program: await exportProgram(native) });
    await settle();
    const spec = (native.calls.find((c) => c.command === 'start_exports')!.input.exports as Array<Record<string, unknown>>)[0]!;
    assert.equal(spec.endMicros, String(Number(long.tracks.find((t) => t.kind === 'audio')!.clips[0]!.startMicros) + 400_000_000), 'the front end must not truncate or pre-reject');
    const job = bridge.jobs()[0]!;
    assert.equal(job.state, 'failed');
    assert.deepEqual(job.error, { code: 'RESOURCE_LIMIT', message: 'export exceeds configured300s duration limit' });

    const roomy = nativeDouble({ open: long, maxExportSeconds: 3600 });
    const ok = new TauriNativeBridge({ invoke: roomy.invoke, listen: roomy.listen, newId: ids() });
    await ok.connect();
    ok.startExport(preset(), { program: await exportProgram(roomy) });
    await settle();
    assert.equal(ok.jobs()[0]!.state, 'queued');
  });

  it('recovers missed progress events through job_status', async () => {
    const native = nativeDouble({ open: buildDemoProject() });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids() });
    await bridge.connect();
    bridge.startExport(preset(), { program: await exportProgram(native) });
    await settle();
    native.progress('job-1', { state: 'FAILED', phase: 'failed', error: { code: 'ENCODER_FAILED', message: 'ffmpeg exited 1' } }, true);
    assert.equal(bridge.jobs()[0]!.state, 'queued');
    await bridge.refreshJobs();
    assert.deepEqual(bridge.jobs()[0]!.error, { code: 'ENCODER_FAILED', message: 'ffmpeg exited 1' });
    assert.equal(bridge.jobs()[0]!.state, 'failed');
  });
});

describe('tauri native bridge · concurrent same-root open (C06 P1)', () => {
  /**
   * Ordered double: every call executes natively at once, but a chosen
   * response is withheld until the test releases it. This pins the interleaving
   * where the second activation has already replaced the session while the
   * first open is still waiting for its own snapshot.
   */
  const ordered = (options: Parameters<typeof nativeDouble>[0]) => {
    const native = nativeDouble(options);
    const hold = new Set<string>();
    const held: Array<() => void> = [];
    const invoke = ((command: string, args: { input: Record<string, unknown> }) => {
      const result = native.invoke(command, args as never);
      if (!hold.has(command)) return result;
      hold.delete(command);
      return new Promise((resolve, reject) => held.push(() => void result.then(resolve, reject)));
    }) as typeof native.invoke;
    return {
      native,
      invoke,
      listen: native.listen,
      holdNext: (command: string) => hold.add(command),
      release: async () => {
        const next = held.shift();
        next?.();
        await settle();
      },
    };
  };

  const projectC = (): Project => ({ ...buildDemoProject(), id: 'cccccccc-0000-4000-8000-00000000000c', name: 'C 工程' });

  it('never binds the B receipt to the C snapshot, so an implicit save cannot overwrite B', async () => {
    const d = ordered({ open: buildDemoProject(), root: '/R', openLocator: 'a.json', projectFiles: { 'b.json': projectB(), 'c.json': projectC() } });
    const bridge = new TauriNativeBridge({ invoke: d.invoke, listen: d.listen, newId: ids(), target: { projectRoot: '/R', locator: 'a.json' } });
    await bridge.connect();
    const bBefore = structuredClone(d.native.disk['b.json']);

    // B activates natively, but its receipt is withheld; C then replaces the session.
    d.holdNext('project_open');
    const openB = assert.rejects(bridge.openProject({ projectRoot: '/R', locator: 'b.json' }), { code: 'SESSION_CONFLICT' });
    await settle();
    const openC = bridge.openProject({ projectRoot: '/R', locator: 'c.json' });
    await settle();
    assert.deepEqual(bridge.fileInfo(), { projectRoot: '/R', locator: 'c.json', savedRevision: 0, contentHash: d.native.diskHash('c.json') });
    await d.release(); // B's receipt now arrives against the C session
    await openB;

    assert.equal(d.native.project()!.id, projectC().id, 'the native session is C');
    assert.deepEqual(bridge.fileInfo(), { projectRoot: '/R', locator: 'c.json', savedRevision: 0, contentHash: d.native.diskHash('c.json') }, "B's receipt is never bound to the C session");
    const info = await bridge.saveProject();
    assert.equal(info.locator, 'c.json');
    assert.deepEqual(
      d.native.calls.filter((c) => c.command === 'project_save').map((c) => c.input.locator),
      ['c.json'],
      'the save pairs C locator with C hash only',
    );
    assert.deepEqual(d.native.disk['b.json'], bBefore, 'B is never overwritten by C');
    await openC;
  });

  it('never records a receipt that does not name its own project', async () => {
    const native = nativeDouble({ open: buildDemoProject(), root: '/R', openLocator: 'a.json', projectFiles: { 'b.json': projectB() } });
    const invoke = ((command: string, args: { input: Record<string, unknown> }) => {
      if (command !== 'project_open') return native.invoke(command, args as never);
      return native.invoke(command, args as never).then((receipt) => {
        const { projectId: _dropped, ...rest } = receipt as Record<string, unknown>;
        return { ...rest, project: { ...(rest.project as Project), id: 'dddddddd-0000-4000-8000-00000000000d' } };
      });
    }) as typeof native.invoke;
    const bridge = new TauriNativeBridge({ invoke, listen: native.listen, newId: ids(), target: { projectRoot: '/R', locator: 'a.json' } });
    await bridge.connect();
    await assert.rejects(bridge.openProject({ projectRoot: '/R', locator: 'b.json' }), { code: 'SESSION_CONFLICT' });
    assert.deepEqual(bridge.fileInfo(), { projectRoot: '/R', locator: null, savedRevision: null, contentHash: null });
    await assert.rejects(bridge.saveProject(), (e: { code: string }) => e.code === 'VALIDATION_FAILED');
    assert.equal(native.calls.some((c) => c.command === 'project_save'), false);
  });

  it('refuses to switch projects while a save is in flight, and to save while a switch is in flight', async () => {
    const d = ordered({ open: buildDemoProject(), root: '/R', openLocator: 'a.json', projectFiles: { 'b.json': projectB() } });
    const bridge = new TauriNativeBridge({ invoke: d.invoke, listen: d.listen, newId: ids(), target: { projectRoot: '/R', locator: 'a.json' } });
    await bridge.connect();
    d.holdNext('project_save');
    const saving = bridge.saveProject();
    await settle();
    await assert.rejects(bridge.openProject({ projectRoot: '/R', locator: 'b.json' }), (e: { code: string }) => e.code === 'SESSION_CONFLICT');
    await d.release();
    assert.equal((await saving).locator, 'a.json');

    d.holdNext('project_open');
    const opening = bridge.openProject({ projectRoot: '/R', locator: 'b.json' });
    await settle();
    await assert.rejects(bridge.saveProject(), (e: { code: string }) => e.code === 'SESSION_CONFLICT');
    await d.release();
    await opening;
    assert.equal(bridge.fileInfo()?.locator, 'b.json');
  });

  it('never adopts an equivalent B activation after a failed proxy prepare, so an implicit save cannot write A', async () => {
    // Same UUID, root and revision as A: only the activation id tells the two apart.
    const equivalentB = (): Project => ({ ...buildDemoProject(), name: 'B 工程' });
    const native = nativeDouble({ open: buildDemoProject(), root: '/R', openLocator: 'a.json', projectFiles: { 'b.json': equivalentB() }, files: MOCK_INBOX });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids(), target: { projectRoot: '/R', locator: 'a.json' } });
    await bridge.connect();
    const sessionA = native.sessionId();
    const aBefore = structuredClone(native.disk['a.json']);
    const aHash = native.diskHash('a.json');
    const bBefore = structuredClone(native.disk['b.json']);

    // The active activation changes natively to the equivalent B; the bridge keeps A's file selection.
    await native.invoke('project_open', { input: { projectRoot: '/R', locator: 'b.json' } });
    await settle();
    assert.notEqual(native.sessionId(), sessionA, 'the native session is B');
    assert.deepEqual(bridge.fileInfo(), { projectRoot: '/R', locator: 'a.json', savedRevision: 0, contentHash: null });

    // The proxy prepare was issued against A's activation and fails; the B session is never adopted.
    await assert.rejects(bridge.prepareProxy(PROXY_SOURCE, () => {}), (e: { code: string }) => e.code === 'SESSION_CONFLICT');
    const prepares = native.calls.filter((c) => c.command === 'media_proxy_prepare');
    assert.equal(prepares.length, 1);
    assert.equal(prepares[0]!.envelope.expectedSessionId, sessionA, 'the prepare named the activation it was issued against');
    assert.equal(bridge.sessionIdentity(), sessionA, 'the failed prepare does not adopt the B activation');
    assert.deepEqual(bridge.fileInfo(), { projectRoot: '/R', locator: 'a.json', savedRevision: 0, contentHash: null });
    assert.equal(native.proxies.length, 0, 'no derived artifact is recorded for the B session');

    // The later implicit save still names A's file, and the native side refuses the stale activation.
    await assert.rejects(bridge.saveProject(), (e: { code: string }) => e.code === 'SESSION_CONFLICT');
    assert.deepEqual(
      native.calls.filter((c) => c.command === 'project_save').map((c) => [c.input.locator, c.envelope.expectedSessionId]),
      [['a.json', sessionA]],
      'the implicit save pairs the A locator with the A activation only',
    );
    assert.deepEqual(native.disk['a.json'], aBefore, "A's bytes are unchanged");
    assert.equal(native.diskHash('a.json'), aHash, "A's hash is unchanged");
    assert.deepEqual(native.disk['b.json'], bBefore);

    // Control: under the B activation the very same save would have overwritten A — the session guard is what prevents it.
    await native.invoke('project_save', { expectedSessionId: native.sessionId(), input: { locator: 'a.json', expectedRevision: 0 } });
    assert.notEqual(native.diskHash('a.json'), aHash);
  });
});

describe('tauri native bridge · missing external tool', () => {
  it('makes a missing FFmpeg visible and degrades the capability that needed it', async () => {
    const native = nativeDouble({ open: buildDemoProject(), files: MOCK_INBOX });
    const invoke = ((command: string, args: { input: Record<string, unknown> }) =>
      command === 'media_probe' ? Promise.reject({ code: 'TOOL_NOT_FOUND', message: 'ffprobe not found', data: { tool: 'ffprobe' } }) : native.invoke(command, args as never)) as typeof native.invoke;
    const bridge = new TauriNativeBridge({ invoke, listen: native.listen, newId: ids(), target: { projectRoot: '/p', locator: 'project.json' } });
    await bridge.connect();
    await assert.rejects(bridge.probeMedia('media/inbox/room-tone.wav'), (e: { code: string }) => e.code === 'TOOL_NOT_FOUND');
    assert.equal(bridge.status().capabilities.mediaImport, false);
    assert.match(bridge.status().message ?? '', /FFmpeg/);
    assert.equal(bridge.status().state, 'connected');
  });
});

describe('tauri native bridge · project_save session envelope', () => {
  it('saves against the known active session, and the double refuses a stale one', async () => {
    const native = nativeDouble({ open: buildDemoProject(), root: '/A', openLocator: 'a.json' });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids(), target: { projectRoot: '/A', locator: 'a.json' } });
    await bridge.connect();
    const info = await bridge.saveProject();
    assert.equal(info.locator, 'a.json');
    const save = native.calls.find((c) => c.command === 'project_save')!;
    assert.equal(save.envelope.expectedSessionId, native.sessionId(), 'the save names the session it was issued against');

    // The native side refuses a save that names a session which is no longer active.
    await assert.rejects(
      native.invoke('project_save', { expectedSessionId: 'session-999', input: { locator: 'other.json', expectedRevision: 0 } }),
      (e: { code: string }) => e.code === 'SESSION_CONFLICT',
    );
    assert.equal(native.disk['other.json'], undefined, 'nothing was written for a foreign session');
    await assert.rejects(
      native.invoke('project_save', { expectedSessionId: 42 as unknown as string, input: { locator: 'other.json', expectedRevision: 0 } }),
      (e: { code: string }) => e.code === 'VALIDATION_FAILED',
    );
    // The legacy call without the envelope still saves.
    const legacy = await native.invoke('project_save', { input: { locator: 'other.json', expectedRevision: 0 } });
    assert.equal((legacy as { relativePath: string }).relativePath, 'other.json');
  });

  it('names the freshly activated session on the initial save of a created project', async () => {
    const native = nativeDouble({ open: buildDemoProject(), root: '/A', openLocator: 'a.json' });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids(), target: { projectRoot: '/A', locator: 'a.json' } });
    await bridge.connect();
    const startupSession = native.sessionId();
    const project = projectB();
    await bridge.createProject({ projectRoot: '/B', locator: 'b.json' }, project);
    assert.deepEqual(native.calls.find((call) => call.command === 'project_create'), {
      command: 'project_create', input: { projectRoot: '/B', project }, envelope: { includeSessionId: true },
    });
    const save = native.calls.find((c) => c.command === 'project_save')!;
    assert.equal(save.envelope.expectedSessionId, native.sessionId());
    assert.notEqual(save.envelope.expectedSessionId, startupSession, 'the startup session id is never reused for the new activation');
    assert.ok(native.disk['b.json']);
  });

  it('refuses to save when the shell does not expose an activation owner', async () => {
    const native = nativeDouble({ open: buildDemoProject(), root: '/A', openLocator: 'a.json' });
    const invoke = ((command: string, args: { input: Record<string, unknown> }) =>
      native.invoke(command, args as never).then((raw) => {
        if (command !== 'get_snapshot') return raw;
        const { sessionId: _dropped, ...rest } = raw as Record<string, unknown>;
        return rest;
      })) as typeof native.invoke;
    const bridge = new TauriNativeBridge({ invoke, listen: native.listen, newId: ids(), target: { projectRoot: '/A', locator: 'a.json' } });
    await bridge.connect();
    await assert.rejects(bridge.saveProject(), { code: 'SESSION_CONFLICT' });
    assert.equal(native.calls.some((call) => call.command === 'project_save'), false);
  });
});

describe('tauri native bridge · create vs. replacing session (C06 P1)', () => {
  const projectC = (): Project => ({ ...buildDemoProject(), id: 'cccccccc-0000-4000-8000-00000000000c', name: 'C 工程' });

  /**
   * Ordered double: another activation replaces B after native create has
   * returned its own identity, just before the frontend verifies that identity.
   */
  const switchBeforeFreshRead = (options: Parameters<typeof nativeDouble>[0]) => {
    const native = nativeDouble(options);
    let armed = false;
    const invoke: typeof native.invoke = async (command, args) => {
      if (armed && command === 'get_snapshot' && args.input.includeSessionId === true) {
        armed = false;
        await native.invoke('project_open', { input: { projectRoot: '/C', locator: 'c.json' } });
      }
      return native.invoke(command, args);
    };
    return { native, invoke, listen: native.listen, arm: () => (armed = true) };
  };

  it('never pairs a foreign session id with the created locator, so nothing is overwritten', async () => {
    const d = switchBeforeFreshRead({ open: buildDemoProject(), root: '/A', openLocator: 'a.json', projectFiles: { 'c.json': projectC() }, replaceUnsaved: true });
    const bridge = new TauriNativeBridge({ invoke: d.invoke, listen: d.listen, newId: ids(), target: { projectRoot: '/A', locator: 'a.json' } });
    await bridge.connect();
    const aBefore = structuredClone(d.native.disk['a.json']);
    const cBefore = structuredClone(d.native.disk['c.json']);

    d.arm();
    await assert.rejects(bridge.createProject({ projectRoot: '/B', locator: 'b.json' }, projectB()), (e: { code: string }) => e.code === 'SESSION_CONFLICT');
    await settle();

    assert.equal(d.native.project()!.id, projectC().id, 'the native session is C');
    assert.equal(d.native.calls.some((c) => c.command === 'project_save'), false, 'no save was issued against the replaced session');
    assert.equal(d.native.disk['b.json'], undefined, 'B is never written into C');
    assert.deepEqual(d.native.disk['c.json'], cBefore);
    assert.deepEqual(d.native.disk['a.json'], aBefore);
  });

  it('still names the created activation when no other session intervenes', async () => {
    const native = nativeDouble({ open: buildDemoProject(), root: '/A', openLocator: 'a.json' });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids(), target: { projectRoot: '/A', locator: 'a.json' } });
    await bridge.connect();
    await bridge.createProject({ projectRoot: '/B', locator: 'b.json' }, projectB());
    const save = native.calls.find((c) => c.command === 'project_save')!;
    assert.equal(save.envelope.expectedSessionId, native.sessionId());
    assert.ok(native.disk['b.json']);
  });
});
