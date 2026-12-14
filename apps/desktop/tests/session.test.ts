/** Session controller end-to-end against the strict native double: boot, conflicts, external sync, files, assets, exports. */
import assert from 'node:assert/strict';
import { beforeEach, describe, it } from 'node:test';
import type { Project } from '@next-nle/contracts';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { MOCK_INBOX } from '../src/bridge/mock-bridge';
import { clearProgramFrame, recordProgramFrame, type RenderPin } from '../src/bridge/native-render';
import type { Invoke } from '../src/bridge/tauri-bridge';
import { buildDemoProject } from '../src/mock/demo-project';
import { TopBar } from '../src/shell/TopBar';
import { createProjectAt, dispatch, getBridge, importLocators, openProjectAt, retryConflict, saveProject, startExport, startSession } from '../src/state/session';
import { app, playhead } from '../src/state/store';
import { admitRenderPin, nativeDouble, settle } from './helpers/native-double';

const shell = (extra: Record<string, unknown> = {}) => ({ __TAURI_INTERNALS__: {}, __NLE_TITLEBAR__: 'overlay', ...extra });
const firstCaption = () => app.get().project!.tracks.find((t) => t.kind === 'subtitle')!.clips[0]!;
const reset = () => {
  clearProgramFrame();
  playhead.set({ micros: 0, playing: false });
  app.set((s) => ({ ...s, project: null, booting: true, bootIssue: null, conflict: null, external: null, assetTasks: [], assetHealth: {}, jobs: [], notices: [], file: null, native: false, aspect: '16:9', variantId: null, exportProfile: 'ffv1' }));
};

function recordPaint(pin: RenderPin, timeMicros = '0') {
  const digest = 'b'.repeat(64);
  recordProgramFrame(pin, timeMicros, `sha256:${digest}`, { canvasDigest: digest, canvasMatchesNative: true, nativeOpaque: true, width: 2, height: 2 });
}

describe('session · native boot', () => {
  beforeEach(reset);

  it('consumes the injected project and never falls back to the mock', async () => {
    const native = nativeDouble({ open: buildDemoProject() });
    await startSession('', shell({ __NLE_PROJECT__: { projectRoot: '/Users/test/Movies/launch', locator: 'project.json' } }), native);
    const s = app.get();
    assert.equal(s.native, true);
    assert.equal(s.status?.kind, 'tauri');
    assert.equal(s.project?.id, buildDemoProject().id);
    assert.deepEqual(s.projectTarget, { projectRoot: '/Users/test/Movies/launch', locator: 'project.json' });
    assert.equal(s.file?.locator, 'project.json');
  });

  it('shows the boot reason (no project, no mock) when nothing is injected', async () => {
    const native = nativeDouble();
    await startSession('', shell(), native);
    const s = app.get();
    assert.equal(s.project, null);
    assert.equal(s.booting, false);
    assert.equal(s.status?.kind, 'tauri');
    assert.match(s.bootIssue ?? '', /__NLE_PROJECT__/);
  });

  it('rejects an invalid injection with a reason, without invoking the backend', async () => {
    const native = nativeDouble({ open: buildDemoProject() });
    await startSession('', shell({ __NLE_PROJECT__: { projectRoot: 'relative', locator: 'p.json' } }), native);
    assert.equal(app.get().project, null);
    assert.match(app.get().bootIssue ?? '', /工程注入无效/);
    assert.equal(native.calls.length, 0);
  });

  it('uses the mock only in a plain browser or when explicitly forced', async () => {
    await startSession('', {});
    assert.equal(app.get().status?.kind, 'mock');
    reset();
    await startSession('?bridge=mock', shell({ __NLE_PROJECT__: '/p' }), nativeDouble());
    assert.equal(app.get().status?.kind, 'mock');
    assert.equal(app.get().native, false);
  });

  it('creates and saves a new project from the boot screen', async () => {
    const native = nativeDouble();
    await startSession('', shell(), native);
    assert.equal(await createProjectAt({ projectRoot: '/Users/me/new', locator: 'project.json' }, '新片'), true);
    assert.equal(app.get().project?.name, '新片');
    assert.equal(app.get().project?.tracks.length, 5);
    assert.match(app.get().project!.createdAt, /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$/);
    assert.ok(native.disk['project.json']);
    assert.equal(app.get().file?.savedRevision, 0);
  });
});

