/**
 * M4 Sprint 2A · Web Scene UI lane (v1.3).
 *
 * SSR proofs (no click simulated): the Inspector mounts the Overrides panel and
 * the Hybrid director panel, the Web Scene preview shows the sandboxed iframe
 * or the explicit native-admission placeholder, the Program preview never sends
 * a web-scene clip through the template registry, and both QC panels report
 * `blocked` instead of a fabricated pass.
 *
 * Pure proofs: `buildOverrideCommand` shape/validation, the sandboxed `srcDoc`
 * CSP + escaped context, the v1.3 bridge envelopes and the `evidenceDomain`
 * surface switch of `perception.runs.analyze`.
 */
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import type { CommandBody, EditorCommand, MgClip, MgOverride, Project } from '@next-nle/contracts';
import { MockBridge } from '../src/bridge/mock-bridge';
import { TauriNativeBridge, type Invoke } from '../src/bridge/tauri-bridge';
import { InspectorPanel } from '../src/inspector/InspectorPanel';
import { createPerceptionClient } from '../src/perception/native-perception';
import { PreviewPanel } from '../src/preview/PreviewPanel';
import { renderPreviewSvg } from '../src/preview/MotionFrame';
import { DirectorQcPanel } from '../src/qc/DirectorQcPanel';
import { NativeQc } from '../src/qc/NativeQc';
import { runDirectorAudit, WebSceneAuditBlocked } from '../src/qc/audit';
import { app, playhead } from '../src/state/store';
import { OverridesPanel, buildOverrideCommand, OverrideValidationError, removeOverride, upsertOverride, validateOverride } from '../src/webscene/OverridesPanel';
import { WebScenePreview } from '../src/webscene/WebScenePreview';
import { WEB_SCENE_CSP, isWebSceneClip, webSceneCtx, webSceneSrcDoc } from '../src/webscene/model';
import { buildDemoProject } from '../src/mock/demo-project';
import { ids, nativeDouble } from './helpers/native-double';

const WEB_SCENE_CLIP = '99999999-9999-4999-8999-999999999901';
const WEB_SCENE_TRACK = '99999999-9999-4999-8999-999999999902';
const CANVAS_169 = '22222222-2222-4222-8222-222222222222';
const CANVAS_916 = '22222222-2222-4222-8222-222222222223';

/** A complete `motion.webscene.render` receipt: every v1.3 evidence member is present. */
function fullRenderReceipt(): Record<string, unknown> {
  const scene = { path: 'scenes/intro.html', sha256: `sha256:${'b'.repeat(64)}` };
  const frameHashes = [`sha256:${'e'.repeat(64)}`];
  return {
    clipId: WEB_SCENE_CLIP,
    canvasId: CANVAS_169,
    revision: 5,
    scene,
    contextHash: `sha256:${'c'.repeat(64)}`,
    overridesHash: `sha256:${'d'.repeat(64)}`,
    admissionId: 'admission-1',
    locator: '.motion/webscene/a.rgba',
    sourceHash: `sha256:${'a'.repeat(64)}`,
    frameCount: 1,
    frameHashes,
    key: {
      shotId: 'web-scene',
      sourceHash: `sha256:${'a'.repeat(64)}`,
      props: { palette: 'ink' },
      viewport: { id: CANVAS_169, aspectRatio: '16:9', width: 1920, height: 1080, safeArea: { top: 0.05, right: 0.05, bottom: 0.05, left: 0.05 } },
      seed: 7,
      handoffIn: {},
      handoffOut: {},
      codec: 'preferred',
      fps: { numerator: 30000, denominator: 1001 },
      webScene: { path: scene.path, sha256: scene.sha256, contextHash: `sha256:${'c'.repeat(64)}`, overridesHash: `sha256:${'d'.repeat(64)}` },
    },
    admission: {
      status: 'pass',
      algorithm: 'web-scene-admission-v1',
      sampledTimesMicros: ['0'],
      orderA: [0],
      orderB: [0],
      samples: [{ timeMicros: '0', frameIndex: 0, sha256A: frameHashes[0], sha256B: frameHashes[0], equal: true }],
      forbiddenApis: [],
      blockedRequests: [],
      consoleErrors: [],
      fontErrors: [],
      textOverflows: [],
    },
  };
}

