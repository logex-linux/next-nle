/**
 * QC surface for a Web Scene clip (M4 Sprint 2A v1.3, P2).
 *
 * A `web-scene` clip is never rendered through the template shot registry, so
 * neither the browser SVG audit nor the template QC path can prove anything
 * about it. Both QC panels show this blocked state instead: the verdict is
 * `blocked` (never a fabricated pass) until native admission and render
 * evidence exist.
 */
import type { ReactElement } from 'react';
import { Icon } from '../design-system/Icon';
import { WEB_SCENE_QC_BLOCKED_TEXT } from '../webscene/model';

export function WebSceneQcBlocked({ mode }: { mode: 'director' | 'native' }): ReactElement {
  return (
    <section className="insp-section qc-panel" data-qc-status="blocked" data-qc-webscene-blocked={mode}>
      <div className="insp-section-head">
        <span>{mode === 'native' ? '原生质检' : '导演质检'}</span>
        <span className="badge badge-danger" data-qc-status="blocked">
          受阻
        </span>
        <span className="section-tail">Web Scene</span>
      </div>
      <div className="insp-fields">
        <div className="insp-note is-error" role="status">
          <Icon name="warning" size={12} />
          <span>{WEB_SCENE_QC_BLOCKED_TEXT}</span>
        </div>
      </div>
    </section>
  );
}
