/**
 * M4 Sprint 2B · P1-07 effective props + P2-03 receipt typing (frontend lane F1).
 *
 * P1-07: template `overrides` are consumed as *effective props* by the preview
 * request (`mgRequest` → motion-engine `resolveTemplateEffectiveProps`), the
 * raw `clip.props` is never rewritten, a clip without overrides keeps its exact
 * previous request bytes, scene overrides never touch template props, and the
 * native ingest key forwards `overrides` beside the untouched raw `props`.
 *
 * P2-03: `WebSceneRenderReceipt` *is* the contracts rpc-mcp
 * `WebSceneRenderResult` (proved by a type-level equality assertion) and the
 * bridge rejects every incomplete / self-contradictory receipt as
 * `VALIDATION_FAILED` instead of reporting a claimed success.
 */
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, it } from 'node:test';
import type { MgClip, MgOverride, Project, WebSceneRenderResult as ContractWebSceneRenderResult } from '@next-nle/contracts';
import { WebSceneError, type RenderRequest } from '@next-nle/motion-engine';
import { getLibraryShot } from '@next-nle/shot-library';
import { mgRequest, templateEffectiveProps } from '../src/preview/composition';
import { checkKey, mgKeyPrefill } from '../src/inspector/NativeMgIngest';
import { checkWebSceneReceipt, type WebSceneRenderReceipt } from '../src/bridge/types';
import { TauriNativeBridge, type Invoke } from '../src/bridge/tauri-bridge';
import { buildDemoProject } from '../src/mock/demo-project';
import { ids } from './helpers/native-double';

const CANVAS_169 = '22222222-2222-4222-8222-222222222222';
const WEB_SCENE_CLIP = '99999999-9999-4999-8999-999999999901';

type Expect<T extends true> = T;
type Equal<A, B> = (<T>() => T extends A ? 1 : 2) extends <T>() => T extends B ? 1 : 2 ? true : false;
/** Compile-time proof that the bridge receipt type is the contracts generated type. */
type ReceiptIsContractType = Expect<Equal<WebSceneRenderReceipt, ContractWebSceneRenderResult>>;
const receiptIsContractType: ReceiptIsContractType = true;
void receiptIsContractType;

function fixture(name: string): unknown {
  const path = fileURLToPath(new URL(`../../../packages/contracts/fixtures/${name}`, import.meta.url));
  return JSON.parse(readFileSync(path, 'utf8'));
}

/** The demo project's hero title clip (its props come from the shot samples, so they satisfy the schema). */
function templateClip(): { project: Project; clip: MgClip } {
  const project = buildDemoProject();
  const clip = project.tracks.flatMap((t) => t.clips).find((c) => c.type === 'mg' && c.shotId === 'hero-kinetic-title');
  assert.ok(clip && clip.type === 'mg', 'demo project must hold a hero-kinetic-title MG clip');
  return { project, clip };
}

const TEMPLATE_TITLE: MgOverride = { target: 'template', key: 'title', property: 'value', value: 'Effective title' };
const TEMPLATE_SUBTITLE: MgOverride = { target: 'template', key: 'subtitle', property: 'value', value: 'Effective subtitle' };
const SCENE_TEXT: MgOverride = { target: 'scene', key: 'headline', property: 'text', value: 'Hello' };

