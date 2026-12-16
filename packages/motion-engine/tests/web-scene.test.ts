import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import {
  applyTemplateOverrides,
  buildWebSceneContext,
  checkTextOverflow,
  computeWebSceneContextHash,
  hashWebSceneContext,
  installWebSceneSandbox,
  runWebSceneFrame,
  validateWebSceneOverrides,
  verifySceneDocument,
  type WebSceneApprovedAnchor,
  type WebSceneContext,
  type WebSceneContextInput,
  type WebSceneOverride,
} from '../src/index';
import { resolveTrackedTarget } from '../src/perception/tracking';

function baseInput(overrides: Partial<WebSceneContextInput> = {}): WebSceneContextInput {
  return {
    width: 1920,
    height: 1080,
    fps: { numerator: 30, denominator: 1 },
    frameInClip: 0,
    seed: 7,
    props: { headline: 'Ship faster' },
    ...overrides,
  };
}

function anchor(partial: Partial<WebSceneApprovedAnchor> & Pick<WebSceneApprovedAnchor, 'anchorId' | 'startMicros' | 'endMicros'>): WebSceneApprovedAnchor {
  return {
    bbox: { x: 0.1, y: 0.2, width: 0.3, height: 0.4 },
    confidence: 0.9,
    ...partial,
  };
}

describe('web scene context', () => {
  it('computes exact canonical clip-local microseconds for 30000/1001 fps', () => {
    const ctx = buildWebSceneContext(baseInput({ fps: { numerator: 30000, denominator: 1001 }, frameInClip: 30000 }));
    assert.equal(ctx.timeMicros, '1001000000');
    assert.equal(ctx.timeSeconds, 1001);
  });

  it('keeps BigInt precision for large frame indices', () => {
    const ctx = buildWebSceneContext(baseInput({ fps: { numerator: 30000, denominator: 1001 }, frameInClip: 8_000_000 }));
    assert.equal(ctx.timeMicros, '266933333333');
    assert.equal(ctx.timeSeconds, 266933.333333);
  });

  it('derives the orientation from exact canvas ratios and rejects others', () => {
    assert.equal(buildWebSceneContext(baseInput({ width: 1920, height: 1080 })).orientation, '16:9');
    assert.equal(buildWebSceneContext(baseInput({ width: 1080, height: 1920 })).orientation, '9:16');
    assert.equal(buildWebSceneContext(baseInput({ width: 1080, height: 1080 })).orientation, '1:1');
    assert.throws(() => buildWebSceneContext(baseInput({ width: 1000, height: 999 })), /WEB_SCENE_ORIENTATION_UNSUPPORTED/);
  });

  it('uses the provided orientation and safe area for the safe rect', () => {
    const ctx = buildWebSceneContext(
      baseInput({ width: 1000, height: 500, orientation: '16:9', safeArea: { top: 0.1, right: 0.1, bottom: 0.1, left: 0.1 } }),
    );
    assert.equal(ctx.orientation, '16:9');
    assert.deepEqual(ctx.safeArea, { top: 0.1, right: 0.1, bottom: 0.1, left: 0.1 });
    assert.deepEqual(ctx.safeRect, { x: 100, y: 50, width: 800, height: 400 });
    const full = buildWebSceneContext(baseInput({ width: 1920, height: 1080 }));
    assert.deepEqual(full.safeRect, { x: 0, y: 0, width: 1920, height: 1080 });
  });

  it('selects only approved anchors whose interval intersects the global frame time, sorted by id', () => {
    const anchors = [
      anchor({ anchorId: 'z-late', startMicros: '0', endMicros: '1000000' }),
      anchor({ anchorId: 'b', startMicros: '500000', endMicros: '1500000' }),
      anchor({ anchorId: 'a', startMicros: '1000000', endMicros: '2000000' }),
    ];
    const ctx = buildWebSceneContext(
      baseInput({ fps: { numerator: 30, denominator: 1 }, frameInClip: 0, clipStartMicros: '1000000', approvedAnchors: anchors }),
    );
    assert.equal(ctx.subject?.anchorId, 'a');
    assert.deepEqual(ctx.subject?.box, anchors[2]!.bbox);
  });

  it('narrows matching to the observation interval', () => {
    const ctx = buildWebSceneContext(
      baseInput({
        fps: { numerator: 30, denominator: 1 },
        frameInClip: 0,
        clipStartMicros: '1000000',
        approvedAnchors: [
          anchor({
            anchorId: 'observed-later',
            startMicros: '500000',
            endMicros: '2000000',
            observationStartMicros: '1200000',
            observationEndMicros: '1800000',
          }),
        ],
      }),
    );
    assert.equal(ctx.subject, null);
  });

  it('derives tracking from approved anchors of the same run', () => {
    const ctx = buildWebSceneContext(
      baseInput({
        fps: { numerator: 1, denominator: 1 },
        frameInClip: 1,
        durationInFrames: 3,
        approvedAnchors: [
          anchor({ anchorId: 'a0', startMicros: '0', endMicros: '2000000', runId: 'run-1', bbox: { x: 0, y: 0, width: 0.2, height: 0.2 } }),
          anchor({ anchorId: 'a1', startMicros: '2000000', endMicros: '4000000', runId: 'run-1', bbox: { x: 0.8, y: 0, width: 0.2, height: 0.2 } }),
        ],
      }),
    );
    assert.equal(ctx.subject?.anchorId, 'a0');
    assert.ok(ctx.tracking);
    assert.equal(ctx.tracking.interpolated, true);
    assert.ok(Math.abs(ctx.tracking.bbox.x - 0.4) < 1e-12);
  });

  it('freezes the context and detaches it from the caller inputs', () => {
    const props = { nested: { value: 1 } };
    const ctx = buildWebSceneContext(baseInput({ props }));
    props.nested.value = 2;
    assert.deepEqual(ctx.props, { nested: { value: 1 } });
    assert.equal(Object.isFrozen(ctx), true);
    assert.equal(Object.isFrozen(ctx.props), true);
    assert.throws(() => {
      (ctx.props as Record<string, unknown>).injected = true;
    });
  });
});

