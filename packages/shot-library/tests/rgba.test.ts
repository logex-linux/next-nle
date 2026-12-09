/** Deterministic RGBA frames: byte stability, size validation and coverage helpers. */
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { coverage, pixelAt, renderFrameRgba, RgbaFrameError, type RgbaRasterizer } from '@next-nle/motion-engine';
import { sampleRequest } from '../src/samples';
import { renderShotFrameSvg, shotRegistry } from '../src/library';

const request = { ...sampleRequest('metric-evolution-card', '16:9', 'zh'), frame: 40 };

/** Deterministic host rasterizer: pixels derived from the SVG bytes only. */
const stable: RgbaRasterizer = async (svg, { width, height }) => {
  const out = new Uint8Array(width * height * 4);
  let h = 2166136261;
  for (let i = 0; i < svg.length; i += 1) h = Math.imul(h ^ svg.charCodeAt(i), 16777619);
  let state = h >>> 0;
  for (let i = 0; i < out.length; i += 1) {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    out[i] = i % 4 === 3 ? 255 : state & 0xff;
  }
  return out;
};

describe('deterministic RGBA frames', () => {
  it('produces byte-identical frames with an identical digest', async () => {
    const a = await renderFrameRgba(shotRegistry, request, stable, { verify: true });
    const b = await renderFrameRgba(shotRegistry, request, stable, { verify: true });
    assert.equal(a.rgbaHash, b.rgbaHash);
    assert.equal(a.svgHash, renderShotFrameSvg(request).digest);
    assert.equal(a.rgba.length, a.width * a.height * 4);
    assert.equal(a.determinant.digest, b.determinant.digest, 'frame-independent identity is stable too');
    assert.match(a.rgbaHash, /^sha256:[a-f0-9]{64}$/);
  });

  it('rejects a rasterizer that drifts between identical inputs', async () => {
    let call = 0;
    const flaky: RgbaRasterizer = async (svg, opts) => {
      const bytes = await stable(svg, opts);
      call += 1;
      if (call === 2) bytes[0] = (bytes[0]! + 1) & 0xff;
      return bytes;
    };
    await assert.rejects(renderFrameRgba(shotRegistry, request, flaky, { verify: true }), (e: RgbaFrameError) => e.code === 'NONDETERMINISTIC_FRAME');
    // Without verification the same rasterizer is accepted (it is the caller's contract).
    const unverified = await renderFrameRgba(shotRegistry, request, flaky);
    assert.equal(unverified.rgba.length, unverified.width * unverified.height * 4);
  });

  it('rejects a rasterizer with the wrong buffer size', async () => {
    await assert.rejects(renderFrameRgba(shotRegistry, request, async () => new Uint8Array(8)), (e: RgbaFrameError) => e.code === 'RASTERIZER_INVALID');
  });

  it('differs across frames and clips, and reports transparent vs opaque', async () => {
    const a = await renderFrameRgba(shotRegistry, request, stable);
    const b = await renderFrameRgba(shotRegistry, { ...request, frame: 41 }, stable);
    assert.notEqual(a.rgbaHash, b.rgbaHash);
    // Full-stage shots paint their own background; lower thirds leave the footage visible.
    const overlay = await renderFrameRgba(shotRegistry, { ...sampleRequest('speaker-lower-third', '16:9', 'zh'), frame: 30 }, stable);
    assert.equal(a.transparent, false, 'metric-evolution-card paints a full stage');
    assert.equal(overlay.transparent, true, 'speaker-lower-third is an alpha overlay');
    assert.equal(a.determinant.shotId, 'metric-evolution-card');
    assert.equal(coverage({ rgba: Uint8Array.of(0, 0, 0, 0, 1, 2, 3, 255) }), 0.5);
    assert.deepEqual(pixelAt({ rgba: Uint8Array.of(9, 8, 7, 6), width: 1 }, 0, 0), [9, 8, 7, 6]);
  });
});
