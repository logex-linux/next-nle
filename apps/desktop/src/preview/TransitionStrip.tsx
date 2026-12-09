/**
 * Continuous handoff strip: the tail of the previous MG clip and the head of the
 * selected one, rendered frame by frame around the cut. This is how an editor
 * checks that the focus object and camera relay instead of the stage resetting.
 */
import { useMemo } from 'react';
import type { MgClip } from '@next-nle/contracts';
import { Icon } from '../design-system/Icon';
import { mgRequest } from './composition';
import { boundaryVerdict, transitionWindow } from './transition';
import { MotionFrame } from './MotionFrame';
import { app, playhead, useStore } from '../state/store';
import { timecode } from '../timeline/geometry';

export function TransitionStrip() {
  const project = useStore(app, (s) => s.project);
  const selection = useStore(app, (s) => s.selection);
  const aspect = useStore(app, (s) => s.aspect);
  const micros = useStore(playhead, (p) => p.micros);

  const mgClip = useMemo<MgClip | null>(() => {
    if (!project || !selection) return null;
    for (const track of project.tracks) for (const clip of track.clips) if (clip.id === selection && clip.type === 'mg') return clip;
    return null;
  }, [project, selection]);

  const strip = useMemo(() => {
    if (!project || !mgClip) return null;
    const window = transitionWindow(project, mgClip, 3);
    if (!window.previous) return { window, verdict: null, requests: [] as Array<{ key: string; micros: number; side: 'out' | 'in'; label: string; request: ReturnType<typeof mgRequest>; offset: number }> };
    const requests = window.frames.map((f) => {
      const clip = f.clipId === mgClip.id ? mgClip : (window.previous as MgClip);
      return { key: `${f.clipId}:${Math.round(f.micros)}`, micros: f.micros, side: f.side, label: f.label, offset: f.offset, request: mgRequest(project, clip, f.micros, aspect) };
    });
    return { window, verdict: boundaryVerdict(project, mgClip, aspect), requests };
  }, [project, mgClip, aspect]);

  if (!strip) return null;
  if (!strip.window.previous) {
    return (
      <div className="transition-strip is-empty">
        <span className="transition-note">
          <Icon name="link" size={12} /> 选中的 MG 镜头没有衔接前序，无法对比 handoff 过渡。
        </span>
      </div>
    );
  }
  const { verdict } = strip;
  return (
    <div className="transition-strip">
      <div className="transition-head">
        <span className="transition-title">Handoff 过渡</span>
        <span className="transition-shots">
          {strip.window.previous!.shotId} → {mgClip?.shotId}
        </span>
        {verdict && (
          <span className={`badge ${verdict.continuous ? 'badge-accent' : 'badge-danger'}`} title={verdict.findings.map((f) => f.message).join('\n') || undefined}>
            {verdict.continuous ? '连续' : `${verdict.findings.length} 处跳变`}
          </span>
        )}
        {verdict?.focusShift !== null && verdict !== null && <span className="transition-meta tnum">焦点位移 {(verdict.focusShift * 100).toFixed(1)}%</span>}
        <span className="transition-meta tnum">{timecode(strip.window.boundaryMicros, project!.timebase.fps)} 切点</span>
      </div>
      <div className="transition-frames">
        {strip.requests.map((f) => (
          <button
            key={f.key}
            type="button"
            className={`transition-frame side-${f.side} ${Math.abs(f.micros - micros) < 16_000 ? 'is-current' : ''}`}
            title={`${f.label} · ${timecode(f.micros, project!.timebase.fps)}`}
            onClick={() => playhead.set({ micros: Math.round(Math.max(0, f.micros)), playing: false })}
          >
            <MotionFrame request={f.request} />
            <span className="transition-label tnum">{f.side === 'out' ? f.offset : `+${f.offset}`}</span>
          </button>
        ))}
      </div>
    </div>
  );
}
