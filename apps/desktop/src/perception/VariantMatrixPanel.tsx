/**
 * Ordered variant matrix panel (M3 · C01 §"Ordered variant matrix and atomic rebase").
 *
 * `project` is read for the current definitions and the revision only; nothing here patches a
 * project. The native answer is authoritative: a `conflict` arm never reads `result.project`, a
 * rejection shows its own code / message and no result, and every answer is bound to one
 * `project.id:project.revision`, so a project update hides it instead of showing a stale hash.
 */
import { useState, type ReactElement } from 'react';
import type { Project, VariantMatrixResult, VariantSelection } from '@next-nle/contracts';
import { evaluateVariants, rebaseVariants } from './actions';
import { assertVariantSelection } from './commands';
import { matrixConflictRows, matrixLayers, matrixRebaseIds } from './variant-matrix';

type Mode = 'base' | 'single' | 'matrix';

/** One answer for one exact project identity, with the rebase order the user arranges. */
interface View {
  key: string;
  result: VariantMatrixResult | null;
  order: string[];
  note: string | null;
}

const MODES: ReadonlyArray<readonly [Mode, string]> = [['base', '基础 base'], ['single', '单一 single'], ['matrix', '有序矩阵 matrix']];
const FIELD = { border: 0, margin: 0, padding: 0 } as const;
const TABLE = { width: '100%', borderCollapse: 'collapse', fontSize: 10 } as const;
const CELL = { border: '1px solid var(--line)', padding: '2px 4px', textAlign: 'left', verticalAlign: 'top' } as const;
const MISSING = '—';
const stateOf = (v: Project['variants'][number]): string => `base r${v.baseRevision} · ${v.enabled ? '启用' : '停用'}`;

/** A typed RPC / command rejection or a bare string, verbatim — never a substitute result. */
function failureText(e: unknown): string {
  const rec = typeof e === 'object' && e !== null ? (e as { code?: unknown; message?: unknown; data?: unknown }) : null;
  const data = typeof rec?.data === 'object' && rec.data !== null ? (rec.data as Record<string, unknown>) : null;
  const revision = data && ('expectedRevision' in data || 'actualRevision' in data) ? ` expectedRevision=${String(data.expectedRevision)} actualRevision=${String(data.actualRevision)}` : '';
  const code = typeof rec?.code === 'string' ? `${rec.code}：` : '';
  return `${code}${typeof e === 'string' ? e : typeof rec?.message === 'string' ? rec.message : String(e)}${revision}`;
}

