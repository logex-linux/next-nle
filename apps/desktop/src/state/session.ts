/**
 * Session controller: owns the bridge, applies EditorCommands with the current
 * revision, recovers from conflicts explicitly, follows external revisions, and
 * runs project-file, asset-import and export flows.
 *
 * Bridge selection:
 *  - inside the macOS shell (`__TAURI_INTERNALS__`): the native bridge, targeted by
 *    `window.__NLE_PROJECT__`. If it cannot attach, the boot screen says why and
 *    offers open/create — it never substitutes the mock silently.
 *  - in a plain browser: the in-process mock (`?project=stress` for the 196-clip
 *    timeline, `?project=stress220` for the 236-clip 200+ clip perf project).
 *    `?bridge=mock` forces it inside the shell for UI debugging.
 */
import { formatI64Micros, type CommandBody, type EditorCommand, type Project } from '@next-nle/contracts';
import { getProgramPin } from '../bridge/native-render';
import { command } from '../bridge/commands';
import { MockBridge } from '../bridge/mock-bridge';
import { TauriNativeBridge, nativeCode, type Invoke, type Listen } from '../bridge/tauri-bridge';
import type { ApplyResult, EditorBridge, ExportOptions, ExportPreset, ExportProfile, Job, ProjectTarget } from '../bridge/types';
import { buildDemoProject, buildEmptyProject, buildStressProject } from '../mock/demo-project';
import { canvasFor, nativeVariantAvailable, projectDuration } from '../preview/composition';
import { readNativeEnv } from '../shell/native-env';
import { snapToFrame } from '../timeline/geometry';
import { ACTIVE_STAGES, newTask, planReconnect, runImport, verifyAssets, type AssetTask } from './asset-pipeline';
import { app, notify, playhead, type Aspect } from './store';
import { isoNow } from './wall-clock';

let bridge: EditorBridge | null = null;
let unsubscribe: (() => void) | null = null;

export function getBridge(): EditorBridge {
  if (!bridge) throw new Error('bridge not initialised');
  return bridge;
}

export function hasBridge(): boolean {
  return bridge !== null;
}

const newId = () => crypto.randomUUID();

function mockFor(params: URLSearchParams): MockBridge {
  const project = params.get('project');
  // `stress220` is the same deterministic stress generator scaled to 50 clips per
  // extra row (236 clips) — the 200+ clip workload the M4 UI perf receipts measure.
  if (project === 'stress220') return new MockBridge(buildStressProject({ clipsPerTrack: 50, name: 'Stress · 236 clips' }));
  return new MockBridge(project === 'stress' ? buildStressProject() : buildDemoProject());
}

function currentVariant(project: Project, variantId: string | null): string | null {
  return project.variants.some((variant) => variant.id === variantId && nativeVariantAvailable(variant, project.revision)) ? variantId : null;
}

function adopt(next: EditorBridge) {
  unsubscribe?.();
  bridge = next;
  unsubscribe = next.subscribe((e) => {
    if (e.type === 'project') {
      app.set((s) => {
        const selectionAlive = !s.selection || e.project.tracks.some((t) => t.clips.some((c) => c.id === s.selection));
        return {
          ...s,
          project: e.project,
          variantId: next.kind === 'tauri' ? currentVariant(e.project, s.variantId) : s.variantId,
          selection: selectionAlive ? s.selection : null,
          external: e.origin === 'external' ? { revision: e.project.revision } : s.external,
          conflict: e.origin === 'external' ? null : s.conflict,
        };
      });
      if (e.origin === 'external') notify('info', `外部修改已同步到 r${e.project.revision}`);
    } else if (e.type === 'status') app.set((s) => ({ ...s, status: e.status }));
    else if (e.type === 'jobs') app.set((s) => ({ ...s, jobs: e.jobs }));
    else if (e.type === 'file') app.set((s) => ({ ...s, file: e.file }));
  });
}

