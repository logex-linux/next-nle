/**
 * M3 Sprint 1 · deterministic adaptive motion (C01 §"Approved subject
 * consumption and deterministic motion").
 *
 * Acceptance intent:
 *
 *  1. `deriveApprovedPerceptionProps` (from `@next-nle/motion-engine`) turns
 *     **approved** anchors only into bounded, safe-area-respecting avoidance
 *     props. Raw, proposed, rejected and heuristic anchors produce nothing.
 *  2. With no applicable anchor the props are empty, so every existing shot's
 *     bytes, renderKey and determinant digest are unchanged.
 *  3. The adapter is a pure function of its declared inputs: the same inputs
 *     give the same `inputHash`; any effective difference changes it.
 *  4. An approved bbox override drives avoidance and the anchor data is never
 *     rewritten (raw truth stays raw).
 *  5. All 13 library shots keep their defaults and every determinant key still
 *     changes the render key.
 *  6. A shot that declares the adaptive props key really consumes it,
 *     deterministically.
 *  7. No clock, random source or network is reachable from the render path.
 *
 * RED: `deriveApprovedPerceptionProps` is not exported yet, and no library shot
 * declares the `adaptive` props key.
 */
import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import path from 'node:path';
import { describe, it } from 'node:test';
import { fileURLToPath } from 'node:url';
import {
  canonicalViewport,
  createRenderKey,
  deriveApprovedPerceptionProps,
  renderDeterminant,
  safeAreaOf,
  type AdaptivePropsInput,
  type AdaptivePropsResult,
  type RenderInput,
} from '@next-nle/motion-engine';
import { getLibraryShot, LIBRARY_SHOTS, renderShotFrame, sampleRequest, shotRegistry } from '@next-nle/shot-library';
import { approvedAnchor, M3_VARIANT_SAFE_AREA } from './helpers/m3-fixtures';

interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

interface AdaptiveProps {
  adaptive?: { avoidRect: Rect; anchorIds: string[]; inputHash: string };
}

const adaptiveOf = (result: AdaptivePropsResult): AdaptiveProps['adaptive'] => (result.props as AdaptiveProps).adaptive;

const overlaps = (a: Rect, b: Rect): boolean =>
  a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;

const MICROS = '1000000';
const CENTERED = { x: 0.4, y: 0.4, width: 0.2, height: 0.2 };

describe('no approved anchor · the existing output is untouched', () => {
  it('returns no props at all', () => {
    const result = deriveApprovedPerceptionProps({ anchors: [], viewport: canonicalViewport('16:9'), micros: MICROS });
    assert.deepEqual(result.props, {}, 'an empty result keeps the shot on its own defaults');
    assert.deepEqual(result.appliedAnchorIds, []);
    assert.equal(typeof result.inputHash, 'string');
  });

  it('leaves all 13 shots byte-identical when merged into their props', () => {
    assert.equal(LIBRARY_SHOTS.length, 13, 'the frozen library still ships 13 shots');
    const empty = deriveApprovedPerceptionProps({ anchors: [], viewport: canonicalViewport('16:9'), micros: MICROS });
    for (const shot of LIBRARY_SHOTS) {
      const request = sampleRequest(shot.definition.shotId, '16:9', 'zh');
      const base = renderShotFrame({ ...request, frame: 5 });
      const merged = renderShotFrame({ ...request, props: { ...request.props, ...empty.props }, frame: 5 });
      assert.deepEqual(merged.scene, base.scene, `${shot.definition.shotId}: no scene change`);
      assert.equal(merged.sceneDigest, base.sceneDigest, `${shot.definition.shotId}: no digest change`);
      assert.equal(merged.renderKey, base.renderKey, `${shot.definition.shotId}: no key change`);
      assert.equal(
        createRenderKey({ ...request, props: { ...request.props, ...empty.props }, frame: 5 }),
        createRenderKey({ ...request, frame: 5 }),
        `${shot.definition.shotId}: no input-key change`,
      );
    }
  });

  it('ignores raw, proposed, rejected and heuristic anchors', () => {
    const viewport = canonicalViewport('16:9');
    const variants = [
      ['proposed', approvedAnchor({ review: { status: 'proposed', actor: 'editor' } as never })],
      ['rejected', approvedAnchor({ review: { status: 'rejected', actor: 'editor' } as never })],
      ['no review', approvedAnchor({ review: undefined as never })],
      ['no source (heuristic only)', approvedAnchor({ source: undefined as never })],
      ['empty run provenance', approvedAnchor({ source: { runId: '', observationId: '', inputFingerprint: '' } as never })],
      ['not a subject', approvedAnchor({ kind: 'object' as never })],
    ] as const;
    for (const [label, anchor] of variants) {
      const result = deriveApprovedPerceptionProps({ anchors: [anchor], viewport, micros: MICROS });
      assert.deepEqual(result.props, {}, `${label} must not produce props`);
      assert.deepEqual(result.appliedAnchorIds, [], `${label} must not be applied`);
    }

    // An explicit selection scope is fail-closed when the anchor carries no selection identity.
    const noSelection = deriveApprovedPerceptionProps({
      anchors: [approvedAnchor({ selection: undefined as never })],
      viewport,
      micros: MICROS,
      selection: { kind: 'single', variantId: M3_VARIANT_SAFE_AREA },
    });
    assert.deepEqual(noSelection.props, {});
    assert.deepEqual(noSelection.appliedAnchorIds, []);
  });
});

