/** Minimal external stores (useSyncExternalStore). The playhead lives in its own store so 60fps playback never re-renders panels that don't read it. */
import { useSyncExternalStore } from 'react';
import type { Project } from '@next-nle/contracts';
import type { BridgeStatus, Job } from '../bridge/types';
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

export interface AppState {
  /** False once the first session (mock or backend) has loaded a project. */
  booting: boolean;
  project: Project | null;
  status: BridgeStatus | null;
  selection: string | null;
  aspect: Aspect;
  /** null = base (no variant overlay preview). */
  variantId: string | null;
  theme: ThemePreference;
  leftTab: LeftTab;
  layout: { left: number; right: number; timeline: number };
  view: { safeArea: boolean; grid: boolean; snap: boolean; loop: boolean };
  /** Live (uncommitted) MG prop drafts per clip, for preview while scrubbing a control. */
  drafts: Record<string, Record<string, unknown>>;
  jobs: Job[];
  notices: Notice[];
  contactSheetClipId: string | null;
  pendingCommands: number;
}

export const app = createStore<AppState>({
  booting: true,
  project: null,
  status: null,
  selection: null,
  aspect: '16:9',
  variantId: null,
  theme: 'studio-dark',
  leftTab: 'shots',
  layout: { left: 288, right: 328, timeline: 312 },
  view: { safeArea: true, grid: false, snap: true, loop: false },
  drafts: {},
  jobs: [],
  notices: [],
  contactSheetClipId: null,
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
