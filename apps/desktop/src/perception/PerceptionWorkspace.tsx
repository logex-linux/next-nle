/**
 * M3 perception workspace mounted in the real Inspector (Sprint 1 · C01).
 *
 * One shared operator actor so every explicit proposal / review / override /
 * cue acceptance carries a visible non-empty actor; every mutation still travels
 * as exactly one EditorCommand through `session.dispatch`. Raw perception truth
 * stays read-only; nothing here writes `perceptionRuns` or the review journal.
 */
import { useState, type ReactElement } from 'react';
import type { AnyClip } from '../inspector/clip-model';
import type { Project } from '@next-nle/contracts';
import { anchorObservations } from './view';
import { PerceptionPanel } from './PerceptionPanel';
import { PerceptionReview } from './PerceptionReview';
import { AnalysisCuePanel } from './AnalysisCuePanel';
import { VariantMatrixPanel } from './VariantMatrixPanel';

export function PerceptionWorkspace({ project, clip = null }: { readonly project: Project; readonly clip?: AnyClip | null }): ReactElement {
  const [actor, setActor] = useState('editor');
  const [status, setStatus] = useState<string | null>(null);
  const sourced = anchorObservations(project).length;

  return (
    <div className="perception-workspace" data-perception-workspace="m3">
      <section className="insp-section" aria-label="感知操作者">
        <div className="insp-section-head">
          <span>感知工作台</span>
          <span className="section-tail">M3 Sprint 1 · EditorCommand</span>
        </div>
        <div className="insp-fields">
          <label className="field">
            <span className="field-label">操作者 actor</span>
            <span className="field-control">
              <input className="input" aria-label="感知操作者 actor" value={actor} onChange={(e) => setActor(e.target.value)} />
            </span>
          </label>
          <p className="insp-note" role="status">
            {status ?? '预览与读取不修改工程；提议、审核、覆写、Cue 接受与变体 rebase 均提交显式 EditorCommand。'}
          </p>
        </div>
      </section>

      <PerceptionPanel project={project} />

      <section className="insp-section" aria-label="感知审核操作">
        <div className="insp-section-head">
          <span>审核与覆写</span>
          <span className="section-tail">{`${sourced} 个来源锚点`}</span>
        </div>
        <div className="insp-fields">
          <PerceptionReview project={project} actor={actor} onStatus={setStatus} />
        </div>
      </section>

      <AnalysisCuePanel project={project} actor={actor} onStatus={setStatus} clip={clip} />
      <VariantMatrixPanel project={project} />
    </div>
  );
}
