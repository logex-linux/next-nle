/**
 * Perception review panel (M3 · C01): a read-only list of the sourced anchors
 * the frozen read model exposes, so raw run truth sits next to review state.
 *
 * Display only: no backend call, no project write, no clock / random / network
 * input. Raw confidence, classification and run / observation identity come
 * straight from `anchorObservations`; the review word is derived from the
 * committed status, so an observation without an explicit approval never reads
 * as approved.
 */
import type { ReactElement } from 'react';
import type { Project } from '@next-nle/contracts';
import { anchorObservations, type AnchorObservationView } from './view';

const MISSING = '—';

/** Only an explicitly committed approval may show the approved token. */
function reviewLabel(view: AnchorObservationView): string {
  const status = view.review?.status;
  if (status === 'approved') return '已批准 · approved';
  if (status === 'rejected') return '已驳回 · rejected';
  if (status === 'proposed') return '待审 · proposed';
  return '未审核';
}

function Field({ label, value }: { label: string; value: string }): ReactElement {
  return (
    <div className="kv-row">
      <dt className="kv-key">{label}</dt>
      <dd className="kv-val" title={value}>
        {value}
      </dd>
    </div>
  );
}

/** One observation: a read-only definition list keyed by run + observation id. */
function ObservationList({ view }: { view: AnchorObservationView }): ReactElement {
  const runId = view.source?.runId ?? '';
  const observationId = view.source?.observationId ?? '';
  const raw = view.raw;
  return (
    <dl
      data-perception-run-id={runId}
      data-perception-observation-id={observationId}
      style={{ display: 'grid', gap: '4px', margin: 0 }}
    >
      <Field label="原始置信度（只读）" value={raw ? String(raw.confidence) : MISSING} />
      <Field label="分类" value={raw ? raw.classification : MISSING} />
      <Field label="Run ID" value={runId || MISSING} />
      <Field label="Observation ID" value={observationId || MISSING} />
      <Field label="审核状态" value={reviewLabel(view)} />
    </dl>
  );
}

export function PerceptionPanel({ project }: { project: Project }): ReactElement {
  const views = anchorObservations(project);
  return (
    <section className="insp-section" aria-label="感知结果审核">
      <div className="insp-section-head">
        <span>感知结果</span>
        <span className="section-tail">{`${views.length} 条 · 只读`}</span>
      </div>
      {views.length === 0 ? (
        <p className="insp-empty">尚无可审核的感知结果</p>
      ) : (
        <div className="insp-fields">
          {views.map((view) => (
            <ObservationList key={view.anchorId} view={view} />
          ))}
        </div>
      )}
    </section>
  );
}