const SCENE_OVERRIDE: MgOverride = { target: 'scene', key: 'headline', property: 'text', value: 'Hello' };
const TEMPLATE_OVERRIDE: MgOverride = { target: 'template', key: 'title', property: 'value', value: 'Hybrid' };

function webSceneClip(overrides?: MgOverride[]): MgClip {
  return {
    type: 'mg',
    id: WEB_SCENE_CLIP,
    name: 'Web Scene · Intro',
    startMicros: '0',
    durationMicros: '3600000',
    shotId: 'web-scene',
    seed: 7,
    props: { palette: 'ink' },
    handoff: {},
    depthLayer: 'behind_subject',
    webScene: { path: 'scenes/intro.html' },
    ...(overrides === undefined ? {} : { overrides }),
  };
}

function webSceneProject(overrides?: MgOverride[]): { project: Project; clip: MgClip } {
  const project = structuredClone(buildDemoProject());
  const clip = webSceneClip(overrides);
  project.tracks = [
    ...project.tracks,
    { id: WEB_SCENE_TRACK, kind: 'mg', name: 'Web Scene', muted: false, locked: false, clips: [clip] } as unknown as Project['tracks'][number],
  ];
  return { project, clip };
}

const reset = (project: Project, selection: string | null = null, native = false) => {
  playhead.set({ micros: 0, playing: false });
  app.set((s) => ({ ...s, project, native, aspect: '16:9', variantId: null, selection, drafts: {}, qcHighlight: null, pendingCommands: 0 }));
};

