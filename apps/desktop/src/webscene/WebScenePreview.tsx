// Adapted from OpenFilm (MIT License, Copyright (c) 2026 OpenFilm contributors); see THIRD_PARTY_NOTICES.md.
/**
 * Web Scene preview (M4 Sprint 2A v1.3).
 *
 * A `web-scene` clip is never rendered through the template shot registry: the
 * browser preview can only show the single-file HTML document inside a
 * sandboxed iframe (`allow-scripts`, never `allow-same-origin`) with a strict
 * CSP, or an explicit placeholder when the document bytes are not available.
 * The placeholder is not a render: only `motion.webscene.render` produces
 * admitted frames, and this component never claims them.
 */
import type { ReactElement } from 'react';
import type { MgClip, Project } from '@next-nle/contracts';
import { isWebSceneClip, WEB_SCENE_PENDING_TEXT, webSceneCtx, webSceneSrcDoc } from './model';

export interface WebScenePreviewProps {
  clip: MgClip;
  project: Project;
  /** Absolute timeline position, canonical i64 microseconds. */
  frameMicros: string;
  /** The self-contained scene HTML bytes, when the caller has them. */
  sceneHtml?: string;
  width?: number;
  height?: number;
}

export function WebScenePreview({ clip, project, frameMicros, sceneHtml, width, height }: WebScenePreviewProps): ReactElement | null {
  if (!isWebSceneClip(clip)) return null;
  if (!sceneHtml) {
    return (
      <div
        className="webscene-preview is-pending"
        data-webscene-preview="pending"
        role="status"
        style={{ width: width ?? '100%', height: height ?? '100%', display: 'grid', placeItems: 'center', padding: 12, textAlign: 'center' }}
      >
        <span>{WEB_SCENE_PENDING_TEXT}</span>
      </div>
    );
  }
  const ctx = webSceneCtx(project, clip, frameMicros);
  return (
    <iframe
      className="webscene-preview is-sandbox"
      data-webscene-preview="sandbox"
      title="Web Scene Preview"
      sandbox="allow-scripts"
      srcDoc={webSceneSrcDoc(sceneHtml, ctx)}
      style={{ width: width ?? '100%', height: height ?? '100%', border: 0 }}
    />
  );
}
