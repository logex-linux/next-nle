/** Handoff debugger: what arrives, what this shot will hand on, and the focus geometry. */
import { useMemo, useState } from 'react';
import { resolveHandoff, type Handoff, type Orientation } from '@next-nle/motion-engine';
import { getLibraryShot } from '@next-nle/shot-library';
import { setHandoffBody } from '../bridge/commands';
import { Button, Field, ScrubSlider } from '../design-system/components';
import { Icon } from '../design-system/Icon';
import { dispatch } from '../state/session';
import { app, notify, useStore } from '../state/store';
import { mgIncoming, outgoingHandoff, handoffCarriesOutgoing, continuityIssues, type MgClip } from './clip-model';

const MAP_W = 100;
const MAP_H = 56.25;

function FocusMap({ handoff, safe, orientation }: { handoff: ReturnType<typeof resolveHandoff>; safe: { top: number; right: number; bottom: number; left: number }; orientation: Orientation }) {
  const w = Math.max(0.8, (handoff.focusW ?? 0.08) * MAP_W);
  const h = Math.max(0.7, (handoff.focusH ?? 0.006) * MAP_H);
  const cx = handoff.focusX * MAP_W;
  const cy = handoff.focusY * MAP_H;
  const rad = (handoff.heading * Math.PI) / 180;
  const len = 14;
  const accent = handoff.accent ?? '#5B87FF';
  return (
    <div className="handoff-map">
      <svg viewBox={`0 0 ${MAP_W} ${MAP_H}`} role="img" aria-label="Incoming focus geometry">
        <defs>
          <marker id="focus-arrow" viewBox="0 0 6 6" refX="5" refY="3" markerWidth="4" markerHeight="4" orient="auto">
            <path d="M0 0L6 3L0 6z" fill={accent} />
          </marker>
        </defs>
        <rect x="0" y="0" width={MAP_W} height={MAP_H} fill="#0A0B0E" />
        <rect x={safe.left * MAP_W} y={safe.top * MAP_H} width={(1 - safe.left - safe.right) * MAP_W} height={(1 - safe.top - safe.bottom) * MAP_H} fill="none" stroke="rgba(255,255,255,0.22)" strokeDasharray="2 1.6" strokeWidth="0.35" />
        <line x1={MAP_W / 2 - 2} y1={MAP_H / 2} x2={MAP_W / 2 + 2} y2={MAP_H / 2} stroke="rgba(255,255,255,0.18)" strokeWidth="0.3" />
        <line x1={MAP_W / 2} y1={MAP_H / 2 - 2} x2={MAP_W / 2} y2={MAP_H / 2 + 2} stroke="rgba(255,255,255,0.18)" strokeWidth="0.3" />
        <rect x={cx - w / 2} y={cy - h / 2} width={w} height={h} rx={Math.min(1.2, (handoff.radius ?? 0.003) * MAP_W)} fill={accent} fillOpacity={0.26 + 0.5 * (handoff.focusFill ?? 0)} stroke={accent} strokeWidth="0.45" />
        <circle cx={cx} cy={cy} r="0.7" fill={accent} />
        <line x1={cx} y1={cy} x2={cx + Math.cos(rad) * len} y2={cy + Math.sin(rad) * len} stroke={accent} strokeWidth="0.5" markerEnd="url(#focus-arrow)" />
        <text x="3" y={MAP_H - 2.4} fill="rgba(255,255,255,0.5)" fontSize="2.6" fontFamily="NLE Mono, monospace">
          {orientation} · {String(Math.round(handoff.focusX * 100))}%/{String(Math.round(handoff.focusY * 100))}%
        </text>
      </svg>
    </div>
  );
}

const HANDOFF_CODES = new Set(['HANDOFF_OUTGOING_MISSING', 'FOCUS_OUTSIDE', 'MOMENTUM_RANGE']);