describe('Web Scene · SSR mounting', () => {
  it('mounts the Overrides panel and the Hybrid director panel inside the real Inspector', () => {
    const { project, clip } = webSceneProject([SCENE_OVERRIDE]);
    reset(project, clip.id);
    const html = renderToStaticMarkup(React.createElement(InspectorPanel));
    assert.match(html, /data-overrides-panel/);
    assert.match(html, /data-override-row/);
    assert.ok(html.includes('headline'), 'the committed override is listed');
    assert.match(html, /data-hybrid-director/);
    assert.ok(html.includes('一键虚实编导'));
    assert.ok(html.includes('data-hybrid-anchor="canvas169"'));
    assert.ok(html.includes('data-hybrid-anchor="canvas916"'));
  });

  it('renders the Overrides panel standalone with the form controls', () => {
    const { project, clip } = webSceneProject([TEMPLATE_OVERRIDE]);
    const html = renderToStaticMarkup(React.createElement(OverridesPanel, { project, clip }));
    assert.match(html, /data-overrides-panel/);
    assert.match(html, /data-override-count="1"/);
    assert.ok(html.includes('添加/更新 override'));
    assert.ok(html.includes('override key'));
    assert.ok(html.includes('override property'));
    assert.ok(html.includes('override value'));
  });

  it('Web Scene preview shows the native-admission placeholder without scene bytes', () => {
    const { project, clip } = webSceneProject();
    const html = renderToStaticMarkup(React.createElement(WebScenePreview, { clip, project, frameMicros: '0' }));
    assert.match(html, /data-webscene-preview="pending"/);
    assert.ok(html.includes('Web Scene 需原生准入渲染（motion.webscene.render）'));
    assert.ok(!html.includes('<iframe'), 'no iframe without scene bytes');
  });

  it('Web Scene preview sandboxes the document with allow-scripts only and a strict CSP', () => {
    const { project, clip } = webSceneProject();
    const sceneHtml = '<html><head><title>scene</title></head><body><div data-nle-id="headline"></div></body></html>';
    const html = renderToStaticMarkup(React.createElement(WebScenePreview, { clip, project, frameMicros: '0', sceneHtml }));
    assert.match(html, /<iframe/);
    assert.match(html, /data-webscene-preview="sandbox"/);
    assert.match(html, /title="Web Scene Preview"/);
    assert.match(html, /sandbox="allow-scripts"/);
    assert.ok(!html.includes('allow-same-origin'), 'the sandbox never grants same-origin access');
    assert.ok(html.includes('Content-Security-Policy'));
    assert.ok(html.includes('default-src'));
    assert.ok(html.includes('connect-src'));
  });

  it('a non-web-scene clip renders nothing through the Web Scene preview', () => {
    const { project, clip } = webSceneProject();
    const { webScene, ...rest } = clip;
    void webScene;
    const plain: MgClip = { ...rest, shotId: 'hero-kinetic-title' };
    assert.equal(isWebSceneClip(plain), false);
    assert.equal(renderToStaticMarkup(React.createElement(WebScenePreview, { clip: plain, project, frameMicros: '0' })), '');
  });

  it('the Program preview renders the placeholder for a web-scene clip instead of calling the template registry', () => {
    const { project, clip } = webSceneProject();
    reset(project, clip.id);
    const html = renderToStaticMarkup(React.createElement(PreviewPanel));
    assert.match(html, /data-webscene-preview="pending"/);
    assert.ok(!html.includes('data-error="true"'), 'no template render error is produced for the web-scene clip');
  });

  it('the template render entry refuses a web-scene shot instead of throwing unknown shot', () => {
    const result = renderPreviewSvg({ shotId: 'web-scene' } as unknown as Parameters<typeof renderPreviewSvg>[0]);
    assert.equal(result.svg, null);
    assert.match(result.error ?? '', /WEB_SCENE_REQUIRES_NATIVE_ADMISSION/);
  });

  it('Director QC blocks a web-scene clip and Native QC renders the native lane instead of the template block', () => {
    const { project, clip } = webSceneProject();
    assert.throws(
      () => runDirectorAudit(project, clip, '16:9'),
      (e: unknown) => e instanceof WebSceneAuditBlocked && (e as Error).message.includes('Web Scene 需原生准入与渲染证据（不能走模板 QC）'),
    );
    reset(project, clip.id);
    const director = renderToStaticMarkup(React.createElement(DirectorQcPanel, { project, clip }));
    assert.match(director, /data-qc-status="blocked"/);
    assert.ok(director.includes('Web Scene 需原生准入与渲染证据（不能走模板 QC）'));
    assert.ok(!director.includes('通过'));
    // Sprint 2B P1-05: the Web Scene clip is audited through the native pinned
    // lane like every other MG clip (unbound/stale fails closed with a native
    // error); it is never reported as a template-QC block.
    const native = renderToStaticMarkup(React.createElement(NativeQc, { project, clip }));
    assert.match(native, /data-qc-mode="native"/);
    assert.match(native, /data-qc-status="blocked"/);
    assert.ok(native.includes('原生质检'));
    assert.ok(!native.includes('Web Scene 需原生准入与渲染证据（不能走模板 QC）'));
    assert.ok(!native.includes('通过'));
  });
});

describe('Web Scene · sandboxed srcDoc', () => {
  it('injects the CSP meta, the context and the nleScene.frame driver', () => {
    const { project, clip } = webSceneProject([SCENE_OVERRIDE]);
    const ctx = webSceneCtx(project, clip, '1500000');
    assert.equal(ctx.localMicros, '1500000');
    assert.equal(ctx.timeSeconds, 1.5);
    const doc = webSceneSrcDoc('<html><head><title>scene</title></head><body></body></html>', ctx);
    assert.ok(doc.includes(`content="${WEB_SCENE_CSP}"`), 'CSP meta carries the exact policy');
    assert.ok(doc.includes("default-src 'none'"));
    assert.ok(doc.includes("connect-src 'none'"));
    assert.ok(doc.includes('window.__NLE_WS_CTX__'));
    assert.ok(doc.includes('window.nleScene.frame'));
    assert.ok(doc.indexOf('Content-Security-Policy') < doc.indexOf('window.__NLE_WS_CTX__'), 'CSP precedes the injected script');
  });

  it('escapes `<` in the injected JSON so a value can never close the script tag', () => {
    const { project, clip } = webSceneProject();
    const ctx = webSceneCtx(project, clip, '0');
    const hostile: MgOverride = { target: 'scene', key: 'x', property: 'text', value: '</script><script>alert(1)</script>' };
    const doc = webSceneSrcDoc('<html><head></head><body></body></html>', { ...ctx, overrides: [hostile] });
    assert.ok(!doc.includes('</script><script>alert(1)'));
    assert.ok(doc.includes('\\u003c/script'), 'the angle brackets are JSON-escaped');
  });
});

