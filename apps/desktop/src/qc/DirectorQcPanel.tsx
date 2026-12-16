/**
 * Director QC panel: contact sheet (entry / action peak / final freeze), safe-area
 * and subject-occlusion findings, cover readability and layout jumps for the
 * selected MG clip. Clicking a finding seeks the playhead and highlights the
 * offending box; a suggested fix is submitted as one undoable EditorCommand.
 */
import { useMemo, useState } from 'react';
import type { MgClip, Project } from '@next-nle/contracts';
import { formatI64Micros } from '@next-nle/contracts';
import { Icon } from '../design-system/Icon';
import { Button } from '../design-system/components';
import { dispatch } from '../state/session';
import { app, notify, playhead, useStore } from '../state/store';
import { timecode } from '../timeline/geometry';
import { mgRequest } from '../preview/composition';
import { MotionFrame } from '../preview/MotionFrame';
import { runDirectorAudit, type DirectorAudit, type DirectorFinding, type Orientation } from './audit';
import { NativeQc } from './NativeQc';
import { WebSceneQcBlocked } from './WebSceneQcBlocked';
import { isWebSceneClip } from '../webscene/model';

const CATEGORY_LABEL: Record<string, string> = {
  safe_area: '安全区',
  subject_occlusion: '主体遮挡',
  layout_jump: '布局跳变',
  continuity: '连续性',
  determinism: '确定性',
  export_parity: '导出一致',
};

const THUMB_FRAMES = 3;