describe('web scene override validation', () => {
  it('accepts valid template and scene overrides', () => {
    const overrides = validateWebSceneOverrides([
      { target: 'template', key: 'headline', property: 'value', value: 'Hello' },
      { target: 'scene', key: 'title', property: 'text', value: 'Hi' },
      { target: 'scene', key: 'panel', property: 'opacity', value: 0.5 },
      { target: 'scene', key: 'badge', property: 'color', value: '#ff0000' },
      { target: 'scene', key: 'badge', property: 'visible', value: false },
    ]);
    assert.equal(overrides.length, 5);
  });

  it('rejects duplicates, structural keys and out-of-range values', () => {
    assert.throws(
      () =>
        validateWebSceneOverrides([
          { target: 'scene', key: 'title', property: 'text', value: 'a' },
          { target: 'scene', key: 'title', property: 'text', value: 'b' },
        ]),
      /OVERRIDE_INVALID/,
    );
    assert.throws(() => validateWebSceneOverrides([{ target: 'template', key: 'depthLayer', property: 'value', value: 'x' }]), /OVERRIDE_INVALID/);
    assert.throws(() => validateWebSceneOverrides([{ target: 'template', key: 'tracking', property: 'value', value: 'x' }]), /OVERRIDE_INVALID/);
    assert.throws(() => validateWebSceneOverrides([{ target: 'template', key: 'headline', property: 'text', value: 'x' }]), /OVERRIDE_INVALID/);
    assert.throws(() => validateWebSceneOverrides([{ target: 'scene', key: 'title', property: 'opacity', value: 2 }]), /OVERRIDE_INVALID/);
    assert.throws(() => validateWebSceneOverrides([{ target: 'scene', key: 'title', property: 'scale', value: 0.001 }]), /OVERRIDE_INVALID/);
    assert.throws(() => validateWebSceneOverrides([{ target: 'scene', key: 'title', property: 'x', value: -1 }]), /OVERRIDE_INVALID/);
    assert.throws(() => validateWebSceneOverrides([{ target: 'scene', key: 'title', property: 'color', value: 'red;}' }]), /OVERRIDE_INVALID/);
    assert.throws(() => validateWebSceneOverrides([{ target: 'scene', key: 'title', property: 'opacity', value: true }]), /OVERRIDE_INVALID/);
    assert.throws(() => validateWebSceneOverrides([{ target: 'template', key: 'headline', property: 'value', value: Number.POSITIVE_INFINITY }]), /OVERRIDE_INVALID/);
    assert.throws(() => validateWebSceneOverrides([{ target: 'template', key: 'bad\nkey', property: 'value', value: 'x' }]), /OVERRIDE_INVALID/);
    assert.throws(
      () => validateWebSceneOverrides([{ target: 'template', key: 'headline', property: 'value', value: 'x'.repeat(2001) }]),
      /OVERRIDE_INVALID/,
    );
    assert.throws(() => validateWebSceneOverrides(new Array(65).fill({ target: 'template', key: 'k', property: 'value', value: 'x' })), /OVERRIDE_INVALID/);
  });

  it('applies template value overrides and validates the merged props schema', () => {
    const schema = {
      type: 'object',
      additionalProperties: false,
      properties: { headline: { type: 'string', maxLength: 10 } },
    };
    const props = { headline: 'old' };
    const merged = applyTemplateOverrides(props, [{ target: 'template', key: 'headline', property: 'value', value: 'new' }], schema);
    assert.deepEqual(merged, { headline: 'new' });
    assert.deepEqual(props, { headline: 'old' });
    assert.notEqual(merged, props);
    assert.throws(
      () => applyTemplateOverrides(props, [{ target: 'template', key: 'headline', property: 'value', value: 'way too long' }], schema),
      /OVERRIDE_INVALID/,
    );
    assert.throws(
      () => applyTemplateOverrides(props, [{ target: 'template', key: 'missing', property: 'value', value: 'x' }], schema),
      /OVERRIDE_INVALID/,
    );
    assert.throws(
      () => applyTemplateOverrides(props, [{ target: 'template', key: 'depthLayer', property: 'value', value: 'x' }], schema),
      /OVERRIDE_INVALID/,
    );
    // No template overrides: shallow copy, no extra validation (legacy behaviour).
    const copy = applyTemplateOverrides({}, [], { type: 'object', required: ['headline'], properties: {} });
    assert.deepEqual(copy, {});
  });
});

