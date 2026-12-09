/**
 * Export bridge for Agent A's backend: single-frame and stepped rendering on the
 * shared render entry. A host (Tauri webview, headless Chromium, or a Node
 * worker) exposes this object as `window.__NEXT_NLE_MOTION__`; the backend
 * requests SVG frames (byte-stable, hashable) and rasterizes them — with a
 * transparent background when baking alpha MG caches.
 */
import type { RenderRequest } from '../core/input';
import type { Handoff } from '../handoff/protocol';
import { MOTION_ENGINE_VERSION, renderFrameSvg, resolveHandoffOut, type ShotRegistry } from '../runtime/render';
import type { SvgOptions } from '../scene/svg';

export const FRAME_SERVER_GLOBAL = '__NEXT_NLE_MOTION__';
export const FRAME_SERVER_PROTOCOL = 'next-nle.motion.frame-server/1';

export interface FrameServerResponse {
  protocol: typeof FRAME_SERVER_PROTOCOL;
  engineVersion: string;
  shotId: string;
  shotVersion: string;
  frame: number;
  timeMicros: string;
  width: number;
  height: number;
  transparent: boolean;
  renderKey: string;
  /** sha256 of `svg`. */
  sha256: string;
  svg: string;
  handoffOut: Handoff;
}

export interface FrameRange {
  start: number;
  /** Inclusive. */
  end: number;
  step?: number;
}

export interface FrameServer {
  readonly protocol: typeof FRAME_SERVER_PROTOCOL;
  readonly engineVersion: string;
  renderFrame(request: RenderRequest): FrameServerResponse;
  /** Stepped export: yields frames lazily so hosts can stream to an encoder. */
  renderRange(request: Omit<RenderRequest, 'frame'>, range: FrameRange): Generator<FrameServerResponse>;
  handoffOut(request: Omit<RenderRequest, 'frame'>): Handoff;
}

export function createFrameServer(registry: ShotRegistry, svgOptions: SvgOptions = {}): FrameServer {
  const one = (request: RenderRequest): FrameServerResponse => {
    const r = renderFrameSvg(registry, request, svgOptions);
    return {
      protocol: FRAME_SERVER_PROTOCOL,
      engineVersion: MOTION_ENGINE_VERSION,
      shotId: r.shotId,
      shotVersion: r.shotVersion,
      frame: r.frame,
      timeMicros: r.timeMicros,
      width: r.scene.width,
      height: r.scene.height,
      transparent: r.scene.background === null,
      renderKey: r.renderKey,
      sha256: r.digest,
      svg: r.svg,
      handoffOut: r.handoffOut,
    };
  };
  return {
    protocol: FRAME_SERVER_PROTOCOL,
    engineVersion: MOTION_ENGINE_VERSION,
    renderFrame: one,
    *renderRange(request, range) {
      const step = Math.max(1, Math.floor(range.step ?? 1));
      const end = Math.min(range.end, request.durationInFrames - 1);
      for (let frame = Math.max(0, range.start); frame <= end; frame += step) yield one({ ...request, frame });
    },
    handoffOut: (request) => resolveHandoffOut(registry, request),
  };
}