describe('approved anchor · bounded avoidance inside the safe area', () => {
  for (const orientation of ['16:9', '9:16', '1:1'] as const) {
    it(`avoids the subject and stays inside the ${orientation} safe area`, () => {
      const viewport = canonicalViewport(orientation);
      const anchor = approvedAnchor({ bbox: CENTERED });
      const result = deriveApprovedPerceptionProps({ anchors: [anchor], viewport, micros: MICROS });
      const adaptive = adaptiveOf(result);
      assert.ok(adaptive, 'an approved anchor produces bounded avoidance props');
      const rect = adaptive.avoidRect;
      for (const key of ['x', 'y', 'width', 'height'] as const) {
        assert.ok(Number.isFinite(rect[key]) && rect[key] >= 0 && rect[key] <= 1, `${orientation}: ${key} is normalized`);
      }
      assert.ok(rect.width > 0 && rect.height > 0, 'the avoidance rect has a positive size');
      assert.ok(rect.x + rect.width <= 1 && rect.y + rect.height <= 1, 'the rect stays inside the frame');
      const safe = safeAreaOf(viewport);
      const eps = 1e-9;
      assert.ok(rect.x >= safe.left - eps && rect.y >= safe.top - eps, `${orientation}: inside the safe area (left/top)`);
      assert.ok(rect.x + rect.width <= 1 - safe.right + eps && rect.y + rect.height <= 1 - safe.bottom + eps, `${orientation}: inside the safe area (right/bottom)`);
      assert.equal(overlaps(rect, anchor.bbox), false, `${orientation}: the subject is not occluded`);
      assert.deepEqual(adaptive.anchorIds, [anchor.anchorId]);
      assert.equal(adaptive.inputHash, result.inputHash);
      assert.deepEqual(deriveApprovedPerceptionProps({ anchors: [structuredClone(anchor)], viewport: canonicalViewport(orientation), micros: MICROS }), result);
    });
  }

  it('never emits an avoidRect below the shot schema minimum extent', () => {
    const viewport = canonicalViewport('16:9');
    const anchor = approvedAnchor({ bbox: { x: 0.055, y: 0.05, width: 0.895, height: 0.9 } });
    const result = deriveApprovedPerceptionProps({ anchors: [anchor], viewport, micros: MICROS });
    assert.deepEqual(result.props, {}, 'a sub-0.01 free sliver is not a usable avoidance region');
    assert.deepEqual(result.appliedAnchorIds, []);
    for (const bbox of [{ x: 0.4, y: 0.4, width: 0.2, height: 0.2 }, { x: 0.1, y: 0.2, width: 0.3, height: 0.4 }]) {
      const derived = deriveApprovedPerceptionProps({ anchors: [approvedAnchor({ bbox })], viewport, micros: MICROS });
      const avoid = adaptiveOf(derived);
      if (avoid) {
        assert.ok(avoid.avoidRect.width >= 0.01 && avoid.avoidRect.height >= 0.01, JSON.stringify(avoid));
      }
    }
  });

  it('uses the approved override and never rewrites the anchor', () => {
    const anchor = approvedAnchor({ bbox: { x: 0.55, y: 0.15, width: 0.3, height: 0.5 }, review: { status: 'approved', actor: 'editor', overriddenFields: ['bbox'] } });
    const before = structuredClone(anchor);
    const result = deriveApprovedPerceptionProps({ anchors: [anchor], viewport: canonicalViewport('16:9'), micros: MICROS });
    const rect = adaptiveOf(result)!.avoidRect;
    assert.equal(overlaps(rect, anchor.bbox), false, 'the reviewed (overridden) bbox drives avoidance');
    assert.deepEqual(anchor, before, 'the adapter never rewrites the approved anchor or its raw provenance');
    assert.deepEqual(result.appliedAnchorIds, [anchor.anchorId]);
  });

  it('applies only the anchors that are inside their interval at this exact time', () => {
    const anchor = approvedAnchor({ startMicros: '0', endMicros: '2000000' });
    const viewport = canonicalViewport('16:9');
    assert.deepEqual(deriveApprovedPerceptionProps({ anchors: [anchor], viewport, micros: '0' }).appliedAnchorIds, [anchor.anchorId]);
    assert.deepEqual(deriveApprovedPerceptionProps({ anchors: [anchor], viewport, micros: '1999999' }).appliedAnchorIds, [anchor.anchorId]);
    assert.deepEqual(deriveApprovedPerceptionProps({ anchors: [anchor], viewport, micros: '2000000' }).appliedAnchorIds, [], 'the interval end is exclusive');
    assert.deepEqual(deriveApprovedPerceptionProps({ anchors: [anchor], viewport, micros: '2000001' }).props, {});
  });
});

