/** Timeline panel: DOM track headers + one Canvas for ruler, markers, clips and playhead. */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { Project } from '@next-nle/contracts';
import { moveClipBody, removeClipBody, setTrackFlagBody, trimClipBody } from '../bridge/commands';
import { Icon, type IconName } from '../design-system/Icon';
import { IconButton } from '../design-system/components';
import { resolveTheme, type TrackCategory } from '../design-system/tokens';
import { dispatch } from '../state/session';
import { app, playhead, useStore } from '../state/store';
import {
  buildModel,
  fitView,
  frameStart,
  hitTest,
  MARKER_H,
  overlaps,
  RULER_H,
  rowAtY,
  snap,
  snapTargets,
  snapToFrame,
  timecode,
  timeToX,
  xToTime,
  zoomAt,
  type ClipItem,
  type TimelineModel,
  type TrackRow,
  type View,
} from './geometry';
import { paintTimeline, type DragGhost } from './paint';

const CATEGORY_ICON: Record<TrackCategory, IconName> = { video: 'film', audio: 'audio', subtitle: 'captions', mg: 'motion', sfx: 'sfx', overlay: 'layers' };

interface Drag {
  mode: 'move' | 'start' | 'end' | 'scrub';
  pointerId: number;
  clip?: ClipItem;
  row?: TrackRow;
  originX: number;
  originY: number;
  moved: boolean;
}

/** Imperative handle used by global shortcuts. */
export const timelineController = {
  zoom: (_factor: number) => {},
  fit: () => {},
  reveal: (_micros: number) => {},
};

/** Interaction frame-interval stats (rAF timestamps), read by the perf capture. */
interface Stats {
  intervals: number[];
  last: number;
}

function percentile(values: number[], p: number): number {
  if (!values.length) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.min(sorted.length - 1, Math.floor((p / 100) * sorted.length))]!;
}

