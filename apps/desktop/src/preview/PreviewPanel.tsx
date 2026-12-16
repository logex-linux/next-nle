/** Program monitor: proxy footage plate, MG layers (shared render entry), captions, guides and transport. */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { formatI64Micros, type Project, type VariantSelection } from '@next-nle/contracts';
import { safeRect, type Orientation } from '@next-nle/motion-engine';
import { IconButton } from '../design-system/components';
import { AnchorOverlay } from '../perception/AnchorOverlay';
import { loadAuthoritativeVariantProject } from '../perception/variant-project';
import { overlayAnchorViews } from '../perception/view';
import { app, persistUi, playhead, useStore } from '../state/store';
import { frameAt, frameStart, snapToFrame, timecode } from '../timeline/geometry';
import { canvasFor, compose, previewVariant, projectDuration } from './composition';
import { MotionFrame } from './MotionFrame';
import { NativeProgramFrame, type NativeProgramStatus } from './NativeProgramFrame';
import { TransitionStrip } from './TransitionStrip';
import { WebScenePreview } from '../webscene/WebScenePreview';
import { isWebSceneClip } from '../webscene/model';

/** Advance the playhead from rAF timestamps (no wall-clock reads in the app). */
export function usePlayback(project: Project | null) {
  const loop = useStore(app, (s) => s.view.loop);
  useEffect(() => {
    if (!project) return;
    let raf = 0;
    let last = 0;
    const duration = projectDuration(project);
    const tick = (ts: number) => {
      raf = requestAnimationFrame(tick);
      const p = playhead.get();
      if (!p.playing) {
        last = 0;
        return;
      }
      if (last) {
        let next = p.micros + (ts - last) * 1000;
        if (next >= duration) {
          if (loop) next = 0;
          else {
            playhead.set({ micros: duration, playing: false });
            last = 0;
            return;
          }
        }
        playhead.set({ micros: Math.round(next), playing: true });
      }
      last = ts;
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [project, loop]);
}

export function togglePlay(project: Project | null) {
  if (!project) return;
  const duration = projectDuration(project);
  playhead.set((p) => ({ micros: !p.playing && p.micros >= duration ? 0 : p.micros, playing: !p.playing }));
}

export function stepFrames(project: Project | null, frames: number) {
  if (!project) return;
  const fps = project.timebase.fps;
  playhead.set((p) => ({ playing: false, micros: Math.max(0, Math.min(projectDuration(project), frameStart(Math.max(0, frameAt(p.micros, fps) + frames), fps))) }));
}

function ProxyPlate({ name, sourceMicros, subject, width, height }: { name: string; sourceMicros: number; subject: { x: number; y: number; width: number; height: number } | null; width: number; height: number }) {
  const s = subject ?? { x: 0.38, y: 0.2, width: 0.26, height: 0.62 };
  const sx = s.x * width;
  const sy = s.y * height;
  const sw = s.width * width;
  const sh = s.height * height;
  const r = Math.min(sw, sh) * 0.2;
  const fs = Math.round(Math.min(width, height) * 0.022);
  return (
    <svg className="proxy-plate" viewBox={`0 0 ${width} ${height}`} preserveAspectRatio="none" aria-label={`Proxy for ${name}`}>
      <defs>
        <linearGradient id="pp-bg" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#2B3A4A" />
          <stop offset="0.55" stopColor="#56626F" />
          <stop offset="1" stopColor="#2E4459" />
        </linearGradient>
        <filter id="pp-soft">
          <feGaussianBlur stdDeviation={Math.min(width, height) * 0.012} />
        </filter>
      </defs>
      <rect width={width} height={height} fill="url(#pp-bg)" />
      <g filter="url(#pp-soft)" opacity="0.9">
        <ellipse cx={sx + sw / 2} cy={sy + r * 1.25} rx={r} ry={r * 1.18} fill="#B08F6C" />
        <path d={`M${sx + sw * 0.08} ${sy + sh}C${sx + sw * 0.1} ${sy + sh * 0.5} ${sx + sw * 0.9} ${sy + sh * 0.5} ${sx + sw * 0.92} ${sy + sh}Z`} fill="#1E2A36" />
      </g>
      <text x={fs} y={height - fs} fontSize={fs} fill="#FFFFFF" fillOpacity="0.72" fontFamily="NLE Mono, monospace">
        PROXY · {name} · src {(sourceMicros / 1e6).toFixed(2)}s
      </text>
    </svg>
  );
}

export function PreviewPanel() {
  const rawProject = useStore(app, (s) => s.project);
  const aspect = useStore(app, (s) => s.aspect);
  const variantId = useStore(app, (s) => s.variantId);
  const drafts = useStore(app, (s) => s.drafts);
  const view = useStore(app, (s) => s.view);
  const selection = useStore(app, (s) => s.selection);
  const qcHighlight = useStore(app, (s) => s.qcHighlight);
  /** True only inside the Tauri shell with the native bridge (never `?bridge=mock`). */
  const native = useStore(app, (s) => s.native);
  const micros = useStore(playhead, (p) => p.micros);
  const playing = useStore(playhead, (p) => p.playing);
  const stageRef = useRef<HTMLDivElement>(null);
  const [box, setBox] = useState({ w: 640, h: 360 });
  const [renderError, setRenderError] = useState<string | null>(null);
  const [nativeStatus, setNativeStatus] = useState<NativeProgramStatus | null>(null);
  const onError = useCallback((m: string | null) => setRenderError(m), []);
  const onNativeStatus = useCallback((s: NativeProgramStatus) => setNativeStatus(s), []);
  /** Native Program variants are only the authoritative evaluated snapshot, never a local patch. */
  const variantReqKey = rawProject ? `${rawProject.id}:${rawProject.revision}:${variantId}` : '';
  const [variantSource, setVariantSource] = useState<{ reqKey: string; project: Project | null; error: string | null } | null>(null);
  useEffect(() => {
    if (!native || !rawProject || variantId === null) {
      setVariantSource(null);
      return;
    }
    const controller = new AbortController();
    setVariantSource(null);
    void loadAuthoritativeVariantProject({ project: rawProject, variantId, signal: controller.signal }).then(
      (evaluated) => {
        if (!controller.signal.aborted) setVariantSource({ reqKey: variantReqKey, project: evaluated, error: null });
      },
      (e: unknown) => {
        if (!controller.signal.aborted) setVariantSource({ reqKey: variantReqKey, project: null, error: (e as Error)?.message ?? String(e) });
      },
    );
    return () => controller.abort();
  }, [native, rawProject, variantId, variantReqKey]);
  const nativeVariant = variantSource?.reqKey === variantReqKey ? variantSource : null;
  const variantPending = native && variantId !== null && nativeVariant === null;
  const localPreview = useMemo(() => (rawProject && !native ? previewVariant(rawProject, variantId, false) : null), [rawProject, native, variantId]);
  const project = native ? (variantId === null ? rawProject : nativeVariant?.project ?? null) : localPreview?.project ?? null;
  const variantError = native ? (variantId === null ? null : nativeVariant?.error ?? null) : localPreview?.error ?? null;
  const programSelection = useMemo<VariantSelection>(() => (variantId ? { kind: 'single', variantId } : { kind: 'base' }), [variantId]);
  /** Display-only anchor overlay: sourced anchors on this exact canvas/selection/frame. */
  const anchorViews = useMemo(() => {
    if (!rawProject) return [];
    try {
      const snapped = snapToFrame(micros, rawProject.timebase.fps);
      if (!Number.isSafeInteger(snapped) || snapped < 0) return [];
      const overlayProject = project ?? rawProject;
      const canvas = canvasFor(overlayProject, aspect);
      return overlayAnchorViews(rawProject, {
        micros: formatI64Micros(BigInt(snapped)),
        canvasId: canvas.id,
        selection: programSelection,
      });
    } catch {
      return [];
    }
  }, [rawProject, project, micros, aspect, programSelection]);
  usePlayback(rawProject);

  useEffect(() => {
    const el = stageRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => {
      const r = el.getBoundingClientRect();
      setBox({ w: r.width, h: r.height });
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  if (!project) {
    return (
      <section className="viewer" aria-label="Preview">
        {variantError !== null ? (
          <p className="insp-note is-error">未取得权威变体工程：{variantError}</p>
        ) : variantPending ? (
          <p className="insp-note">正在获取原生权威变体工程…</p>
        ) : null}
      </section>
    );
  }
  const fps = project.timebase.fps;
  const frameMicros = snapToFrame(micros, fps);
  const comp = compose(project, frameMicros, aspect as Orientation, drafts);
  const { width: cw, height: ch } = comp.canvas;
  const scale = Math.min((box.w - 32) / cw, (box.h - 32) / ch);
  const fw = Math.max(1, Math.floor(cw * scale));
  const fh = Math.max(1, Math.floor(ch * scale));
  const safe = safeRect({ width: cw, height: ch, orientation: aspect as Orientation, safeArea: comp.canvas.safeArea });
  const duration = projectDuration(project);
  const captionSize = Math.max(11, fh * 0.042);

  return (
    <section className="viewer" aria-label="Preview">
      <div className="viewer-head">
        <span className="viewer-title">Program</span>
        <span className="viewer-meta tnum">
          {cw}×{ch} · {(fps.numerator / fps.denominator).toFixed(3).replace(/\.?0+$/, '')} fps
        </span>
        {variantError && <span className="viewer-warn">{variantError}</span>}
        {renderError && <span className="viewer-warn" title={renderError}>MG render error</span>}
        <span className="viewer-spacer" />
        {native ? (
          <span className="viewer-meta tnum" data-preview-source="native" title={nativeStatus?.message ?? '原生 pin 渲染（无 SVG 代理）'}>
            原生 · {nativeStatus?.phase === 'ready' ? `pin r${nativeStatus.revision}` : nativeStatus?.phase === 'error' ? (nativeStatus.code ?? 'error') : 'pin…'}
            {nativeStatus?.snapshotHash ? ` · ${nativeStatus.snapshotHash.slice(0, 12)}` : ''}
          </span>
        ) : (
          <span className="viewer-meta" data-preview-source="browser" title="独立浏览器预览：SVG 代理与共享 MG 渲染，不经过原生 pin">
            浏览器预览（代理）
          </span>
        )}
        <IconButton icon="safe" label="Safe area" active={view.safeArea} onClick={() => app.set((s) => ({ ...s, view: { ...s.view, safeArea: !s.view.safeArea } }))} />
        <IconButton icon="grid" label="Thirds grid" active={view.grid} onClick={() => app.set((s) => ({ ...s, view: { ...s.view, grid: !s.view.grid } }))} />
        <IconButton
          icon="link"
          label="Handoff 过渡"
          active={view.transition}
          onClick={() => {
            app.set((s) => ({ ...s, view: { ...s.view, transition: !s.view.transition } }));
            persistUi();
          }}
        />
      </div>
      <div ref={stageRef} className="viewer-stage">
        <div className="frame" style={{ width: fw, height: fh }} data-preview-source={native ? 'native' : 'browser'} data-anchor-overlay-count={anchorViews.length}>
          {native ? (
            !variantError && <NativeProgramFrame projectId={project.id} revision={project.revision} canvasId={comp.canvas.id} variantId={variantId} timeMicros={frameMicros} onStatus={onNativeStatus} />
          ) : (
            <>
              {comp.footage ? (
                <ProxyPlate name={comp.footage.clip.name} sourceMicros={comp.footage.sourceMicros} subject={comp.subject} width={cw} height={ch} />
              ) : (
                <div className="frame-black" />
              )}
              {comp.mg.map((layer) =>
                isWebSceneClip(layer.clip) ? (
                  // A `web-scene` clip never enters the template render registry: it shows the
                  // sandboxed Web Scene preview or the explicit native-admission placeholder.
                  <WebScenePreview key={layer.clip.id} clip={layer.clip} project={project} frameMicros={String(frameMicros)} width={cw} height={ch} />
                ) : (
                  <MotionFrame key={layer.clip.id} request={layer.request} className={layer.clip.id === selection ? 'is-selected' : undefined} onError={onError} />
                ),
              )}
              {comp.subtitle && comp.subtitle.text && (
                <div className="caption" style={{ bottom: `${(comp.canvas.safeArea.bottom * 100).toFixed(2)}%`, fontSize: captionSize, maxWidth: `${(1 - comp.canvas.safeArea.left - comp.canvas.safeArea.right) * 100}%` }}>
                  <span>{comp.subtitle.text}</span>
                </div>
              )}
            </>
          )}
          {view.safeArea && (
            <div className="guide-safe" style={{ left: `${(safe.x / cw) * 100}%`, top: `${(safe.y / ch) * 100}%`, width: `${(safe.width / cw) * 100}%`, height: `${(safe.height / ch) * 100}%` }} />
          )}
          {view.grid && <div className="guide-grid" />}
          {qcHighlight && qcHighlight.clipId === selection && (
            <>
              {qcHighlight.showSafe && (
                <div className="guide-safe is-qc" style={{ left: `${(safe.x / cw) * 100}%`, top: `${(safe.y / ch) * 100}%`, width: `${(safe.width / cw) * 100}%`, height: `${(safe.height / ch) * 100}%` }} />
              )}
              {qcHighlight.rect && (
                <div
                  className="qc-box"
                  style={{
                    left: `${(qcHighlight.rect.x / cw) * 100}%`,
                    top: `${(qcHighlight.rect.y / ch) * 100}%`,
                    width: `${(qcHighlight.rect.width / cw) * 100}%`,
                    height: `${(qcHighlight.rect.height / ch) * 100}%`,
                  }}
                />
              )}
            </>
          )}
          <AnchorOverlay views={anchorViews} />
        </div>
      </div>
      {view.transition && !native && <TransitionStrip />}
      <Transport project={project} micros={micros} duration={duration} playing={playing} />
    </section>
  );
}

function Transport({ project, micros, duration, playing }: { project: Project; micros: number; duration: number; playing: boolean }) {
  const fps = project.timebase.fps;
  const loop = useStore(app, (s) => s.view.loop);
  return (
    <div className="transport">
      <div className="transport-buttons">
        <IconButton icon="skipStart" label="Go to start" shortcut="Home" onClick={() => playhead.set({ micros: 0, playing: false })} />
        <IconButton icon="stepBack" label="Previous frame" shortcut="←" onClick={() => stepFrames(project, -1)} />
        <button type="button" className="play-btn" aria-label={playing ? 'Pause' : 'Play'} title={playing ? 'Pause (Space)' : 'Play (Space)'} onClick={() => togglePlay(project)}>
          <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
            {playing ? <path d="M5 3.5v9M11 3.5v9" stroke="currentColor" strokeWidth="2" strokeLinecap="round" /> : <path d="M5 3v10l8-5z" fill="currentColor" />}
          </svg>
        </button>
        <IconButton icon="stepForward" label="Next frame" shortcut="→" onClick={() => stepFrames(project, 1)} />
        <IconButton icon="skipEnd" label="Go to end" shortcut="End" onClick={() => playhead.set({ micros: duration, playing: false })} />
        <IconButton icon="loop" label="Loop playback" active={loop} onClick={() => app.set((s) => ({ ...s, view: { ...s.view, loop: !s.view.loop } }))} />
      </div>
      <div className="transport-time">
        <span className="timecode transport-tc">{timecode(micros, fps)}</span>
        <span className="timecode transport-dur">/ {timecode(duration, fps)}</span>
      </div>
      <div className="transport-right">
        <span className="text-3 tnum">F {frameAt(micros, fps)}</span>
      </div>
    </div>
  );
}
