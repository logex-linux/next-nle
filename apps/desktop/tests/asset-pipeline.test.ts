/** Asset import state machine, health check and reconnect, against the mock volume. */
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { MOCK_INBOX, MockBridge } from '../src/bridge/mock-bridge';
import { NO_CAPABILITIES, type EditorBridge, type ProxyReceipt } from '../src/bridge/types';
import { buildDemoProject } from '../src/mock/demo-project';
import { kindForLocator, newTask, planReconnect, playbackCompatibility, runImport, validateLocator, verifyAssets, type AssetTask } from '../src/state/asset-pipeline';
import { ids } from './helpers/native-double';

function harness(bridge = new MockBridge(buildDemoProject())) {
  const newId = ids();
  const history: string[] = [];
  let revision = 0;
  const run = (locator: string) =>
    runImport(newTask(newId(), locator), {
      bridge,
      newId,
      revision: () => revision,
      update: (t: AssetTask) => history.push(t.stage),
      committed: (p) => {
        revision = p.revision;
      },
    });
  // Drive simulated proxies to completion in the background.
  const pump = setInterval(() => bridge.tick(4), 1);
  return { bridge, run, history, stop: () => clearInterval(pump), revision: () => revision };
}

describe('asset import pipeline', () => {
  it('validates locators before touching the backend', () => {
    assert.equal(validateLocator('media/a.mov'), null);
    assert.match(validateLocator('/Users/me/a.mov') ?? '', /相对/);
    assert.match(validateLocator('../a.mov') ?? '', /相对/);
    assert.match(validateLocator('notes.txt') ?? '', /扩展名/);
    assert.equal(newTask('t', '../a.mov').stage, 'failed');
    assert.equal(kindForLocator('a.WAV'), 'audio');
  });

  it('flags codecs WKWebView cannot decode', () => {
    assert.deepEqual(playbackCompatibility(MOCK_INBOX['media/inbox/launch-keynote.mov']!.probe), { playable: true });
    const vp9 = playbackCompatibility(MOCK_INBOX['media/inbox/screen-capture.mkv']!.probe);
    assert.equal(vp9.playable, false);
  });

  it('natively decodable media: probing → importing → ready, one revision', async () => {
    const h = harness();
    const task = await h.run('media/inbox/launch-keynote.mov');
    h.stop();
    assert.equal(task.stage, 'ready');
    assert.equal(task.kind, 'footage');
    assert.deepEqual(h.history, ['probing', 'importing', 'importing', 'ready']);
    assert.equal(h.revision(), 1);
  });

  it('non-native codec: imports, then transcodes and builds a proxy', async () => {
    const h = harness();
    const task = await h.run('media/inbox/screen-capture.mkv');
    h.stop();
    assert.equal(task.stage, 'ready');
    assert.ok(h.history.includes('transcoding'));
    assert.ok(h.history.includes('proxying'));
    assert.ok(h.history.indexOf('transcoding') < h.history.indexOf('proxying'));
  });

  it('missing file ends in "missing" without a revision change', async () => {
    const h = harness();
    const task = await h.run('media/inbox/gone.mov');
    h.stop();
    assert.equal(task.stage, 'missing');
    assert.equal(h.revision(), 0);
  });

  it('kind follows the probe, not the extension (audio-only .mov)', async () => {
    const bridge = new MockBridge(buildDemoProject(), {
      volume: { 'media/vo-only.mov': { contentHash: `sha256:${'1'.repeat(64)}`, probe: { container: 'mov,mp4,m4a,3gp,3g2,mj2', durationMicros: '1000000', streams: [{ index: 0, kind: 'audio', codec: 'aac', sampleRate: 48000, channels: 1 }] } } },
    });
    const h = harness(bridge);
    const task = await h.run('media/vo-only.mov');
    h.stop();
    assert.equal(task.kind, 'audio');
    assert.equal((await bridge.getProject()).assets.at(-1)!.kind, 'audio');
  });

  it('reports needs-proxy when the backend cannot prepare proxies', async () => {
    const bridge = new MockBridge(buildDemoProject());
    const noProxy = Object.assign(Object.create(bridge), { status: () => ({ ...bridge.status(), capabilities: { ...bridge.status().capabilities, proxyPrepare: false } }) }) as MockBridge;
    const h = harness(noProxy);
    const task = await h.run('media/inbox/screen-capture.mkv');
    h.stop();
    assert.equal(task.stage, 'needs-proxy');
  });

  it('rejects a duplicate import with a structured error', async () => {
    const h = harness();
    await h.run('media/inbox/room-tone.wav');
    const again = await h.run('media/inbox/room-tone.wav');
    h.stop();
    assert.equal(again.stage, 'failed');
    assert.equal(again.error?.code, 'VALIDATION_FAILED');
  });

  it('shows only valid revision coordinates on a revision conflict', async () => {
    const locator = 'media/inbox/screen-capture.mkv';
    const message = 'stale revision';
    for (const [code, actualRevision, suffix] of [
      ['REVISION_CONFLICT', 2, ' · expectedRevision=1 · actualRevision=2'],
      ['REVISION_CONFLICT', '2', ''],
      ['INTERNAL', 2, ''],
    ] as const) {
      const bridge = nativeReceiptBridge(undefined);
      bridge.importAsset = async () => {
        throw { code, message, data: { expectedRevision: 1, actualRevision, diagnostic: 'hidden' } };
      };
      const newId = ids();
      const task = await runImport(newTask(newId(), locator), { bridge, newId, revision: () => 1, update: () => {} });
      assert.equal(task.stage, 'failed');
      assert.deepEqual(task.error, { code, message: `${message}${suffix}` });
    }
  });
});