export function VariantMatrixPanel({ project }: { project: Project }): ReactElement {
  const [mode, setMode] = useState<Mode>('base');
  const [singleId, setSingleId] = useState('');
  const [matrixIds, setMatrixIds] = useState<string[]>([]);
  const [busy, setBusy] = useState<'evaluate' | 'rebase' | null>(null);
  const [view, setView] = useState<View | null>(null);

  /** Chosen definitions are never rewritten by a project update; an answer shows for one identity only. */
  const key = `${project.id}:${project.revision}`;
  const shown = view !== null && view.key === key ? view : null;
  const result = shown?.result ?? null;
  const conflict = result?.status === 'conflict' ? result : null;
  const evaluated = result?.status === 'evaluated' ? result : null;
  const rows = conflict !== null ? matrixConflictRows(conflict) : [];
  const layers = result !== null ? matrixLayers(result) : [];
  const ids = conflict !== null ? matrixRebaseIds(conflict) : [];
  const order = shown?.order ?? [];
  const rebaseReady = conflict !== null && ids.length > 0 && order.length === ids.length && ids.every((id) => project.variants.some((v) => v.id === id));
  const selection: VariantSelection = mode === 'base' ? { kind: 'base' } : mode === 'single' ? { kind: 'single', variantId: singleId } : { kind: 'matrix', variantIds: matrixIds as [string, ...string[]] };
  const tag = mode === 'base' ? 'base' : mode === 'single' ? `single:${singleId || MISSING}` : `matrix:[${matrixIds.join(' ') || MISSING}]`;
  const ready = mode === 'base' || (mode === 'single' ? singleId !== '' : matrixIds.length > 0);
  const nameOf = (id: string): string => project.variants.find((v) => v.id === id)?.name ?? MISSING;

  /** Evaluate is read-only; rebase is one dispatch. Both keep the answer bound to the key they started with. */
  const run = async (kind: 'evaluate' | 'rebase'): Promise<void> => {
    setBusy(kind);
    try {
      if (kind === 'evaluate') {
        setView({ key, result: null, order: [], note: null });
        const answer = await evaluateVariants(assertVariantSelection(selection));
        setView({ key, result: answer, order: matrixRebaseIds(answer), note: null });
      } else {
        const applied = await rebaseVariants(order);
        setView((s) => (s === null ? s : { ...s, note: applied.ok ? `variants.rebase 已提交 · r${applied.revision}` : failureText(applied.error) }));
      }
    } catch (e) {
      setView((s) => (kind === 'rebase' && s !== null ? { ...s, note: failureText(e) } : { key, result: null, order: [], note: failureText(e) }));
    } finally {
      setBusy(null);
    }
  };

  const toggle = (id: string): void => setMatrixIds((s) => (s.includes(id) ? s.filter((x) => x !== id) : [...s, id]));
  const move = (i: number, d: number): void => {
    setView((s) => {
      if (s === null || s.key !== key) return s;
      const next = [...s.order];
      const j = i + d;
      if (j < 0 || j >= next.length) return s;
      [next[i], next[j]] = [next[j], next[i]];
      return { ...s, order: next };
    });
  };

  return (
    <section className="insp-section" aria-label="有序变体矩阵" data-variant-selection={tag} data-variant-matrix-status={result?.status ?? 'none'}>
      <div className="insp-section-head">
        <span>有序变体矩阵</span>
        <span className="section-tail">{`r${project.revision} · 只读比较`}</span>
      </div>
      <fieldset className="insp-fields" style={FIELD}>
        <legend>求值选择（显式）</legend>
        <div role="group" aria-label="求值选择">
          {MODES.map(([value, label]) => (
            <button key={value} type="button" className="btn btn-secondary btn-sm" aria-pressed={mode === value} disabled={busy !== null} onClick={() => setMode(value)}>{label}</button>
          ))}
        </div>
        <p className="insp-note mono">{`selection ${tag}`}</p>
        {mode === 'single' && (
          <label className="field">
            <span className="field-label">单一变体（single）</span>
            <span className="field-control">
              <select className="input" aria-label="单一变体" value={singleId} disabled={busy !== null} onChange={(e) => setSingleId(e.target.value)}>
                <option value="">— 显式选择一个变体 —</option>
                {singleId !== '' && !project.variants.some((v) => v.id === singleId) && <option value={singleId}>{`${singleId}（当前定义不可用）`}</option>}
                {project.variants.map((v) => <option key={v.id} value={v.id}>{`${v.name} · ${stateOf(v)}`}</option>)}
              </select>
            </span>
          </label>
        )}
        {mode === 'matrix' && (
          <>
            <fieldset className="insp-fields" style={FIELD}>
              <legend>候选定义（勾选即追加；声明顺序即求值顺序）</legend>
              {project.variants.map((v) => (
                <label key={v.id} className="field field-inline">
                  <span className="field-label">{v.name}</span>
                  <span className="field-control">
                    <input type="checkbox" checked={matrixIds.includes(v.id)} disabled={busy !== null} aria-label={`矩阵成员 ${v.name} · ${v.id}`} onChange={() => toggle(v.id)} />
                    <span className="mono">{`${v.id} · ${stateOf(v)}`}</span>
                  </span>
                </label>
              ))}
            </fieldset>
            <ol className="insp-fields" aria-label="有序矩阵成员">
              {matrixIds.map((id, i) => <li key={id} className="kv-val">{`${i + 1}. ${nameOf(id)} · ${id}`}</li>)}
            </ol>
            <p className="insp-note is-warn">矩阵没有单一变体 Program / QC / 导出身份，不会被折算成 single。</p>
          </>
        )}
        <button type="button" className="btn btn-primary btn-sm" disabled={busy !== null || !ready} onClick={() => void run('evaluate')}>{busy === 'evaluate' ? '求值中…' : '求值（只读）'}</button>
        {!ready && <p className="insp-note is-warn">需要显式选择：single 要一个 variantId，matrix 要至少一个有序 id。</p>}
      </fieldset>
      {shown?.note != null && <p className="insp-note is-error" role="alert">{shown.note}</p>}
      {result !== null && (
        <ul className="insp-fields" aria-label="层诊断（含停用层）">
          {layers.map((layer) => <li key={layer.variantId} className="kv-val">{`${layer.variantId} · ${layer.enabled ? '启用' : '停用（仍计入身份）'}`}</li>)}
        </ul>
      )}
      {conflict !== null && (
        <div className="insp-fields">
          <p className="insp-note is-warn">{`冲突 ${rows.length} 条 · r${conflict.inputRevision}：conflict 结果不携带 project，也不声明任何求值。`}</p>
          <table style={TABLE}>
            <caption>冲突明细（只读）</caption>
            <thead><tr>{['variantId', 'other', 'op', 'path', 'from', 'reason', 'r'].map((h) => <th key={h} scope="col" style={CELL}>{h}</th>)}</tr></thead>
            <tbody>
              {rows.map((row, i) => (
                <tr key={`${row.variantId}:${row.op}:${row.path}:${i}`}>
                  {[row.variantId, row.otherVariantId ?? MISSING, row.op, row.path, row.from ?? MISSING, row.reason, `${row.baseRevision}→${row.targetRevision}`].map((cell, c) => (
                    <td key={c} style={CELL} className={c === 6 ? 'tnum' : 'mono'}>{cell}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
          <ol aria-label="有序依赖 id（冲突涉及的变体）">
            {order.map((id, i) => (
              <li key={id} className="kv-val">
                {`${i + 1}. ${nameOf(id)} · ${id}`}
                <button type="button" className="btn btn-secondary btn-sm" aria-label={`上移 ${id}`} disabled={!rebaseReady || busy !== null || i === 0} onClick={() => move(i, -1)}>上移</button>
                <button type="button" className="btn btn-secondary btn-sm" aria-label={`下移 ${id}`} disabled={!rebaseReady || busy !== null || i === order.length - 1} onClick={() => move(i, 1)}>下移</button>
              </li>
            ))}
          </ol>
          {rebaseReady ? (
            <button type="button" className="btn btn-primary btn-sm" disabled={busy !== null} onClick={() => void run('rebase')}>{busy === 'rebase' ? '提交中…' : '提交一次原子 variants.rebase'}</button>
          ) : (
            <p className="insp-note">{`冲突结果没有给出可在当前定义中完整解析的有序 id 列表（${ids.length} 个），rebase 保持禁用；这里不对冲突能否解决作任何断言。`}</p>
          )}
        </div>
      )}
      {evaluated !== null && (
        <div className="insp-fields">
          <p className="insp-note mono">{`evaluationHash ${evaluated.evaluationHash} · r${evaluated.inputRevision} · ${JSON.stringify(evaluated.selection)}`}</p>
          <table style={TABLE}>
            <caption>评估工程片段（只读 · RPC 结果本身）</caption>
            <thead><tr>{['clipId', 'type', 'startMicros', 'selectedProps'].map((h) => <th key={h} scope="col" style={CELL}>{h}</th>)}</tr></thead>
            <tbody>
              {evaluated.project.tracks.flatMap((track) => track.clips).map((clip) => (
                <tr key={clip.id}>
                  {[clip.id, clip.type, clip.startMicros, 'props' in clip ? JSON.stringify(clip.props) : MISSING].map((cell, c) => (
                    <td key={c} style={CELL} className={c === 2 ? 'tnum' : 'mono'}>{cell}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
          <p className="insp-note">只读比较：不写入工程，也不替代当前工程或导出。</p>
        </div>
      )}
    </section>
  );
}

export default VariantMatrixPanel;