async function load(next: EditorBridge): Promise<boolean> {
  adopt(next);
  const status = await next.connect();
  app.set((s) => ({ ...s, status, file: next.fileInfo?.() ?? null }));
  if (status.state !== 'connected') {
    app.set((s) => ({ ...s, project: null, variantId: next.kind === 'tauri' ? null : s.variantId, booting: false, bootIssue: status.message ?? status.state }));
    return false;
  }
  const project = await next.getProject();
  app.set((s) => ({ ...s, project, variantId: next.kind === 'tauri' ? null : s.variantId, jobs: next.jobs?.() ?? [], booting: false, bootIssue: null, conflict: null, external: null, assetHealth: {} }));
  return true;
}

/** Native transports; tests inject doubles, the app uses @tauri-apps/api. */
let transport: { invoke?: Invoke; listen?: Listen } = {};

export async function startSession(
  search = typeof location !== 'undefined' ? location.search : '',
  win?: unknown,
  native: { invoke?: Invoke; listen?: Listen } = {},
): Promise<EditorBridge> {
  transport = native;
  const params = new URLSearchParams(search);
  const env = readNativeEnv(win);
  const forceMock = params.get('bridge') === 'mock';
  app.set((s) => ({ ...s, native: env.isNative && !forceMock, projectTarget: env.project?.ok ? env.project.target : null }));
  if (!env.isNative || forceMock) {
    await load(mockFor(params));
    return bridge!;
  }
  if (env.project && !env.project.ok) {
    adopt(new TauriNativeBridge({ target: null, newId, ...transport }));
    app.set((s) => ({ ...s, booting: false, bootIssue: `工程注入无效：${env.project && !env.project.ok ? env.project.reason : ''}` }));
    return bridge!;
  }
  await load(new TauriNativeBridge({ target: env.project?.ok ? env.project.target : null, newId, ...transport }));
  return bridge!;
}

/** Explicit, user-chosen offline mode inside the shell (labelled everywhere as Mock). */
export async function openDemoMock(): Promise<void> {
  app.set((s) => ({ ...s, native: false }));
  await load(new MockBridge(buildDemoProject()));
  notify('info', '已切换到离线演示（Mock），修改不会写入磁盘');
}

// ── commands ────────────────────────────────────────────────────────────────

const ERROR_TEXT: Record<string, string> = {
  REVISION_CONFLICT: '修订号冲突：项目已被其他写入方修改',
  TRANSACTION_CONFLICT: '事务被拒绝，未产生任何修改',
  VALIDATION_FAILED: '校验失败',
  NOT_FOUND: '对象不存在',
  UNSUPPORTED: '后端暂不支持该操作',
  INTERNAL: '后端内部错误',
};

/** Apply one command body at the current revision. Never retries silently on conflict. */
export async function dispatch(body: CommandBody): Promise<ApplyResult> {
  return submit(body, (b, cmd) => b.apply(cmd));
}

/**
 * Apply one command body on the explicit v1.3 surface (`dispatch_v13`). Same
 * store, conflict and pending handling as `dispatch`; used whenever the body
 * or the document carries v1.3 members (`overrides`, `webScene`,
 * `evidenceDomain`, `admissionId`, `hybrid_aroll_package`). The mock bridge
 * implements the same method by delegating to its local commit.
 */
export async function dispatchV13(body: CommandBody): Promise<ApplyResult> {
  return submit(body, (b, cmd) => (b.dispatchV13 ? b.dispatchV13(cmd) : b.apply(cmd)));
}

