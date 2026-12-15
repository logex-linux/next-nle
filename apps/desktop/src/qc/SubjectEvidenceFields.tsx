/**
 * Explicit subject-evidence fields for native QC (C01 §"Approved subject
 * consumption", C02 `SubjectEvidence`): the mode defaults to `approved_anchor`
 * with an empty anchor id, an eligible anchor is never auto-selected even when
 * there is exactly one, and the manual box draft reaches a request only after
 * the user explicitly switches to `manual`. The selection is derived in a pure
 * `useMemo` and reported from an effect, so no hover, no render and no default
 * yields passing evidence; a typed error keeps `evidence: null` — no fallback
 * box, no legacy `subjectBox`.
 */
import { useEffect, useMemo, useState, type CSSProperties, type ReactElement, type ReactNode } from 'react';
import type { Project, SubjectBox, SubjectEvidence, VariantSelection } from '@next-nle/contracts';
import { approvedSubjectAnchors, type AnchorObservationView } from '../perception/view';
import { SubjectEvidenceError, subjectEvidenceFor, type SubjectEvidenceContext, type SubjectEvidenceRequest } from './subject-evidence';

type Mode = 'approved_anchor' | 'manual';

const BOX_FIELDS = [
  { key: 'x', label: 'X' },
  { key: 'y', label: 'Y' },
  { key: 'width', label: '宽' },
  { key: 'height', label: '高' },
] as const;

type BoxKey = (typeof BOX_FIELDS)[number]['key'];

/** Draft text only: it becomes a request box solely in explicit `manual` mode. */
const DEFAULT_BOX_TEXT: Record<BoxKey, string> = { x: '0.3', y: '0.2', width: '0.4', height: '0.6' };

const ROW: CSSProperties = { display: 'flex', alignItems: 'center', gap: 6 };
const FILL: CSSProperties = { width: '100%', minWidth: 0 };

/** Empty or malformed text becomes `NaN` so validation rejects it; nothing is clamped or substituted. */
function parseBoxField(text: string): number {
  const trimmed = text.trim();
  return trimmed === '' ? Number.NaN : Number(trimmed);
}

function Row({ label, children }: { label: string; children: ReactNode }): ReactElement {
  return (
    <label className="qc-metric" style={ROW}>
      <span style={{ flex: '0 0 auto' }}>{label}</span>
      {children}
    </label>
  );
}

/** What the parent needs to run (or block) one QC pass for one context. */
export interface SubjectEvidenceSelection {
  contextKey: string;
  request: SubjectEvidenceRequest;
  evidence: SubjectEvidence | null;
  error: string | null;
}

export interface Props {
  project: Project | null;
  canvasId: string | null;
  micros: string | null;
  variantId: string | null;
  contextKey: string;
  disabled: boolean;
  onChange: (selection: SubjectEvidenceSelection) => void;
}

