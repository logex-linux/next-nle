/**
 * M4 Sprint 2B · P1-07 effective props + MgKey v1.3 fields.
 *
 * Proves the template override surface end to end at the engine level:
 * `resolveTemplateEffectiveProps` merges only `target: 'template'` overrides,
 * never mutates the raw props, validates structural keys and the merged
 * schema, and leaves clips without overrides byte-identical. `mgKeyOf` /
 * `mgCacheKey` add the v1.3 `overrides` / `webScene` fields only when present,
 * so every legacy key hash stays exactly what it was (the expected digests
 * below are computed from the canonical JSON literal with node:crypto, i.e.
 * independently of the engine helpers, mirroring Rust `MgKey::hash` epoch 3).
 */
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { describe, it } from 'node:test';
import {
  applyTemplateOverrides,
  canonicalJson,
  mgCacheKey,
  mgKeyOf,
  resolveTemplateEffectiveProps,
  validateWebSceneOverrides,
  WebSceneError,
  type RenderDeterminant,
  type SchemaNode,
  type WebSceneOverride,
} from '../src/index';

const PROPS_SCHEMA: SchemaNode = {
  type: 'object',
  additionalProperties: false,
  required: ['title'],
  properties: {
    title: { type: 'string', minLength: 1, maxLength: 60 },
    subtitle: { type: 'string', maxLength: 90 },
    intensity: { type: 'number', minimum: 0, maximum: 1 },
    depthLayer: { type: 'string', enum: ['above_subject', 'behind_subject'] },
    tracking: { type: 'object' },
    adaptive: { type: 'object' },
  },
};

const RAW_PROPS = { title: '从素材到成片，一条命令。', intensity: 0.7 };
const TEMPLATE_TITLE: WebSceneOverride = { target: 'template', key: 'title', property: 'value', value: 'Effective title' };
const SCENE_TEXT: WebSceneOverride = { target: 'scene', key: 'headline', property: 'text', value: 'Hello' };

function isOverrideInvalid(fn: () => unknown): boolean {
  return (() => {
    try {
      fn();
      return false;
    } catch (e) {
      return e instanceof WebSceneError && e.code === 'OVERRIDE_INVALID';
    }
  })();
}

