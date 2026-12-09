/**
 * Determinant + MG cache key: frame-independent, stable, and byte-identical to
 * Agent A's `MgKey::hash` (crates/nle-media/src/mg.rs, MG_CACHE_EPOCH = 3).
 *
 * The expected keys here are recomputed with Node's own crypto over an
 * independent canonical-JSON implementation, so a bug in our canonicalizer or
 * SHA-256 cannot make the test agree with itself.
 */
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { describe, it } from 'node:test';
import {
  canonicalJson,
  DETERMINANT_VERSION,
  MG_CACHE_EPOCH,
  mgCacheKey,
  mgKeyOf,
  renderDeterminant,
  renderFrame,
  rgbaDigest,
  sha256,
  type RenderDeterminant,
  type RenderRequest,
} from '@next-nle/motion-engine';
import { sampleRequest } from '../src/samples';
import { shotRegistry } from '../src/library';

/** Independent canonical JSON: sort keys recursively, no whitespace, Rust-compatible scalars. */
function rustCanonical(value: unknown): string {
  if (value === null) return 'null';
  if (typeof value === 'number') {
    if (!Number.isFinite(value)) throw new Error('non-finite');
    // serde_json prints integral f64 as `1.0`; determinants must stay integral.
    return Number.isInteger(value) ? String(value) : JSON.stringify(value);
  }
  if (typeof value === 'string' || typeof value === 'boolean') return JSON.stringify(value);
  if (Array.isArray(value)) return `[${value.map(rustCanonical).join(',')}]`;
  const entries = Object.entries(value as Record<string, unknown>).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
  return `{${entries.map(([k, v]) => `${JSON.stringify(k)}:${rustCanonical(v)}`).join(',')}}`;
}

const rustDigest = (value: unknown) => `sha256:${createHash('sha256').update(rustCanonical(value), 'utf8').digest('hex')}`;

const registry = shotRegistry;
const base = sampleRequest('hero-kinetic-title', '16:9', 'zh');

function determinantOf(patch: Partial<RenderRequest> = {}): RenderDeterminant {
  return renderDeterminant(registry, { ...base, ...patch } as Omit<RenderRequest, 'frame'>);
}

describe('render determinant', () => {
  it('is identical across repeated evaluation and independent of the frame', () => {
    const a = determinantOf();
    const b = determinantOf();
    assert.equal(a.digest, b.digest);
    assert.deepEqual(a, b);
    // Rendering the same clip's first and last frame yields the same outgoing handoff identity.
    const first = renderFrame(registry, { ...base, frame: 0 });
    const last = renderFrame(registry, { ...base, frame: base.durationInFrames - 1 });
    assert.equal(a.handoffOut.focusX, last.handoffOut.focusX);
    assert.equal(a.handoffOut.momentum, last.handoffOut.momentum);
    assert.notEqual(first.sceneDigest, last.sceneDigest, 'frames still differ where motion differs');
  });

  it('matches an independent canonical-JSON + SHA-256 implementation', () => {
    const d = determinantOf();
    const expected = rustDigest({
      version: DETERMINANT_VERSION,
      determinants: {
        engine: d.engine,
        shotId: d.shotId,
        shotVersion: d.shotVersion,
        props: d.props,
        viewport: d.viewport,
        seed: d.seed,
        fps: d.fps,
        durationInFrames: d.durationInFrames,
        durationMicros: d.durationMicros,
        handoffIn: d.handoffIn,
        handoffOut: d.handoffOut,
      },
    });
    assert.equal(d.digest, expected);
    assert.equal(canonicalJson({ b: 1, a: [2, { d: 3, c: 4 }] }), '{"a":[2,{"c":4,"d":3}],"b":1}');
    assert.equal(sha256('abc'), 'sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad');
  });

  it('carries the clip values, not merged shot defaults', () => {
    const raw = { ...base, props: { title: '只传一个字段' } };
    const d = renderDeterminant(registry, raw as Omit<RenderRequest, 'frame'>);
    // A validates MgKey against the clip field by field: extra default keys would never match.
    assert.deepEqual(d.props, { title: '只传一个字段' });
    const effective = renderFrame(registry, { ...raw, frame: 0 }).props;
    assert.ok(Object.keys(effective).length > 1, 'defaults are still merged for rendering');
    assert.ok(Number(d.durationMicros) > 0);
    assert.match(d.durationMicros, /^\d+$/);
  });

  it('changes with every determinant input', () => {
    const seen = new Map<string, string>();
    const record = (label: string, d: RenderDeterminant) => {
      for (const [other, digest] of seen) assert.notEqual(digest, d.digest, `${label} must differ from ${other}`);
      seen.set(label, d.digest);
    };
    record('base', determinantOf());
    record('props', determinantOf({ props: { ...base.props, title: '另一个标题' } }));
    record('seed', determinantOf({ seed: (base.seed + 1) >>> 0 }));
    record('duration', determinantOf({ durationInFrames: base.durationInFrames - 1 }));
    record('fps', determinantOf({ fpsNumerator: 24, fpsDenominator: 1 }));
    record('viewport', determinantOf({ viewport: { ...base.viewport, width: 1920, height: 1200 } }));
    record('safeArea', determinantOf({ viewport: { ...base.viewport, safeArea: { top: 0.1, right: 0.05, bottom: 0.05, left: 0.05 } } }));
    record('handoff', determinantOf({ handoff: { ...base.handoff, focusX: 0.2 } }));
    assert.equal(seen.size, 8);
  });
});

