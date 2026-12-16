/** Native QC binds its verdict to the current Program paint, clip and subject evidence. */
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { parseI64Micros, type MgClip, type Project } from '@next-nle/contracts';
import { getProgramPaintId, subscribeProgramFrame, type ProgramPinQuery } from '../bridge/native-render';
import { Icon } from '../design-system/Icon';
import { Button } from '../design-system/components';
import { locateClip } from '../inspector/clip-model';
import { loadAuthoritativeVariantProject } from '../perception/variant-project';
import { canvasFor } from '../preview/composition';
import { app, playhead, useStore } from '../state/store';
import { snapToFrame } from '../timeline/geometry';
import { runNativeQc, type NativeQcResult } from './native-audit';
import { buildReceipt, RECEIPT_LABEL } from './receipt';
import { freezeRevisionLog, type RevisionEntry } from './revision-log';
import { SubjectEvidenceFields, type SubjectEvidenceSelection } from './SubjectEvidenceFields';

type Phase = 'idle' | 'running' | 'done' | 'error';

/** The authoritative variant answer for one request key, or why there is none. */
interface VariantSource {
  reqKey: string;
  project: Project | null;
  error: string | null;
}

/**
 * Native QC entry point: every MG clip — a Web Scene clip included — is
 * proven against the native pinned Program paint and the bound native MG cache
 * (Sprint 2B P1-05). An unbound or stale clip fails closed with the native
 * error; it is never audited through the template registry.
 */
export function NativeQc({ project, clip }: { project: Project; clip: MgClip }) {
  return <NativeQcInner project={project} clip={clip} />;
}

