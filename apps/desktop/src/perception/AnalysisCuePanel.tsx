/**
 * Perception analysis and cue-suggestion panel (M3 · C01 §"macOS capability,
 * analysis and trusted ingest", §"Cue-to-SFX recommendation and approval").
 *
 * Every read is an explicit button click: capabilities, frame analysis (recorded
 * as one `EditorCommand`) and read-only cue suggestions. Accepting a suggestion
 * is a separate, explicit click that dispatches `cue.accept_suggestion` with the
 * operator's actor. No effect calls the backend, no suggestion binds itself and
 * no local draft ever becomes project state.
 */
import { useMemo, useRef, useState, type ReactElement } from 'react';
import { formatI64Micros, type CueSfxSuggestion, type PerceptionCapabilities, type Project, type VariantSelection } from '@next-nle/contracts';
import { app, playhead, useStore } from '../state/store';
import { canvasFor } from '../preview/composition';
import { snapToFrame } from '../timeline/geometry';
import { acceptCue, analyseAndRecord, perceptionCapabilities, suggestCues } from './actions';
import { captureTimesForClip } from '../qc/native-audit';
import type { AnyClip } from '../inspector/clip-model';

function failureText(e: unknown): string {
  if (typeof e === 'object' && e !== null) {
    const rec = e as { code?: unknown; message?: unknown };
    const code = typeof rec.code === 'string' ? `${rec.code}：` : '';
    return `${code}${typeof rec.message === 'string' ? rec.message : String(e)}`;
  }
  return String(e);
}

function selectionTag(selection: VariantSelection): string {
  if (selection.kind === 'base') return 'base';
  if (selection.kind === 'single') return `single:${selection.variantId}`;
  return `matrix:[${selection.variantIds.join(' ')}]`;
}

/** Canonical µs of the frame-snapped playhead, or `null` when it cannot be represented. */
function frameMicrosOf(project: Project, micros: number): string | null {
  try {
    const snapped = snapToFrame(micros, project.timebase.fps);
    if (!Number.isSafeInteger(snapped) || snapped < 0) return null;
    return formatI64Micros(BigInt(snapped));
  } catch {
    return null;
  }
}

interface SuggestionAnswer {
  key: string;
  suggestions: readonly CueSfxSuggestion[];
}