export function TimelinePanel() {
  const project = useStore(app, (s) => s.project);
  const selection = useStore(app, (s) => s.selection);
  const snapEnabled = useStore(app, (s) => s.view.snap);
  const themePref = useStore(app, (s) => s.theme);
  const prefersDark = typeof matchMedia !== 'undefined' ? matchMedia('(prefers-color-scheme: dark)').matches : true;
  const theme = resolveTheme(themePref, prefersDark);
  const model = useMemo(() => (project ? buildModel(project) : null), [project]);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const wrapRef = useRef<HTMLDivElement>(null);
  const headersRef = useRef<HTMLDivElement>(null);
  const viewRef = useRef<View>({ pps: 60, scrollX: 0, scrollY: 0, width: 800, height: 240 });
  const dirty = useRef(true);
  const fitted = useRef(false);
  const ghost = useRef<DragGhost | null>(null);
  const snapAt = useRef<number | null>(null);
  const hover = useRef<{ clipId: string; part: 'body' | 'start' | 'end' } | null>(null);
  const drag = useRef<Drag | null>(null);
  const stats = useRef<Stats>({ intervals: [], last: 0 });
  const [zoomLabel, setZoomLabel] = useState('');
  const modelRef = useRef<TimelineModel | null>(model);
  modelRef.current = model;
  const paintArgs = useRef({ selection, theme, project });
  paintArgs.current = { selection, theme, project };
  // Asset hashes change only with the project, never per painted frame.
  const assetHashes = useRef(new Map<string, string>());
  useEffect(() => {
    assetHashes.current = new Map((project?.assets ?? []).map((a) => [a.id, a.contentHash]));
  }, [project]);

  const markDirty = useCallback(() => {
    dirty.current = true;
  }, []);
  useEffect(markDirty, [model, selection, theme, markDirty]);

  const syncHeaders = useCallback(() => {
    if (headersRef.current) headersRef.current.style.transform = `translateY(${-viewRef.current.scrollY}px)`;
    const v = viewRef.current;
    setZoomLabel(v.pps >= 100 ? `${Math.round(v.pps)} px/s` : `${v.pps.toFixed(1)} px/s`);
  }, []);

  const clampScroll = useCallback(() => {
    const v = viewRef.current;
    const m = modelRef.current;
    if (!m) return;
    const maxX = Math.max(0, (m.duration / 1e6) * v.pps + v.width * 0.5 - v.width);
    v.scrollX = Math.min(Math.max(0, v.scrollX), maxX);
    const maxY = Math.max(0, m.contentHeight + RULER_H + MARKER_H - v.height + 8);
    v.scrollY = Math.min(Math.max(0, v.scrollY), maxY);
  }, []);

  // Imperative controller for shortcuts.
  useEffect(() => {
    timelineController.zoom = (factor) => {
      const v = viewRef.current;
      viewRef.current = zoomAt(v, factor, timeToX(playhead.get().micros, v));
      clampScroll();
      syncHeaders();
      markDirty();
    };
    timelineController.fit = () => {
      const m = modelRef.current;
      if (!m) return;
      viewRef.current = fitView(viewRef.current, m.duration);
      syncHeaders();
      markDirty();
    };
    timelineController.reveal = (micros) => {
      const v = viewRef.current;
      const x = timeToX(micros, v);
      if (x < 0 || x > v.width - 24) {
        v.scrollX = Math.max(0, (micros / 1e6) * v.pps - v.width * 0.15);
        clampScroll();
        markDirty();
      }
    };
  }, [clampScroll, markDirty, syncHeaders]);

  // Size + DPR.
  useEffect(() => {
    const wrap = wrapRef.current;
    const canvas = canvasRef.current;
    if (!wrap || !canvas) return;
    const ro = new ResizeObserver(() => {
      const r = wrap.getBoundingClientRect();
      const dpr = window.devicePixelRatio || 1;
      canvas.width = Math.max(1, Math.round(r.width * dpr));
      canvas.height = Math.max(1, Math.round(r.height * dpr));
      canvas.style.width = `${r.width}px`;
      canvas.style.height = `${r.height}px`;
      viewRef.current = { ...viewRef.current, width: r.width, height: r.height };
      if (!fitted.current && modelRef.current && r.width > 100) {
        viewRef.current = fitView(viewRef.current, modelRef.current.duration);
        fitted.current = true;
      }
      clampScroll();
      syncHeaders();
      markDirty();
    });
    ro.observe(wrap);
    return () => ro.disconnect();
  }, [clampScroll, markDirty, syncHeaders]);

  // Paint loop: repaint only when dirty or the playhead moved.
  useEffect(() => {
    let raf = 0;
    let lastPlayhead = -1;
    const unsub = playhead.subscribe(() => {
      dirty.current = true;
    });
    const loop = (ts: number) => {
      raf = requestAnimationFrame(loop);
      const st = stats.current;
      if (st.last && drag.current) {
        st.intervals.push(ts - st.last);
        if (st.intervals.length > 600) st.intervals.shift();
      }
      st.last = ts;
      const ph = playhead.get();
      if (ph.playing && ph.micros !== lastPlayhead) timelineController.reveal(ph.micros);
      if (!dirty.current && ph.micros === lastPlayhead) return;
      lastPlayhead = ph.micros;
      dirty.current = false;
      const canvas = canvasRef.current;
      const m = modelRef.current;
      const args = paintArgs.current;
      if (!canvas || !m || !args.project) return;
      const ctx = canvas.getContext('2d');
      if (!ctx) return;
      const dpr = canvas.width / Math.max(1, viewRef.current.width);
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      paintTimeline(ctx, {
        model: m,
        view: viewRef.current,
        theme: args.theme,
        playhead: ph.micros,
        selection: args.selection,
        hover: hover.current,
        ghost: ghost.current,
        snapAt: snapAt.current,
        assetHash: (id) => assetHashes.current.get(id) ?? id,
      });
    };
    raf = requestAnimationFrame(loop);
    (window as unknown as { __NLE_TIMELINE__?: unknown }).__NLE_TIMELINE__ = {
      stats: () => ({ samples: stats.current.intervals.length, p50: percentile(stats.current.intervals, 50), p95: percentile(stats.current.intervals, 95), max: Math.max(0, ...stats.current.intervals) }),
      resetStats: () => (stats.current.intervals = []),
      clipCount: () => modelRef.current?.rows.reduce((n, r) => n + r.clips.length, 0) ?? 0,
      view: () => ({ ...viewRef.current }),
    };
    return () => {
      cancelAnimationFrame(raf);
      unsub();
    };
  }, []);

  const local = (e: { clientX: number; clientY: number }) => {
    const r = canvasRef.current!.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  };

  const setPlayheadFromX = (x: number) => {
    const m = modelRef.current;
    if (!m) return;
    const t = Math.max(0, Math.min(m.duration, xToTime(x, viewRef.current)));
    playhead.set((p) => ({ ...p, micros: snapToFrame(t, m.fps) }));
  };

  const onPointerDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const m = modelRef.current;
    if (!m || e.button !== 0) return;
    const { x, y } = local(e);
    canvasRef.current!.setPointerCapture(e.pointerId);
    if (y < RULER_H + MARKER_H) {
      drag.current = { mode: 'scrub', pointerId: e.pointerId, originX: x, originY: y, moved: false };
      setPlayheadFromX(x);
      return;
    }
    const hit = hitTest(m, viewRef.current, x, y - RULER_H - MARKER_H + viewRef.current.scrollY);
    if (!hit) {
      app.set((s) => ({ ...s, selection: null }));
      setPlayheadFromX(x);
      return;
    }
    app.set((s) => ({ ...s, selection: hit.clip.id }));
    if (hit.row.locked) return;
    drag.current = { mode: hit.part === 'body' ? 'move' : hit.part, pointerId: e.pointerId, clip: hit.clip, row: hit.row, originX: x, originY: y, moved: false };
  };

  const onPointerMove = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const m = modelRef.current;
    if (!m) return;
    const { x, y } = local(e);
    const v = viewRef.current;
    const d = drag.current;
    if (!d) {
      const hit = y > RULER_H + MARKER_H ? hitTest(m, v, x, y - RULER_H - MARKER_H + v.scrollY) : null;
      const next = hit ? { clipId: hit.clip.id, part: hit.part } : null;
      if (next?.clipId !== hover.current?.clipId || next?.part !== hover.current?.part) {
        hover.current = next;
        canvasRef.current!.style.cursor = !hit ? 'default' : hit.row.locked ? 'not-allowed' : hit.part === 'body' ? 'grab' : 'ew-resize';
        markDirty();
      }
      return;
    }
    if (d.mode === 'scrub') {
      setPlayheadFromX(x);
      return;
    }
    if (!d.moved && Math.abs(x - d.originX) < 3 && Math.abs(y - d.originY) < 3) return;
    d.moved = true;
    const clip = d.clip!;
    const dt = ((x - d.originX) / v.pps) * 1e6;
    let start = clip.start;
    let end = clip.end;
    let row = d.row!;
    if (d.mode === 'move') {
      start = clip.start + dt;
      end = clip.end + dt;
      const over = rowAtY(m, y - RULER_H - MARKER_H + v.scrollY);
      if (over && over.kind === row.kind && !over.locked) row = over;
    } else if (d.mode === 'start') start = Math.min(clip.end - 1, clip.start + dt);
    else end = Math.max(clip.start + 1, clip.end + dt);
    snapAt.current = null;
    if (snapEnabled && !e.altKey) {
      const targets = snapTargets(m, playhead.get().micros, clip.id);
      const edges = d.mode === 'move' ? [start, end] : d.mode === 'start' ? [start] : [end];
      const hit = snap(edges, targets, v);
      if (hit) {
        if (d.mode === 'move') {
          start += hit.delta;
          end += hit.delta;
        } else if (d.mode === 'start') start += hit.delta;
        else end += hit.delta;
        snapAt.current = hit.at;
      }
    }
    // Frame-quantize the moving edges.
    if (d.mode === 'move') {
      const q = snapToFrame(Math.max(0, start), m.fps);
      end = q + (clip.end - clip.start);
      start = q;
    } else if (d.mode === 'start') start = snapToFrame(Math.max(0, start), m.fps);
    else end = Math.max(start + frameStart(1, m.fps), snapToFrame(end, m.fps));
    const valid = start >= 0 && end - start >= frameStart(1, m.fps) && !overlaps(row, start, end, clip.id);
    ghost.current = { clipId: clip.id, rowIndex: row.index, start, end, valid };
    markDirty();
  };

  const onPointerUp = async (e: React.PointerEvent<HTMLCanvasElement>) => {
    const d = drag.current;
    drag.current = null;
    if (canvasRef.current?.hasPointerCapture(e.pointerId)) canvasRef.current.releasePointerCapture(e.pointerId);
    const g = ghost.current;
    ghost.current = null;
    snapAt.current = null;
    markDirty();
    if (!d || d.mode === 'scrub' || !d.moved || !g || !g.valid || !project || !d.clip) return;
    const clip = d.clip;
    const changed = g.start !== clip.start || g.end !== clip.end || g.rowIndex !== clip.trackIndex;
    if (!changed) return;
    // Single EditorCommand per gesture; the preview above was local only.
    const body =
      d.mode === 'move'
        ? moveClipBody(project, clip.id, g.start, project.tracks[g.rowIndex]!.id)
        : trimClipBody(project, clip.id, d.mode, g.start, g.end - g.start);
    await dispatch(body);
  };

  const onWheel = (e: React.WheelEvent<HTMLCanvasElement>) => {
    const v = viewRef.current;
    // macOS: ⌘+wheel zooms; a trackpad pinch arrives as ctrl+wheel, so both zoom.
    if (e.ctrlKey || e.metaKey) {
      const { x } = local(e);
      viewRef.current = zoomAt(v, Math.exp(-e.deltaY * 0.0025), x);
    } else if (e.shiftKey || Math.abs(e.deltaX) > Math.abs(e.deltaY)) {
      v.scrollX += e.shiftKey ? e.deltaY : e.deltaX;
    } else {
      v.scrollY += e.deltaY;
    }
    clampScroll();
    syncHeaders();
    markDirty();
  };

  if (!project || !model) return <section className="timeline" aria-label="Timeline" />;
  return (
    <section className="timeline" aria-label="Timeline">
      <div className="tl-headers">
        <div className="tl-corner">
          <TimecodeReadout fps={model.fps} />
          <div className="tl-zoom">
            <IconButton icon="zoomOut" label="Zoom out" shortcut="-" onClick={() => timelineController.zoom(1 / 1.5)} />
            <span className="tl-zoom-label tnum">{zoomLabel}</span>
            <IconButton icon="zoomIn" label="Zoom in" shortcut="+" onClick={() => timelineController.zoom(1.5)} />
            <IconButton icon="fit" label="Fit project" shortcut="⌘0" onClick={() => timelineController.fit()} />
          </div>
        </div>
        <div className="tl-header-viewport">
          <div ref={headersRef} className="tl-header-rows">
            {model.rows.map((row) => (
              <TrackHeader key={row.id} row={row} project={project} />
            ))}
          </div>
        </div>
      </div>
      <div ref={wrapRef} className="tl-canvas-wrap">
        <canvas
          ref={canvasRef}
          className="tl-canvas"
          role="application"
          aria-label="Timeline tracks. Drag clips to move, drag edges to trim, Delete removes the selected clip."
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
          onPointerCancel={onPointerUp}
          onPointerLeave={() => {
            if (hover.current) {
              hover.current = null;
              markDirty();
            }
          }}
          onWheel={onWheel}
        />
      </div>
    </section>
  );
}