describe('determinism · the hash covers every effective input', () => {
  it('is stable for identical inputs and changes for any effective difference', () => {
    const viewport = canonicalViewport('16:9');
    const anchor = approvedAnchor({ bbox: CENTERED });
    const base = deriveApprovedPerceptionProps({ anchors: [anchor], viewport, micros: MICROS });
    assert.equal(deriveApprovedPerceptionProps({ anchors: [structuredClone(anchor)], viewport: canonicalViewport('16:9'), micros: MICROS }).inputHash, base.inputHash);

    const variations: Array<[string, Partial<AdaptivePropsInput>]> = [
      ['time', { micros: '1000001' }],
      ['viewport', { viewport: canonicalViewport('9:16') }],
      ['viewport scale', { viewport: canonicalViewport('16:9', 0.5) }],
      ['bbox', { anchors: [approvedAnchor({ bbox: { x: 0.3, y: 0.3, width: 0.2, height: 0.2 } })] }],
      ['anchor id', { anchors: [approvedAnchor({ anchorId: '55555555-5555-4555-8555-555555555557' })] }],
      ['run fingerprint', { anchors: [approvedAnchor({ source: { runId: approvedAnchor().source.runId, observationId: approvedAnchor().source.observationId, inputFingerprint: `sha256:${'c'.repeat(64)}` } })] }],
      ['selection', { selection: { kind: 'single', variantId: M3_VARIANT_SAFE_AREA } }],
    ];
    for (const [label, patch] of variations) {
      const other = deriveApprovedPerceptionProps({ anchors: [anchor], viewport, micros: MICROS, ...patch });
      assert.notEqual(other.inputHash, base.inputHash, `${label} must change the adaptive input hash`);
    }
  });

  it('keeps every determinant key in the render key and determinant digest', () => {
    const request = sampleRequest('hero-kinetic-title', '16:9', 'zh');
    const input: RenderInput = { ...request, frame: 5 };
    const key = createRenderKey(input);
    const variations: Array<[string, RenderInput]> = [
      ['frame', { ...input, frame: 6 }],
      ['fps numerator', { ...input, fpsNumerator: 25 }],
      ['fps denominator', { ...input, fpsDenominator: 2 }],
      ['durationInFrames', { ...input, durationInFrames: (input.durationInFrames ?? 1) - 1 }],
      ['props', { ...input, props: { ...input.props, intensity: 0.11 } }],
      ['viewport', { ...input, viewport: canonicalViewport('9:16') }],
      ['seed', { ...input, seed: input.seed + 1 }],
      ['handoff', { ...input, handoff: { ...input.handoff, momentum: 0.2 } }],
    ];
    for (const [label, changed] of variations) assert.notEqual(createRenderKey(changed), key, `${label} must change the render key`);
    // A viewport-only change also changes the frame-independent determinant digest.
    assert.notEqual(
      renderDeterminant(shotRegistry, { ...request, viewport: canonicalViewport('9:16') }).digest,
      renderDeterminant(shotRegistry, request).digest,
    );
  });
});