describe('template effective props (P1-07)', () => {
  it('applies a valid template override without mutating the raw props', () => {
    const raw = { ...RAW_PROPS };
    const snapshot = structuredClone(raw);
    const effective = resolveTemplateEffectiveProps(raw, [TEMPLATE_TITLE], PROPS_SCHEMA);
    assert.equal(effective.title, 'Effective title');
    assert.equal(effective.intensity, 0.7);
    assert.deepEqual(raw, snapshot, 'raw clip props must never be mutated');
    assert.notEqual(effective, raw, 'the result is a new object');
  });

  it('keeps the raw props untouched for a clip without overrides (no schema validation, no new bytes)', () => {
    // A legacy clip whose props predate a schema tightening must still render:
    // with no overrides nothing is validated and the shallow copy is equal.
    const legacy = { title: 'Legacy' } as Record<string, unknown>;
    assert.deepEqual(resolveTemplateEffectiveProps(legacy, undefined, PROPS_SCHEMA), legacy);
    assert.deepEqual(resolveTemplateEffectiveProps(legacy, [], PROPS_SCHEMA), legacy);
    // An out-of-schema legacy value is *not* rejected when no template override applies.
    const weird = { title: '', extra: true } as Record<string, unknown>;
    assert.deepEqual(resolveTemplateEffectiveProps(weird, [SCENE_TEXT], PROPS_SCHEMA), weird);
  });

  it('ignores scene overrides (they address the Web Scene DOM, never template props)', () => {
    const effective = resolveTemplateEffectiveProps(RAW_PROPS, [SCENE_TEXT], PROPS_SCHEMA);
    assert.deepEqual(effective, RAW_PROPS);
    assert.notEqual(effective, RAW_PROPS);
    const mixed = resolveTemplateEffectiveProps(RAW_PROPS, [SCENE_TEXT, TEMPLATE_TITLE], PROPS_SCHEMA);
    assert.equal(mixed.title, 'Effective title');
  });

  it('rejects an undeclared prop key', () => {
    assert.ok(isOverrideInvalid(() => resolveTemplateEffectiveProps(RAW_PROPS, [{ target: 'template', key: 'nope', property: 'value', value: 'x' }], PROPS_SCHEMA)));
  });

  it('rejects structural prop keys (depthLayer / tracking / adaptive)', () => {
    for (const key of ['depthLayer', 'tracking', 'adaptive']) {
      assert.ok(
        isOverrideInvalid(() => resolveTemplateEffectiveProps(RAW_PROPS, [{ target: 'template', key, property: 'value', value: 'x' }], PROPS_SCHEMA)),
        `structural key ${key} must not be overridable`,
      );
    }
  });

  it('rejects a template override that sets any property other than "value"', () => {
    assert.ok(isOverrideInvalid(() => resolveTemplateEffectiveProps(RAW_PROPS, [{ target: 'template', key: 'title', property: 'text', value: 'x' }], PROPS_SCHEMA)));
  });

  it('rejects a merged value that violates the shot propsSchema', () => {
    // `intensity` is a 0..1 number; a string fails the merged-schema check.
    assert.ok(isOverrideInvalid(() => resolveTemplateEffectiveProps(RAW_PROPS, [{ target: 'template', key: 'intensity', property: 'value', value: 'loud' }], PROPS_SCHEMA)));
    // `title` has maxLength 60.
    assert.ok(
      isOverrideInvalid(() =>
        resolveTemplateEffectiveProps(RAW_PROPS, [{ target: 'template', key: 'title', property: 'value', value: 'x'.repeat(61) }], PROPS_SCHEMA),
      ),
    );
  });

  it('rejects duplicate (target, key, property) entries and non-array overrides', () => {
    assert.ok(isOverrideInvalid(() => resolveTemplateEffectiveProps(RAW_PROPS, [TEMPLATE_TITLE, { ...TEMPLATE_TITLE }], PROPS_SCHEMA)));
    assert.ok(isOverrideInvalid(() => resolveTemplateEffectiveProps(RAW_PROPS, { target: 'template' }, PROPS_SCHEMA)));
    assert.ok(isOverrideInvalid(() => resolveTemplateEffectiveProps(RAW_PROPS, ['title'], PROPS_SCHEMA)));
  });

  it('keeps applyTemplateOverrides and validateWebSceneOverrides behaviour intact', () => {
    const overrides = validateWebSceneOverrides([SCENE_TEXT, TEMPLATE_TITLE]);
    assert.equal(overrides.length, 2);
    const set = overrides.filter((o) => o.target === 'template');
    assert.equal(applyTemplateOverrides(RAW_PROPS, set, PROPS_SCHEMA).title, 'Effective title');
    assert.deepEqual(applyTemplateOverrides(RAW_PROPS, [], PROPS_SCHEMA), RAW_PROPS);
  });
});

const SOURCE_HASH = `sha256:${'ab'.repeat(32)}`;
const DETERMINANT: RenderDeterminant = {
  format: 'next-nle.mg.determinant/1',
  determinantVersion: 1,
  engine: 'motion-engine/1',
  shotId: 'hero-kinetic-title',
  shotVersion: '1.0.0',
  props: { title: 'A' },
  viewport: { width: 1920, height: 1080, orientation: '16:9', safeArea: { top: 0, right: 0, bottom: 0, left: 0 } },
  seed: 1,
  fps: { numerator: 30, denominator: 1 },
  durationInFrames: 30,
  durationMicros: '1000000',
  handoffIn: { focusX: 0.5, focusY: 0.5, momentum: 0.5 },
  handoffOut: { focusX: 0.5, focusY: 0.5, momentum: 0.3 },
  handoffFrame: 29,
  digest: 'deadbeef',
};

/** Rust `MgKey::hash` = sha256(canonical_json({"version":3,"determinants":MgKey})), `sha256:`-prefixed. */
function rustHash(canonicalDeterminants: string): string {
  return `sha256:${createHash('sha256').update(canonicalDeterminants).digest('hex')}`;
}

const LEGACY_CANONICAL =
  '{"determinants":{"codec":"ffv1","durationMicros":"1000000","fps":{"denominator":1,"numerator":30},"handoffIn":{"focusX":0.5,"focusY":0.5,"momentum":0.5},"handoffOut":{"focusX":0.5,"focusY":0.5,"momentum":0.3},"props":{"title":"A"},"seed":1,"shotId":"hero-kinetic-title","sourceHash":"' +
  SOURCE_HASH +
  '","viewport":{"height":1080,"orientation":"16:9","safeArea":{"bottom":0,"left":0,"right":0,"top":0},"width":1920}},"version":3}';

