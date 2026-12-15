/**
 * Perception review controls (M3 · C01): the explicit, click-driven companion
 * of the read-only `PerceptionPanel`.
 *
 * Every button is exactly one `EditorCommand` through `./actions`: nothing here
 * writes a project field, a store slice or a raw observation. Raw run truth
 * (confidence, classification, source identity) is rendered read-only next to
 * the effective anchor values; only an explicitly approved anchor offers the
 * four reviewable override fields. A typed builder / lane error and an
 * `ApplyResult` rejection both reach `onStatus` verbatim — no retry, no local
 * success, no fallback box. Success reports only the returned revision; the
 * new document arrives through the session's own dispatch.
 */
import { useRef, useState, type ReactElement } from 'react';
import type { AnchorOverrideOperation, Project } from '@next-nle/contracts';
import type { ApplyResult } from '../bridge/types';
import { overrideAnchor, proposeObservation, reviewAnchor } from './actions';
import { anchorObservations, perceptionRuns, type AnchorObservationView } from './view';

const BOX_KEYS = ['x', 'y', 'width', 'height'] as const;
type BoxKey = (typeof BOX_KEYS)[number];
type BoxText = Readonly<Record<BoxKey, string>>;
const EMPTY_BOX: BoxText = { x: '', y: '', width: '', height: '' };

/** Empty text parses to `NaN` so the command builder rejects it; nothing is clamped. */
const num = (text: string): number => (text.trim() === '' ? Number.NaN : Number(text));

/** One pending flag per command key; the promise is never retried or swallowed. */
function useAction(onStatus: (status: string) => void) {
  const [pending, setPending] = useState<readonly string[]>([]);
  const live = useRef<Set<string>>(new Set());
  const fire = (key: string, send: () => Promise<ApplyResult>): void => {
    if (live.current.has(key)) return;
    live.current.add(key);
    setPending([...live.current]);
    void (async () => {
      try {
        const result = await send();
        onStatus(result.ok ? `已提交 · r${result.revision}` : `${result.error.code}：${result.error.message}`);
      } catch (e) {
        const err = e as { code?: unknown; message?: unknown };
        onStatus(`${typeof err.code === 'string' ? err.code : 'UNKNOWN'}：${typeof err.message === 'string' ? err.message : String(e)}`);
      } finally {
        live.current.delete(key);
        setPending([...live.current]);
      }
    })();
  };
  return { pending, fire };
}

function Field({ name, text, type = 'text', value, onChange }: {
  readonly name: string;
  readonly text: string;
  readonly type?: 'text' | 'number';
  readonly value: string;
  readonly onChange: (value: string) => void;
}): ReactElement {
  return (
    <label className="field">
      <span className="field-label">{text}</span>
      <span className="field-control">
        <input className="input" aria-label={name} type={type} step={type === 'number' ? 'any' : undefined} value={value} onChange={(e) => onChange(e.target.value)} />
      </span>
    </label>
  );
}

/** `anchors.propose` for one identified raw observation; a sourced pair is a disabled duplicate. */
function ProposeButton({ runId, observationId, duplicate, actor, onStatus }: {
  readonly runId: string;
  readonly observationId: string;
  readonly duplicate: boolean;
  readonly actor: string;
  readonly onStatus: (status: string) => void;
}): ReactElement {
  const { pending, fire } = useAction(onStatus);
  const busy = pending.includes('propose');
  return (
    <button type="button" className="btn btn-secondary btn-sm" aria-label={`提议 ${runId} ${observationId}`} disabled={duplicate || busy} onClick={() => fire('propose', () => proposeObservation({ runId, observationId, actor }))}>
      {duplicate ? '已有来源' : busy ? '提交中…' : '提议'}
    </button>
  );
}

/** `anchors.review` — the two explicit review decisions, never a raw-truth write. */
function ReviewButtons({ anchorId, actor, onStatus }: {
  readonly anchorId: string;
  readonly actor: string;
  readonly onStatus: (status: string) => void;
}): ReactElement {
  const { pending, fire } = useAction(onStatus);
  const button = (status: 'approved' | 'rejected', text: string): ReactElement => (
    <button type="button" className={`btn btn-${status === 'approved' ? 'primary' : 'secondary'} btn-sm`} aria-label={`${text} ${anchorId}`} disabled={pending.includes(status)} onClick={() => fire(status, () => reviewAnchor({ anchorId, status, actor }))}>
      {pending.includes(status) ? '提交中…' : text}
    </button>
  );
  return <div role="group" aria-label={`审核 ${anchorId}`}>{button('approved', '批准')} {button('rejected', '驳回')}</div>;
}

/**
 * `anchors.override` for one approved anchor. Drafts start from the effective
 * values and are reset only by the caller's `key` (anchor id + revision), so no
 * effect ever overwrites what the user typed. Only changed fields become ops.
 */
