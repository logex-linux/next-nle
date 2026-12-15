/**
 * Adaptive motion panel (M3 · C01 §"Approved subject consumption and
 * deterministic motion").
 *
 * Shows the bounded avoidance props derived from approved semantic subject
 * anchors for the current canvas / Program selection / frame. Rendering this
 * panel never writes the project or a perception run: only the explicit save
 * button dispatches one `timeline.update_clip` EditorCommand carrying the
 * derived `adaptive` object, which stays undoable like any other edit.
 */
import { useMemo, useRef, useState, type ReactElement } from 'react';
import { formatI64Micros, type MgClip, type Project, type VariantSelection } from '@next-nle/contracts';
import { canvasFor } from '../preview/composition';
import { dispatch } from '../state/session';
import { app, playhead, useStore } from '../state/store';
import { snapToFrame } from '../timeline/geometry';
import { setMgPropBody } from '../bridge/commands';
import { deriveAdaptiveMotion } from './adaptive-motion';

function frameMicrosOf(project: Project, micros: number): string | null {
  try {
    const snapped = snapToFrame(micros, project.timebase.fps);
    if (!Number.isSafeInteger(snapped) || snapped < 0) return null;
    return formatI64Micros(BigInt(snapped));
  } catch {
    return null;
  }
}

function failureText(e: unknown): string {
  if (typeof e === 'object' && e !== null) {
    const rec = e as { code?: unknown; message?: unknown };
    return `${typeof rec.code === 'string' ? `${rec.code}：` : ''}${typeof rec.message === 'string' ? rec.message : String(e)}`;
  }
  return String(e);
}

/** JSON serialization ordering from native commands cannot make an equal plan look stale. */
function stableJson(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map(stableJson).join(',')}]`;
  if (value !== null && typeof value === 'object') {
    const record = value as Record<string, unknown>;
    return `{${Object.keys(record).sort().map((key) => `${JSON.stringify(key)}:${stableJson(record[key])}`).join(',')}}`;
  }
  return JSON.stringify(value);
}

export function AdaptiveMotionPanel({ project, clip }: { readonly project: Project; readonly clip: MgClip }): ReactElement {
  const aspect = useStore(app, (s) => s.aspect);
  const variantId = useStore(app, (s) => s.variantId);
  const micros = useStore(playhead, (p) => p.micros);
  const [busy, setBusy] = useState(false);
  const live = useRef(false);
  const [status, setStatus] = useState<string | null>(null);

  const selection = useMemo<VariantSelection>(() => (variantId ? { kind: 'single', variantId } : { kind: 'base' }), [variantId]);
  const canvas = useMemo(() => canvasFor(project, aspect), [project, aspect]);
  const atMicros = useMemo(() => frameMicrosOf(project, micros), [project, micros]);
  const plan = useMemo(() => {
    if (atMicros === null) return null;
    return deriveAdaptiveMotion(project, {
      canvasId: canvas.id,
      selection,
      micros: atMicros,
      viewport: { width: canvas.width, height: canvas.height, orientation: canvas.aspectRatio, safeArea: canvas.safeArea },
    });
  }, [project, canvas, selection, atMicros]);

  const derived = plan?.props.adaptive ?? null;
  const saved = (clip.props as Record<string, unknown>).adaptive;
  const savedMatches = derived !== null && saved !== undefined && stableJson(saved) === stableJson(derived);
  const savedLabel = saved === undefined ? '未保存' : savedMatches ? '已保存且与当前推导一致' : '已保存但与当前推导不同/已过期';

  const save = (): void => {
    if (!derived || live.current) return;
    live.current = true;
    setBusy(true);
    void (async () => {
      try {
        const result = await dispatch(setMgPropBody(clip, 'adaptive', structuredClone(derived)));
        setStatus(result.ok ? `已保存自适应避让 props · r${result.revision}（⌘Z 可撤销）` : `${result.error.code}：${result.error.message}`);
      } catch (e) {
        setStatus(failureText(e));
      } finally {
        live.current = false;
        setBusy(false);
      }
    })();
  };

  return (
    <section className="insp-section" aria-label="自适应避让" data-adaptive-motion data-adaptive-applied={plan?.appliedAnchorIds.length ?? 0}>
      <div className="insp-section-head">
        <span>自适应避让</span>
        <span className="section-tail">{`已批准 ${plan?.appliedAnchorIds.length ?? 0} · ${savedLabel}`}</span>
      </div>
      <div className="insp-fields">
        <p className="insp-note mono">{`canvas ${canvas.id} · ${atMicros ?? '—'}µs · ${selection.kind === 'base' ? 'base' : selection.kind === 'single' ? `single:${selection.variantId}` : `matrix:[${selection.variantIds.join(' ')}]`}`}</p>
        {derived === null || atMicros === null ? (
          <p className="insp-note">当前画布、Program 选择或帧没有可用的已批准语义主体锚点；镜头保持默认布局。</p>
        ) : (
          <>
            <dl className="insp-fields" data-adaptive-hash={derived.inputHash}>
              <div className="kv-row">
                <dt className="kv-key">avoidRect</dt>
                <dd className="kv-val mono">{`x ${derived.avoidRect.x.toFixed(4)} · y ${derived.avoidRect.y.toFixed(4)} · w ${derived.avoidRect.width.toFixed(4)} · h ${derived.avoidRect.height.toFixed(4)}`}</dd>
              </div>
              <div className="kv-row">
                <dt className="kv-key">anchorIds</dt>
                <dd className="kv-val mono">{derived.anchorIds.join(' · ')}</dd>
              </div>
              <div className="kv-row">
                <dt className="kv-key">inputHash</dt>
                <dd className="kv-val mono">{derived.inputHash}</dd>
              </div>
            </dl>
            <button type="button" className="btn btn-primary btn-sm" disabled={busy || savedMatches} onClick={save}>
              {busy ? '保存中…' : savedMatches ? '已与当前推导一致' : '保存避让 props（EditorCommand）'}
            </button>
            <p className="insp-note">预览不修改工程；保存会写入一条可撤销的 EditorCommand。</p>
          </>
        )}
        {status !== null && <p className="insp-note" role="status">{status}</p>}
      </div>
    </section>
  );
}