describe('shot consumption · a declaring shot really uses the props', () => {
  it('has at least one library shot that declares and consumes the adaptive props key', () => {
    const consumers = LIBRARY_SHOTS.filter((shot) => {
      const properties = (shot.definition.propsSchema as { properties?: Record<string, unknown> }).properties ?? {};
      return Object.prototype.hasOwnProperty.call(properties, 'adaptive');
    });
    assert.ok(consumers.length >= 1, 'the adaptive adapter needs at least one shot that declares `adaptive` in its props schema');
    const shot = consumers[0]!;
    assert.ok(getLibraryShot(shot.definition.shotId), 'the declaring shot is a real library shot');
    const request = sampleRequest(shot.definition.shotId, '16:9', 'zh');
    const derived = deriveApprovedPerceptionProps({ anchors: [approvedAnchor({ bbox: CENTERED })], viewport: request.viewport, micros: MICROS });
    assert.notDeepEqual(derived.props, {}, 'an approved anchor yields props to consume');
    const withAdaptive = renderShotFrame({ ...request, props: { ...request.props, ...derived.props }, frame: 5 });
    const without = renderShotFrame({ ...request, frame: 5 });
    assert.notEqual(withAdaptive.sceneDigest, without.sceneDigest, 'the shot layout really reacts to the bounded props');
    assert.equal(withAdaptive.sceneDigest, renderShotFrame({ ...request, props: { ...request.props, ...derived.props }, frame: 5 }).sceneDigest, 'and does so deterministically');
  });
});

describe('render path · no clock, random source or network', () => {
  const here = path.dirname(fileURLToPath(import.meta.url));
  const roots = [path.resolve(here, '../../../packages/motion-engine/src'), path.resolve(here, '../src/perception')];
  const banned: Array<[string, RegExp]> = [
    ['Math.random', /\bMath\s*\.\s*random\s*\(/],
    ['Date.now', /\bDate\s*\.\s*now\s*\(/],
    ['new Date', /\bnew\s+Date\s*\(/],
    ['performance.now', /\bperformance\s*\.\s*now\s*\(/],
    ['fetch', /(?<![.\w])fetch\s*\(/],
    ['XMLHttpRequest', /\bXMLHttpRequest\b/],
    ['node network', /from\s+'node:(?:http|https|net|dgram|tls)'/],
  ];

  const files = (dir: string): string[] =>
    readdirSync(dir).flatMap((name) => {
      const p = path.join(dir, name);
      return statSync(p).isDirectory() ? files(p) : /\.(ts|tsx)$/.test(name) ? [p] : [];
    });

  it('keeps the motion and perception sources free of ambient state', () => {
    assert.ok(existsSync(roots[1]!), 'apps/desktop/src/perception must exist for the M3 perception lane');
    for (const root of roots) {
      for (const file of files(root!)) {
        const source = readFileSync(file, 'utf8');
        for (const [label, pattern] of banned) assert.doesNotMatch(source, pattern, `${path.relative(here, file)} uses ${label}`);
      }
    }
  });
});
