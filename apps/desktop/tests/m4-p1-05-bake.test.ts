/**
 * M4 Sprint 2B · P1-05 template MG auto bake lane (`motion_template_bake`).
 *
 * Proves the bridge contract of the new native command: the strict
 * `{ input, expectedSessionId }` envelope, the `MgCache` receipt gate (an
 * incomplete or mismatched answer is `VALIDATION_FAILED`, a native rejection
 * keeps its code, mock mode reports `UNSUPPORTED`), the strict native double
 * route, and the end-to-end per-canvas prepare through the real bridge where
 * the Web Scene clip and every template MG clip are bound on one revision.
 */
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import type { MgClip, Project } from '@next-nle/contracts';
import { durationInFramesFromMicros } from '@next-nle/motion-engine';
import { MockBridge } from '../src/bridge/mock-bridge';
import { TauriNativeBridge, type Invoke } from '../src/bridge/tauri-bridge';
import { checkTemplateBakeReceipt, type TemplateBakeReceipt } from '../src/bridge/types';
import { prepareCanvasAll, type NativeMgBound } from '../src/director/hybrid';
import { buildDemoProject } from '../src/mock/demo-project';
import { ids, nativeDouble } from './helpers/native-double';

const CANVAS_169 = '22222222-2222-4222-8222-222222222222';
const CANVAS_916 = '22222222-2222-4222-8222-222222222223';
const TEMPLATE_CLIP_ID = '77777777-7777-4777-8777-777777777701';
const WEB_SCENE_CLIP_ID = '77777777-7777-4777-8777-777777777702';
const WEB_SCENE_TRACK = '77777777-7777-4777-8777-777777777703';
const SHA_A = `sha256:${'a'.repeat(64)}`;
const SHA_B = `sha256:${'b'.repeat(64)}`;

/** A complete `MgCache` receipt as `motion_template_bake` returns it. */
function cacheReceipt(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    key: SHA_A,
    determinants: { shotId: 'hero-kinetic-title', sourceHash: SHA_B },
    frameCount: 2,
    relativePath: '.analysis/providers/a.rgba',
    encodedRelativePath: '.mg-cache/a/frames.mkv',
    encodedCodec: 'ffv1',
    rawBytes: 128,
    encodedBytes: 128,
    frameHashes: [SHA_A, SHA_B],
    fallbacks: [],
    codecValidation: {},
    ...overrides,
  };
}

function bridgeStub(bake: unknown, failure?: { code: string; message: string }) {
  const project = { ...buildDemoProject(), revision: 5, schemaVersion: '1.3.0' };
  const calls: Array<{ command: string; args: Record<string, unknown> }> = [];
  const invoke: Invoke = async (command, args) => {
    calls.push({ command, args: structuredClone(args) as Record<string, unknown> });
    if (command === 'get_snapshot') {
      return {
        project,
        revision: 5,
        projectId: project.id,
        projectRoot: '/Users/test/Movies/launch',
        ...(args.input.includeSessionId === true ? { sessionId: 'session-1' } : {}),
      };
    }
    if (failure) throw { ...failure, data: {}, retryable: false };
    if (command === 'motion_template_bake') return bake;
    throw { code: 'NOT_FOUND', message: `unexpected command ${command}`, data: {} };
  };
  return { bridge: new TauriNativeBridge({ invoke, listen: async () => () => {}, newId: ids() }), calls };
}