describe('web scene context hash', () => {
  it('is stable and sensitive to deterministic fields', () => {
    const input = baseInput({ approvedAnchors: [anchor({ anchorId: 'a', startMicros: '0', endMicros: '1000000' })] });
    assert.equal(computeWebSceneContextHash(input), computeWebSceneContextHash(structuredClone(input)));
    assert.notEqual(computeWebSceneContextHash(input), computeWebSceneContextHash({ ...input, seed: 8 }));
    assert.notEqual(computeWebSceneContextHash(input), computeWebSceneContextHash({ ...input, props: { headline: 'Other' } }));
    assert.match(computeWebSceneContextHash(input), /^sha256:[a-f0-9]{64}$/);
  });

  it('ignores approved anchor input order but keeps override order significant', () => {
    const a = anchor({ anchorId: 'a', startMicros: '0', endMicros: '1000000' });
    const b = anchor({ anchorId: 'b', startMicros: '0', endMicros: '1000000' });
    assert.equal(
      computeWebSceneContextHash(baseInput({ approvedAnchors: [a, b] })),
      computeWebSceneContextHash(baseInput({ approvedAnchors: [b, a] })),
    );
    const first: WebSceneOverride = { target: 'scene', key: 'one', property: 'x', value: 1 };
    const second: WebSceneOverride = { target: 'scene', key: 'two', property: 'x', value: 2 };
    assert.notEqual(
      computeWebSceneContextHash(baseInput({ overrides: [first, second] })),
      computeWebSceneContextHash(baseInput({ overrides: [second, first] })),
    );
  });

  it('hashes a prebuilt context', () => {
    const ctx = buildWebSceneContext(baseInput());
    assert.equal(hashWebSceneContext(ctx), computeWebSceneContextHash(baseInput()));
  });
});

interface FakeElement {
  tagName: string;
  style: Record<string, string>;
  textContent: string;
  scrollWidth: number;
  clientWidth: number;
  scrollHeight: number;
  clientHeight: number;
  parentElement: FakeElement | null;
  getBoundingClientRect(): { left: number; top: number; right: number; bottom: number; width: number; height: number };
}

function fakeElement(tagName = 'DIV'): FakeElement {
  return {
    tagName,
    style: {},
    textContent: '',
    scrollWidth: 0,
    clientWidth: 0,
    scrollHeight: 0,
    clientHeight: 0,
    parentElement: null,
    getBoundingClientRect: () => ({ left: 0, top: 0, right: 0, bottom: 0, width: 0, height: 0 }),
  };
}