/** Submit one already-compiled command verbatim (keeps commandId + expectedRevision). */
export async function dispatchCommandV13(cmd: EditorCommand): Promise<ApplyResult> {
  const b = getBridge();
  const project = app.get().project;
  if (!project) throw new Error('no project loaded');
  app.set((s) => ({ ...s, pendingCommands: s.pendingCommands + 1 }));
  try {
    const result = await (b.dispatchV13 ? b.dispatchV13(cmd) : b.apply(cmd));
    if (result.ok) {
      app.set((s) => ({ ...s, project: result.project, variantId: b.kind === 'tauri' ? currentVariant(result.project, s.variantId) : s.variantId, conflict: null }));
    } else {
      const err = result.error;
      if (err.code === 'REVISION_CONFLICT') {
        const fresh = await b.getProject();
        app.set((s) => ({ ...s, project: fresh, variantId: b.kind === 'tauri' ? currentVariant(fresh, s.variantId) : s.variantId, conflict: { expected: err.data.expectedRevision, actual: err.data.actualRevision ?? fresh.revision, body: cmd.body, label: describeBody(cmd.body) } }));
      } else {
        notify('error', `${ERROR_TEXT[err.code] ?? err.code}：${err.message}`);
      }
    }
    return result;
  } finally {
    app.set((s) => ({ ...s, pendingCommands: Math.max(0, s.pendingCommands - 1) }));
  }
}

async function submit(body: CommandBody, run: (b: EditorBridge, cmd: ReturnType<typeof command>) => Promise<ApplyResult>): Promise<ApplyResult> {
  const b = getBridge();
  const project = app.get().project;
  if (!project) throw new Error('no project loaded');
  app.set((s) => ({ ...s, pendingCommands: s.pendingCommands + 1 }));
  try {
    const result = await run(b, command(project.revision, body));
    if (result.ok) {
      app.set((s) => ({ ...s, project: result.project, variantId: b.kind === 'tauri' ? currentVariant(result.project, s.variantId) : s.variantId, conflict: null }));
    } else {
      const err = result.error;
      if (err.code === 'REVISION_CONFLICT') {
        const fresh = await b.getProject();
        app.set((s) => ({
          ...s,
          project: fresh,
          variantId: b.kind === 'tauri' ? currentVariant(fresh, s.variantId) : s.variantId,
          conflict: { expected: err.data.expectedRevision, actual: err.data.actualRevision ?? fresh.revision, body, label: describeBody(body) },
        }));
      } else {
        notify('error', `${ERROR_TEXT[err.code] ?? err.code}：${err.message}`);
      }
    }
    return result;
  } finally {
    app.set((s) => ({ ...s, pendingCommands: Math.max(0, s.pendingCommands - 1) }));
  }
}

function describeBody(body: CommandBody): string {
  switch (body.type) {
    case 'history.undo':
      return '撤销';
    case 'history.redo':
      return '重做';
    case 'timeline.update_clip':
      return '修改片段';
    case 'timeline.insert_clip':
    case 'timeline.ripple_insert':
      return '插入片段';
    case 'timeline.remove_clip':
    case 'timeline.ripple_remove':
      return '删除片段';
    case 'transaction.apply':
      return `${body.commands.length} 步事务`;
    default:
      return body.type;
  }
}

/** Re-applies the rejected edit on top of the latest revision (an explicit user decision). */
export async function retryConflict(): Promise<ApplyResult | null> {
  const conflict = app.get().conflict;
  if (!conflict) return null;
  app.set((s) => ({ ...s, conflict: null }));
  return dispatch(conflict.body);
}