function TimecodeReadout({ fps }: { fps: { numerator: number; denominator: number } }) {
  const micros = useStore(playhead, (p) => p.micros);
  return (
    <div className="tl-timecode timecode" aria-label="Playhead timecode">
      {timecode(micros, fps)}
    </div>
  );
}

function TrackHeader({ row, project }: { row: TrackRow; project: Project }) {
  const toggle = (flag: 'muted' | 'locked') => dispatch(setTrackFlagBody(project, row.id, flag, !row[flag]));
  const audible = row.category === 'audio' || row.category === 'sfx';
  return (
    <div className={`tl-header tl-cat-${row.category}${row.locked ? ' is-locked' : ''}`} style={{ top: row.y, height: row.height }}>
      <span className="tl-header-icon">
        <Icon name={CATEGORY_ICON[row.category]} />
      </span>
      <span className="tl-header-name" title={row.name}>
        {row.name}
      </span>
      <span className="tl-header-actions">
        <IconButton icon={row.muted ? 'speakerOff' : 'speaker'} label={audible ? (row.muted ? 'Unmute track' : 'Mute track') : row.muted ? 'Show track' : 'Hide track'} active={row.muted} onClick={() => toggle('muted')} />
        <IconButton icon={row.locked ? 'lock' : 'unlock'} label={row.locked ? 'Unlock track' : 'Lock track'} active={row.locked} onClick={() => toggle('locked')} />
      </span>
    </div>
  );
}

/** Delete the current selection through a single EditorCommand. */
export async function deleteSelection() {
  const { selection, project } = app.get();
  if (!selection || !project) return;
  const locked = project.tracks.find((t) => t.clips.some((c) => c.id === selection))?.locked;
  if (locked) return;
  const result = await dispatch(removeClipBody(selection));
  if (result.ok) app.set((s) => ({ ...s, selection: null }));
}