function OverrideFields({ view, actor, onStatus }: {
  readonly view: AnchorObservationView;
  readonly actor: string;
  readonly onStatus: (status: string) => void;
}): ReactElement {
  const { pending, fire } = useAction(onStatus);
  const box = view.bbox;
  const initial: BoxText = box ? { x: String(box.x), y: String(box.y), width: String(box.width), height: String(box.height) } : EMPTY_BOX;
  const [label, setLabel] = useState(view.label);
  const [start, setStart] = useState(view.startMicros);
  const [end, setEnd] = useState(view.endMicros);
  const [boxText, setBoxText] = useState<BoxText>(initial);
  const [rationale, setRationale] = useState('');
  const id = view.anchorId;
  const ops: AnchorOverrideOperation[] = [];
  if (label !== view.label) ops.push({ op: 'replace', path: '/label', value: label });
  if (start !== view.startMicros) ops.push({ op: 'replace', path: '/startMicros', value: start });
  if (end !== view.endMicros) ops.push({ op: 'replace', path: '/endMicros', value: end });
  const touched = BOX_KEYS.some((k) => boxText[k] !== initial[k]);
  const parsed = { x: num(boxText.x), y: num(boxText.y), width: num(boxText.width), height: num(boxText.height) };
  // An `add` needs all four numbers; a partial draft never becomes a default box.
  const partial = touched && box === null && !BOX_KEYS.every((k) => boxText[k].trim() !== '');
  const sameBox = box !== null && BOX_KEYS.every((k) => parsed[k] === box[k]);
  if (touched && !partial && !sameBox) ops.push(box ? { op: 'replace', path: '/bbox', value: parsed } : { op: 'add', path: '/bbox', value: parsed });
  const busy = pending.includes('override');
  const hint = partial ? 'bbox 需四个字段齐全' : ops.length === 0 ? '无更改' : '';
  return (
    <div className="insp-fields" data-override-anchor-id={id} style={{ padding: 0 }}>
      <Field name={`${id} 覆盖标签`} text="标签" value={label} onChange={setLabel} />
      <Field name={`${id} 覆盖开始微秒`} text="开始 µs" value={start} onChange={setStart} />
      <Field name={`${id} 覆盖结束微秒`} text="结束 µs" value={end} onChange={setEnd} />
      {BOX_KEYS.map((k) => (
        <Field key={k} name={`${id} 覆盖 bbox ${k}`} text={`bbox ${k}`} type="number" value={boxText[k]} onChange={(v) => setBoxText({ ...boxText, [k]: v })} />
      ))}
      <Field name={`${id} 覆盖理由`} text="理由" value={rationale} onChange={setRationale} />
      <button
        type="button"
        className="btn btn-primary btn-sm"
        aria-label={`提交覆盖 ${id}`}
        disabled={busy || partial || ops.length === 0}
        onClick={() => fire('override', () => overrideAnchor({ anchorId: id, actor, patch: { operations: ops as [AnchorOverrideOperation, ...AnchorOverrideOperation[]] }, rationale }))}
      >
        {busy ? '提交中…' : '提交覆盖'}
      </button>
      <span className="insp-note">{hint}</span>
    </div>
  );
}

/** One sourced anchor: read-only raw-vs-effective comparison plus its explicit controls. */
function AnchorRow({ view, revision, actor, onStatus }: {
  readonly view: AnchorObservationView;
  readonly revision: number;
  readonly actor: string;
  readonly onStatus: (status: string) => void;
}): ReactElement {
  const raw = view.raw;
  const approved = view.review?.status === 'approved';
  return (
    <div className="insp-fields" data-anchor-id={view.anchorId} style={{ padding: 0 }}>
      <p className="insp-note">{`审核状态：${view.review?.status ?? '未审核'} · 审核人 ${view.review?.actor ?? '—'} · 已覆盖 ${view.review?.overriddenFields.join('/') || '无'}`}</p>
      <p className="insp-note">{`原始（只读）：${raw ? `${raw.label} · ${raw.kind} · ${raw.classification} · 置信度 ${raw.confidence} · ${raw.startMicros}–${raw.endMicros}µs` : '无原始观测'}`}</p>
      <p className="insp-note">{`生效（只读）：${view.label} · ${view.startMicros}–${view.endMicros}µs · 置信度 ${view.confidence}`}</p>
      <ReviewButtons anchorId={view.anchorId} actor={actor} onStatus={onStatus} />
      {approved && <OverrideFields key={`${view.anchorId}:${revision}`} view={view} actor={actor} onStatus={onStatus} />}
    </div>
  );
}

export function PerceptionReview({ project, actor, onStatus }: {
  readonly project: Project;
  readonly actor: string;
  readonly onStatus: (status: string) => void;
}): ReactElement {
  const runs = perceptionRuns(project);
  const views = anchorObservations(project);
  const sourced = new Set(views.map((v) => `${v.source?.runId}:${v.source?.observationId}`));
  return (
    <section aria-label="感知审核操作">
      <h3>原始观测（只读）</h3>
      {runs.map((run) => (
        <div key={run.runId} data-run-id={run.runId}>
          <p>{`${run.backend} · ${run.algorithmId}@${run.algorithmVersion} · ${run.determinism} · ${run.observations.length} 条观测`}</p>
          {run.observations.map((o) => (
            <div key={o.observationId} data-observation-id={o.observationId}>
              <span>{`${o.label} · ${o.kind} · ${o.classification} · 置信度 ${o.confidence}（只读） · ${o.startMicros}–${o.endMicros}µs`}</span>
              <ProposeButton runId={run.runId} observationId={o.observationId} duplicate={sourced.has(`${run.runId}:${o.observationId}`)} actor={actor} onStatus={onStatus} />
            </div>
          ))}
        </div>
      ))}
      <h3>已提议锚点</h3>
      {views.map((view) => (
        <AnchorRow key={view.anchorId} view={view} revision={project.revision} actor={actor} onStatus={onStatus} />
      ))}
    </section>
  );
}