/** Demo project with one short template clip and one Web Scene clip. */
function bakeProject(): { project: Project; templateClip: MgClip; webSceneClip: MgClip } {
  const project = structuredClone(buildDemoProject());
  const found = project.tracks.flatMap((track) => track.clips).find((c) => c.type === 'mg' && c.shotId === 'hero-kinetic-title');
  assert.ok(found && found.type === 'mg');
  const templateClip: MgClip = { ...found, id: TEMPLATE_CLIP_ID, durationMicros: '100000' };
  for (const track of project.tracks) track.clips = track.clips.map((c) => (c.id === found.id ? (templateClip as never) : c));
  const webSceneClip: MgClip = {
    type: 'mg',
    id: WEB_SCENE_CLIP_ID,
    name: 'Hybrid · Web Scene',
    startMicros: '0',
    durationMicros: '2000000',
    shotId: 'web-scene',
    seed: 7,
    props: { headline: 'Hybrid' },
    handoff: {},
    webScene: { path: 'scenes/intro.html' },
  };
  project.tracks = [
    ...project.tracks,
    { id: WEB_SCENE_TRACK, kind: 'mg', name: 'Web Scene', muted: false, locked: false, clips: [webSceneClip] } as unknown as Project['tracks'][number],
  ];
  return { project, templateClip, webSceneClip };
}

describe('P1-05 · motion_template_bake bridge contract', () => {
  it('sends the strict { input, expectedSessionId } envelope and returns the MgCache receipt', async () => {
    const { bridge, calls } = bridgeStub(cacheReceipt());
    await bridge.connect();
    const input = { clipId: TEMPLATE_CLIP_ID, canvasId: CANVAS_169, expectedRevision: 5, svgFrames: ['<svg/>', '<svg/>'] };
    const receipt: TemplateBakeReceipt = await bridge.motionTemplateBake(input);
    assert.equal(receipt.frameCount, 2);
    const bakeCall = calls.find((c) => c.command === 'motion_template_bake');
    assert.ok(bakeCall, 'motion_template_bake was invoked');
    assert.deepEqual(bakeCall!.args, { input, expectedSessionId: 'session-1' });
    assert.ok(!('contractVersion' in bakeCall!.args), 'the wrapper carries no contractVersion key');
  });

  it('passes variantId through only when present', async () => {
    const { bridge, calls } = bridgeStub(cacheReceipt());
    await bridge.connect();
    await bridge.motionTemplateBake({ clipId: TEMPLATE_CLIP_ID, canvasId: CANVAS_169, expectedRevision: 5, variantId: 'variant-1', svgFrames: ['<svg/>', '<svg/>'] });
    const bakeCall = calls.find((c) => c.command === 'motion_template_bake')!;
    assert.equal((bakeCall.args.input as Record<string, unknown>).variantId, 'variant-1');
  });

  it('rejects an incomplete or mismatched receipt as VALIDATION_FAILED', async () => {
    const broken: Array<[string, unknown]> = [
      ['non-object', 'ok'],
      ['missing key', cacheReceipt({ key: '' })],
      ['missing determinants', cacheReceipt({ determinants: undefined })],
      ['missing shotId', cacheReceipt({ determinants: {} })],
      ['zero frameCount', cacheReceipt({ frameCount: 0, frameHashes: [] })],
      ['frameCount disagrees with svgFrames', cacheReceipt({ frameCount: 3, frameHashes: [SHA_A, SHA_B, SHA_A] })],
      ['frameHashes length mismatch', cacheReceipt({ frameHashes: [SHA_A] })],
      ['non-sha frame hash', cacheReceipt({ frameHashes: ['deadbeef', SHA_B] })],
      ['travel relativePath', cacheReceipt({ relativePath: '../escape.rgba' })],
      ['missing fallbacks', cacheReceipt({ fallbacks: undefined })],
    ];
    for (const [label, answer] of broken) {
      const { bridge } = bridgeStub(answer);
      await bridge.connect();
      await assert.rejects(
        () => bridge.motionTemplateBake({ clipId: TEMPLATE_CLIP_ID, canvasId: CANVAS_169, expectedRevision: 5, svgFrames: ['<svg/>', '<svg/>'] }),
        (e: { code: string; message: string }) => e.code === 'VALIDATION_FAILED' && e.message.includes('回执'),
        `${label} must be rejected`,
      );
    }
  });

  it('keeps the native rejection code instead of reporting a claimed bake', async () => {
    const { bridge } = bridgeStub(null, { code: 'TEMPLATE_RASTER_FAILED', message: 'raster failed' });
    await bridge.connect();
    await assert.rejects(
      () => bridge.motionTemplateBake({ clipId: TEMPLATE_CLIP_ID, canvasId: CANVAS_169, expectedRevision: 5, svgFrames: ['<svg/>', '<svg/>'] }),
      (e: { code: string; message: string }) => e.code === 'TEMPLATE_RASTER_FAILED' && e.message === 'raster failed',
    );
  });

  it('mock mode reports UNSUPPORTED instead of faking a bake', async () => {
    const mock = new MockBridge(structuredClone(buildDemoProject()));
    await assert.rejects(
      () => mock.motionTemplateBake({ clipId: TEMPLATE_CLIP_ID, canvasId: CANVAS_169, expectedRevision: 1, svgFrames: ['<svg/>'] }),
      (e: { code: string }) => e.code === 'UNSUPPORTED',
    );
  });

  it('checkTemplateBakeReceipt cross-checks shotId, frame count and frame hashes', () => {
    assert.equal(checkTemplateBakeReceipt(cacheReceipt(), { shotId: 'hero-kinetic-title', frameCount: 2 }).ok, true);
    assert.equal(checkTemplateBakeReceipt(cacheReceipt(), { shotId: 'speaker-lower-third' }).ok, false);
    assert.equal(checkTemplateBakeReceipt(cacheReceipt(), { frameHashes: [SHA_A, SHA_A] }).ok, false);
  });
});