describe('session · revision safety', () => {
  beforeEach(reset);

  it('keeps a rejected edit for explicit re-apply after REVISION_CONFLICT, never overwriting', async () => {
    const native = nativeDouble({ open: buildDemoProject() });
    await startSession('', shell({ __NLE_PROJECT__: { projectRoot: '/p', locator: 'project.json' } }), native);
    const caption = firstCaption();
    // Another writer commits while our view is still at r0 (its event is delayed).
    const agent = buildDemoProject().tracks.find((t) => t.kind === 'subtitle')!.clips[1]!;
    native.external({ type: 'timeline.update_clip', clipId: agent.id, patch: { op: 'replace', path: '/text', value: 'Agent' } });
    app.set((s) => ({ ...s, project: { ...s.project!, revision: 0 }, external: null }));

    const body = { type: 'timeline.update_clip' as const, clipId: caption.id, patch: { op: 'replace' as const, path: '/text', value: '我的修改' } };
    const result = await dispatch(body);
    assert.equal(!result.ok && result.error.code, 'REVISION_CONFLICT');
    const conflict = app.get().conflict!;
    assert.deepEqual([conflict.expected, conflict.actual, conflict.label], [0, 1, '修改片段']);
    assert.equal(app.get().project!.revision, 1, 'view refreshed to the latest revision');
    const agentText = app.get().project!.tracks.find((t) => t.kind === 'subtitle')!.clips[1]!;
    assert.equal(agentText.type === 'subtitle' && agentText.text, 'Agent', "the other writer's change is kept");

    const retried = await retryConflict();
    assert.ok(retried?.ok);
    assert.equal(app.get().conflict, null);
    assert.equal(app.get().project!.revision, 2);
  });

  it('follows external revisions and drops a selection the other writer removed', async () => {
    const native = nativeDouble({ open: buildDemoProject() });
    await startSession('', shell({ __NLE_PROJECT__: { projectRoot: '/p', locator: 'project.json' } }), native);
    const victim = firstCaption();
    app.set((s) => ({ ...s, selection: victim.id }));
    native.external({ type: 'timeline.remove_clip', clipId: victim.id });
    await settle();
    assert.equal(app.get().project!.revision, 1);
    assert.deepEqual(app.get().external, { revision: 1 });
    assert.equal(app.get().selection, null);
  });

  it('own edits do not raise the external banner', async () => {
    const native = nativeDouble({ open: buildDemoProject() });
    await startSession('', shell({ __NLE_PROJECT__: { projectRoot: '/p', locator: 'project.json' } }), native);
    const before = native.calls.length;
    await dispatch({ type: 'timeline.update_clip', clipId: firstCaption().id, patch: { op: 'replace', path: '/text', value: 'x' } });
    await settle();
    assert.equal(app.get().external, null);
    assert.deepEqual(native.calls.slice(before).map((c) => c.command), ['dispatch', 'get_snapshot'], 'exactly one snapshot after an own edit');
  });

  it('saves with ⌘S semantics and tracks the dirty revision', async () => {
    const native = nativeDouble({ projectFiles: { 'project.json': buildDemoProject() } });
    await startSession('', shell({ __NLE_PROJECT__: { projectRoot: '/p', locator: 'project.json' } }), native);
    await dispatch({ type: 'timeline.update_clip', clipId: firstCaption().id, patch: { op: 'replace', path: '/text', value: 'y' } });
    assert.notEqual(app.get().file!.savedRevision, app.get().project!.revision);
    assert.equal(await saveProject(), true);
    assert.equal(app.get().file!.savedRevision, app.get().project!.revision);
  });
});

describe('session · assets and exports', () => {
  beforeEach(reset);

  it('imports project-relative media through the native commands', async () => {
    const native = nativeDouble({ open: buildDemoProject(), files: MOCK_INBOX });
    await startSession('', shell({ __NLE_PROJECT__: { projectRoot: '/p', locator: 'project.json' } }), native);
    const [ok, missing] = await importLocators(['media/inbox/launch-keynote.mov', 'media/inbox/nope.mov']);
    assert.equal(ok!.stage, 'ready');
    assert.equal(missing!.stage, 'missing');
    assert.equal(app.get().project!.assets.at(-1)!.relativePath, 'media/inbox/launch-keynote.mov');
    assert.deepEqual(
      native.calls.map((c) => c.command).filter((c) => c.startsWith('media')),
      ['media_probe', 'media_import_probe', 'media_probe'],
    );
  });

  it('shows the backend export refusal on the job, with no client-side cap', async () => {
    const long = buildDemoProject();
    long.tracks.find((t) => t.kind === 'audio')!.clips[0]!.durationMicros = '400000000';
    const native = nativeDouble({ open: long, maxExportSeconds: 300 });
    await startSession('', shell({ __NLE_PROJECT__: { projectRoot: '/p', locator: 'project.json' } }), native);
    recordPaint(await admitRenderPin(native));
    startExport('16:9', 'ffv1');
    await settle();
    const job = app.get().jobs[0]!;
    assert.equal(job.state, 'failed');
    assert.equal(job.error?.code, 'RESOURCE_LIMIT');
    assert.equal(getBridge().kind, 'tauri');
  });
});