describe('P1-07 · mgRequest consumes effective template props', () => {
  it('applies a template override on top of the clip props without mutating the clip', () => {
    const { project, clip } = templateClip();
    const rawTitle = clip.props.title;
    const withOverride: MgClip = { ...clip, overrides: [TEMPLATE_TITLE] };
    const before = structuredClone(withOverride);

    const request = mgRequest(project, withOverride, Number(clip.startMicros), '16:9');
    assert.equal(request.props.title, 'Effective title');
    assert.deepEqual(withOverride, before, 'the clip (raw props) must not be mutated');
    assert.equal(clip.props.title, rawTitle);
    assert.notEqual(clip.props.title, 'Effective title');
  });

  it('keeps the exact legacy request bytes for a clip without overrides', () => {
    const { project, clip } = templateClip();
    const fps = project.timebase.fps;
    const legacy: RenderRequest = {
      shotId: clip.shotId,
      frame: 0,
      fpsNumerator: fps.numerator,
      fpsDenominator: fps.denominator,
      durationInFrames: Math.max(1, Math.round((Number(clip.durationMicros) * fps.numerator) / (1_000_000 * fps.denominator))),
      props: { ...clip.props },
      viewport: { width: 1920, height: 1080, orientation: '16:9', safeArea: project.canvases[0]!.safeArea },
      seed: clip.seed,
      handoff: clip.handoff as RenderRequest['handoff'],
    };
    const request = mgRequest(project, clip, Number(clip.startMicros), '16:9');
    assert.deepEqual(request.props, legacy.props, 'no overrides → props are the raw clip props');
    assert.equal(JSON.stringify(request), JSON.stringify(legacy), 'no overrides → byte-identical request');
    // An empty overrides array is the same as none at all (and is never validated).
    const empty: MgClip = { ...clip, overrides: [] };
    assert.equal(JSON.stringify(mgRequest(project, empty, Number(clip.startMicros), '16:9')), JSON.stringify(legacy));
  });

  it('ignores scene overrides and never touches template props', () => {
    const { project, clip } = templateClip();
    const withScene: MgClip = { ...clip, overrides: [SCENE_TEXT] };
    const request = mgRequest(project, withScene, Number(clip.startMicros), '16:9');
    assert.deepEqual(request.props, { ...clip.props });
    const mixed: MgClip = { ...clip, overrides: [SCENE_TEXT, TEMPLATE_TITLE] };
    assert.equal(mgRequest(project, mixed, Number(clip.startMicros), '16:9').props.title, 'Effective title');
  });

  it('treats drafts as the base that overrides are applied on top of', () => {
    const { project, clip } = templateClip();
    const withOverride: MgClip = { ...clip, overrides: [TEMPLATE_TITLE] };
    const drafted = mgRequest(project, withOverride, Number(clip.startMicros), '16:9', { subtitle: 'Draft subtitle' });
    assert.equal(drafted.props.title, 'Effective title');
    assert.equal(drafted.props.subtitle, 'Draft subtitle');
    // Without overrides the drafts stay the only change (legacy behaviour).
    const plain = mgRequest(project, clip, Number(clip.startMicros), '16:9', { subtitle: 'Draft subtitle' });
    assert.equal(plain.props.subtitle, 'Draft subtitle');
    assert.equal(plain.props.title, clip.props.title);
  });

  it('is deterministic for the same clip + overrides', () => {
    const { project, clip } = templateClip();
    const withOverrides: MgClip = { ...clip, overrides: [TEMPLATE_TITLE, TEMPLATE_SUBTITLE] };
    const first = mgRequest(project, withOverrides, Number(clip.startMicros), '16:9');
    const second = mgRequest(project, structuredClone(withOverrides), Number(clip.startMicros), '16:9');
    assert.equal(JSON.stringify(first), JSON.stringify(second));
    assert.equal(first.props.title, 'Effective title');
    assert.equal(first.props.subtitle, 'Effective subtitle');
  });

  it('leaves a Web Scene clip on its raw props (scene overrides belong to the backend)', () => {
    const project = buildDemoProject();
    const clip: MgClip = {
      type: 'mg',
      id: WEB_SCENE_CLIP,
      name: 'Web Scene · Intro',
      startMicros: '0',
      durationMicros: '3600000',
      shotId: 'web-scene',
      seed: 7,
      props: { headline: 'Raw' },
      handoff: {},
      webScene: { path: 'scenes/intro.html' },
      overrides: [SCENE_TEXT, TEMPLATE_TITLE],
    };
    const request = mgRequest(project, clip, 0, '16:9');
    assert.deepEqual(request.props, { headline: 'Raw' });
  });

  it('fails strict for an invalid template override, but the preview request falls back to raw props', () => {
    const { project, clip } = templateClip();
    const structural: MgClip = { ...clip, overrides: [{ target: 'template', key: 'depthLayer', property: 'value', value: 'behind_subject' }] };
    // The pure helper throws a readable, typed error…
    assert.throws(
      () => templateEffectiveProps(structural, { ...clip.props }),
      (e: unknown) => e instanceof WebSceneError && e.code === 'OVERRIDE_INVALID',
    );
    // …while the preview request never crashes: it renders the raw base props.
    const request = mgRequest(project, structural, Number(clip.startMicros), '16:9');
    assert.deepEqual(request.props, { ...clip.props });

    // An undeclared key and a schema-invalid merged value are rejected the same way.
    for (const bad of [
      { target: 'template', key: 'nope', property: 'value', value: 'x' },
      { target: 'template', key: 'intensity', property: 'value', value: 'loud' },
    ] as MgOverride[]) {
      const invalid: MgClip = { ...clip, overrides: [bad] };
      assert.throws(() => templateEffectiveProps(invalid, { ...clip.props }), (e: unknown) => e instanceof WebSceneError && e.code === 'OVERRIDE_INVALID');
      assert.deepEqual(mgRequest(project, invalid, Number(clip.startMicros), '16:9').props, { ...clip.props });
    }
  });

  it('passes the shot propsSchema from the shot library into the merge', () => {
    const { project, clip } = templateClip();
    const schema = getLibraryShot(clip.shotId)!.definition.propsSchema;
    assert.ok(schema.properties && 'title' in schema.properties);
    // A declared optional prop (subtitle, maxLength 90) is overridable; over-long copy is not.
    assert.equal(templateEffectiveProps({ ...clip, overrides: [TEMPLATE_SUBTITLE] }, { ...clip.props }).subtitle, 'Effective subtitle');
    const tooLong: MgClip = { ...clip, overrides: [{ target: 'template', key: 'subtitle', property: 'value', value: 'x'.repeat(91) }] };
    assert.throws(() => templateEffectiveProps(tooLong, { ...clip.props }), (e: unknown) => e instanceof WebSceneError && e.code === 'OVERRIDE_INVALID');
    assert.deepEqual(mgRequest(project, tooLong, Number(clip.startMicros), '16:9').props, { ...clip.props });
  });
});

