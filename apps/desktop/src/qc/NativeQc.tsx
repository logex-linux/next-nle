/**
 * Native QC: a real native audit of the pinned program frame.
 *
 * This panel never shows a result it did not receive from the native shell.
 * Until `runNativeQc` returns a verdict for the current workbench identity
 * (project / canvas / variant / time / subject box) the panel is **blocked**:
 * there is no browser fallback, no SVG estimate, no cached verdict replayed
 * for a different identity.
 */
import { useEffect, useMemo, useRef, useState } from 'react';
import type { MgClip, Project } from '@next-nle/contracts';
import { formatI64Micros } from '@next-nle/contracts';
import { Icon } from '../design-system/Icon';
import { Button } from '../design-system/components';
import { app, playhead, useStore } from '../state/store';
import { compose, previewVariant } from '../preview/composition';
import { snapToFrame } from '../timeline/geometry';
import type { Orientation } from './audit';
import { runNativeQc, type NativeQcEvidence } from './native-audit';
import { buildReceipt, RECEIPT_LABEL } from './receipt';
import { freezeRevisionLog, type RevisionEntry } from './revision-log';

/** Verdict returned by `runNativeQc` (declared here so this panel does not depend on the helper's type exports). */
interface NativeQcResult {
  status: 'pass' | 'fail' | 'blocked';
  snapshotHash: string;
  rgbaHash: string;
  jobId: string;
  evidence?: NativeQcEvidence;
}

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
  const aspect = useStore(app, (s) => s.aspect) as Orientation;
  const variantId = useStore(app, (s) => s.variantId);
  const micros = useStore(playhead, (p) => p.micros);

  const { canvasId, canvasName, frameMicros } = useMemo(() => {
    try {
      // Same frame the Program monitor painted: `snapToFrame` on the variant project's timebase.
      const variant = previewVariant(project, variantId).project;
      const snapped = snapToFrame(micros, variant.timebase.fps);
      const comp = compose(variant, snapped, aspect);
      return { canvasId: comp.canvas.id, canvasName: comp.canvas.id, frameMicros: snapped };
    } catch {
      return { canvasId: null as string | null, canvasName: null as string | null, frameMicros: Math.max(0, Math.round(micros)) };
    }
  }, [project, variantId, micros, aspect]);

  const [text, setText] = useState<Record<keyof Box, string>>({ x: '0.3', y: '0.2', width: '0.4', height: '0.6' });
  const [phase, setPhase] = useState<Phase>('idle');
  const [jobPhase, setJobPhase] = useState<string>('');
  const [result, setResult] = useState<NativeQcResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** Diagnostic `仅轮询 job_status`: that run subscribes to no progress event at all. */
  const [pollOnly, setPollOnly] = useState(false);
  const [evidence, setEvidence] = useState<NativeQcEvidence | null>(null);
  /** Revision events frozen at the moment the run completed, filtered to this project. */
  const [frozenRevisions, setFrozenRevisions] = useState<readonly RevisionEntry[]>([]);
  /** Identity the verdict belongs to; a newer identity is blocked again. */
  const [resultKey, setResultKey] = useState<string | null>(null);
  const runId = useRef(0);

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

  const timeMicros = String(frameMicros);
  const identity = `${project.id}@${project.revision}|${canvasId ?? '?'}|${variantId ?? '-'}|${timeMicros}|${box.x},${box.y},${box.width},${box.height}`;
  // Half-open clip range, on the snapped frame time: start <= frameTime < end.
  const clipInRange = frameMicros >= Number(clip.startMicros) && frameMicros < Number(clip.startMicros) + Number(clip.durationMicros);
  const canRun = phase !== 'running' && canvasId !== null && !invalid && clipInRange;

  // A verdict only stands while it belongs to the current identity.
  const settled = result !== null && resultKey === identity;

  useEffect(
    () => () => {
      runId.current += 1;
    },
    [],
  );

  const start = async () => {
    if (!canvasId || invalid) return;
    const id = (runId.current += 1);
    const key = identity;
    setPhase('running');
    setJobPhase('提交');
    setError(null);
    setResult(null);
    setEvidence(null);
    setFrozenRevisions([]);
    try {
      const verdict = await runNativeQc({
        project,
        clip,
        canvasId,
        variantId,
        timeMicros: formatI64Micros(BigInt(timeMicros)),
        subjectBox: { x: box.x, y: box.y, width: box.width, height: box.height },
        pollOnly,
        onProgress: (p: string) => {
          if (runId.current === id) setJobPhase(p);
        },
      });
      if (runId.current !== id) return;
      setEvidence(verdict.evidence ?? null);
      setFrozenRevisions(freezeRevisionLog(project.id));
      setResult(verdict);
      setResultKey(key);
      setJobPhase('完成');
      setPhase('done');
    } catch (e) {
      if (runId.current !== id) return;
      setEvidence(null);
      setError((e as Error)?.message ?? String(e));
      setJobPhase('失败');
      setPhase('error');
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
                    : result
                      ? '画面或主体框已变化，需要重新运行原生质检。'
                      : '尚无原生结论：请核对主体框后运行。'}
          </span>
        </div>

        <div className="qc-metrics">
          <span className="qc-metric">
            画布 <b className="tnum">{canvasName ?? '不可用'}</b>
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
