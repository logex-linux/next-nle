/** Minimal external stores (useSyncExternalStore). The playhead lives in its own store so 60fps playback never re-renders panels that don't read it. */
import { useSyncExternalStore } from 'react';
import type { CommandBody, Project } from '@next-nle/contracts';
import type { BridgeStatus, ExportProfile, Job, ProjectFileInfo, ProjectTarget } from '../bridge/types';
import type { AssetCheck, AssetTask } from './asset-pipeline';
import type { ThemePreference } from '../design-system/tokens';

export interface Store<T> {
  get(): T;
  set(next: T | ((prev: T) => T)): void;
  subscribe(listener: () => void): () => void;
}

export function createStore<T>(initial: T): Store<T> {
  let state = initial;
  const listeners = new Set<() => void>();
  return {
    get: () => state,
    set(next) {
      const value = typeof next === 'function' ? (next as (p: T) => T)(state) : next;
      if (Object.is(value, state)) return;
      state = value;
      for (const l of listeners) l();
    },
    subscribe(l) {
      listeners.add(l);
      return () => listeners.delete(l);
    },
  };
}

export function useStore<T, S = T>(store: Store<T>, selector: (s: T) => S = (s) => s as unknown as S): S {
  return useSyncExternalStore(
    store.subscribe,
    () => selector(store.get()),
    () => selector(store.get()),
  );
}

export type Aspect = '16:9' | '9:16' | '1:1';
export type LeftTab = 'media' | 'shots' | 'jobs';

export interface Notice {
  id: number;
  tone: 'info' | 'error' | 'success';
  text: string;
}

/** A command the backend rejected with REVISION_CONFLICT, kept so the user can re-apply it on the latest revision. */
export interface ConflictState {
  expected: number;
  actual: number;
  body: CommandBody;
  label: string;
}

export interface AppState {
  /** False once the first session (mock or backend) has loaded a project. */
  booting: boolean;
  /** Why the boot screen is shown instead of a project (null while booting or loaded). */
  bootIssue: string | null;
  /** True inside the macOS shell using the native bridge. */
  native: boolean;
  /** Validated `window.__NLE_PROJECT__`. */
  projectTarget: ProjectTarget | null;
  /** Native project file identity; null for the mock. */
  file: ProjectFileInfo | null;
  conflict: ConflictState | null;
  /** Last revision committed by another writer and synced into this view. */
  external: { revision: number } | null;
  assetTasks: AssetTask[];
  assetHealth: Record<string, AssetCheck>;
  exportProfile: ExportProfile;
  project: Project | null;
  status: BridgeStatus | null;
  selection: string | null;
  aspect: Aspect;
  /** null = base (no variant overlay preview). */
  variantId: string | null;
  theme: ThemePreference;
  leftTab: LeftTab;
  layout: { left: number; right: number; timeline: number };
  view: { safeArea: boolean; grid: boolean; snap: boolean; loop: boolean; transition: boolean };
  /** Live (uncommitted) MG prop drafts per clip, for preview while scrubbing a control. */
  drafts: Record<string, Record<string, unknown>>;
  jobs: Job[];
  notices: Notice[];
  contactSheetClipId: string | null;
  /** QC highlight: the box a director finding points at, drawn on the preview. */
  qcHighlight: { clipId: string; rect: { x: number; y: number; width: number; height: number } | null; showSafe: boolean; width: string } | null;
  pendingCommands: number;
}

export const app = createStore<AppState>({
  booting: true,
  bootIssue: null,
  native: false,
  projectTarget: null,
  file: null,
  conflict: null,
  external: null,
  assetTasks: [],
  assetHealth: {},
  exportProfile: 'ffv1',
  project: null,
  status: null,
  selection: null,
  aspect: '16:9',
  variantId: null,
  theme: 'studio-dark',
  leftTab: 'shots',
  layout: { left: 288, right: 328, timeline: 312 },
  view: { safeArea: true, grid: false, snap: true, loop: false, transition: false },
  drafts: {},
  jobs: [],
  notices: [],
  contactSheetClipId: null,
  qcHighlight: null,
  pendingCommands: 0,
});

/** Playhead in integer microseconds (UI-internal number; contract values stay i64 strings). */
export const playhead = createStore<{ micros: number; playing: boolean }>({ micros: 0, playing: false });

let noticeId = 0;
export function notify(tone: Notice['tone'], text: string) {
  const id = (noticeId += 1);
  app.set((s) => ({ ...s, notices: [...s.notices.slice(-3), { id, tone, text }] }));
  return id;
}

export function dismissNotice(id: number) {
  app.set((s) => ({ ...s, notices: s.notices.filter((n) => n.id !== id) }));
}

const LAYOUT_KEY = 'next-nle.layout.v1';
export function loadPersistedUi() {
  try {
    const raw = localStorage.getItem(LAYOUT_KEY);
    if (!raw) return;
    const saved = JSON.parse(raw) as Partial<Pick<AppState, 'layout' | 'theme' | 'view' | 'aspect'>>;
    app.set((s) => ({
      ...s,
      layout: { ...s.layout, ...(saved.layout ?? {}) },
      theme: saved.theme ?? s.theme,
      view: { ...s.view, ...(saved.view ?? {}) },
      aspect: saved.aspect ?? s.aspect,
    }));
  } catch {
    /* corrupted UI prefs are ignored */
  }
}

export function persistUi() {
  const s = app.get();
  try {
    localStorage.setItem(LAYOUT_KEY, JSON.stringify({ layout: s.layout, theme: s.theme, view: s.view, aspect: s.aspect }));
  } catch {
    /* storage unavailable */
  }
}