describe('P1-07 · native ingest key carries overrides beside raw props', () => {
  it('prefills overrides when the clip has them and leaves props raw', () => {
    const { project, clip } = templateClip();
    const canvas = project.canvases[0]!;
    const plain = mgKeyPrefill(project, clip, canvas);
    assert.equal('overrides' in plain, false, 'a clip without overrides prefills no overrides field');
    assert.deepEqual(plain.props, { ...clip.props });
    // `sourceHash` comes from the provider manifest (empty in the prefill), so
    // fill it before shape-checking the rest of the key.
    const filled = { ...plain, sourceHash: `sha256:${'a'.repeat(64)}` };
    assert.equal(checkKey(filled), null);

    const withOverride: MgClip = { ...clip, overrides: [TEMPLATE_TITLE, SCENE_TEXT] };
    const key = mgKeyPrefill(project, withOverride, canvas);
    assert.deepEqual(key.overrides, [TEMPLATE_TITLE, SCENE_TEXT]);
    assert.deepEqual(key.props, { ...clip.props }, 'the key keeps the raw clip props (backend compares field by field)');
    assert.equal(checkKey({ ...key, sourceHash: filled.sourceHash }), null);
    // The prefill is a copy: editing it never edits the clip.
    (key.overrides as MgOverride[])[0]!.value = 'edited';
    assert.equal(TEMPLATE_TITLE.value, 'Effective title');
  });

  it('accepts and shape-checks the v1.3 key members', () => {
    const { project, clip } = templateClip();
    const key = mgKeyPrefill(project, clip, project.canvases[0]!);
    const sourceHash = `sha256:${'d'.repeat(64)}`;
    const webScene = {
      path: 'scenes/intro.html',
      sha256: `sha256:${'a'.repeat(64)}`,
      contextHash: `sha256:${'b'.repeat(64)}`,
      overridesHash: `sha256:${'c'.repeat(64)}`,
    };
    assert.equal(checkKey({ ...key, sourceHash, webScene }), null);
    assert.match(checkKey({ ...key, sourceHash, overrides: 'nope' }) ?? '', /overrides/);
    assert.match(checkKey({ ...key, sourceHash, overrides: Array.from({ length: 65 }, () => TEMPLATE_TITLE) }) ?? '', /64/);
    assert.match(checkKey({ ...key, sourceHash, overrides: ['title'] }) ?? '', /overrides/);
    assert.match(checkKey({ ...key, sourceHash, webScene: { path: 'scenes/intro.html' } }) ?? '', /webScene\.sha256/);
  });
});