export function HandoffDebugger({ clip }: { clip: MgClip }) {
  const project = useStore(app, (s) => s.project)!;
  const aspect = useStore(app, (s) => s.aspect);
  const [live, setLive] = useState<Partial<Handoff> | null>(null);
  const shot = getLibraryShot(clip.shotId);
  const incoming = useMemo(() => mgIncoming(project, clip), [project, clip]);
  const out = useMemo(() => outgoingHandoff(project, clip), [project, clip]);
  const shown = useMemo(() => resolveHandoff({ ...(clip.handoff as Partial<Handoff>), ...(live ?? {}) }), [clip, live]);
  const canvas = project.canvases.find((c) => c.aspectRatio === aspect) ?? project.canvases[0]!;
  const issues = useMemo(() => continuityIssues(project, clip).filter((i) => HANDOFF_CODES.has(i.code)), [project, clip]);
  const carries = handoffCarriesOutgoing(clip, incoming?.clip ?? null);

  const commit = (value: Partial<Handoff>) => {
    setLive(null);
    void dispatch(setHandoffBody(clip.id, { ...(clip.handoff as Record<string, unknown>), ...value }));
  };

  const relay = () => {
    if (!incoming) return;
    const prev = outgoingHandoff(project, incoming.clip);
    if (!prev.handoff) {
      notify('error', `无法取回上一镜头的 outgoing：${prev.error ?? '未知错误'}`);
      return;
    }
    setLive(null);
    void dispatch(setHandoffBody(clip.id, prev.handoff as unknown as Record<string, unknown>));
    notify('success', `已从「${incoming.clip.name}」接管焦点与动量`);
  };

  return (
    <div className="insp-fields">
      <FocusMap handoff={shown} safe={canvas.safeArea} orientation={aspect} />
      <div className="handoff-legend">
        <span className="legend-key">
          <span className="legend-swatch" style={{ background: shown.accent ?? 'var(--accent)' }} />
          焦点
        </span>
        <span className="legend-key">
          <span className="legend-swatch" style={{ border: '1px dashed rgba(255,255,255,0.5)' }} />
          安全区
        </span>
        <span className="legend-key">heading {Math.round(shown.heading)}°</span>
      </div>

      <div className="handoff-origin">
        <Icon name="link" size={12} />
        {incoming ? (
          <>
            接力自 <span className="origin-name">{incoming.clip.name}</span>
            <span className={`badge ${carries ? 'badge-accent' : 'badge-danger'}`}>{carries ? 'outgoing ✓' : 'outgoing ✗'}</span>
          </>
        ) : (
          <span className="text-3">无衔接前序镜头 · 使用镜头默认 handoffIn</span>
        )}
      </div>

      <Field label="Momentum · 进入能量">
        <ScrubSlider label="Momentum" value={shown.momentum} min={0} max={1} step={0.01} format={(v) => v.toFixed(2)} onInput={(v) => setLive({ momentum: v })} onCommit={(v) => commit({ momentum: v })} />
      </Field>
      <Field label="焦点 X（归一化）">
        <ScrubSlider label="Focus X" value={shown.focusX} min={0} max={1} step={0.005} format={(v) => v.toFixed(3)} onInput={(v) => setLive({ focusX: v })} onCommit={(v) => commit({ focusX: v })} />
      </Field>
      <Field label="焦点 Y（归一化）">
        <ScrubSlider label="Focus Y" value={shown.focusY} min={0} max={1} step={0.005} format={(v) => v.toFixed(3)} onInput={(v) => setLive({ focusY: v })} onCommit={(v) => commit({ focusY: v })} />
      </Field>

      <div className="insp-grid2">
        <Button size="sm" variant="secondary" icon="undo" onClick={() => commit((getLibraryShot(clip.shotId)?.definition.defaultHandoff as Partial<Handoff>) ?? {})}>
          镜头默认
        </Button>
        <Button size="sm" variant={carries ? 'secondary' : 'primary'} icon="link" disabled={!incoming} onClick={relay}>
          从上一镜头接力
        </Button>
      </div>

      {issues.map((issue) => (
        <div key={issue.code} className={`insp-note ${issue.level === 'error' ? 'is-error' : 'is-warn'}`}>
          <Icon name="warning" size={12} />
          <span>{issue.text}</span>
        </div>
      ))}

      <div className="kv-row">
        <span className="kv-key">Outgoing</span>
        <span className="kv-val wrap">
          {out.error ? `计算失败：${out.error}` : out.handoff ? `${out.handoff.outgoing?.shotId ?? shot?.definition.shotId} · momentum ${(out.handoff.momentum ?? 0).toFixed(2)}` : '—'}
        </span>
      </div>
      <div className="kv-row">
        <span className="kv-key">Focus size</span>
        <span className="kv-val">
          {(shown.focusW ?? 0).toFixed(3)} × {(shown.focusH ?? 0).toFixed(3)} · r {(shown.radius ?? 0).toFixed(3)}
        </span>
      </div>
      <div className="kv-row">
        <span className="kv-key">Camera</span>
        <span className="kv-val">
          zoom {shown.zoom.toFixed(2)} · drift {Math.round(shown.stageX)},{Math.round(shown.stageY)}
        </span>
      </div>
      <div className="kv-row">
        <span className="kv-key">Light</span>
        <span className="kv-val">
          {shown.glowX !== undefined && shown.glowY !== undefined ? `${shown.glowX.toFixed(2)}, ${shown.glowY.toFixed(2)} · ${(shown.glowStrength ?? 0).toFixed(2)}` : '未携带'}
        </span>
      </div>
    </div>
  );
}
