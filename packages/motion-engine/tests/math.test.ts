import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { describe, it } from 'node:test';
import Ajv from 'ajv';
import {
  canonicalJson,
  contrastRatio,
  createRng,
  cubicBezier,
  Easing,
  ensureContrast,
  hash32,
  interpolate,
  random01,
  sha256,
  spring,
  springSettleFrames,
  settledSpring,
  SpringPresets,
  validateSchema,
  applyDefaults,
  frameToMicros,
  durationInFramesFromMicros,
  microsToFrame,
  PALETTES,
  stageBackdrop,
  type SchemaNode,
} from '../src/index';

describe('seeded randomness', () => {
  it('is a pure function of seed and keys', () => {
    assert.equal(random01(42, 'a', 3), random01(42, 'a', 3));
    assert.notEqual(random01(42, 'a', 3), random01(43, 'a', 3));
    assert.notEqual(hash32(1, 'x'), hash32(1, 'y'));
    // Golden values pin the algorithm so a refactor cannot silently change output.
    assert.equal(hash32(42, 'hero', 0), 3741951492);
    const rng = createRng(7);
    const first = [rng(), rng(), rng()].map((v) => v.toFixed(8));
    assert.deepEqual(first, ['0.01170475', '0.06195826', '0.97690763']);
  });

  it('stays in [0, 1)', () => {
    for (let i = 0; i < 2000; i += 1) {
      const v = random01(i, 'range', i * 7);
      assert.ok(v >= 0 && v < 1);
    }
  });
});

describe('easing and springs', () => {
  it('cubic-bezier hits endpoints and matches CSS ease midpoint', () => {
    const ease = cubicBezier(0.25, 0.1, 0.25, 1);
    assert.equal(ease(0), 0);
    assert.equal(ease(1), 1);
    assert.ok(Math.abs(ease(0.5) - 0.8024033877399112) < 1e-4);
    for (const fn of Object.values(Easing)) {
      assert.ok(Math.abs(fn(0)) < 1e-9);
      assert.ok(Math.abs(fn(1) - 1) < 1e-9);
    }
  });

  it('interpolates and clamps', () => {
    assert.equal(interpolate(5, [0, 10], [0, 100]), 50);
    assert.equal(interpolate(-5, [0, 10], [0, 100]), 0);
    assert.equal(interpolate(15, [0, 10], [0, 100]), 100);
    assert.equal(interpolate(15, [0, 10, 20], [0, 100, 0]), 50);
    assert.throws(() => interpolate(1, [0], [0]));
  });

  it('springs settle deterministically and settledSpring lands exactly', () => {
    const settle = springSettleFrames(30, SpringPresets.snappy);
    assert.ok(settle > 3 && settle < 60, `settle ${settle}`);
    assert.equal(spring({ frame: 0, fps: 30 }), 0);
    assert.ok(Math.abs(spring({ frame: 120, fps: 30 }) - 1) < 1e-3);
    const bouncy = Array.from({ length: 40 }, (_, f) => spring({ frame: f, fps: 30, config: SpringPresets.bouncy }));
    assert.ok(Math.max(...bouncy) > 1, 'bouncy spring overshoots');
    assert.equal(settledSpring({ frame: 20, fps: 30, endFrame: 20, config: SpringPresets.bouncy }), 1);
  });
});

describe('time conversion', () => {
  it('uses exact rational arithmetic', () => {
    assert.equal(frameToMicros(30, 30000, 1001), '1001000');
    assert.equal(frameToMicros(0, 30, 1), '0');
    assert.equal(microsToFrame('1001000', 30000, 1001), 30);
    assert.equal(durationInFramesFromMicros('2000000', 30, 1), 60);
    assert.equal(durationInFramesFromMicros('2000001', 30, 1), 61);
  });
});