/** Minimal native-shaped bridge: the receipt is whatever the test hands back. */
function nativeReceiptBridge(receipt: unknown): EditorBridge {
  const project = buildDemoProject();
  const probe = MOCK_INBOX['media/inbox/screen-capture.mkv']!.probe;
  const asset = { id: '12345678-0000-4000-8000-000000000001', kind: 'footage' as const, relativePath: 'media/inbox/screen-capture.mkv', contentHash: `sha256:${'1'.repeat(64)}`, probe };
  const status = {
    kind: 'tauri' as const,
    state: 'connected' as const,
    contractVersion: '1.1.0',
    serverVersion: 'tauri-native',
    revision: 1,
    message: null,
    capabilities: { ...NO_CAPABILITIES, mediaImport: true, proxyPrepare: true },
    applied: 1,
  };
  return {
    kind: 'tauri',
    connect: async () => status,
    status: () => status,
    subscribe: () => () => {},
    getProject: async () => project,
    apply: async () => ({ ok: true, revision: 1, project }),
    probeMedia: async (locator: string) => ({ relativePath: locator, contentHash: asset.contentHash, probe, probeBackend: 'ffprobe' }),
    importAsset: async () => ({ asset, probeBackend: 'ffprobe', revision: 1, project }),
    prepareProxy: async () => receipt as ProxyReceipt,
  };
}