function NativeQcInner({ project, clip }: { project: Project; clip: MgClip }) {
  const aspect = useStore(app, (s) => s.aspect);
  const variantId = useStore(app, (s) => s.variantId);
  const micros = useStore(playhead, (p) => p.micros);
  /**
   * The Program project this QC may prove anything about. The base Program is
   * the caller's project; a variant exists only as the native evaluated answer
   * for this exact `project.id:project.revision:variantId`. Until it arrives —
   * or when it is rejected — `programProject` is null, so there is no query, no
   * paint and no run; a late answer for an older key is never read.
   */
  const reqKey = `${project.id}:${project.revision}:${variantId}`;
  const [variantSource, setVariantSource] = useState<VariantSource | null>(null);
  useEffect(() => {
    if (variantId === null) return;
    const controller = new AbortController();
    setVariantSource(null);
    void loadAuthoritativeVariantProject({ project, variantId, signal: controller.signal }).then(
      (evaluated) => {
        if (!controller.signal.aborted) setVariantSource({ reqKey, project: evaluated, error: null });
      },
      (e: unknown) => {
        if (!controller.signal.aborted) setVariantSource({ reqKey, project: null, error: (e as Error)?.message ?? String(e) });
      },
    );
    return () => controller.abort();
  }, [project, variantId, reqKey]);
  const authoritative = variantSource?.reqKey === reqKey ? variantSource : null;
  const variantPending = variantId !== null && authoritative === null;
  const variantError = variantId === null ? null : authoritative?.error ?? null;
  const programProject = variantId === null ? project : authoritative?.project ?? null;
  const location = useMemo(() => (programProject ? locateClip(programProject, clip.id) : null), [programProject, clip.id]);
  const programClip = location?.track.muted ? null : location?.clip;
  const query = useMemo<ProgramPinQuery | null>(() => {
    if (!programProject || variantError || variantPending) return null;
    try {
      const frameMicros = snapToFrame(micros, programProject.timebase.fps);
      if (!Number.isSafeInteger(frameMicros)) return null;
      return { projectId: programProject.id, revision: programProject.revision, canvasId: canvasFor(programProject, aspect).id, variantId, timeMicros: String(frameMicros) };
    } catch {
      return null;
    }
  }, [programProject, variantError, variantPending, variantId, micros, aspect]);
  const readPaintId = () => query && getProgramPaintId(query);
  const paintId = useSyncExternalStore(subscribeProgramFrame, readPaintId, () => null);
  const clipInRange = useMemo(() => {
    if (!query || programClip?.type !== 'mg') return false;
    try {
      const at = parseI64Micros(query.timeMicros);
      const start = parseI64Micros(programClip.startMicros);
      return at >= start && at < start + parseI64Micros(programClip.durationMicros);
    } catch {
      return false;
    }
  }, [query, programClip]);

  const [runPhase, setPhase] = useState<Phase>('idle');
  const [runProgress, setJobPhase] = useState<string>('');
  const [result, setResult] = useState<NativeQcResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** Diagnostic `仅轮询 job_status`: that run subscribes to no progress event at all. */
  const [pollOnly, setPollOnly] = useState(false);
  const evidence = result?.evidence ?? null;
  /** Revision events frozen at the moment the run completed, filtered to this project. */
  const [frozenRevisions, setFrozenRevisions] = useState<readonly RevisionEntry[]>([]);
  const [runKey, setRunKey] = useState<string | null>(null);
  const activeRun = useRef<AbortController | null>(null);
  /** What the subject fields reported for one exact context; an older report is never kept as current. */
  const [subjectSelection, setSubjectSelection] = useState<SubjectEvidenceSelection | null>(null);
  const onSubjectChange = useCallback((selection: SubjectEvidenceSelection) => setSubjectSelection(selection), []);

  const contextKey = `${reqKey}:${query?.canvasId ?? ''}:${query?.timeMicros ?? ''}`;
  /** Evidence and raw request are read only from the report that names exactly this key. */
  const currentSubject = subjectSelection?.contextKey === contextKey ? subjectSelection : null;
  const subjectValid = currentSubject !== null && currentSubject.evidence !== null;

  const identity = JSON.stringify([query, paintId, clip.id, programClip?.type, programClip?.startMicros, programClip?.durationMicros, currentSubject?.evidence, currentSubject?.request]);
  const current = runKey === identity && clipInRange;
  const phase = current ? runPhase : 'idle';
  const jobPhase = current ? runProgress : '';
  const settled = current && result !== null;
  const canRun = phase !== 'running' && paintId !== null && subjectValid && clipInRange;

  useLayoutEffect(() => {
    // Discard the old key even if the user later returns to the same clip and evidence.
    setRunKey(null);
    return () => {
      activeRun.current?.abort();
      activeRun.current = null;
    };
  }, [identity, project]);

  const start = async () => {
    const subjectEvidence = currentSubject?.evidence ?? null;
    if (!canRun || !query || !programProject || programClip?.type !== 'mg' || paintId === null || activeRun.current || subjectEvidence === null) return;
    const controller = new AbortController();
    const stillCurrent = () => {
      const currentApp = app.get();
      return !controller.signal.aborted && readPaintId() === paintId && currentApp.project === project && currentApp.selection === clip.id;
    };
    if (!stillCurrent()) return;
    activeRun.current = controller;
    setRunKey(identity);
    setPhase('running');
    setJobPhase('提交');
    setError(null);
    setResult(null);
    setFrozenRevisions([]);
    try {
      const verdict = await runNativeQc({
        ...query,
        project: programProject,
        clip: programClip,
        paintId,
        signal: controller.signal,
        subjectEvidence,
        pollOnly,
        onProgress: (p) => {
          if (stillCurrent()) setJobPhase(p);
        },
      });
      if (!stillCurrent()) return;
      setFrozenRevisions(freezeRevisionLog(query.projectId));
      setResult(verdict);
      setJobPhase('完成');
      setPhase('done');
    } catch (e) {
      if (!stillCurrent()) return;
      setError((e as Error)?.message ?? String(e));
      setJobPhase('失败');
      setPhase('error');
    } finally {
      if (activeRun.current === controller) activeRun.current = null;
    }
  };

  const status = phase === 'error' ? 'blocked' : settled ? result.status : 'blocked';

  return (
    <section className="insp-section qc-panel" data-qc-mode="native" data-qc-status={status}>
      <div className="insp-section-head">
        <span>原生质检</span>
        <span className={`badge ${status === 'pass' ? 'badge-accent' : 'badge-danger'}`} data-qc-status={status}>
          {status === 'pass' ? '通过' : status === 'fail' ? '不通过' : '受阻'}
        </span>
        <span className="section-tail tnum">{phase === 'running' ? `作业：${jobPhase || '排队'}` : jobPhase || '未运行'}</span>
      </div>

      <div className="insp-fields">
        <div className="qc-cover" data-readable={status === 'pass' ? 'true' : 'false'} role="status" aria-live="polite">
          <Icon name={status === 'pass' ? 'check' : 'warning'} size={12} />
          <span>
            {status === 'pass'
              ? '原生快照已核对。'
              : status === 'fail'
                ? '原生快照核对未通过。'
                : phase === 'running'
                  ? '原生作业进行中，尚未取得结论。'
                  : phase === 'error'
                    ? `未取得原生结论：${error ?? '未知错误'}`
                    : variantError
                      ? `未取得权威变体工程：${variantError}`
                      : variantPending
                        ? '正在获取原生变体工程，暂不可运行。'
                        : paintId === null
                          ? '等待节目画面完成当前帧。'
                          : settled
                            ? `原生质检受阻${evidence?.code ? `（${evidence.code}）` : ''}。`
                            : result
                              ? '画面、片段或主体证据已变化，需要重新运行原生质检。'
                              : '尚无原生结论：请选择主体证据后运行。'}
          </span>
        </div>

        <div className="qc-metrics">
          <span className="qc-metric">
            画布 <b className="tnum">{query?.canvasId ?? '不可用'}</b>
          </span>
          <span className="qc-metric">
            时间 <b className="tnum">{(micros / 1e6).toFixed(2)}s</b>
          </span>
          <span className="qc-metric">
            变体 <b className="tnum">{variantId ?? '默认'}</b>
          </span>
        </div>

        <SubjectEvidenceFields
          project={programProject}
          canvasId={query?.canvasId ?? null}
          micros={query?.timeMicros ?? null}
          variantId={variantId}
          contextKey={contextKey}
          disabled={phase === 'running'}
          onChange={onSubjectChange}
        />
        {!clipInRange && (
          <div className="insp-note is-error">
            <Icon name="warning" size={12} />
            <span>播放头不在所选片段范围内，无法取证。</span>
          </div>
        )}

        <label className="qc-metric" style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
          <input
            type="checkbox"
            checked={pollOnly}
            disabled={phase === 'running'}
            onChange={(e) => setPollOnly(e.target.checked)}
            aria-describedby="qc-poll-only-note"
          />
          <span>仅轮询 job_status（诊断）</span>
        </label>
        <div id="qc-poll-only-note" className="insp-note">
          <span>该次运行不订阅 nle://job-progress，只以 job_status 为准，且不回退到事件。</span>
        </div>

        <Button variant="primary" icon="play" disabled={!canRun} onClick={() => void start()} title="对当前原生 pin 帧运行质检">
          {phase === 'running' ? '运行中…' : settled ? '重新运行' : '开始原生质检'}
        </Button>

        {settled && evidence && (
          <div className="qc-metrics" data-qc-evidence={evidence.status}>
            <span className="qc-metric">
              job_status <b className="tnum">{evidence.jobStatusPolls}</b> 次
            </span>
            <span className="qc-metric">
              进度事件 <b className="tnum">{evidence.progressEvents}</b> 条
            </span>
            <span className="qc-metric">
              终态 <b className="tnum">{evidence.jobTerminalState || '未到达'}</b>（{evidence.jobTerminalSource}）
            </span>
          </div>
        )}

        <label className="qc-metric" htmlFor="qc-native-receipt">
          {RECEIPT_LABEL}
        </label>
        <textarea
          id="qc-native-receipt"
          className="tnum"
          readOnly
          rows={8}
          aria-label={RECEIPT_LABEL}
          data-qc-receipt="native"
          value={settled && evidence ? buildReceipt(evidence, frozenRevisions) : ''}
          placeholder="运行一次原生质检后，此处显示只读回执。"
          style={{ width: '100%', minWidth: 0, fontSize: 11, lineHeight: 1.35, resize: 'vertical' }}
        />

        {settled && (
          <div className="qc-metrics" data-qc-native-result={result.status}>
            <span className="qc-metric">
              快照 <b className="tnum">{result.snapshotHash.slice(0, 12)}</b>
            </span>
            <span className="qc-metric">
              RGBA <b className="tnum">{result.rgbaHash.slice(0, 12)}</b>
            </span>
            <span className="qc-metric">
              作业 <b className="tnum">{result.jobId}</b>
            </span>
          </div>
        )}
      </div>
    </section>
  );
}
