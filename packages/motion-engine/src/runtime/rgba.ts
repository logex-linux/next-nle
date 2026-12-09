/**
 * Deterministic RGBA frames: the same request and the same rasterizer must
 * produce the same bytes. Rasterization is a host concern (WKWebView canvas,
 * headless Chromium, or Agent A's Rust rasterizer), so this module owns the
 * contract around it — the digest, the receipt, and a byte-stability check that
 * fails loudly instead of caching a frame that drifts.
 */
import type { RenderRequest } from '../core/input';
import { renderFrameSvg, type ShotRegistry } from './render';
import { renderDeterminant, rgbaDigest, type RenderDeterminant } from './determinant';

export type RgbaRasterizer = (svg: string, options: { width: number; height: number; background: string | null }) => Promise<Uint8Array>;

export interface RgbaFrame {
  shotId: string;
  frame: number;
  timeMicros: string;
  width: number;
  height: number;
  transparent: boolean;
  /** sha256 of the SVG bytes (identical for preview and export). */
  svgHash: string;
  /** sha256 of the raw straight RGBA8 bytes. */
  rgbaHash: string;
  rgba: Uint8Array;
  /** Frame-independent identity, so a cache entry can be filed under it. */
  determinant: RenderDeterminant;
}

export class RgbaFrameError extends Error {
  readonly code: 'NONDETERMINISTIC_FRAME' | 'RASTERIZER_INVALID';
  constructor(code: RgbaFrameError['code'], message: string) {
    super(message);
    this.name = 'RgbaFrameError';
    this.code = code;
  }
}

/**
 * Renders one frame and rasterizes it to straight RGBA8. With `verify`, the
 * frame is rasterized twice and both byte streams must hash identically; a
 * mismatch means the cache key would describe drifting pixels.
 */
export async function renderFrameRgba(
  registry: ShotRegistry,
  request: RenderRequest,
  rasterize: RgbaRasterizer,
  options: { verify?: boolean; background?: string | null } = {},
): Promise<RgbaFrame> {
  const svg = renderFrameSvg(registry, request);
  const { frame: _frame, ...withoutFrame } = request;
  void _frame;
  const width = svg.scene.width;
  const height = svg.scene.height;
  const transparent = svg.scene.background === null;
  const background = options.background ?? (transparent ? null : svg.scene.background);
  const expected = width * height * 4;

  const once = async (): Promise<Uint8Array> => {
    const bytes = await rasterize(svg.svg, { width, height, background });
    if (bytes.length !== expected) {
      throw new RgbaFrameError('RASTERIZER_INVALID', `rasterizer returned ${bytes.length} bytes, expected ${expected} (${width}×${height} RGBA8)`);
    }
    return bytes;
  };

  const first = await once();
  const rgbaHash = rgbaDigest(first);
  if (options.verify) {
    const second = await once();
    const again = rgbaDigest(second);
    if (again !== rgbaHash) {
      throw new RgbaFrameError('NONDETERMINISTIC_FRAME', `${request.shotId} frame ${request.frame} rasterized to two different images (${rgbaHash} vs ${again})`);
    }
  }
  return {
    shotId: svg.shotId,
    frame: svg.frame,
    timeMicros: svg.timeMicros,
    width,
    height,
    transparent,
    svgHash: svg.digest,
    rgbaHash,
    rgba: first,
    determinant: renderDeterminant(registry, withoutFrame),
  };
}

/** Samples one pixel as straight RGBA (test and QC helper). */
export function pixelAt(frame: Pick<RgbaFrame, 'rgba' | 'width'>, x: number, y: number): [number, number, number, number] {
  const i = (y * frame.width + x) * 4;
  return [frame.rgba[i] ?? 0, frame.rgba[i + 1] ?? 0, frame.rgba[i + 2] ?? 0, frame.rgba[i + 3] ?? 0];
}

/** Fraction of pixels with alpha > 0 — the cheap "is anything actually on stage" check. */
export function coverage(frame: Pick<RgbaFrame, 'rgba'>): number {
  let opaque = 0;
  for (let i = 3; i < frame.rgba.length; i += 4) if (frame.rgba[i]! > 0) opaque += 1;
  return frame.rgba.length ? opaque / (frame.rgba.length / 4) : 0;
}