describe('P2-03 · motion.webscene.render receipt gate', () => {
  const valid = fixture('rpc-webscene-result-v13.valid.json') as Record<string, unknown>;
  const missingAdmission = fixture('rpc-webscene-result-v13-missing-admission.invalid.json');

  function bridgeStub(render: unknown) {
    const project = { ...buildDemoProject(), revision: 5, schemaVersion: '1.3.0' };
    const invoke: Invoke = async (command, args) => {
      if (command === 'get_snapshot') {
        return {
          project,
          revision: 5,
          projectId: project.id,
          projectRoot: '/Users/test/Movies/launch',
          ...(args.input.includeSessionId === true ? { sessionId: 'session-1' } : {}),
        };
      }
      if (command === 'motion_webscene_render') return render;
      throw { code: 'NOT_FOUND', message: `unexpected command ${command}`, data: {} };
    };
    return new TauriNativeBridge({ invoke, listen: async () => () => {}, newId: ids() });
  }

  it('accepts the contract valid fixture and the typed receipt exposes the admission block', async () => {
    const checked = checkWebSceneReceipt(valid);
    assert.equal(checked.ok, true);
    assert.ok(checked.ok);
    const receipt: WebSceneRenderReceipt = checked.receipt;
    // Required by the contracts type (a compile error if the alias were loosened).
    assert.equal(receipt.admission.status, 'pass');
    assert.equal(receipt.admission.algorithm, 'web-scene-admission-v1');
    assert.equal(receipt.admission.samples.length, 2);
    assert.equal(receipt.frameHashes.length, receipt.frameCount);
    assert.equal(receipt.key.shotId, 'web-scene');

    const bridge = bridgeStub(valid);
    await bridge.connect();
    const rendered = await bridge.motionWebsceneRender({ clipId: String(valid.clipId), canvasId: CANVAS_169, expectedRevision: 5 });
    assert.equal(rendered.admissionId, valid.admissionId);
    assert.equal(rendered.admission.status, 'pass');
    assert.equal(rendered.frameCount, 2);
  });

  it('accepts global frame-index admission orders for sampled frames beyond the sample count', () => {
    const r = structuredClone(valid) as Record<string, unknown> & {
      admission: Record<string, unknown>;
      frameHashes: string[];
    };
    const frameCount = 30;
    const hashes = Array.from({ length: frameCount }, (_, index) => `sha256:${index.toString(16).padStart(64, '0')}`);
    r.frameCount = frameCount;
    r.frameHashes = hashes;
    // Rust `sample_indices(30)` picks frames [0, 17]; orderA/orderB are the sampled
    // frame indices in render order, never sample slots 0..n-1.
    r.admission.sampledTimesMicros = ['0', '566667'];
    r.admission.samples = [
      { timeMicros: '0', frameIndex: 0, sha256A: hashes[0], sha256B: hashes[0], equal: true },
      { timeMicros: '566667', frameIndex: 17, sha256A: hashes[17], sha256B: hashes[17], equal: true },
    ];
    r.admission.orderA = [17, 0];
    r.admission.orderB = [0, 17];
    assert.equal(checkWebSceneReceipt(r).ok, true, 'global frame indices must be accepted');
    const duplicate = structuredClone(r) as typeof r;
    duplicate.admission.orderA = [17, 17];
    assert.equal(checkWebSceneReceipt(duplicate).ok, false, 'a duplicated frame index is rejected');
    const outsideSet = structuredClone(r) as typeof r;
    outsideSet.admission.orderA = [17, 2];
    assert.equal(checkWebSceneReceipt(outsideSet).ok, false, 'a frame index outside the sampled set is rejected');
  });

  it('rejects an incomplete or self-contradictory receipt as VALIDATION_FAILED', async () => {
    const clone = () => structuredClone(valid) as Record<string, unknown> & {
      admission: Record<string, unknown>;
      frameHashes: unknown[];
    };
    const broken: Array<[string, () => unknown]> = [
      ['missing admission', () => missingAdmission],
      ['non-object', () => 'pass'],
      ['missing scene', () => { const r = clone(); delete r.scene; return r; }],
      ['missing contextHash', () => { const r = clone(); delete r.contextHash; return r; }],
      ['non-sha sourceHash', () => ({ ...clone(), sourceHash: 'not-a-hash' })],
      ['absolute locator', () => ({ ...clone(), locator: '/etc/passwd' })],
      ['travel locator', () => ({ ...clone(), locator: '../escape.rgba' })],
      ['frameHashes length mismatch', () => { const r = clone(); r.frameHashes = [r.frameHashes[0]]; return r; }],
      ['frameHashes non-sha entry', () => { const r = clone(); r.frameHashes = ['nope', r.frameHashes[1]]; return r; }],
      ['wrong key.shotId', () => { const r = clone(); (r.key as Record<string, unknown>).shotId = 'hero-kinetic-title'; return r; }],
      ['key.webScene missing', () => { const r = clone(); delete (r.key as Record<string, unknown>).webScene; return r; }],
      ['key.webScene digest mismatch', () => { const r = clone(); (r.key as Record<string, unknown>).webScene = { ...(r.key as { webScene: Record<string, unknown> }).webScene, sha256: `sha256:${'0'.repeat(64)}` }; return r; }],
      ['admission status fail', () => { const r = clone(); r.admission.status = 'fail'; return r; }],
      ['admission status missing', () => { const r = clone(); delete r.admission.status; return r; }],
      ['wrong algorithm', () => { const r = clone(); r.admission.algorithm = 'web-scene-admission-v0'; return r; }],
      ['missing order arrays', () => { const r = clone(); delete r.admission.orderA; return r; }],
      ['identical multi-frame orders', () => { const r = clone(); r.admission.orderB = [...(r.admission.orderA as number[])]; return r; }],
      ['order covering wrong samples', () => { const r = clone(); r.admission.orderA = [0, 0]; return r; }],
      ['sampledTimesMicros not canonical', () => { const r = clone(); r.admission.sampledTimesMicros = ['00', '1666666']; return r; }],
      ['sample hashes differ', () => { const r = clone(); (r.admission.samples as Array<Record<string, unknown>>)[0]!.sha256B = `sha256:${'9'.repeat(64)}`; return r; }],
      ['sample not equal', () => { const r = clone(); (r.admission.samples as Array<Record<string, unknown>>)[0]!.equal = false; return r; }],
      ['samples length mismatch', () => { const r = clone(); r.admission.samples = (r.admission.samples as unknown[]).slice(0, 1); return r; }],
      ['admission carries a forbidden API on a pass', () => { const r = clone(); r.admission.forbiddenApis = ['Math.random']; return r; }],
      ['admission carries console errors on a pass', () => { const r = clone(); r.admission.consoleErrors = ['boom']; return r; }],
      ['admission carries text overflows on a pass', () => { const r = clone(); r.admission.textOverflows = ['overflow']; return r; }],
    ];
    for (const [label, build] of broken) {
      const checked = checkWebSceneReceipt(build());
      assert.equal(checked.ok, false, `${label} must be rejected`);
      const bridge = bridgeStub(build());
      await bridge.connect();
      await assert.rejects(
        () => bridge.motionWebsceneRender({ clipId: String(valid.clipId), canvasId: CANVAS_169, expectedRevision: 5 }),
        (e: { code: string; message: string }) => e.code === 'VALIDATION_FAILED' && e.message.includes('回执'),
        `${label} must be rejected by the bridge`,
      );
    }
  });

  it('rejects a minimal legacy-shaped answer: the complete v1.3 receipt is mandatory', () => {
    const sha = `sha256:${'e'.repeat(64)}`;
    const minimal = {
      clipId: String(valid.clipId),
      canvasId: CANVAS_169,
      revision: 5,
      admissionId: 'admission-1',
      locator: '.motion/webscene/a.rgba',
      sourceHash: `sha256:${'a'.repeat(64)}`,
      key: { shotId: 'web-scene' },
      frameHashes: [sha],
      admission: { status: 'pass' },
    };
    // Core identity alone is never enough: scene digests, frameCount, key.webScene
    // and the full admission evidence block are all required.
    const minimalChecked = checkWebSceneReceipt(minimal);
    assert.equal(minimalChecked.ok, false);
    assert.match(!minimalChecked.ok ? minimalChecked.reason : '', /scene/);
    assert.equal(checkWebSceneReceipt({ ...minimal, admission: undefined }).ok, false);
    const rejected: Array<[string, Record<string, unknown>]> = [
      ['no admission', { ...minimal, admission: undefined }],
      ['admission fail', { ...minimal, admission: { status: 'fail' } }],
      ['admission status missing', { ...minimal, admission: {} }],
      ['no admissionId', { ...minimal, admissionId: '' }],
      ['absolute locator', { ...minimal, locator: '/etc/passwd' }],
      ['sourceHash not sha256', { ...minimal, sourceHash: 'src' }],
      ['empty frameHashes', { ...minimal, frameHashes: [] }],
      ['frame hash not sha256', { ...minimal, frameHashes: ['deadbeef'] }],
      ['key shotId not web-scene', { ...minimal, key: { shotId: 'hero-kinetic-title' } }],
      ['revision not an integer', { ...minimal, revision: 1.5 }],
    ];
    for (const [label, receipt] of rejected) {
      assert.equal(checkWebSceneReceipt(receipt).ok, false, `${label} must be rejected`);
    }
  });

  it('keeps a native rejection code instead of reporting a claimed success', async () => {
    const bridge = new TauriNativeBridge({
      invoke: async (command, args) => {
        if (command === 'get_snapshot') {
          const project = { ...buildDemoProject(), revision: 5, schemaVersion: '1.3.0' };
          return { project, revision: 5, projectId: project.id, projectRoot: '/Users/test/Movies/launch', ...(args.input.includeSessionId === true ? { sessionId: 'session-1' } : {}) };
        }
        throw { code: 'WEB_SCENE_UNAVAILABLE', message: 'renderer missing', data: {}, retryable: false };
      },
      listen: async () => () => {},
      newId: ids(),
    });
    await bridge.connect();
    await assert.rejects(
      () => bridge.motionWebsceneRender({ clipId: WEB_SCENE_CLIP, canvasId: CANVAS_169, expectedRevision: 5 }),
      (e: { code: string; message: string }) => e.code === 'WEB_SCENE_UNAVAILABLE' && e.message === 'renderer missing',
    );
  });
});