describe('P1-05 · strict native double route', () => {
  it('bakes the template clip through the real bridge and rejects stale revisions', async () => {
    const { project, templateClip } = bakeProject();
    const native = nativeDouble({ open: { ...project, schemaVersion: '1.3.0' } });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids() });
    await bridge.connect();
    const revision = native.project()!.revision;
    const fps = native.project()!.timebase.fps;
    const frameCount = durationInFramesFromMicros(templateClip.durationMicros, fps.numerator, fps.denominator);
    const svgFrames = Array.from({ length: frameCount }, (_, index) => `<svg data-frame="${index}"/>`);

    const receipt = await bridge.motionTemplateBake({ clipId: templateClip.id, canvasId: CANVAS_169, expectedRevision: revision, svgFrames });
    assert.equal(receipt.frameCount, frameCount);
    assert.equal(receipt.frameHashes.length, frameCount);
    assert.equal(receipt.determinants.shotId, templateClip.shotId);
    assert.ok(receipt.relativePath.startsWith('.analysis/providers/'));

    await assert.rejects(
      () => bridge.motionTemplateBake({ clipId: templateClip.id, canvasId: CANVAS_169, expectedRevision: revision + 1, svgFrames }),
      (e: { code: string }) => e.code === 'REVISION_CONFLICT',
    );
    await assert.rejects(
      () => bridge.motionTemplateBake({ clipId: templateClip.id, canvasId: CANVAS_169, expectedRevision: revision, svgFrames: svgFrames.slice(1) }),
      (e: { code: string }) => e.code === 'VALIDATION_FAILED',
    );
  });

  it('rejects a Web Scene clip on the template bake lane and honours a scripted queue', async () => {
    const { project, templateClip, webSceneClip } = bakeProject();
    const frameCount = durationInFramesFromMicros(templateClip.durationMicros, project.timebase.fps.numerator, project.timebase.fps.denominator);
    const svgFrames = Array.from({ length: frameCount }, () => '<svg/>');
    const native = nativeDouble({
      open: { ...project, schemaVersion: '1.3.0' },
      templateBake: { queue: [{ fail: { code: 'TEMPLATE_RASTER_FAILED', message: 'first bake fails' } }] },
    });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids() });
    await bridge.connect();
    const revision = native.project()!.revision;

    await assert.rejects(
      () => bridge.motionTemplateBake({ clipId: webSceneClip.id, canvasId: CANVAS_169, expectedRevision: revision, svgFrames }),
      (e: { code: string }) => e.code === 'WEB_SCENE_REQUIRES_RENDER',
    );
    await assert.rejects(
      () => bridge.motionTemplateBake({ clipId: templateClip.id, canvasId: CANVAS_169, expectedRevision: revision, svgFrames }),
      (e: { code: string; message: string }) => e.code === 'TEMPLATE_RASTER_FAILED' && e.message === 'first bake fails',
    );
    const ok = await bridge.motionTemplateBake({ clipId: templateClip.id, canvasId: CANVAS_169, expectedRevision: revision, svgFrames });
    assert.equal(ok.frameCount, frameCount, 'after the scripted failure the default MgCache receipt answers');

    const bakeCalls = native.calls.filter((c) => c.command === 'motion_template_bake');
    for (const call of bakeCalls) {
      assert.deepEqual(Object.keys(call.envelope), ['expectedSessionId']);
      assert.equal(call.envelope.expectedSessionId, native.sessionId());
    }
  });

  it('rejects an unknown input field on the bake lane', async () => {
    const { project, templateClip } = bakeProject();
    const native = nativeDouble({ open: { ...project, schemaVersion: '1.3.0' } });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids() });
    await bridge.connect();
    await assert.rejects(
      () =>
        native.invoke('motion_template_bake', {
          input: { clipId: templateClip.id, canvasId: CANVAS_169, expectedRevision: native.project()!.revision, svgFrames: ['<svg/>'], extra: true },
          expectedSessionId: native.sessionId(),
        }),
      (e: { code: string; message: string }) => e.code === 'VALIDATION_FAILED' && e.message.includes('unknown field'),
    );
  });
});