describe('Web Scene · override command', () => {
  it('builds one timeline.update_clip command replacing /overrides', () => {
    const { project, clip } = webSceneProject([SCENE_OVERRIDE]);
    const next: MgOverride[] = [SCENE_OVERRIDE, TEMPLATE_OVERRIDE];
    const command = buildOverrideCommand(project, clip, next, 'aaaaaaaa-0000-4000-8000-000000000001');
    assert.equal(command.commandId, 'aaaaaaaa-0000-4000-8000-000000000001');
    assert.equal(command.expectedRevision, project.revision);
    assert.equal(command.body.type, 'timeline.update_clip');
    const body = command.body as Extract<CommandBody, { type: 'timeline.update_clip' }>;
    assert.equal(body.clipId, clip.id);
    assert.deepEqual(body.patch, { op: 'replace', path: '/overrides', value: next });
  });

  it('uses add for a clip without an overrides member and allows the empty array on delete', () => {
    const { project, clip } = webSceneProject();
    const added = buildOverrideCommand(project, clip, [SCENE_OVERRIDE], 'aaaaaaaa-0000-4000-8000-000000000002');
    const addBody = added.body as Extract<CommandBody, { type: 'timeline.update_clip' }>;
    assert.equal(addBody.patch.op, 'add');
    assert.equal(addBody.patch.path, '/overrides');
    const removed = buildOverrideCommand(project, webSceneClip([SCENE_OVERRIDE]), [], 'aaaaaaaa-0000-4000-8000-000000000003');
    const removeBody = removed.body as Extract<CommandBody, { type: 'timeline.update_clip' }>;
    assert.equal(removeBody.patch.op, 'replace');
    assert.deepEqual(removeBody.patch.value, []);
  });

  it('rejects structural keys, scene overrides without webScene and out-of-range values', () => {
    const { project, clip } = webSceneProject();
    const plain = webSceneClip();
    delete plain.webScene;
    for (const key of ['depthLayer', 'tracking', 'adaptive']) {
      assert.throws(
        () => buildOverrideCommand(project, clip, [{ target: 'template', key, property: 'value', value: 1 }]),
        (e: unknown) => e instanceof OverrideValidationError && (e as Error).message.includes(key),
        `template key ${key} must be rejected`,
      );
    }
    assert.throws(() => buildOverrideCommand(project, plain, [SCENE_OVERRIDE]), /clip\.webScene/);
    assert.throws(() => buildOverrideCommand(project, clip, [{ target: 'template', key: 'title', property: 'text', value: 'x' }]), /property 必须为 value/);
    assert.throws(() => buildOverrideCommand(project, clip, [{ target: 'template', key: '   ', property: 'value', value: 'x' }]), /key 不能为空/);
    assert.throws(() => buildOverrideCommand(project, clip, [{ target: 'template', key: 'k'.repeat(129), property: 'value', value: 'x' }]), /128/);
    assert.throws(() => buildOverrideCommand(project, clip, [SCENE_OVERRIDE, SCENE_OVERRIDE]), /重复/);
    assert.throws(() => buildOverrideCommand(project, clip, [{ target: 'scene', key: 'x', property: 'opacity', value: 2 }]), /opacity/);
    assert.throws(() => buildOverrideCommand(project, clip, [{ target: 'scene', key: 'x', property: 'visible', value: 'yes' as unknown as boolean }]), /boolean/);
    assert.throws(() => buildOverrideCommand(project, clip, [{ target: 'scene', key: 'x', property: 'color', value: 'url(javascript:alert(1))' }]), /color/);
    assert.equal(validateOverride(clip, { target: 'scene', key: 'x', property: 'opacity', value: 0.5 }), null);
  });

  it('upserts by (target,key,property) and removes by the same structural key', () => {
    const initial: MgOverride[] = [SCENE_OVERRIDE];
    const updated = upsertOverride(initial, { ...SCENE_OVERRIDE, value: 'Updated' });
    assert.equal(updated.length, 1);
    assert.equal(updated[0]!.value, 'Updated');
    assert.equal(initial[0]!.value, 'Hello', 'the input array is never mutated');
    const appended = upsertOverride(initial, TEMPLATE_OVERRIDE);
    assert.equal(appended.length, 2);
    assert.deepEqual(removeOverride(appended, 'scene', 'headline', 'text'), [TEMPLATE_OVERRIDE]);
  });
});