describe('asset import pipeline · proxy receipt (C06)', () => {
  const run = (receipt: unknown) => {
    const newId = ids();
    return runImport(newTask(newId(), 'media/inbox/screen-capture.mkv'), { bridge: nativeReceiptBridge(receipt), newId, revision: () => 0, update: () => {} });
  };

  it('reports the actual project-relative artifact and only then becomes ready', async () => {
    const task = await run({ relativePath: '.proxies/abc123.mp4', contentHash: `sha256:${'2'.repeat(64)}`, encoder: 'h264_videotoolbox', fallbacks: [] });
    assert.equal(task.stage, 'ready');
    assert.deepEqual(task.proxy, { relativePath: '.proxies/abc123.mp4', contentHash: `sha256:${'2'.repeat(64)}`, encoder: 'h264_videotoolbox' });
    assert.equal(task.message.includes('.proxies/abc123.mp4'), true);
  });

  it('is never ready without a valid project-relative receipt', async () => {
    for (const receipt of [
      { relativePath: '/tmp/evil.mp4', contentHash: `sha256:${'2'.repeat(64)}`, encoder: 'x', fallbacks: [] },
      { relativePath: '../escape.mp4', contentHash: `sha256:${'2'.repeat(64)}`, encoder: 'x', fallbacks: [] },
      { relativePath: 'media/inbox/screen-capture.mkv', contentHash: `sha256:${'2'.repeat(64)}`, encoder: 'x', fallbacks: [] },
      { relativePath: '.proxies/abc.mp4', encoder: 'x', fallbacks: [] },
      {},
    ]) {
      const task = await run(receipt);
      assert.equal(task.stage, 'needs-proxy', JSON.stringify(receipt));
      assert.equal(task.proxy, undefined);
      assert.equal(task.error?.code, 'PROXY_RECEIPT_INVALID');
    }
  });

  it('keeps the mock receipt compatible', async () => {
    const h = harness();
    const task = await h.run('media/inbox/screen-capture.mkv');
    h.stop();
    assert.equal(task.stage, 'ready');
    assert.match(task.proxy?.relativePath ?? '', /^\.proxies\//);
  });
});

describe('asset health and reconnect', () => {
  it('detects missing and changed media', async () => {
    const project = buildDemoProject();
    const bridge = new MockBridge(project);
    const [a, b] = project.assets.filter((x) => x.probe);
    bridge.setVolumeFile(a!.relativePath, null);
    bridge.setVolumeFile(b!.relativePath, { contentHash: `sha256:${'9'.repeat(64)}`, probe: b!.probe! });
    const checks = await verifyAssets(bridge, project);
    assert.equal(checks.find((c) => c.assetId === a!.id)!.health, 'missing');
    assert.equal(checks.find((c) => c.assetId === b!.id)!.health, 'changed');
    assert.ok(checks.filter((c) => c.health === 'ok').length >= 1);
  });

  it('reconnects to a moved file of identical content with one undoable project.patch', async () => {
    const project = buildDemoProject();
    const bridge = new MockBridge(project);
    const asset = project.assets.find((x) => x.probe)!;
    bridge.setVolumeFile(asset.relativePath, null);
    bridge.setVolumeFile('archive/moved.mov', { contentHash: asset.contentHash, probe: asset.probe! });
    const plan = await planReconnect(bridge, project, asset.id, 'archive/moved.mov');
    assert.ok(plan.ok);
    assert.equal(plan.sameContent, true);
    const result = bridge.applySync({ commandId: '00000000-0000-4000-8000-000000000001', expectedRevision: 0, body: plan.body });
    assert.ok(result.ok);
    assert.equal(result.project.assets.find((x) => x.id === asset.id)!.relativePath, 'archive/moved.mov');
    const undo = bridge.applySync({ commandId: '00000000-0000-4000-8000-000000000002', expectedRevision: 1, body: { type: 'history.undo' } });
    assert.ok(undo.ok);
    assert.equal(undo.project.assets.find((x) => x.id === asset.id)!.relativePath, asset.relativePath);
  });

  it('requires explicit confirmation before relinking to different content', async () => {
    const project = buildDemoProject();
    const bridge = new MockBridge(project);
    const asset = project.assets.find((x) => x.probe)!;
    bridge.setVolumeFile('archive/other.mov', { contentHash: `sha256:${'8'.repeat(64)}`, probe: asset.probe! });
    const refused = await planReconnect(bridge, project, asset.id, 'archive/other.mov');
    assert.equal(refused.ok, false);
    assert.equal(!refused.ok && refused.sameContent, false);
    const accepted = await planReconnect(bridge, project, asset.id, 'archive/other.mov', true);
    assert.ok(accepted.ok);
    const result = bridge.applySync({ commandId: '00000000-0000-4000-8000-000000000003', expectedRevision: 0, body: accepted.body });
    assert.ok(result.ok);
    assert.equal(result.project.assets.find((x) => x.id === asset.id)!.contentHash, `sha256:${'8'.repeat(64)}`);
  });
});
