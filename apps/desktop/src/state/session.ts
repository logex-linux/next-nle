/**
 * Session controller: owns the bridge, applies EditorCommands with the current
 * revision, surfaces conflicts, and keeps the project snapshot in the store.
 */
import type { CommandBody, Project } from '@next-nle/contracts';
import { command } from '../bridge/commands';
import { JsonRpcBridge, httpTransport } from '../bridge/rpc-bridge';
import { TauriNativeBridge, nativeTarget } from '../bridge/tauri-bridge';
import { MockBridge } from '../bridge/mock-bridge';
import type { ApplyResult, EditorBridge, ExportPreset, Job } from '../bridge/types';
import { buildDemoProject, buildStressProject } from '../mock/demo-project';
import { app, notify, type Aspect } from './store';

let bridge: EditorBridge | null = null;

export function getBridge(): EditorBridge {
  if (!bridge) throw new Error('bridge not initialised');
  return bridge;
}

function isTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

function mockFor(params: URLSearchParams): MockBridge {
  return new MockBridge(params.get('project') === 'stress' ? buildStressProject() : buildDemoProject());
}

/**
 * Bridge selection: `?bridge=mock|tauri|http`; default is the native Tauri
 * commands (SYNC-20261208-A02) inside the
 * desktop shell and the mock elsewhere. If the real backend is unreachable the
 * session falls back to the mock and says so in the status lamp.
 */
export async function startSession(search = typeof location !== 'undefined' ? location.search : ''): Promise<EditorBridge> {
  const params = new URLSearchParams(search);
  const requested = params.get('bridge') ?? (isTauri() ? 'tauri' : 'mock');
  let candidate: EditorBridge =
    requested === 'tauri'
      ? new TauriNativeBridge({
          target: nativeTarget(params, (globalThis as { __NLE_PROJECT__?: { projectRoot?: string; locator?: string } }).__NLE_PROJECT__, import.meta.env?.VITE_NLE_PROJECT_ROOT),
          seed: () => (params.get('project') === 'stress' ? buildStressProject() : buildDemoProject()),
        })
      : requested === 'http'
        ? new JsonRpcBridge(httpTransport(params.get('rpc') ?? undefined))
        : mockFor(params);
  let status = await candidate.connect();
  if (candidate.kind !== 'mock' && status.state !== 'connected') {
    const reason = status.message ?? status.state;
    candidate = mockFor(params);
    status = await candidate.connect();
    status = { ...status, message: `Backend unavailable (${reason}); using mock` };
    notify('info', `后端未连接，已切换到 Mock 后端：${reason}`);
  }
  bridge = candidate;
  bridge.subscribe((e) => {
    if (e.type === 'project') app.set((s) => ({ ...s, project: e.project }));
    else if (e.type === 'status') app.set((s) => ({ ...s, status: { ...e.status, message: status.message ?? e.status.message } }));
    else if (e.type === 'jobs') app.set((s) => ({ ...s, jobs: e.jobs }));
  });
  const project = await bridge.getProject();
  app.set((s) => ({ ...s, project, status, jobs: bridge?.jobs?.() ?? [], booting: false }));
  return bridge;
}

const ERROR_TEXT: Record<string, string> = {
  REVISION_CONFLICT: '修订号冲突：项目已被其他客户端修改，已刷新到最新版本',
  TRANSACTION_CONFLICT: '事务被拒绝，未产生任何修改',
  VALIDATION_FAILED: '校验失败',
  NOT_FOUND: '对象不存在',
  UNSUPPORTED: '后端暂不支持该操作',
  INTERNAL: '后端内部错误',
};

/** Apply one command body at the current revision. Never retries silently on conflict. */
export async function dispatch(body: CommandBody): Promise<ApplyResult> {
  const b = getBridge();
  const project = app.get().project;
  if (!project) throw new Error('no project loaded');
  app.set((s) => ({ ...s, pendingCommands: s.pendingCommands + 1 }));
  try {
    const result = await b.apply(command(project.revision, body));
    if (result.ok) {
      app.set((s) => ({ ...s, project: result.project }));
    } else {
      const err = result.error;
      notify('error', `${ERROR_TEXT[err.code] ?? err.code}：${err.message}`);
      if (err.code === 'REVISION_CONFLICT') {
        const fresh = await b.getProject();
        app.set((s) => ({ ...s, project: fresh }));
      }
    }
    return result;
  } finally {
    app.set((s) => ({ ...s, pendingCommands: Math.max(0, s.pendingCommands - 1) }));
  }
}

export function currentProject(): Project {
  const p = app.get().project;
  if (!p) throw new Error('no project');
  return p;
}

/** Undo and redo are commands with their own revision checks (never local state rollback). */
export async function undo(): Promise<ApplyResult> {
  return dispatch({ type: 'history.undo' });
}

export async function redo(): Promise<ApplyResult> {
  return dispatch({ type: 'history.redo' });
}

const EXPORT_PRESETS: Record<Aspect, ExportPreset> = {
  '16:9': { id: 'master-16x9', label: 'Master 16:9', orientation: '16:9', codec: 'H.264 High · 20 Mbps', width: 1920, height: 1080 },
  '9:16': { id: 'social-9x16', label: 'Social 9:16', orientation: '9:16', codec: 'H.264 High · 16 Mbps', width: 1080, height: 1920 },
  '1:1': { id: 'square-1x1', label: 'Square 1:1', orientation: '1:1', codec: 'H.264 High · 12 Mbps', width: 1080, height: 1080 },
};

/** Queue an export through the bridge; preview and export resolve the same render entry. */
export function startExport(aspect: Aspect = app.get().aspect): Job | null {
  const bridge = getBridge();
  const project = app.get().project;
  if (!project) return null;
  if (!bridge.startExport) {
    notify('info', '当前后端未暴露导出（M1 交付为 Mock 管线）');
    return null;
  }
  const job = bridge.startExport(EXPORT_PRESETS[aspect]);
  app.set((s) => ({ ...s, jobs: [job, ...s.jobs.filter((j) => j.id !== job.id)], leftTab: 'jobs' }));
  notify('info', `已排队导出：${EXPORT_PRESETS[aspect].label}`);
  return job;
}

/** Simulated mock-job progress; a real backend pushes job events instead. */
export function tickJobs(): void {
  if (!bridge?.tick) return;
  if (!app.get().jobs.some((j) => j.state === 'queued' || j.state === 'running')) return;
  bridge.tick(1);
}

let sessionStarted = false;
/** Boot once per renderer (React StrictMode effects run twice in development). */
export async function ensureSession(): Promise<EditorBridge | null> {
  if (sessionStarted) return bridge;
  sessionStarted = true;
  try {
    return await startSession();
  } catch (e) {
    sessionStarted = false;
    app.set((s) => ({ ...s, booting: false }));
    notify('error', `无法启动会话：${(e as Error).message}`);
    return null;
  }
}