describe('sha256', () => {
  it('matches node:crypto for ASCII, CJK and long inputs', () => {
    for (const text of ['', 'abc', '从素材到成片，一条命令。', 'x'.repeat(1000), '😀 emoji']) {
      const expected = createHash('sha256').update(text, 'utf8').digest('hex');
      assert.equal(sha256(text), `sha256:${expected}`);
    }
  });

  it('canonical JSON sorts keys recursively', () => {
    assert.equal(canonicalJson({ b: 1, a: { d: [1, { z: 1, y: 2 }], c: null } }), '{"a":{"c":null,"d":[1,{"y":2,"z":1}]},"b":1}');
  });
});

describe('schema-lite validator', () => {
  const schema: SchemaNode = {
    type: 'object',
    additionalProperties: false,
    required: ['title', 'count'],
    properties: {
      title: { type: 'string', minLength: 1, maxLength: 8 },
      count: { type: 'integer', minimum: 0, maximum: 5 },
      color: { type: 'string', pattern: '^#[a-fA-F0-9]{6}$', default: '#5B8CFF' },
      mode: { type: 'string', enum: ['a', 'b'] },
      steps: { type: 'array', minItems: 1, maxItems: 3, items: { type: 'object', required: ['label'], properties: { label: { type: 'string' } } } },
    },
  };
  const ajv = new Ajv({ allErrors: true, strict: false });
  const ajvValidate = ajv.compile(schema);
  const cases: unknown[] = [
    { title: '中文标题', count: 2 },
    { title: '', count: 2 },
    { title: 'toolongtitle', count: 2 },
    { title: 'ok', count: 2.5 },
    { title: 'ok', count: 9 },
    { title: 'ok', count: 1, color: 'blue' },
    { title: 'ok', count: 1, mode: 'c' },
    { title: 'ok', count: 1, extra: true },
    { title: 'ok', count: 1, steps: [] },
    { title: 'ok', count: 1, steps: [{ label: 'x' }, { nolabel: 1 }] },
    { count: 1 },
    'not-an-object',
  ];
  it('agrees with Ajv on pass/fail for representative cases', () => {
    for (const value of cases) {
      assert.equal(validateSchema(schema, value).length === 0, ajvValidate(value), JSON.stringify(value));
    }
  });
  it('applies defaults without overwriting', () => {
    assert.deepEqual(applyDefaults(schema, { title: 'a', count: 1 }), { title: 'a', count: 1, color: '#5B8CFF' });
    assert.deepEqual(applyDefaults(schema, { title: 'a', count: 1, color: '#000000' }), { title: 'a', count: 1, color: '#000000' });
  });
});

describe('palettes', () => {
  it('meet WCAG ratios for every text role on stage and surfaces', () => {
    for (const p of Object.values(PALETTES)) {
      const backdrop = stageBackdrop(p);
      assert.ok(contrastRatio(p.ink, backdrop) >= 7, `${p.id} ink on stage`);
      assert.ok(contrastRatio(p.inkMuted, backdrop) >= 4.5, `${p.id} muted on stage`);
      assert.ok(contrastRatio(p.inkSubtle, p.surface) >= 4.5, `${p.id} subtle on surface ${contrastRatio(p.inkSubtle, p.surface)}`);
      assert.ok(contrastRatio(p.inkSubtle, backdrop) >= 4.5, `${p.id} subtle on stage ${contrastRatio(p.inkSubtle, backdrop)}`);
      assert.ok(contrastRatio(p.ink, p.surfaceRaised) >= 7, `${p.id} ink on raised`);
      assert.ok(contrastRatio(p.accentInk, p.accent) >= 4.5, `${p.id} accent ink ${contrastRatio(p.accentInk, p.accent)}`);
      assert.ok(contrastRatio(p.accent, backdrop) >= 3, `${p.id} accent as large text`);
    }
  });
  it('ensureContrast reaches the target ratio', () => {
    const fixed = ensureContrast('#777777', '#808080', 4.5);
    assert.ok(contrastRatio(fixed, '#808080') >= 4.5 || fixed === '#000000' || fixed === '#FFFFFF');
  });
});