export function AnalysisCuePanel({ project, actor, onStatus, clip = null }: {
  readonly project: Project;
  readonly actor: string;
  readonly onStatus: (status: string) => void;
  readonly clip?: AnyClip | null;
}): ReactElement {
  const aspect = useStore(app, (s) => s.aspect);
  const variantId = useStore(app, (s) => s.variantId);
  const micros = useStore(playhead, (p) => p.micros);
  const [pending, setPending] = useState<readonly string[]>([]);
  const live = useRef<Set<string>>(new Set());
  const [capabilities, setCapabilities] = useState<PerceptionCapabilities | null>(null);
  const [backend, setBackend] = useState('');
  const [runId, setRunId] = useState('');
  const [answer, setAnswer] = useState<SuggestionAnswer | null>(null);

  const selection = useMemo<VariantSelection>(() => (variantId ? { kind: 'single', variantId } : { kind: 'base' }), [variantId]);
  const canvas = useMemo(() => canvasFor(project, aspect), [project, aspect]);
  const atMicros = useMemo(() => frameMicrosOf(project, micros), [project, micros]);
  const contextKey = `${project.id}:${project.revision}:${canvas.id}:${JSON.stringify(selection)}:${runId}`;
  const windowTimes = useMemo(() => {
    if (clip?.type !== 'mg' || atMicros === null) return null;
    try {
      return captureTimesForClip(clip, project.timebase.fps, atMicros);
    } catch {
      return null;
    }
  }, [clip, project.timebase.fps, atMicros]);
  const runs = project.perceptionRuns ?? [];
  const runStale = runId !== '' && !runs.some((run) => run.id === runId);
  const suggestions = answer !== null && answer.key === contextKey ? answer.suggestions : null;

  const fire = (key: string, send: () => Promise<void>): void => {
    if (live.current.has(key)) return;
    live.current.add(key);
    setPending([...live.current]);
    void (async () => {
      try {
        await send();
      } finally {
        live.current.delete(key);
        setPending([...live.current]);
      }
    })();
  };

  const loadCapabilities = (): void => {
    fire('capabilities', async () => {
      try {
        const caps = await perceptionCapabilities();
        setCapabilities(caps);
        const summary = caps.capabilities.map((c) => `${c.backend} ${c.available ? 'available' : 'unavailable'} ${c.determinism}`).join(' · ');
        onStatus(`感知能力（只读）：${summary}`);
      } catch (e) {
        onStatus(failureText(e));
      }
    });
  };

  const analyse = (): void => {
    if (atMicros === null) {
      onStatus('VALIDATION_FAILED：当前播放头无法换算为规范微秒时间');
      return;
    }
    fire('analyse', async () => {
      try {
        const result = await analyseAndRecord({ atMicros, canvasId: canvas.id, selection, ...(backend ? { backend } : {}) });
        onStatus(result.ok ? `感知运行已记录 · r${result.revision}（⌘Z 可撤销）` : `${result.error.code}：${result.error.message}`);
      } catch (e) {
        onStatus(failureText(e));
      }
    });
  };

  const analyseWindow = (): void => {
    if (windowTimes === null || atMicros === null) return;
    fire('analyse-window', async () => {
      try {
        const result = await analyseAndRecord({ atMicros, canvasId: canvas.id, selection, ...(backend ? { backend } : {}), windowTimesMicros: windowTimes });
        onStatus(result.ok ? `窗口感知运行已记录 · r${result.revision}（${windowTimes.length} 帧，⌘Z 可撤销）` : `${result.error.code}：${result.error.message}`);
      } catch (e) {
        onStatus(failureText(e));
      }
    });
  };

  const requestSuggestions = (): void => {
    if (runId === '' || runStale || atMicros === null) return;
    const key = contextKey;
    fire('suggest', async () => {
      try {
        const list = await suggestCues({ runId, canvasId: canvas.id, selection });
        setAnswer({ key, suggestions: list });
        onStatus(`Cue 建议（只读）：${list.length} 条，尚未绑定到工程`);
      } catch (e) {
        setAnswer(null);
        onStatus(failureText(e));
      }
    });
  };

  const accept = (suggestion: CueSfxSuggestion): void => {
    fire(`accept:${suggestion.suggestionId}`, async () => {
      try {
        const result = await acceptCue({ suggestion, actor });
        onStatus(result.ok ? `cue 已接受 · r${result.revision}（⌘Z 可撤销）` : `${result.error.code}：${result.error.message}`);
      } catch (e) {
        onStatus(failureText(e));
      }
    });
  };

  const busy = pending.length > 0;
  return (
    <section className="insp-section" aria-label="感知分析与 Cue" data-perception-analysis>
      <div className="insp-section-head">
        <span>感知分析与 Cue</span>
        <span className="section-tail">{`r${project.revision} · 显式读取`}</span>
      </div>
      <div className="insp-fields">
        <p className="insp-note mono">{`canvas ${canvas.id} · ${atMicros ?? '—'}µs · ${selectionTag(selection)}`}</p>
        <label className="field">
          <span className="field-label">感知后端</span>
          <span className="field-control">
            <select className="input" aria-label="感知后端" value={backend} disabled={busy} onChange={(e) => setBackend(e.target.value)}>
              <option value="">自动（本地确定性回退）</option>
              <option value="apple-vision" disabled={capabilities !== null && !(capabilities.capabilities.find((item) => item.backend === 'apple-vision')?.available ?? false)}>
                Apple Vision（语义主体）
              </option>
              <option value="coreml" disabled={capabilities !== null && !(capabilities.capabilities.find((item) => item.backend === 'coreml')?.available ?? false)}>
                CoreML（需已安装模型）
              </option>
            </select>
          </span>
        </label>
        <div role="group" aria-label="感知读取动作">
          <button type="button" className="btn btn-secondary btn-sm" disabled={pending.includes('capabilities')} onClick={loadCapabilities}>
            {pending.includes('capabilities') ? '读取中…' : '读取能力（只读）'}
          </button>{' '}
          <button type="button" className="btn btn-primary btn-sm" disabled={atMicros === null || pending.includes('analyse')} onClick={analyse}>
            {pending.includes('analyse') ? '分析中…' : '分析当前帧并记录'}
          </button>{' '}
          {windowTimes !== null && (
            <button type="button" className="btn btn-secondary btn-sm" disabled={pending.includes('analyse-window')} onClick={analyseWindow}>
              {pending.includes('analyse-window') ? '窗口分析中…' : `分析片段窗口并记录（${windowTimes.length} 帧）`}
            </button>
          )}
        </div>
        {capabilities !== null && (
          <ul className="insp-fields" aria-label="感知能力矩阵（只读）">
            {capabilities.capabilities.map((capability) => (
              <li key={capability.backend} className="kv-val mono" data-capability-backend={capability.backend} data-available={capability.available ? 'true' : 'false'}>
                {`${capability.backend} · ${capability.available ? 'available' : 'unavailable'} · ${capability.determinism}${capability.reason ? ` · ${capability.reason}` : ''}${capability.fallback ? ` · fallback ${capability.fallback.backend} (${capability.fallback.reason})` : ''}`}
              </li>
            ))}
          </ul>
        )}
        <label className="field">
          <span className="field-label">已记录运行</span>
          <span className="field-control">
            <select className="input" aria-label="已记录运行" value={runId} disabled={busy} onChange={(e) => setRunId(e.target.value)}>
              <option value="">— 显式选择一次已记录运行 —</option>
              {runStale && <option value={runId}>{`${runId}（当前工程不可用）`}</option>}
              {runs.map((run) => (
                <option key={run.id} value={run.id}>{`${run.algorithmId}@${run.algorithmVersion} · r${run.sourceRevision} · ${run.id}`}</option>
              ))}
            </select>
          </span>
        </label>
        <button type="button" className="btn btn-primary btn-sm" disabled={runId === '' || runStale || pending.includes('suggest')} onClick={requestSuggestions}>
          {pending.includes('suggest') ? '建议生成中…' : '生成 Cue 建议（只读）'}
        </button>
        {suggestions !== null && (
          <div className="insp-fields" aria-label="Cue 建议（只读）">
            {suggestions.length === 0 ? (
              <p className="insp-note">当前运行没有符合条件的已批准节拍/动作锚点或音频素材。</p>
            ) : (
              suggestions.map((suggestion) => (
                <div key={suggestion.suggestionId} className="insp-note" data-cue-suggestion-id={suggestion.suggestionId}>
                  <span className="mono">{`cue ${suggestion.cueId} · ${suggestion.atMicros}µs · sfx ${suggestion.sfxAssetId} · ${suggestion.gainDb} dB · conf ${suggestion.confidence} · ${suggestion.reason}`}</span>{' '}
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm"
                    aria-label={`接受建议 ${suggestion.suggestionId}`}
                    disabled={pending.includes(`accept:${suggestion.suggestionId}`)}
                    onClick={() => accept(suggestion)}
                  >
                    {pending.includes(`accept:${suggestion.suggestionId}`) ? '提交中…' : '接受建议（EditorCommand）'}
                  </button>
                </div>
              ))
            )}
            <p className="insp-note">建议不会自行绑定；点击「接受建议」才会提交一条带 actor 与当前修订的 EditorCommand。</p>
          </div>
        )}
      </div>
    </section>
  );
}
