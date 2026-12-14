/** Native QC binds its verdict to the current Program paint, clip and subject box. */
import { useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { parseI64Micros, type MgClip, type Project } from '@next-nle/contracts';
import { getProgramPaintId, subscribeProgramFrame, type ProgramPinQuery } from '../bridge/native-render';
import { Icon } from '../design-system/Icon';
import { Button } from '../design-system/components';
import { locateClip } from '../inspector/clip-model';
import { canvasFor, previewVariant } from '../preview/composition';
import { app, playhead, useStore } from '../state/store';
import { snapToFrame } from '../timeline/geometry';
import { runNativeQc, type NativeQcResult } from './native-audit';
import { buildReceipt, RECEIPT_LABEL } from './receipt';
import { freezeRevisionLog, type RevisionEntry } from './revision-log';

type Phase = 'idle' | 'running' | 'done' | 'error';

interface Box {
  x: number;
  y: number;
  width: number;
  height: number;
}

const BOX_FIELDS: { key: keyof Box; label: string }[] = [
  { key: 'x', label: '主体 X' },
  { key: 'y', label: '主体 Y' },
  { key: 'width', label: '主体宽' },
  { key: 'height', label: '主体高' },
];

const DEFAULT_BOX: Box = { x: 0.3, y: 0.2, width: 0.4, height: 0.6 };

function clamp01(v: number): number {
  if (!Number.isFinite(v)) return 0;
  return Math.min(1, Math.max(0, v));
}

/** Parse one normalized field; empty or malformed text is `null`. */
function parseField(text: string): number | null {
  const trimmed = text.trim();
  if (!trimmed) return null;
  const n = Number(trimmed);
  return Number.isFinite(n) ? clamp01(n) : null;
}

function boxError(box: Box): string | null {
  if (box.width <= 0 || box.height <= 0) return '主体框宽高必须大于 0';
  if (box.x + box.width > 1 || box.y + box.height > 1) return '主体框超出画面（归一化坐标 0–1）';
  return null;
}

export function NativeQc({ project, clip }: { project: Project; clip: MgClip }) {
  const aspect = useStore(app, (s) => s.aspect);
  const variantId = useStore(app, (s) => s.variantId);
  const micros = useStore(playhead, (p) => p.micros);
  const { project: programProject, error: variantError } = useMemo(() => previewVariant(project, variantId, true), [project, variantId]);
  const location = useMemo(() => locateClip(programProject, clip.id), [programProject, clip.id]);
  const programClip = location?.track.muted ? null : location?.clip;
  const query = useMemo<ProgramPinQuery | null>(() => {
    try {
      const frameMicros = snapToFrame(micros, programProject.timebase.fps);
      if (variantError || !Number.isSafeInteger(frameMicros)) return null;
      return { projectId: programProject.id, revision: programProject.revision, canvasId: canvasFor(programProject, aspect).id, variantId, timeMicros: String(frameMicros) };
    } catch {
      return null;
    }
  }, [programProject, variantError, variantId, micros, aspect]);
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

  const [text, setText] = useState<Record<keyof Box, string>>({ x: '0.3', y: '0.2', width: '0.4', height: '0.6' });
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

  const box = useMemo<Box>(
    () => ({
      x: parseField(text.x) ?? DEFAULT_BOX.x,
      y: parseField(text.y) ?? DEFAULT_BOX.y,
      width: parseField(text.width) ?? DEFAULT_BOX.width,
      height: parseField(text.height) ?? DEFAULT_BOX.height,
    }),
    [text],
  );
  const invalid = useMemo(
    () => BOX_FIELDS.some((f) => parseField(text[f.key]) === null) || boxError(box) !== null,
    [text, box],
  );
  const boxMessage = useMemo(
    () => BOX_FIELDS.map((f) => (parseField(text[f.key]) === null ? `${f.label} 需要 0–1 的数值` : null)).find(Boolean) ?? boxError(box),
    [text, box],
  );

  const identity = JSON.stringify([query, paintId, clip.id, programClip?.type, programClip?.startMicros, programClip?.durationMicros, box, invalid]);
  const current = runKey === identity && clipInRange;
  const phase = current ? runPhase : 'idle';
  const jobPhase = current ? runProgress : '';
  const settled = current && result !== null;
  const canRun = phase !== 'running' && paintId !== null && !invalid && clipInRange;

  useLayoutEffect(() => {
    // Discard the old key even if the user later returns to the same clip and box.
    setRunKey(null);
    return () => {
      activeRun.current?.abort();
      activeRun.current = null;
    };
  }, [identity, project]);

  const start = async () => {
    if (!canRun || !query || programClip?.type !== 'mg' || paintId === null || activeRun.current) return;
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
        subjectBox: box,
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
                    : paintId === null
                      ? '等待节目画面完成当前帧。'
                      : settled
                        ? `原生质检受阻${evidence?.code ? `（${evidence.code}）` : ''}。`
                        : result
                          ? '画面、片段或主体框已变化，需要重新运行原生质检。'
                          : '尚无原生结论：请核对主体框后运行。'}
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

        <div role="group" aria-label="主体框（归一化 0–1）" style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 6 }}>
          {BOX_FIELDS.map((f) => (
            <label key={f.key} className="qc-metric" style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
              <span style={{ flex: '0 0 auto' }}>{f.label}</span>
              <input
                type="number"
                inputMode="decimal"
                min={0}
                max={1}
                step={0.01}
                className="tnum"
                aria-label={`${f.label}（归一化 0–1）`}
                aria-invalid={parseField(text[f.key]) === null}
                value={text[f.key]}
                disabled={phase === 'running'}
                onChange={(e) => setText((s) => ({ ...s, [f.key]: e.target.value }))}
                style={{ width: '100%', minWidth: 0 }}
              />
            </label>
          ))}
        </div>

        {boxMessage && (
          <div className="insp-note is-error">
            <Icon name="warning" size={12} />
            <span>{boxMessage}</span>
          </div>
        )}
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