describe('P1-05 · per-canvas prepare through the real bridge', () => {
  it('binds the Web Scene clip and every template clip on both canvases at one revision', async () => {
    const { project, templateClip, webSceneClip } = bakeProject();
    const native = nativeDouble({ open: { ...project, schemaVersion: '1.3.0' } });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids() });
    await bridge.connect();
    const current = native.project()!;
    const bounds: NativeMgBound[] = [];
    const io = {
      renderWebScene: bridge.motionWebsceneRender.bind(bridge),
      ingestWebScene: bridge.mediaCacheIngestV13.bind(bridge),
      templateBake: bridge.motionTemplateBake.bind(bridge),
      notifyBound: (bound: NativeMgBound) => bounds.push(bound),
    };
    for (const canvasId of [CANVAS_169, CANVAS_916]) {
      const outcome = await prepareCanvasAll(
        { project: current, canvasId, expectedRevision: current.revision, webSceneClipId: webSceneClip.id, templateClipIds: [templateClip.id] },
        io,
      );
      assert.equal(outcome.phase, 'ready', JSON.stringify(outcome));
      assert.equal(outcome.webSceneBound, true);
      assert.equal(outcome.templateCount, 1);
      assert.ok(outcome.admissionId, 'the Web Scene admission id came back');
    }
    assert.deepEqual(
      bounds.map((b) => `${b.canvasId}:${b.source}:${b.clipId}:${b.revision}`),
      [
        `${CANVAS_169}:webscene:${WEB_SCENE_CLIP_ID}:${current.revision}`,
        `${CANVAS_169}:template:${templateClip.id}:${current.revision}`,
        `${CANVAS_916}:webscene:${WEB_SCENE_CLIP_ID}:${current.revision}`,
        `${CANVAS_916}:template:${templateClip.id}:${current.revision}`,
      ],
    );
    const calls = native.calls.map((c) => c.command);
    assert.equal(calls.filter((name) => name === 'motion_webscene_render').length, 2);
    assert.equal(calls.filter((name) => name === 'media_cache_ingest_v13').length, 2);
    assert.equal(calls.filter((name) => name === 'motion_template_bake').length, 2);
  });
});
