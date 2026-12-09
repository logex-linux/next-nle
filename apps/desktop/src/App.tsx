/** Workbench composition, boot, theme and the ⌘-first shortcut map (macOS). */
import { useEffect } from 'react';
import type { CSSProperties } from 'react';
import { InspectorPanel } from './inspector/InspectorPanel';
import { PreviewPanel, stepFrames, togglePlay } from './preview/PreviewPanel';
import { app, playhead, useStore } from './state/store';
import { ensureSession, redo, tickJobs, undo } from './state/session';
import { deleteSelection, timelineController, TimelinePanel } from './timeline/TimelinePanel';
import { projectDuration } from './preview/composition';
import { resolveTheme } from './design-system/tokens';
import { LeftPanel } from './shell/LeftPanel';
import { Notices } from './shell/Notices';
import { Splitter } from './shell/Splitter';
import { StatusBar } from './shell/StatusBar';
import { TopBar } from './shell/TopBar';

function isTyping(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  if (!el) return false;
  return el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT' || el.isContentEditable;
}

export default function App() {
  const project = useStore(app, (s) => s.project);
  const booting = useStore(app, (s) => s.booting);
  const layout = useStore(app, (s) => s.layout);
  const theme = useStore(app, (s) => s.theme);
  const notices = useStore(app, (s) => s.notices);

  useEffect(() => {
    void ensureSession();
  }, []);

  useEffect(() => {
    const timer = setInterval(() => tickJobs(), 150);
    return () => clearInterval(timer);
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
      <main className="boot">
        <div className="boot-card">
          <span className="brand">
            <span className="brand-mark">n</span>
            next-nle
          </span>
          <h1>{booting ? '正在加载工作台…' : '项目未能加载'}</h1>
          <p className="text-3">{booting ? '连接本地内核（Mock 或 Tauri IPC）并读取项目快照' : '检查后端状态，或使用 ?bridge=mock 打开演示项目'}</p>
          {!booting && notices.length > 0 && <p className="boot-reason">{notices[notices.length - 1]!.text}</p>}
          {!booting && (
            <button type="button" className="btn btn-primary" onClick={() => location.reload()}>
              重试
            </button>
          )}
        </div>
      </main>
    );
  }

  const style = {
    '--left-w': `${layout.left}px`,
    '--right-w': `${layout.right}px`,
    '--timeline-h': `${layout.timeline}px`,
    '--topbar-h': '44px',
  } as CSSProperties;

  return (
    <div className="app" style={style}>
      <TopBar />
      <LeftPanel />
      <Splitter axis="x" />
      <PreviewPanel />
      <Splitter axis="x" side="right" />
      <InspectorPanel />
      <Splitter axis="y" />
      <TimelinePanel />
      <StatusBar />
      <Notices />
    </div>
  );
}