export function dismissConflict() {
  app.set((s) => ({ ...s, conflict: null }));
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

// ── project files ───────────────────────────────────────────────────────────

export async function saveProject(): Promise<boolean> {
  const b = getBridge();
  if (!b.saveProject) {
    notify('info', '离线演示（Mock）不写入磁盘');
    return false;
  }
  try {
    const info = await b.saveProject();
    notify('success', `已保存 ${info.locator} · r${info.savedRevision}`);
    return true;
  } catch (e) {
    const err = e as { code?: string; message?: string };
    notify('error', err.code === 'SOURCE_CHANGED' ? '磁盘上的工程文件已被其他程序修改，保存被拒绝以免覆盖' : `保存失败 ${err.code ?? ''}: ${err.message ?? e}`);
    return false;
  }
}

function sessionBridge(): EditorBridge {
  if (bridge && bridge.kind === 'tauri') return bridge;
  if (!app.get().native && !transport.invoke) throw new Error('仅在 macOS 桌面壳层中可用');
  const next = new TauriNativeBridge({ target: null, newId, ...transport });
  adopt(next);
  return next;
}

function fileError(e: unknown, verb: string) {
  const code = nativeCode(e);
  const message = (e as { message?: string }).message ?? String(e);
  if (code === 'TRANSACTION_CONFLICT') return `${verb}前请先保存当前工程（⌘S）`;
  if (code === 'IO_ERROR') return `${verb}失败：路径不存在或不可读`;
  return `${verb}失败 ${code}: ${message}`;
}

export async function openProjectAt(target: Required<ProjectTarget>): Promise<boolean> {
  try {
    const b = sessionBridge();
    await b.openProject!(target);
    const ok = await load(b);
    if (ok) notify('success', `已打开 ${target.locator}`);
    return ok;
  } catch (e) {
    const text = fileError(e, '打开');
    app.set((s) => ({ ...s, bootIssue: s.project ? s.bootIssue : text }));
    notify('error', text);
    return false;
  }
}

export async function createProjectAt(target: Required<ProjectTarget>, name: string): Promise<boolean> {
  try {
    const b = sessionBridge();
    await b.createProject!(target, buildEmptyProject({ id: newId(), name: name.trim() || '未命名工程', now: isoNow(), canvasIds: [newId(), newId(), newId()] }));
    const ok = await load(b);
    if (ok) notify('success', `已新建 ${target.locator}`);
    return ok;
  } catch (e) {
    const text = fileError(e, '新建');
    app.set((s) => ({ ...s, bootIssue: s.project ? s.bootIssue : text }));
    notify('error', text);
    return false;
  }
}

// ── assets ──────────────────────────────────────────────────────────────────

function putTask(task: AssetTask) {
  app.set((s) => {
    const exists = s.assetTasks.some((t) => t.id === task.id);
    return { ...s, assetTasks: exists ? s.assetTasks.map((t) => (t.id === task.id ? task : t)) : [task, ...s.assetTasks].slice(0, 40) };
  });
}

/** Imports project-relative locators sequentially (each import is one revision). */
export async function importLocators(locators: string[]): Promise<AssetTask[]> {
  const b = getBridge();
  const tasks = locators.map((l) => newTask(newId(), l));
  tasks.forEach(putTask);
  const done: AssetTask[] = [];
  for (const task of tasks) {
    done.push(
      await runImport(task, {
        bridge: b,
        revision: () => app.get().project?.revision ?? 0,
        newId,
        update: putTask,
        committed: (project) => app.set((s) => ({ ...s, project, variantId: b.kind === 'tauri' ? currentVariant(project, s.variantId) : s.variantId })),
      }),
    );
  }
  const ready = done.filter((t) => t.stage === 'ready' || t.stage === 'needs-proxy').length;
  if (ready) notify('success', `已入库 ${ready} 个素材`);
  return done;
}

export function clearFinishedAssetTasks() {
  app.set((s) => ({ ...s, assetTasks: s.assetTasks.filter((t) => ACTIVE_STAGES.has(t.stage)) }));
}

export async function checkAssets(): Promise<void> {
  const project = app.get().project;
  if (!project) return;
  const checks = await verifyAssets(getBridge(), project);
  app.set((s) => ({ ...s, assetHealth: Object.fromEntries(checks.map((c) => [c.assetId, c])) }));
  const missing = checks.filter((c) => c.health === 'missing').length;
  const changed = checks.filter((c) => c.health === 'changed').length;
  notify(missing || changed ? 'error' : 'success', missing || changed ? `素材校验：${missing} 个缺失，${changed} 个内容已变化` : `素材校验通过（${checks.length} 个）`);
}

export async function reconnectAsset(assetId: string, locator: string, acceptDifferentContent = false): Promise<{ ok: boolean; reason?: string; needsConfirm?: boolean }> {
  const project = app.get().project;
  if (!project) return { ok: false, reason: '没有工程' };
  const plan = await planReconnect(getBridge(), project, assetId, locator, acceptDifferentContent);
  if (!plan.ok) return { ok: false, reason: plan.reason, needsConfirm: plan.sameContent === false };
  const result = await dispatch(plan.body);
  if (!result.ok) return { ok: false, reason: result.error.message };
  app.set((s) => ({ ...s, assetHealth: { ...s.assetHealth, [assetId]: { assetId, health: 'ok', message: plan.sameContent ? '已重连' : '已重连（内容已更新）' } } }));
  return { ok: true };
}

// ── export & jobs ───────────────────────────────────────────────────────────

export const EXPORT_PRESETS: Record<Aspect, ExportPreset> = {
  '16:9': { id: 'master-16x9', label: 'Master 16:9', orientation: '16:9', codec: 'H.264 High · 20 Mbps', width: 1920, height: 1080 },
  '9:16': { id: 'social-9x16', label: 'Social 9:16', orientation: '9:16', codec: 'H.264 High · 16 Mbps', width: 1080, height: 1920 },
  '1:1': { id: 'square-1x1', label: 'Square 1:1', orientation: '1:1', codec: 'H.264 High · 12 Mbps', width: 1080, height: 1080 },
};

/** Queue an export through the bridge; limits and failures are the backend's, shown verbatim. */
export async function startExport(aspect: Aspect = app.get().aspect, profile: ExportProfile = app.get().exportProfile): Promise<Job | null> {
  const b = getBridge();
  const project = app.get().project;
  if (!project) return null;
  if (!b.startExport) {
    notify('info', '当前后端未开放导出');
    return null;
  }
  const options: ExportOptions = { profile };
  if (b.kind === 'tauri') {
    const { variantId } = app.get();
    let programProject = project;
    if (variantId !== null) {
      // A native export consumes the authoritative evaluated snapshot, never a local patch.
      try {
        const { loadAuthoritativeVariantProject } = await import('../perception/variant-project');
        programProject = await loadAuthoritativeVariantProject({ project, variantId });
      } catch (e) {
        notify('error', `未取得权威变体工程，无法导出：${(e as Error)?.message ?? String(e)}`);
        return null;
      }
      const latest = app.get();
      if (!latest.project || latest.project.id !== project.id || latest.project.revision !== project.revision || latest.variantId !== variantId) {
        notify('error', '工程或变体在获取权威快照期间变化，导出已取消');
        return null;
      }
    }
    const canvas = canvasFor(programProject, aspect);
    const micros = snapToFrame(playhead.get().micros, programProject.timebase.fps);
    const pin = getProgramPin({ projectId: project.id, revision: project.revision, canvasId: canvas.id, variantId, timeMicros: formatI64Micros(BigInt(micros)) });
    if (!pin) {
      notify('error', '当前 Program 帧尚未就绪，无法导出');
      return null;
    }
    options.program = { pin, durationMicros: projectDuration(programProject) };
  }
  const job = b.startExport(EXPORT_PRESETS[aspect], options);
  app.set((s) => ({ ...s, jobs: [job, ...s.jobs.filter((j) => j.id !== job.id)], leftTab: 'jobs' }));
  notify('info', `已提交导出：${EXPORT_PRESETS[aspect].label}`);
  return job;
}

/** Mock: deterministic simulated progress. Native: progress is pushed by events. */
export function tickJobs(): void {
  bridge?.tick?.(1);
}

/** Native: re-query active jobs (missed `nle://job-progress` while suspended). */
export async function refreshJobs(): Promise<void> {
  await bridge?.refreshJobs?.();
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
    app.set((s) => ({ ...s, booting: false, bootIssue: `无法启动会话：${(e as Error).message}` }));
    return null;
  }
}