describe('MG cache key', () => {
  const sourceHash = `sha256:${'a1'.repeat(32)}`;

  it('is sha256 over {version: 3, determinants} — the exact Rust formula', () => {
    const d = determinantOf();
    const key = mgKeyOf({ determinant: d, sourceHash });
    assert.deepEqual(Object.keys(key), ['shotId', 'sourceHash', 'props', 'viewport', 'seed', 'handoffIn', 'handoffOut', 'codec', 'fps', 'durationMicros']);
    assert.equal(mgCacheKey({ determinant: d, sourceHash }), rustDigest({ version: MG_CACHE_EPOCH, determinants: key }));
    assert.equal(MG_CACHE_EPOCH, 3);
  });

  it('aliases lossless to ffv1 and keeps every other profile distinct', () => {
    const d = determinantOf();
    assert.equal(mgCacheKey({ determinant: d, sourceHash, codec: 'lossless' }), mgCacheKey({ determinant: d, sourceHash, codec: 'ffv1' }));
    const profiles = (['preferred', 'hevc-alpha', 'prores4444', 'ffv1'] as const).map((codec) => mgCacheKey({ determinant: d, sourceHash, codec }));
    assert.equal(new Set(profiles).size, 4);
  });

  it('changes with the source hash and every frame-independent input', () => {
    const d = determinantOf();
    assert.notEqual(mgCacheKey({ determinant: d, sourceHash }), mgCacheKey({ determinant: d, sourceHash: `sha256:${'b2'.repeat(32)}` }));
    assert.notEqual(mgCacheKey({ determinant: d, sourceHash }), mgCacheKey({ determinant: determinantOf({ seed: 7 }), sourceHash }));
  });

  it('keeps integral numbers integral so Rust serde reads them as i64', () => {
    const json = canonicalJson(mgKeyOf({ determinant: determinantOf(), sourceHash }));
    assert.doesNotMatch(json, /\d+\.0[,}]/, 'an integral float would serialize as 1.0 in Rust and fork the key');
  });
});

describe('RGBA digest', () => {
  it('hashes the raw bytes', () => {
    const bytes = Uint8Array.from([0, 1, 2, 253, 254, 255]);
    assert.equal(rgbaDigest(bytes), `sha256:${createHash('sha256').update(Buffer.from(bytes)).digest('hex')}`);
    assert.notEqual(rgbaDigest(bytes), rgbaDigest(Uint8Array.from([0, 1, 2, 253, 254, 0])));
  });
});