const OVERRIDES_CANONICAL =
  '{"determinants":{"codec":"ffv1","durationMicros":"1000000","fps":{"denominator":1,"numerator":30},"handoffIn":{"focusX":0.5,"focusY":0.5,"momentum":0.5},"handoffOut":{"focusX":0.5,"focusY":0.5,"momentum":0.3},"overrides":[{"key":"title","property":"value","target":"template","value":"B"}],"props":{"title":"A"},"seed":1,"shotId":"hero-kinetic-title","sourceHash":"' +
  SOURCE_HASH +
  '","viewport":{"height":1080,"orientation":"16:9","safeArea":{"bottom":0,"left":0,"right":0,"top":0},"width":1920}},"version":3}';

describe('MgKey v1.3 fields (overrides / webScene)', () => {
  const OVERRIDES = [{ target: 'template', key: 'title', property: 'value', value: 'B' }];

  it('omits overrides/webScene for a legacy key and reproduces the Rust epoch-3 hash', () => {
    const key = mgKeyOf({ determinant: DETERMINANT, sourceHash: SOURCE_HASH });
    assert.ok(!('overrides' in key), 'a legacy key must never carry an overrides field');
    assert.ok(!('webScene' in key), 'a legacy key must never carry a webScene field');
    assert.equal(canonicalJson({ version: 3, determinants: key }), LEGACY_CANONICAL);
    assert.equal(mgCacheKey({ determinant: DETERMINANT, sourceHash: SOURCE_HASH }), rustHash(LEGACY_CANONICAL));
  });

  it('keeps the legacy key byte-identical for an empty overrides array and for lossless', () => {
    const legacy = mgKeyOf({ determinant: DETERMINANT, sourceHash: SOURCE_HASH });
    assert.deepEqual(mgKeyOf({ determinant: DETERMINANT, sourceHash: SOURCE_HASH, overrides: [] }), legacy);
    assert.equal(
      mgCacheKey({ determinant: DETERMINANT, sourceHash: SOURCE_HASH, overrides: [] }),
      mgCacheKey({ determinant: DETERMINANT, sourceHash: SOURCE_HASH }),
    );
    // `lossless` aliases to `ffv1` in the hash (as in Rust), in both lanes.
    assert.equal(
      mgCacheKey({ determinant: DETERMINANT, sourceHash: SOURCE_HASH, codec: 'lossless' }),
      mgCacheKey({ determinant: DETERMINANT, sourceHash: SOURCE_HASH, codec: 'ffv1' }),
    );
    assert.equal(mgCacheKey({ determinant: DETERMINANT, sourceHash: SOURCE_HASH, codec: 'ffv1' }), rustHash(LEGACY_CANONICAL));
  });

  it('carries non-empty overrides into the key and the hash, and the hash is stable', () => {
    const key = mgKeyOf({ determinant: DETERMINANT, sourceHash: SOURCE_HASH, overrides: OVERRIDES });
    assert.deepEqual(key.overrides, OVERRIDES);
    assert.ok(!('webScene' in key));
    assert.equal(canonicalJson({ version: 3, determinants: key }), OVERRIDES_CANONICAL);
    const digest = mgCacheKey({ determinant: DETERMINANT, sourceHash: SOURCE_HASH, overrides: OVERRIDES });
    assert.equal(digest, rustHash(OVERRIDES_CANONICAL));
    assert.notEqual(digest, mgCacheKey({ determinant: DETERMINANT, sourceHash: SOURCE_HASH }));
    // Rebuilding the inputs (fresh objects, different insertion order) repeats the digest.
    const again = mgCacheKey({
      determinant: structuredClone(DETERMINANT),
      sourceHash: SOURCE_HASH,
      overrides: [{ value: 'B', property: 'value', key: 'title', target: 'template' }],
    });
    assert.equal(again, digest);
    // The caller's array is copied, never shared or mutated.
    assert.notEqual(key.overrides, OVERRIDES);
  });

  it('carries the Web Scene identity when supplied', () => {
    const webScene = {
      path: 'scenes/intro.html',
      sha256: `sha256:${'11'.repeat(32)}`,
      contextHash: `sha256:${'22'.repeat(32)}`,
      overridesHash: `sha256:${'33'.repeat(32)}`,
    };
    const key = mgKeyOf({ determinant: DETERMINANT, sourceHash: SOURCE_HASH, webScene });
    assert.deepEqual(key.webScene, webScene);
    const withScene = mgCacheKey({ determinant: DETERMINANT, sourceHash: SOURCE_HASH, webScene });
    assert.notEqual(withScene, mgCacheKey({ determinant: DETERMINANT, sourceHash: SOURCE_HASH }));
    assert.equal(withScene, mgCacheKey({ determinant: structuredClone(DETERMINANT), sourceHash: SOURCE_HASH, webScene: { ...webScene } }));
  });
});
