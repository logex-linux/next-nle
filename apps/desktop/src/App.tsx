/** Workbench composition, boot, theme and the ⌘-first shortcut map (macOS). */
import { useEffect, useMemo, useState } from 'react';
import type { CSSProperties } from 'react';
import type { Project } from '@next-nle/contracts';
import { DirectorSidebar } from './director/DirectorSidebar';
import { MockDirectorClient, TauriDirectorClient } from './director/director-client';
import type { DirectorClient } from './director/types';
import { ColorGradePanel } from './inspector/ColorGradePanel';
import { InspectorPanel } from './inspector/InspectorPanel';
import './app.css';
import { PreviewPanel, stepFrames, togglePlay } from './preview/PreviewPanel';
import { app, playhead, useStore } from './state/store';
import { ensureSession, redo, saveProject, tickJobs, undo, openDemoMock } from './state/session';
import { deleteSelection, timelineController, TimelinePanel } from './timeline/TimelinePanel';
import { projectDuration } from './preview/composition';
import { resolveTheme } from './design-system/tokens';
import { LeftPanel } from './shell/LeftPanel';
import { ProjectDialog } from './shell/ProjectDialog';
import { SyncBanner } from './shell/SyncBanner';
import { Notices } from './shell/Notices';
import { Splitter } from './shell/Splitter';
import { StatusBar } from './shell/StatusBar';
import { TopBar } from './shell/TopBar';
import { subscribeRevisionLog } from './qc/revision-log';

function isTyping(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  if (!el) return false;
  return el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT' || el.isContentEditable;
}

interface DirectorDockProps {
  client: DirectorClient;
  project: Project;
  collapsed: boolean;
  onCollapsedChange: (collapsed: boolean) => void;
}

/**
 * The director sidebar reads the playhead itself so 60fps playback only
 * re-renders the dock, never the rest of the workbench.
 */
function DirectorDock({ client, project, collapsed, onCollapsedChange }: DirectorDockProps) {
  const playheadMicros = useStore(playhead, (s) => s.micros);
  return (
    <div className="director-dock">
      <DirectorSidebar
        client={client}
        project={project}
        playheadMicros={playheadMicros}
        collapsed={collapsed}
        onCollapsedChange={onCollapsedChange}
      />
    </div>
  );
}