function nativeBridgeStub(overrides: { render?: unknown; compile?: unknown; fail?: { code: string; message: string } } = {}) {
  const { project } = webSceneProject();
  const base = { ...project, revision: 5, schemaVersion: '1.3.0' };
  const calls: Array<{ command: string; args: Record<string, unknown> }> = [];
  const invoke: Invoke = async (command, args) => {
    calls.push({ command, args: structuredClone(args) as Record<string, unknown> });
    if (overrides.fail && command !== 'get_snapshot') return Promise.reject({ ...overrides.fail, data: {}, retryable: false });
    switch (command) {
      case 'get_snapshot':
        return { project: base, revision: 5, projectId: base.id, projectRoot: '/Users/test/Movies/launch', ...(args.input.includeSessionId === true ? { sessionId: 'session-1' } : {}) };
      case 'dispatch_v13':
        return { commandResult: { event: { commandId: 'x', revision: 5, commandType: 'timeline.update_clip' }, revision: 5 }, revisionEventEmitted: true };
      case 'motion_webscene_render':
        return overrides.render ?? fullRenderReceipt();
      case 'media_cache_ingest_v13':
        return { clipId: WEB_SCENE_CLIP, cached: true };
      case 'motion_composite_compile':
        return overrides.compile ?? {
          command: { commandId: 'aaaaaaaa-0000-4000-8000-000000000009', expectedRevision: 5, body: { type: 'timeline.update_clip', clipId: WEB_SCENE_CLIP, patch: { op: 'replace', path: '/name', value: 'x' } } },
          revision: 5,
          executed: false,
        };
      default:
        return Promise.reject(`command ${command} not found`);
    }
  };
  const listen = async () => () => {};
  const bridge = new TauriNativeBridge({ invoke, listen, newId: ids() });
  return { bridge, calls };
}

