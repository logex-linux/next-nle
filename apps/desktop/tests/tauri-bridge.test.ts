/** TauriNativeBridge against the strict native double (SYNC-A02 + M2). */
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { MOCK_INBOX } from '../src/bridge/mock-bridge';
import { TauriNativeBridge, toCommandError } from '../src/bridge/tauri-bridge';
import { buildDemoProject } from '../src/mock/demo-project';
import { ids, nativeDouble, settle } from './helpers/native-double';

const preset = (orientation: '16:9' | '9:16' | '1:1' = '16:9') => ({ id: `p-${orientation.replace(':', 'x')}`, label: `P ${orientation}`, orientation, codec: 'x', width: 1920, height: 1080 });

describe('tauri native bridge · session attach', () => {
  it('attaches to the session the shell opened at startup without calling open/create', async () => {
    const native = nativeDouble({ open: buildDemoProject() });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids(), target: { projectRoot: '/Users/test/Movies/launch', locator: 'project.json' } });
    const status = await bridge.connect();
    assert.equal(status.state, 'connected');
    assert.equal(status.contractVersion, '1.1.0');
    assert.deepEqual(native.calls.map((c) => c.command), ['get_snapshot']);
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
    assert.deepEqual(native.calls[1]!.input, { projectRoot: '/Volumes/Edit/launch', locator: 'cut.json' });
    assert.equal(bridge.fileInfo()?.contentHash, `sha256:${'a'.repeat(64)}`);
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
    assert.deepEqual(native.calls.at(-1)!.input, { locator: 'cut.json', expectedRevision: 0, expectedContentHash: `sha256:${'a'.repeat(64)}` });
    assert.equal(info.savedRevision, 0);
    // Another program rewrote the file: the remembered hash no longer matches.
    (bridge as unknown as { file: { contentHash: string } }).file.contentHash = `sha256:${'f'.repeat(64)}`;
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

describe('tauri native bridge · exports', () => {
  it('submits the full programme with no front-end duration cap and follows progress events', async () => {
    const native = nativeDouble({ open: buildDemoProject() });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids() });
    await bridge.connect();
    bridge.startExport(preset('9:16'), { profile: 'h264' });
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
    bridge.startExport(preset());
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
    bridge.startExport(preset());
    await settle();
    const spec = (native.calls.find((c) => c.command === 'start_exports')!.input.exports as Array<Record<string, unknown>>)[0]!;
    assert.equal(spec.endMicros, String(Number(long.tracks.find((t) => t.kind === 'audio')!.clips[0]!.startMicros) + 400_000_000), 'the front end must not truncate or pre-reject');
    const job = bridge.jobs()[0]!;
    assert.equal(job.state, 'failed');
    assert.deepEqual(job.error, { code: 'RESOURCE_LIMIT', message: 'export exceeds configured300s duration limit' });

    const roomy = nativeDouble({ open: long, maxExportSeconds: 3600 });
    const ok = new TauriNativeBridge({ invoke: roomy.invoke, listen: roomy.listen, newId: ids() });
    await ok.connect();
    ok.startExport(preset());
    await settle();
    assert.equal(ok.jobs()[0]!.state, 'queued');
  });

  it('recovers missed progress events through job_status', async () => {
    const native = nativeDouble({ open: buildDemoProject() });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids() });
    await bridge.connect();
    bridge.startExport(preset());
    await settle();
    native.progress('job-1', { state: 'FAILED', phase: 'failed', error: { code: 'ENCODER_FAILED', message: 'ffmpeg exited 1' } }, true);
    assert.equal(bridge.jobs()[0]!.state, 'queued');
    await bridge.refreshJobs();
    assert.deepEqual(bridge.jobs()[0]!.error, { code: 'ENCODER_FAILED', message: 'ffmpeg exited 1' });
    assert.equal(bridge.jobs()[0]!.state, 'failed');
  });
});