export default function App() {
  const project = useStore(app, (s) => s.project);
  const booting = useStore(app, (s) => s.booting);
  const layout = useStore(app, (s) => s.layout);
  const theme = useStore(app, (s) => s.theme);
  const bootIssue = useStore(app, (s) => s.bootIssue);
  const native = useStore(app, (s) => s.native);
  const [directorCollapsed, setDirectorCollapsed] = useState(false);

  // Same signal the session uses to pick TauriNativeBridge vs MockBridge
  // (`__TAURI_INTERNALS__`, minus an explicit `?bridge=mock` override).
  const directorClient = useMemo<DirectorClient>(
    () => (native ? new TauriDirectorClient() : new MockDirectorClient()),
    [native],
  );

  useEffect(() => {
    void ensureSession();
  }, []);

  useEffect(() => {
    const timer = setInterval(() => tickJobs(), 150);
    return () => clearInterval(timer);
  }, []);

  // Separate, read-only app listener on the real `nle://revision` channel: it
  // only keeps the newest public fields for the acceptance receipt and never
  // touches the bridge's own subscription or the session.
  useEffect(() => {
    let stop: (() => void) | null = null;
    let cancelled = false;
    void subscribeRevisionLog().then((off) => {
      if (cancelled) off();
      else stop = off;
    });
    return () => {
      cancelled = true;
      stop?.();
    };
  }, []);

  useEffect(() => {
    const media = matchMedia('(prefers-color-scheme: dark)');
    const apply = () => {
      document.documentElement.dataset.theme = resolveTheme(theme, media.matches);
    };
    apply();
    media.addEventListener('change', apply);
    return () => media.removeEventListener('change', apply);
  }, [theme]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const meta = e.metaKey;
      if (meta) {
        const key = e.key.toLowerCase();
        if (key === 'z') {
          e.preventDefault();
          void (e.shiftKey ? redo() : undo());
        } else if (key === 's') {
          e.preventDefault();
          void saveProject();
        } else if (key === '0') {
          e.preventDefault();
          timelineController.fit();
        } else if (key === '=' || key === '+') {
          e.preventDefault();
          timelineController.zoom(1.5);
        } else if (key === '-') {
          e.preventDefault();
          timelineController.zoom(1 / 1.5);
        } else if (key === '1' || key === '2' || key === '3') {
          e.preventDefault();
          app.set((s) => ({ ...s, aspect: key === '1' ? '16:9' : key === '2' ? '9:16' : '1:1' }));
        } else if (key === 'd' && e.shiftKey) {
          e.preventDefault();
          setDirectorCollapsed((collapsed) => !collapsed);
        }
        return;
      }
      if (isTyping(e.target)) return;
      const current = app.get().project;
      if (!current) return;
      if (e.key === ' ') {
        e.preventDefault();
        togglePlay(current);
      } else if (e.key === 'ArrowLeft') {
        e.preventDefault();
        stepFrames(current, e.shiftKey ? -10 : -1);
      } else if (e.key === 'ArrowRight') {
        e.preventDefault();
        stepFrames(current, e.shiftKey ? 10 : 1);
      } else if (e.key === 'Home') {
        e.preventDefault();
        playhead.set({ micros: 0, playing: false });
      } else if (e.key === 'End') {
        e.preventDefault();
        playhead.set({ micros: projectDuration(current), playing: false });
      } else if (e.key === 'Backspace' || e.key === 'Delete') {
        e.preventDefault();
        void deleteSelection();
      } else if (e.key === 'Escape') {
        app.set((s) => ({ ...s, selection: null }));
      } else if (!e.altKey && !e.shiftKey) {
        const key = e.key.toLowerCase();
        if (key === 's') app.set((s) => ({ ...s, view: { ...s.view, snap: !s.view.snap } }));
        else if (key === 'v') app.set((s) => ({ ...s, view: { ...s.view, safeArea: !s.view.safeArea } }));
        else if (key === 'g') app.set((s) => ({ ...s, view: { ...s.view, grid: !s.view.grid } }));
        else if (key === 'l') app.set((s) => ({ ...s, view: { ...s.view, loop: !s.view.loop } }));
        else if (key === '[') timelineController.zoom(1 / 1.4);
        else if (key === ']') timelineController.zoom(1.4);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  if (!project) {
    return (
      <main className="boot" data-tauri-drag-region>
        <div className="boot-card">
          <span className="brand">
            <span className="brand-mark">n</span>
            next-nle
          </span>
          <h1>{booting ? '正在加载工作台…' : native ? '打开或新建工程' : '项目未能加载'}</h1>
          <p className="text-3">{booting ? '连接本地内核并读取项目快照' : native ? '原生内核已就绪，但没有可用的工程会话。' : '浏览器预览使用内置演示工程。'}</p>
          {!booting && bootIssue && (
            <p className="boot-reason" role="alert">
              {bootIssue}
            </p>
          )}
          {!booting && native && <ProjectDialog />}
          {!booting && (
            <div className="boot-actions">
              <button type="button" className="btn btn-ghost btn-sm" onClick={() => location.reload()}>
                重试
              </button>
              {native && (
                <button type="button" className="btn btn-ghost btn-sm" onClick={() => void openDemoMock()}>
                  以离线演示打开（Mock，不写入磁盘）
                </button>
              )}
            </div>
          )}
        </div>
      </main>
    );
  }

  const style = {
    '--left-w': `${layout.left}px`,
    '--right-w': `${layout.right}px`,
    '--timeline-h': `${layout.timeline}px`,
  } as CSSProperties;

  return (
    <div className="app" style={style}>
      <TopBar />
      <LeftPanel />
      <Splitter axis="x" />
      <PreviewPanel />
      <SyncBanner />
      <Splitter axis="x" side="right" />
      <div className="inspector-column">
        <InspectorPanel />
        <ColorGradePanel project={project} />
      </div>
      <DirectorDock
        client={directorClient}
        project={project}
        collapsed={directorCollapsed}
        onCollapsedChange={setDirectorCollapsed}
      />
      <Splitter axis="y" />
      <TimelinePanel />
      <StatusBar />
      <Notices />
    </div>
  );
}