describe('v1.3 bridge surface', () => {
  it('dispatchV13 sends dispatch_v13 with expectedSessionId and contractVersion 1.3.0', async () => {
    const { bridge, calls } = nativeBridgeStub();
    await bridge.connect();
    const command: EditorCommand = {
      commandId: 'aaaaaaaa-0000-4000-8000-000000000010',
      expectedRevision: 5,
      body: { type: 'timeline.update_clip', clipId: WEB_SCENE_CLIP, patch: { op: 'replace', path: '/overrides', value: [SCENE_OVERRIDE] } },
    };
    const result = await bridge.dispatchV13(command);
    assert.equal(result.ok, true);
    const dispatchCall = calls.find((c) => c.command === 'dispatch_v13');
    assert.ok(dispatchCall, 'dispatch_v13 was invoked');
    assert.equal(dispatchCall!.args.expectedSessionId, 'session-1');
    assert.equal(dispatchCall!.args.contractVersion, '1.3.0');
    assert.deepEqual(dispatchCall!.args.input, { command });
    assert.equal(result.ok && result.revision, 5);
  });

  it('motionWebsceneRender / mediaCacheIngestV13 / motionCompositeCompile use their strict envelopes', async () => {
    const { bridge, calls } = nativeBridgeStub();
    await bridge.connect();
    const rendered = await bridge.motionWebsceneRender({ clipId: WEB_SCENE_CLIP, canvasId: CANVAS_169, expectedRevision: 5 });
    assert.equal(rendered.admissionId, 'admission-1');
    const renderCall = calls.find((c) => c.command === 'motion_webscene_render');
    assert.ok(renderCall);
    assert.deepEqual(renderCall!.args, { input: { clipId: WEB_SCENE_CLIP, canvasId: CANVAS_169, expectedRevision: 5 }, expectedSessionId: 'session-1' });
    assert.ok(!('contractVersion' in renderCall!.args), 'the v1.3 wrappers carry no contractVersion key');

    const receipt = await bridge.mediaCacheIngestV13({ clipId: WEB_SCENE_CLIP, key: rendered.key, locator: rendered.locator, expectedRevision: 5, admissionId: rendered.admissionId });
    assert.deepEqual(receipt, { clipId: WEB_SCENE_CLIP, cached: true });
    const ingestCall = calls.find((c) => c.command === 'media_cache_ingest_v13');
    assert.deepEqual(ingestCall!.args, {
      input: { clipId: WEB_SCENE_CLIP, key: rendered.key, locator: '.motion/webscene/a.rgba', expectedRevision: 5, admissionId: 'admission-1' },
      expectedSessionId: 'session-1',
    });

    const compiled = await bridge.motionCompositeCompile({ commandId: 'aaaaaaaa-0000-4000-8000-000000000009', expectedRevision: 5, recipe: { type: 'hybrid_aroll_package' } });
    assert.equal(compiled.commandId, 'aaaaaaaa-0000-4000-8000-000000000009');
    assert.equal(compiled.body.type, 'timeline.update_clip');
    const compileCall = calls.find((c) => c.command === 'motion_composite_compile');
    assert.deepEqual(compileCall!.args, {
      input: { commandId: 'aaaaaaaa-0000-4000-8000-000000000009', expectedRevision: 5, recipe: { type: 'hybrid_aroll_package' } },
      expectedSessionId: 'session-1',
    });
  });

  it('keeps the native rejection code on the v1.3 wrappers instead of reporting success', async () => {
    const { bridge } = nativeBridgeStub({ fail: { code: 'WEB_SCENE_ADMISSION_REQUIRED', message: 'admission required' } });
    await bridge.connect();
    await assert.rejects(
      () => bridge.motionWebsceneRender({ clipId: WEB_SCENE_CLIP, canvasId: CANVAS_169, expectedRevision: 5 }),
      (e: { code: string; message: string }) => e.code === 'WEB_SCENE_ADMISSION_REQUIRED' && e.message === 'admission required',
    );
  });

  it('mock bridge delegates dispatchV13 and reports UNSUPPORTED for native-only v1.3 services', async () => {
    const { project, clip } = webSceneProject([SCENE_OVERRIDE]);
    const mock = new MockBridge(project);
    await assert.rejects(() => mock.motionWebsceneRender(), (e: { code: string }) => e.code === 'UNSUPPORTED');
    await assert.rejects(() => mock.mediaCacheIngestV13(), (e: { code: string }) => e.code === 'UNSUPPORTED');
    await assert.rejects(() => mock.motionCompositeCompile(), (e: { code: string }) => e.code === 'UNSUPPORTED');
    await assert.rejects(() => mock.motionTemplateBake({ clipId: 'clip', canvasId: CANVAS_169, expectedRevision: 1, svgFrames: ['<svg/>'] }), (e: { code: string }) => e.code === 'UNSUPPORTED');
    const applied = await mock.dispatchV13({
      commandId: 'aaaaaaaa-0000-4000-8000-000000000011',
      expectedRevision: project.revision,
      body: { type: 'timeline.update_clip', clipId: clip.id, patch: { op: 'replace', path: '/overrides', value: [] } },
    });
    assert.equal(applied.ok, true);
    assert.equal(applied.ok && applied.revision, project.revision + 1);
  });

  it('routes the new commands through the strict native double', async () => {
    const { project } = webSceneProject();
    const native = nativeDouble({ open: { ...project, schemaVersion: '1.3.0' } });
    const bridge = new TauriNativeBridge({ invoke: native.invoke, listen: native.listen, newId: ids() });
    await bridge.connect();
    const revision = native.project()!.revision;

    const rendered = await bridge.motionWebsceneRender({ clipId: WEB_SCENE_CLIP, canvasId: CANVAS_169, expectedRevision: revision });
    assert.equal(rendered.clipId, WEB_SCENE_CLIP);
    assert.equal(rendered.canvasId, CANVAS_169);
    const ingest = await bridge.mediaCacheIngestV13({ clipId: WEB_SCENE_CLIP, key: rendered.key, locator: rendered.locator, expectedRevision: revision, admissionId: rendered.admissionId });
    assert.equal((ingest as { frameCount?: number }).frameCount, rendered.frameCount, 'the native lane answers with a complete MgCache receipt');

    const compiled = await bridge.motionCompositeCompile({ commandId: 'aaaaaaaa-0000-4000-8000-000000000012', expectedRevision: revision, recipe: { type: 'hybrid_aroll_package' } });
    assert.equal(compiled.commandId, 'aaaaaaaa-0000-4000-8000-000000000012');
    const submitted = await bridge.dispatchV13(compiled);
    assert.equal(submitted.ok, true, JSON.stringify(submitted));
    assert.equal(submitted.ok && submitted.revision, revision + 1);
    const calls = native.calls.map((c) => c.command);
    for (const name of ['motion_webscene_render', 'media_cache_ingest_v13', 'motion_composite_compile', 'dispatch_v13']) assert.ok(calls.includes(name), `${name} was routed`);
  });
});

