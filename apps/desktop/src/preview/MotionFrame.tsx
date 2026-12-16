/** Renders one MG frame through the shared entry and mounts the SVG bytes directly (no reconciliation). */
import { memo, useEffect, useMemo, useRef } from 'react';
import { MotionRenderError, sceneToSvg, type RenderRequest } from '@next-nle/motion-engine';
import { renderShotFrame } from '@next-nle/shot-library';

export interface MotionFrameResult {
  svg: string | null;
  error: string | null;
  transparent: boolean;
}

/** The preview path: renderShotFrame (shared entry) → sceneToSvg (shared serializer). */
export function renderPreviewSvg(request: RenderRequest): MotionFrameResult {
  if (request.shotId === 'web-scene') {
    // A Web Scene is never rendered through the template shot registry: it needs
    // native admission (`motion.webscene.render`), and the preview shows a placeholder.
    return { svg: null, error: 'WEB_SCENE_REQUIRES_NATIVE_ADMISSION：Web Scene 不走模板渲染', transparent: true };
  }
  try {
    const r = renderShotFrame(request);
    return { svg: sceneToSvg(r.scene), error: null, transparent: r.scene.background === null };
  } catch (e) {
    const message = e instanceof MotionRenderError ? `${e.code}: ${e.message}` : (e as Error).message;
    return { svg: null, error: message, transparent: true };
  }
}

export const MotionFrame = memo(function MotionFrame({ request, className, onError }: { request: RenderRequest; className?: string; onError?: (message: string | null) => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const key = useMemo(() => JSON.stringify(request), [request]);
  // Re-render only when the serialized request changes (stable across identical frames).
  const result = useMemo(() => renderPreviewSvg(JSON.parse(key) as RenderRequest), [key]);
  useEffect(() => {
    if (ref.current) ref.current.innerHTML = result.svg ?? '';
    onError?.(result.error);
  }, [result, onError]);
  return <div ref={ref} className={`motion-frame${className ? ` ${className}` : ''}`} data-error={result.error ? 'true' : undefined} />;
});