export function SubjectEvidenceFields({ project, canvasId, micros, variantId, contextKey, disabled, onChange }: Props): ReactElement {
  const [mode, setMode] = useState<Mode>('approved_anchor');
  const [anchorId, setAnchorId] = useState('');
  const [actor, setActor] = useState('');
  const [rationale, setRationale] = useState('');
  const [boxText, setBoxText] = useState<Record<BoxKey, string>>(DEFAULT_BOX_TEXT);

  const selection = useMemo<VariantSelection>(() => (variantId ? { kind: 'single', variantId } : { kind: 'base' }), [variantId]);
  /** The evidence context exists only when project, canvas and exact time are all present. */
  const ctx = useMemo<SubjectEvidenceContext | null>(
    () => (project && canvasId !== null && micros !== null ? { project, canvasId, selection, micros } : null),
    [project, canvasId, micros, selection],
  );
  const eligible = useMemo<readonly AnchorObservationView[]>(
    () => (ctx ? approvedSubjectAnchors(ctx.project, { canvasId: ctx.canvasId, micros: ctx.micros, selection: ctx.selection }) : []),
    [ctx],
  );

  const report = useMemo<SubjectEvidenceSelection>(() => {
    const request: SubjectEvidenceRequest =
      mode === 'approved_anchor'
        ? { mode: 'approved_anchor', anchorId }
        : {
            mode: 'manual',
            box: { x: parseBoxField(boxText.x), y: parseBoxField(boxText.y), width: parseBoxField(boxText.width), height: parseBoxField(boxText.height) } satisfies SubjectBox,
            actor,
            rationale,
          };
    if (!ctx) return { contextKey, request, evidence: null, error: 'CONTEXT_NOT_READY：缺少工程、画布或精确时间，主体证据保持阻断' };
    try {
      return { contextKey, request, evidence: subjectEvidenceFor(request, ctx), error: null };
    } catch (e: unknown) {
      return { contextKey, request, evidence: null, error: e instanceof SubjectEvidenceError ? `${e.code}：${e.message}` : String(e) };
    }
  }, [ctx, contextKey, mode, anchorId, boxText, actor, rationale]);

  /**
   * The parent is expected to pass a stable `onChange` (`useCallback`) and to
   * memoize what it stores: an inline arrow re-runs this effect once per parent
   * render with the very same selection.
   */
  useEffect(() => onChange(report), [report, onChange]);

  const staleAnchor = anchorId !== '' && !eligible.some((view) => view.anchorId === anchorId);
  const blockedNote =
    mode !== 'approved_anchor'
      ? null
      : !ctx
        ? '上下文未就绪：候选锚点不可用，approved_anchor 保持阻断。'
        : eligible.length === 0
          ? '此画布、选择与时间下没有已批准的语义主体锚点，approved_anchor 保持阻断。'
          : null;

  return (
    <div className="qc-metrics" data-qc-subject-evidence-key={contextKey} data-qc-subject-evidence-mode={mode}>
      <Row label="主体证据">
        <select aria-label="主体证据" value={mode} disabled={disabled} style={FILL} onChange={(e) => setMode(e.target.value === 'manual' ? 'manual' : 'approved_anchor')}>
          <option value="approved_anchor">批准的语义主体锚点</option>
          <option value="manual">人工复核框（manual）</option>
        </select>
      </Row>
      {mode === 'approved_anchor' && (
        <Row label="批准的语义主体锚点">
          <select aria-label="批准的语义主体锚点" value={anchorId} disabled={disabled} style={FILL} onChange={(e) => setAnchorId(e.target.value)}>
            <option value="">— 显式选择一个已批准的锚点 —</option>
            {staleAnchor && <option value={anchorId}>{`${anchorId}（当前上下文不可用）`}</option>}
            {eligible.map((view) => (
              <option key={view.anchorId} value={view.anchorId}>{`${view.label} · ${view.anchorId}`}</option>
            ))}
          </select>
        </Row>
      )}
      {blockedNote !== null && <p className="insp-note is-error">{blockedNote}</p>}
      {mode === 'manual' && (
        <>
          <Row label="复核人">
            <input aria-label="复核人" value={actor} disabled={disabled} style={FILL} onChange={(e) => setActor(e.target.value)} />
          </Row>
          <Row label="复核理由">
            <input aria-label="复核理由" value={rationale} disabled={disabled} style={FILL} onChange={(e) => setRationale(e.target.value)} />
          </Row>
          <div role="group" aria-label="人工复核框（归一化 0–1）" style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 6 }}>
            {BOX_FIELDS.map((field) => (
              <Row key={field.key} label={field.label}>
                <input
                  type="number"
                  inputMode="decimal"
                  min={0}
                  max={1}
                  step={0.01}
                  className="tnum"
                  aria-label={`${field.label}（归一化 0–1）`}
                  aria-invalid={!Number.isFinite(parseBoxField(boxText[field.key]))}
                  value={boxText[field.key]}
                  disabled={disabled}
                  style={FILL}
                  onChange={(e) => setBoxText((s) => ({ ...s, [field.key]: e.target.value }))}
                />
              </Row>
            ))}
          </div>
          <p className="insp-note is-warn">{`manual不是原始感知真值：复核人 ${actor.trim() || '未填写'}，理由 ${rationale.trim() || '未填写'}。`}</p>
        </>
      )}

      {report.error !== null && <p className="insp-note is-error">{`主体证据受阻：${report.error}`}</p>}
    </div>
  );
}