describe('perception.runs.analyze · evidenceDomain surface', () => {
  const PROJECT_ID = '11111111-1111-4111-8111-111111111114';
  const RUN_ID = '44444444-4444-4444-8444-444444444444';

  function perceptionStub() {
    const calls: Array<{ command: string; args: Record<string, unknown> }> = [];
    const invoke: Invoke = async (command, args) => {
      calls.push({ command, args: structuredClone(args) as Record<string, unknown> });
      const input = args.input as Record<string, unknown>;
      return {
        run: {
          id: RUN_ID,
          projectId: PROJECT_ID,
          backend: 'apple-vision',
          algorithmId: 'vision-subject',
          algorithmVersion: '1',
          backendFingerprint: `sha256:${'a'.repeat(64)}`,
          inputFingerprint: `sha256:${'b'.repeat(64)}`,
          sourceRevision: input.expectedRevision,
          canvasId: input.canvasId,
          analysisMicros: input.analysisMicros,
          selection: input.selection,
          observations: [],
          ...(input.evidenceDomain === undefined ? {} : { evidenceDomain: input.evidenceDomain }),
        },
        runHandle: 'handle-1',
      };
    };
    const client = createPerceptionClient({ invoke, sessionId: () => 'session-1', projectId: () => PROJECT_ID });
    return { client, calls };
  }

  it('keeps the frozen 1.2.0 envelope when no evidenceDomain is given', async () => {
    const { client, calls } = perceptionStub();
    await client.analyzeRun({ expectedRevision: 1, analysisMicros: '0', canvasId: CANVAS_169, selection: { kind: 'base' } });
    assert.equal(calls.length, 1);
    assert.equal(calls[0]!.command, 'perception_runs_analyze');
    assert.equal(calls[0]!.args.contractVersion, '1.2.0');
    assert.ok(!('evidenceDomain' in (calls[0]!.args.input as Record<string, unknown>)));
  });

  it('selects contractVersion 1.3.0 and forwards evidenceDomain when provided', async () => {
    const { client, calls } = perceptionStub();
    await client.analyzeRun({ expectedRevision: 1, analysisMicros: '0', canvasId: CANVAS_916, selection: { kind: 'base' }, evidenceDomain: 'plate' });
    assert.equal(calls[0]!.args.contractVersion, '1.3.0');
    assert.equal((calls[0]!.args.input as Record<string, unknown>).evidenceDomain, 'plate');
  });
});