function DirectorQcPanelInner({ project, clip }: { project: Project; clip: MgClip }) {
  const aspect = useStore(app, (s) => s.aspect) as Orientation;
  const micros = useStore(playhead, (p) => p.micros);
  const pending = useStore(app, (s) => s.pendingCommands);
  const [expanded, setExpanded] = useState(false);
  const [onlyFailures, setOnlyFailures] = useState(false);

  // Pure and memoized: the audit is a function of (project, clip, canvas).
  const audit = useMemo<DirectorAudit | { error: string }>(() => {
    try {
      return runDirectorAudit(project, clip, aspect);
    } catch (e) {
      return { error: (e as Error).message };
    }
  }, [project, clip, aspect]);

  if ('error' in audit) {
    return (
      <section className="insp-section">
        <div className="insp-section-head">
          <span>导演质检</span>
          <span className="section-tail">无法审计</span>
        </div>
        <div className="insp-fields">
          <div className="insp-note is-error">
            <Icon name="warning" size={12} />
            <span>{audit.error}</span>
          </div>
        </div>
      </section>
    );
  }

  const failures = audit.findings.filter((f) => f.status === 'fail');
  const shown = onlyFailures ? audit.findings.filter((f) => f.status === 'fail') : audit.findings;
  const elapsed = micros - Number(clip.startMicros);
  const fps = project.timebase.fps;
  const frameNow = Math.max(0, Math.min(audit.contact.length ? audit.contact.length - 1 : 0, Math.round((elapsed / Math.max(1, Number(clip.durationMicros))) * 100)));
  void frameNow;

  const seek = (f: DirectorFinding) => {
    playhead.set({ micros: Math.max(0, Math.round(f.timeUs)), playing: false });
    app.set((s) => ({ ...s, qcHighlight: { clipId: clip.id, rect: f.rect, showSafe: f.showSafe, width: audit.audit.finalFreezeFrame.orientation } }));
  };

  const applyFix = async (f: DirectorFinding) => {
    if (!f.fix) return;
    const result = await dispatch(f.fix.body);
    if (result.ok) notify('success', `已应用修正：${f.fix.label}（⌘Z 可撤销）`);
  };

  // Contact sheet: one frame per key moment, rendered through the shared entry.
  const thumbs = audit.contact
    .filter((c) => c.label !== null)
    .slice(0, THUMB_FRAMES)
    .map((c) => ({ ...c, request: mgRequest(project, clip, Number(clip.startMicros) + Math.round((c.frame * 1_000_000 * fps.denominator) / fps.numerator), aspect) }));

  return (
    <section className="insp-section qc-panel" data-qc-status={audit.audit.status}>
      <div className="insp-section-head">
        <span>导演质检</span>
        <span className={`badge ${audit.audit.status === 'pass' ? 'badge-accent' : 'badge-danger'}`} data-qc-status={audit.audit.status}>
          {audit.audit.status === 'pass' ? '通过' : `${failures.length} 错误`}
        </span>
        <span className="section-tail tnum">{audit.audit.summary.score} 分</span>
      </div>

      <div className="insp-fields">
        <div className="qc-contact" role="group" aria-label="Contact sheet">
          {thumbs.map((t) => (
            <button key={t.frame} type="button" className="qc-thumb" title={`${t.label} · ${timecode(Number(clip.startMicros) + Math.round((t.frame * 1_000_000 * fps.denominator) / fps.numerator), fps)}`} onClick={() => playhead.set({ micros: Math.round(Number(clip.startMicros) + (t.frame * 1_000_000 * fps.denominator) / fps.numerator), playing: false })}>
              <MotionFrame request={t.request} />
              <span className="qc-thumb-label">{t.label === 'entry' ? '入场' : t.label === 'peak' ? '峰值' : '定格'}</span>
            </button>
          ))}
        </div>

        <div className="qc-cover" data-readable={audit.cover.readable ? 'true' : 'false'}>
          <Icon name={audit.cover.readable ? 'check' : 'warning'} size={12} />
          <span>{audit.cover.message}</span>
        </div>

        <div className="qc-metrics">
          <span className="qc-metric">
            布局跳变 <b className="tnum">{(audit.audit.motionWindows[0]!.metrics.layoutJumpScore * 100).toFixed(1)}%</b>
          </span>
          <span className="qc-metric">
            主体遮挡 <b className="tnum">{audit.audit.motionWindows[0]!.metrics.subjectOcclusions}</b>
          </span>
          <span className="qc-metric">
            安全区 <b className="tnum">{audit.audit.motionWindows[0]!.metrics.safeAreaViolations}</b>
          </span>
          <button type="button" className="qc-filter" onClick={() => setOnlyFailures((v) => !v)}>
            {onlyFailures ? '显示全部' : '只看错误'}
          </button>
        </div>

        {shown.length === 0 ? (
          <div className="insp-note">
            <Icon name="check" size={12} />
            <span>安全区、主体遮挡、布局稳定性、确定性与导出一致性全部通过。</span>
          </div>
        ) : (
          <div className={`qc-findings ${expanded ? 'is-expanded' : ''}`}>
            {shown.slice(0, expanded ? shown.length : 5).map((f, i) => (
              <div key={`${f.checkId}-${f.frame}-${i}`} className={`qc-finding is-${f.severity}`} data-category={f.category}>
                <button type="button" className="qc-finding-main" onClick={() => seek(f)} title="定位到该帧并高亮">
                  <span className="qc-cat">{CATEGORY_LABEL[f.category] ?? f.category}</span>
                  <span className="qc-msg">{f.message}</span>
                  <span className="qc-time tnum">{timecode(f.timeUs, fps)}</span>
                </button>
                {f.fix && (
                  <Button size="sm" variant="secondary" icon="wand" disabled={pending > 0} onClick={() => void applyFix(f)} title={f.fix.label}>
                    修正
                  </Button>
                )}
              </div>
            ))}
            {shown.length > 5 && (
              <button type="button" className="qc-more" onClick={() => setExpanded((v) => !v)}>
                {expanded ? '收起' : `展开其余 ${shown.length - 5} 项`}
              </button>
            )}
          </div>
        )}
      </div>
    </section>
  );
}

/**
 * Entry point. In the native shell the verdict can only come from the pinned
 * native snapshot, so the SVG audit is replaced by `NativeQc`; there is no
 * fallback to it. The original panel is still rendered for the browser
 * preview, where no native proof can exist.
 */
export function DirectorQcPanel({ project, clip }: { project: Project; clip: MgClip }) {
  const native = useStore(app, (s) => s.native);
  // A Web Scene clip is never template-audited: blocked in both modes, never a pass.
  if (isWebSceneClip(clip)) return <WebSceneQcBlocked mode={native ? 'native' : 'director'} />;
  return native ? <NativeQc project={project} clip={clip} /> : <DirectorQcPanelInner project={project} clip={clip} />;
}