function fakeDocument(byKey: Record<string, FakeElement[]>, animations: any[] = []): any {
  const all = Object.values(byKey).flat();
  return {
    querySelectorAll(selector: string) {
      if (selector === 'canvas,video,audio,iframe,object,embed') {
        return all.filter((el) => ['CANVAS', 'VIDEO', 'AUDIO', 'IFRAME', 'OBJECT', 'EMBED'].includes(el.tagName));
      }
      if (selector === '*') return all;
      const match = /^\[data-nle-id="(.*)"\]$/.exec(selector);
      if (match) return byKey[match[1]!.replace(/\\"/g, '"').replace(/\\\\/g, '\\')] ?? [];
      return [];
    },
    getAnimations: () => animations,
  };
}

function sceneCtx(overrides: WebSceneOverride[]): WebSceneContext {
  return buildWebSceneContext(baseInput({ overrides }));
}

describe('web scene host', () => {
  it('runs a frame, pauses animations and applies scene overrides', async () => {
    const title = fakeElement();
    const panel = fakeElement();
    const hidden = fakeElement();
    const animation = { paused: false, currentTime: 0, pause() { this.paused = true; } };
    const doc = fakeDocument({ title: [title], panel: [panel], badge: [hidden] }, [animation]);
    const ctx = sceneCtx([
      { target: 'scene', key: 'title', property: 'text', value: 'New title' },
      { target: 'scene', key: 'panel', property: 'opacity', value: 0.4 },
      { target: 'scene', key: 'panel', property: 'x', value: 12 },
      { target: 'scene', key: 'badge', property: 'visible', value: false },
    ]);
    let received: unknown;
    const result = await runWebSceneFrame(
      { frame: (_t, frameCtx) => { received = frameCtx; } },
      2.5,
      ctx,
      doc,
    );
    assert.deepEqual(result.forbiddenApis, []);
    assert.equal(received, ctx);
    assert.equal(title.textContent, 'New title');
    assert.equal(panel.style.opacity, '0.4');
    assert.equal(panel.style.left, '12px');
    assert.equal(hidden.style.visibility, 'hidden');
    assert.equal(animation.paused, true);
    assert.equal(animation.currentTime, 2500);
  });

  it('fails when an override node is missing or duplicated', async () => {
    const ctx = sceneCtx([{ target: 'scene', key: 'missing', property: 'text', value: 'x' }]);
    await assert.rejects(runWebSceneFrame({ frame: () => {} }, 0, ctx, fakeDocument({})), /WEB_SCENE_OVERRIDE_INVALID/);

    const el = fakeElement();
    const dupCtx = sceneCtx([{ target: 'scene', key: 'dup', property: 'text', value: 'x' }]);
    await assert.rejects(runWebSceneFrame({ frame: () => {} }, 0, dupCtx, fakeDocument({ dup: [el, el] })), /WEB_SCENE_OVERRIDE_INVALID/);
  });

  it('records forbidden APIs and fails the frame', async () => {
    const fakeWin: any = {
      Date,
      Math: { random: () => 0.5 },
      performance: { now: () => 0 },
      crypto: {},
    };
    const sandbox = installWebSceneSandbox(fakeWin);
    assert.throws(() => fakeWin.Date.now(), /WEB_SCENE_NONDETERMINISTIC/);
    assert.throws(() => fakeWin.Math.random(), /WEB_SCENE_NONDETERMINISTIC/);
    assert.ok(sandbox.forbiddenApis.includes('Date.now'));
    assert.ok(sandbox.forbiddenApis.includes('Math.random'));

    const ctx = sceneCtx([]);
    await assert.rejects(
      runWebSceneFrame({ frame: () => { try { fakeWin.Date.now(); } catch { /* recorded */ } } }, 0, ctx, fakeDocument({}), fakeWin),
      /WEB_SCENE_NONDETERMINISTIC/,
    );
    sandbox.restore();
    assert.equal(fakeWin.Date, Date);
  });

  it('detects text overflow and unsupported content', () => {
    const textNode = {
      nodeType: 3,
      textContent: 'overflowing text',
      parentElement: {
        style: { overflow: 'hidden' },
        parentElement: null,
        getBoundingClientRect: () => ({ left: 0, top: 0, right: 50, bottom: 20, width: 50, height: 20 }),
      },
    };
    const doc: any = {
      body: {},
      defaultView: { getComputedStyle: (el: any) => el.style ?? {} },
      createTreeWalker: () => {
        let index = -1;
        const nodes = [textNode];
        return { nextNode: () => (++index < nodes.length ? nodes[index] : null) };
      },
      createRange: () => ({
        selectNodeContents: () => {},
        getBoundingClientRect: () => ({ left: 10, top: 10, right: 200, bottom: 30, width: 190, height: 20 }),
      }),
      querySelectorAll: () => [],
    };
    const overflow = checkTextOverflow(doc, { width: 100, height: 100 });
    assert.ok(overflow.some((message) => message.includes('WEB_SCENE_TEXT_OVERFLOW')));

    const canvas = fakeElement('CANVAS');
    const unsupported = verifySceneDocument({ querySelectorAll: () => [canvas] });
    assert.ok(unsupported.some((message) => message.includes('WEB_SCENE_UNSUPPORTED_CONTENT')));
    assert.deepEqual(verifySceneDocument({ querySelectorAll: () => [] }), []);
  });
});

describe('tracking target resolution', () => {
  const fallback = { x: 0.01, y: 0.02, width: 0.1, height: 0.2 };
  const samples = [
    { micros: '0', bbox: { x: 0.1, y: 0.1, width: 0.1, height: 0.1 }, confidence: 0.9 },
    { micros: '2000000', bbox: { x: 0.5, y: 0.1, width: 0.1, height: 0.1 }, confidence: 0.9 },
    { micros: '4000000', bbox: { x: 0.9, y: 0.1, width: 0.1, height: 0.1 }, confidence: 0.8, breakBefore: true },
  ];

  it('uses the interpolated bbox when tracking is confident', () => {
    const resolved = resolveTrackedTarget({ clipStartMicros: '0', samples }, '1000000', fallback);
    assert.equal(resolved.source, 'tracking');
    assert.equal(resolved.lowConfidence, false);
    assert.ok(Math.abs(resolved.bbox.x - 0.3) < 1e-12);
  });

  it('falls back to static or holds on low confidence', () => {
    const low = [
      { micros: '0', bbox: { x: 0.2, y: 0.2, width: 0.1, height: 0.1 }, confidence: 0.3 },
      { micros: '2000000', bbox: { x: 0.6, y: 0.2, width: 0.1, height: 0.1 }, confidence: 0.3 },
    ];
    const asStatic = resolveTrackedTarget({ clipStartMicros: '0', samples: low }, '1000000', fallback);
    assert.equal(asStatic.source, 'static');
    assert.deepEqual(asStatic.bbox, fallback);
    const asHold = resolveTrackedTarget({ clipStartMicros: '0', samples: low, fallback: 'hold' }, '1000000', fallback);
    assert.equal(asHold.source, 'hold');
    assert.equal(asHold.lowConfidence, true);
    assert.ok(Math.abs(asHold.bbox.x - 0.4) < 1e-12);
  });

  it('never interpolates across breakBefore and holds the previous sample', () => {
    assert.equal(resolveTrackedTarget({ clipStartMicros: '0', samples }, '3000000', fallback).source, 'static');
    const held = resolveTrackedTarget({ clipStartMicros: '0', samples, fallback: 'hold' }, '3000000', fallback);
    assert.equal(held.source, 'hold');
    assert.ok(Math.abs(held.bbox.x - 0.5) < 1e-12);
  });

  it('handles times before the first and after the last sample', () => {
    const before = resolveTrackedTarget({ clipStartMicros: '0', samples, fallback: 'hold' }, '0', fallback);
    assert.equal(before.source, 'tracking');
    const late = resolveTrackedTarget({ clipStartMicros: '0', samples, fallback: 'hold' }, '9000000', fallback);
    assert.equal(late.source, 'hold');
    assert.ok(Math.abs(late.bbox.x - 0.9) < 1e-12);
    const noTracking = resolveTrackedTarget(undefined, '1000000', fallback);
    assert.equal(noTracking.source, 'static');
    assert.deepEqual(noTracking.bbox, fallback);
    const empty = resolveTrackedTarget({ clipStartMicros: '0', samples: [] }, '1000000', fallback);
    assert.equal(empty.source, 'static');
  });

  it('compares large microsecond values with BigInt precision', () => {
    const large = [
      { micros: '9007199254740993', bbox: { x: 0.1, y: 0.1, width: 0.1, height: 0.1 }, confidence: 0.9 },
      { micros: '9007199254741003', bbox: { x: 0.5, y: 0.1, width: 0.1, height: 0.1 }, confidence: 0.9 },
    ];
    const resolved = resolveTrackedTarget({ clipStartMicros: '0', samples: large }, '9007199254740998', fallback);
    assert.equal(resolved.source, 'tracking');
    assert.ok(Math.abs(resolved.bbox.x - 0.3) < 1e-9);
    const held = resolveTrackedTarget({ clipStartMicros: '0', samples: large, fallback: 'hold' }, '9007199254740999', fallback);
    assert.equal(held.source, 'tracking');
    assert.throws(() => resolveTrackedTarget({ clipStartMicros: '0', samples: large }, '01', fallback), /TRACKING_INVALID_TIME/);
  });
});