describe('session · saved-file identity (C06)', () => {
  beforeEach(reset);

  it('opens another project, reconnects and saves it without touching the startup file', async () => {
    const a = buildDemoProject();
    const b = { ...buildDemoProject(), id: 'bbbbbbbb-0000-4000-8000-00000000000b', name: 'B 工程' };
    const native = nativeDouble({ open: a, root: '/A', openLocator: 'a.json', projectFiles: { 'b.json': b } });
    await startSession('', shell({ __NLE_PROJECT__: { projectRoot: '/A', locator: 'a.json' } }), native);
    const aBefore = structuredClone(native.disk['a.json']);
    const aHash = native.diskHash('a.json');

    assert.equal(await openProjectAt({ projectRoot: '/B', locator: 'b.json' }), true);
    assert.deepEqual(app.get().file, { projectRoot: '/B', locator: 'b.json', savedRevision: 0, contentHash: native.diskHash('b.json') });
    await dispatch({ type: 'timeline.update_clip', clipId: firstCaption().id, patch: { op: 'replace', path: '/text', value: 'B 的修改' } });
    assert.equal(await saveProject(), true);
    assert.equal(app.get().file?.locator, 'b.json');
    assert.equal(app.get().file?.savedRevision, 1);
    assert.deepEqual(native.disk['a.json'], aBefore);
    assert.equal(native.diskHash('a.json'), aHash);
    assert.equal(native.disk['b.json']!.revision, 1);
    assert.deepEqual(
      native.calls.filter((c) => c.command === 'project_save').map((c) => c.input.locator),
      ['b.json'],
    );
  });

  it('creates a project in another root, reconnects and saves it', async () => {
    const native = nativeDouble({ open: buildDemoProject(), root: '/A', openLocator: 'a.json' });
    await startSession('', shell({ __NLE_PROJECT__: { projectRoot: '/A', locator: 'a.json' } }), native);
    const aBefore = structuredClone(native.disk['a.json']);
    assert.equal(await createProjectAt({ projectRoot: '/B', locator: 'b.json' }, 'B 工程'), true);
    await dispatch({ type: 'checkpoints.upsert', checkpoint: { id: 'dddddddd-0000-4000-8000-00000000000d', name: '标记', timeMicros: '0' } });
    assert.equal(await saveProject(), true);
    assert.equal(app.get().file?.locator, 'b.json');
    assert.equal(app.get().file?.savedRevision, 1);
    assert.deepEqual(native.disk['a.json'], aBefore);
  });
});

describe('session · proxy preparation (C06)', () => {
  beforeEach(reset);

  it('builds a real project-relative proxy and leaves the asset identity untouched', async () => {
    const native = nativeDouble({ open: buildDemoProject(), files: MOCK_INBOX });
    await startSession('', shell({ __NLE_PROJECT__: { projectRoot: '/Users/test/Movies/launch', locator: 'project.json' } }), native);
    const [task] = await importLocators(['media/inbox/screen-capture.mkv']);
    assert.equal(task!.stage, 'ready');
    assert.match(task!.proxy?.relativePath ?? '', /^\.proxies\//);
    assert.equal(task!.message.includes(task!.proxy!.relativePath), true);
    assert.deepEqual(native.proxies.map((p) => [p.locator, p.maxWidth]), [['media/inbox/screen-capture.mkv', 960]]);
    const asset = app.get().project!.assets.at(-1)!;
    assert.equal(asset.relativePath, 'media/inbox/screen-capture.mkv');
    assert.equal(app.get().project!.revision, 1, 'only the import advanced the revision');
    assert.equal(native.calls.some((c) => c.command === 'dispatch'), false);
  });

  it('shows the proxy failure instead of a silent fallback', async () => {
    const native = nativeDouble({ open: buildDemoProject(), files: MOCK_INBOX, unregistered: ['media_proxy_prepare'] });
    await startSession('', shell({ __NLE_PROJECT__: { projectRoot: '/Users/test/Movies/launch', locator: 'project.json' } }), native);
    const [task] = await importLocators(['media/inbox/screen-capture.mkv']);
    assert.equal(task!.stage, 'needs-proxy');
    assert.equal(task!.proxy, undefined);
    assert.match(task!.error?.code ?? '', /COMMAND_NOT_FOUND|UNSUPPORTED/);
    assert.equal(getBridge().kind, 'tauri');
    assert.equal(app.get().status?.capabilities.proxyPrepare, false);
  });
});
