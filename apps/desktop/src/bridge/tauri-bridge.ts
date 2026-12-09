/**
 * Native Tauri bridge over Agent A's registered commands (docs/SYNC.md
 * SYNC-20261208-A02 and the M2 capture/audit additions). Every call is
 * `invoke(name, { input: DTO })` with camelCase DTOs and no unknown properties;
 * failures reject with `{code, message, data, retryable}` (or a bare string for
 * Tauri protocol errors). State changes arrive as `nle://revision` and
 * `nle://job-progress` events. The UI still mutates only via EditorCommand.
 */
import { CONTRACT_VERSION, formatI64Micros, type CommandError, type EditorCommand, type Project } from '@next-nle/contracts';
import { projectDuration } from '../preview/composition';
import {
  NO_CAPABILITIES,
  type ApplyResult,
  type AssetImportReceipt,
  type AssetImportRequest,
  type BridgeEvent,
  type BridgeStatus,
  type EditorBridge,
  type ExportPreset,
  type ExportProfile,
  type FrameReceipt,
  type Job,
  type JobState,
  type MediaProbeReceipt,
  type ProjectFileInfo,
  type ProjectTarget,
} from './types';

export type Invoke = (command: string, args: { input: Record<string, unknown> }) => Promise<unknown>;
export type Listen = (event: string, handler: (event: { payload: unknown }) => void) => Promise<() => void>;

export interface TauriBridgeOptions {
  invoke?: Invoke;
  listen?: Listen;
  /** Injected by the native shell (`window.__NLE_PROJECT__`). */
  target?: ProjectTarget | null;
  newId?: () => string;
}

interface NativeError {
  code: string;
  message: string;
  data?: Record<string, unknown>;
  retryable?: boolean;
}

interface Snapshot {
  project: Project;
  revision: number;
  projectId: string;
  projectRoot: string;
}

interface RevisionEvent {
  projectId: string;
  revision: number;
  commandId: string | null;
}

/** `nle://job-progress` payload; `job_status` returns the same receipt. */
interface JobProgress {
  jobId: string;
  projectId?: string;
  state: 'QUEUED' | 'RUNNING' | 'SUCCEEDED' | 'FAILED';
  phase: string;
  locator?: string;
  completedFrames?: number;
  totalFrames?: number;
  renderProgress?: number;
  result?: { relativePath?: string; contentHash?: string; frameCount?: number };
  error?: { code: string; message: string };
}

const CONTRACT_CODES = new Set(['TRANSACTION_CONFLICT', 'VALIDATION_FAILED', 'NOT_FOUND', 'UNSUPPORTED', 'INTERNAL']);

function isNativeError(e: unknown): e is NativeError {
  return typeof e === 'object' && e !== null && typeof (e as NativeError).code === 'string' && typeof (e as NativeError).message === 'string';
}

/** Tauri rejects unknown commands / bad envelopes with plain strings. */
function protocolError(message: string): NativeError {
  return /command .+ not found/i.test(message)
    ? { code: 'UNSUPPORTED', message, data: { nativeCode: 'COMMAND_NOT_FOUND' } }
    : { code: 'INTERNAL', message, data: { nativeCode: 'PROTOCOL' } };
}

/** Maps a native rejection onto the contract `CommandError`; non-contract codes keep their name in `data.nativeCode`. */
export function toCommandError(e: unknown): CommandError {
  const native = typeof e === 'string' ? protocolError(e) : e;
  if (!isNativeError(native)) return { code: 'INTERNAL', message: native instanceof Error ? native.message : String(native) };
  const data = native.data ?? {};
  if (native.code === 'REVISION_CONFLICT') {
    return { code: 'REVISION_CONFLICT', message: native.message, data: data as never, retryable: false };
  }
  if (CONTRACT_CODES.has(native.code)) {
    return { code: native.code as Exclude<CommandError['code'], 'REVISION_CONFLICT'>, message: native.message, data, retryable: native.retryable ?? false };
  }
  return { code: 'INTERNAL', message: native.message, data: { ...data, nativeCode: native.code }, retryable: native.retryable ?? false };
}

/** The most specific code a native failure carries (e.g. `RESOURCE_LIMIT`, `IO_ERROR`). */
export function nativeCode(e: unknown): string {
  const err = toCommandError(e);
  return (err.data as { nativeCode?: string } | undefined)?.nativeCode ?? err.code;
}

/** Re-throws a native failure as a structured `{code, message, data}` value. */
function rethrow(e: unknown): never {
  const err = toCommandError(e);
  throw { code: nativeCode(e), message: err.message, data: err.data ?? {} };
}

const JOB_STATE: Record<JobProgress['state'], JobState> = { QUEUED: 'queued', RUNNING: 'running', SUCCEEDED: 'done', FAILED: 'failed' };
const PHASE_LABEL: Record<string, string> = {
  queued: '排队',
  starting: '启动',
  render: '渲染帧',
  mixAudio: '混音',
  encode: '编码',
  complete: '完成',
  failed: '失败',
  enqueue: '提交失败',
};

export const PROFILE_EXTENSION: Record<ExportProfile, string> = { ffv1: 'mkv', h264: 'mp4', hevc: 'mp4' };
export const PROFILE_LABEL: Record<ExportProfile, string> = { ffv1: 'FFV1 母版 · 无损 RGBA', h264: 'H.264 交付', hevc: 'HEVC 交付' };

const defaultInvoke: Invoke = async (command, args) => {
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke(command, args);
};

const defaultListen: Listen = async (event, handler) => {
  const { listen } = await import('@tauri-apps/api/event');
  return listen(event, handler);
};

export class TauriNativeBridge implements EditorBridge {
  readonly kind = 'tauri' as const;
  private readonly invoke: Invoke;
  private readonly listen: Listen;
  private readonly newId: () => string;
  private listeners = new Set<(e: BridgeEvent) => void>();
  private unlisten: Array<() => void> = [];
  private current: BridgeStatus = {
    kind: 'tauri',
    state: 'connecting',
    contractVersion: null,
    serverVersion: null,
    revision: null,
    message: null,
    capabilities: { ...NO_CAPABILITIES, mediaImport: true, jobs: true, renderFrame: true, motionCapture: true, qualityAudit: true, projectFiles: true },
    applied: 0,
  };
  private projectId: string | null = null;
  private applied = 0;
  private jobList: Job[] = [];
  /** Commands this bridge is applying; their revision events are answered by `apply` itself. */
  private inFlight = new Set<string>();
  private file: ProjectFileInfo | null = null;

  constructor(private readonly options: TauriBridgeOptions = {}) {
    this.invoke = options.invoke ?? defaultInvoke;
    this.listen = options.listen ?? defaultListen;
    this.newId = options.newId ?? (() => crypto.randomUUID());
  }

  private call<T>(command: string, input: Record<string, unknown>): Promise<T> {
    return this.invoke(command, { input }) as Promise<T>;
  }

  private emit(event: BridgeEvent) {
    for (const l of this.listeners) l(event);
  }

  private setStatus(patch: Partial<BridgeStatus>) {
    this.current = { ...this.current, ...patch, applied: this.applied };
    this.emit({ type: 'status', status: this.current });
  }

  private setFile(next: ProjectFileInfo | null) {
    this.file = next;
    this.emit({ type: 'file', file: next });
  }

  /** Marks a capability off after the shell reports the command as unregistered. */
  private unsupported(e: unknown, capability: keyof BridgeStatus['capabilities']) {
    if (nativeCode(e) === 'COMMAND_NOT_FOUND') this.setStatus({ capabilities: { ...this.current.capabilities, [capability]: false } });
  }

  status(): BridgeStatus {
    return this.current;
  }

  subscribe(listener: (e: BridgeEvent) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  fileInfo(): ProjectFileInfo | null {
    return this.file;
  }

  /**
   * Attach to the session the shell activated at startup (the shell creates the
   * project file when it is absent). If no session is active, the injected
   * target is opened; without a target the bridge stays offline and says why.
   * The bridge never substitutes the mock.
   */
  async connect(): Promise<BridgeStatus> {
    this.setStatus({ state: 'connecting' });
    let snapshot: Snapshot;
    const target = this.options.target ?? null;
    try {
      snapshot = await this.snapshot();
    } catch (e) {
      if (nativeCode(e) !== 'NOT_FOUND') return this.fail(e);
      if (!target?.locator) {
        this.setStatus({ state: 'offline', message: target ? '原生工程目录已注入，但未指定工程文件' : '原生壳层没有注入工程（window.__NLE_PROJECT__）' });
        return this.current;
      }
      try {
        await this.openProject({ projectRoot: target.projectRoot, locator: target.locator });
        snapshot = await this.snapshot();
      } catch (err) {
        return this.fail(err);
      }
    }
    await this.adopt(snapshot, target?.locator ?? this.file?.locator ?? null);
    return this.current;
  }

  private async adopt(snapshot: Snapshot, locator: string | null) {
    const schema = snapshot.project.schemaVersion;
    const compatible = schema.split('.')[0] === CONTRACT_VERSION.split('.')[0];
    this.projectId = snapshot.projectId;
    if (!this.file || this.file.projectRoot !== snapshot.projectRoot || this.file.locator !== locator) {
      // A startup-opened file is in sync with disk until the first edit.
      this.setFile({ projectRoot: snapshot.projectRoot, locator, savedRevision: locator ? snapshot.revision : null, contentHash: this.file?.contentHash ?? null });
    }
    await this.attachEvents();
    this.setStatus({
      state: compatible ? 'connected' : 'error',
      contractVersion: schema,
      serverVersion: 'tauri-native',
      revision: snapshot.revision,
      message: compatible ? null : `契约不兼容：工程 ${schema}，界面 ${CONTRACT_VERSION}`,
    });
  }

  private fail(e: unknown): BridgeStatus {
    const err = toCommandError(e);
    this.setStatus({ state: 'offline', message: `${nativeCode(e)}: ${err.message}` });
    return this.current;
  }

  private async attachEvents() {
    if (this.unlisten.length) return;
    this.unlisten.push(
      await this.listen('nle://revision', ({ payload }) => {
        const event = payload as RevisionEvent;
        if (event.projectId !== this.projectId || event.revision <= (this.current.revision ?? -1)) return;
        if (event.commandId && this.inFlight.has(event.commandId)) return;
        void this.getProject().then((project) => this.emit({ type: 'project', project, origin: 'external' }));
      }),
      await this.listen('nle://job-progress', ({ payload }) => this.onJob(payload as JobProgress)),
    );
  }

  private async snapshot(): Promise<Snapshot> {
    return this.call<Snapshot>('get_snapshot', {});
  }

  async getProject(): Promise<Project> {
    const snapshot = await this.snapshot();
    this.setStatus({ revision: snapshot.revision });
    return snapshot.project;
  }

  async apply(command: EditorCommand): Promise<ApplyResult> {
    this.setStatus({ state: 'syncing' });
    this.inFlight.add(command.commandId);
    try {
      const { body } = command;
      if (body.type === 'history.undo' || body.type === 'history.redo') {
        await this.call(body.type === 'history.undo' ? 'undo' : 'redo', { commandId: command.commandId, expectedRevision: command.expectedRevision });
      } else {
        await this.call('dispatch', { command });
      }
      // dispatch returns only `{commandResult: {event, revision}}`; the snapshot is the source of truth.
      const snapshot = await this.snapshot();
      this.applied += 1;
      this.setStatus({ state: 'connected', revision: snapshot.revision });
      return { ok: true, revision: snapshot.revision, project: snapshot.project };
    } catch (e) {
      this.setStatus({ state: 'connected' });
      return { ok: false, error: toCommandError(e) };
    } finally {
      this.inFlight.delete(command.commandId);
    }
  }

  // ── project files ──────────────────────────────────────────────────────────

  async saveProject(locator?: string): Promise<ProjectFileInfo> {
    const target = locator ?? this.file?.locator;
    if (!target) throw { code: 'VALIDATION_FAILED', message: '尚未指定工程文件路径', data: {} };
    const revision = this.current.revision ?? 0;
    const sameFile = target === this.file?.locator;
    try {
      const receipt = await this.call<{ relativePath: string; contentHash: string; revision: number }>('project_save', {
        locator: target,
        expectedRevision: revision,
        ...(sameFile && this.file?.contentHash ? { expectedContentHash: this.file.contentHash } : {}),
      });
      const root = this.file?.projectRoot ?? this.options.target?.projectRoot ?? '';
      this.setFile({ projectRoot: root, locator: receipt.relativePath, savedRevision: receipt.revision, contentHash: receipt.contentHash });
      return this.file!;
    } catch (e) {
      return rethrow(e);
    }
  }

  async openProject(target: Required<ProjectTarget>): Promise<Project> {
    try {
      const receipt = await this.call<{ project: Project; revision: number; projectRoot: string; saved: { locator: string; contentHash: string } | null }>('project_open', {
        projectRoot: target.projectRoot,
        locator: target.locator,
      });
      this.jobList = [];
      this.emit({ type: 'jobs', jobs: [] });
      this.setFile({
        projectRoot: receipt.projectRoot ?? target.projectRoot,
        locator: receipt.saved?.locator ?? target.locator,
        savedRevision: receipt.revision,
        contentHash: receipt.saved?.contentHash ?? null,
      });
      if (this.unlisten.length) await this.adopt(await this.snapshot(), this.file!.locator);
      return receipt.project;
    } catch (e) {
      return rethrow(e);
    }
  }

  /** Creates a session from `project`, then persists it to `target.locator`. */
  async createProject(target: Required<ProjectTarget>, project: Project): Promise<Project> {
    try {
      await this.call('project_create', { projectRoot: target.projectRoot, project });
      const snapshot = await this.snapshot();
      this.setFile({ projectRoot: snapshot.projectRoot, locator: null, savedRevision: null, contentHash: null });
      await this.adopt(snapshot, null);
      await this.saveProject(target.locator);
      return snapshot.project;
    } catch (e) {
      return rethrow(e);
    }
  }

  // ── media ──────────────────────────────────────────────────────────────────

  async probeMedia(locator: string): Promise<MediaProbeReceipt> {
    try {
      return await this.call<MediaProbeReceipt>('media_probe', { locator });
    } catch (e) {
      return rethrow(e);
    }
  }

  async importAsset(request: AssetImportRequest): Promise<AssetImportReceipt> {
    this.inFlight.add(request.commandId);
    try {
      const receipt = await this.call<{ asset: AssetImportReceipt['asset']; probeBackend: string }>('media_import_probe', {
        locator: request.locator,
        assetId: request.assetId,
        kind: request.kind,
        commandId: request.commandId,
        expectedRevision: request.expectedRevision,
      });
      const snapshot = await this.snapshot();
      this.applied += 1;
      this.setStatus({ revision: snapshot.revision });
      return { asset: receipt.asset, probeBackend: receipt.probeBackend, revision: snapshot.revision, project: snapshot.project };
    } catch (e) {
      return rethrow(e);
    } finally {
      this.inFlight.delete(request.commandId);
    }
  }

  async renderFrame(timeMicros: string, options: { canvasId?: string; variantId?: string } = {}): Promise<FrameReceipt> {
    try {
      return await this.call<FrameReceipt>('render_frame', {
        timeMicros,
        ...(options.canvasId ? { canvasId: options.canvasId } : {}),
        ...(options.variantId ? { variantId: options.variantId } : {}),
      });
    } catch (e) {
      this.unsupported(e, 'renderFrame');
      return rethrow(e);
    }
  }

  // ── jobs ───────────────────────────────────────────────────────────────────

  jobs(): Job[] {
    return this.jobList;
  }

  private publishJobs(next: Job[]) {
    this.jobList = next;
    this.emit({ type: 'jobs', jobs: next });
  }

  private patchJob(id: string, patch: Partial<Job>) {
    this.publishJobs(this.jobList.map((j) => (j.id === id ? { ...j, ...patch } : j)));
  }

  private jobPatch(event: JobProgress): Partial<Job> {
    const total = event.totalFrames ?? 0;
    const done = event.completedFrames ?? 0;
    const progress = event.state === 'SUCCEEDED' ? 1 : Math.max(0, Math.min(1, event.renderProgress ?? (total ? done / total : 0)));
    return {
      state: JOB_STATE[event.state] ?? 'running',
      progress,
      done,
      total,
      message: PHASE_LABEL[event.phase] ?? event.phase,
      ...(event.error ? { error: event.error } : {}),
      ...(event.result ? { result: { relativePath: event.result.relativePath, contentHash: event.result.contentHash, frameCount: event.result.frameCount } } : {}),
    };
  }

  private onJob(event: JobProgress) {
    if ((event.projectId && event.projectId !== this.projectId) || !this.jobList.some((j) => j.id === event.jobId)) return;
    this.patchJob(event.jobId, this.jobPatch(event));
  }

  /** Re-queries active jobs via `job_status` (events may be missed while the webview is suspended). */
  async refreshJobs(): Promise<void> {
    const active = this.jobList.filter((j) => (j.state === 'queued' || j.state === 'running') && !j.id.startsWith('pending-'));
    for (const job of active) {
      try {
        const receipt = await this.call<JobProgress>('job_status', { jobId: job.id });
        this.patchJob(job.id, this.jobPatch({ ...receipt, jobId: job.id }));
      } catch (e) {
        if (nativeCode(e) === 'NOT_FOUND') this.patchJob(job.id, { state: 'failed', message: '任务回执已过期', error: { code: 'NOT_FOUND', message: toCommandError(e).message } });
      }
    }
  }

  /**
   * Queues one export of the whole programme on the matching canvas. Duration
   * limits are the backend's: a refusal (e.g. `RESOURCE_LIMIT`) is shown verbatim.
   */
  startExport(preset: ExportPreset, options: { profile?: ExportProfile } = {}): Job {
    const profile = options.profile ?? 'ffv1';
    const localId = `pending-${this.newId()}`;
    const job: Job = {
      id: localId,
      kind: 'export',
      label: preset.label,
      detail: `${PROFILE_LABEL[profile]} · ${preset.width}×${preset.height}`,
      state: 'queued',
      progress: 0,
      done: 0,
      total: 0,
      message: '提交中',
      cancelable: false,
    };
    this.publishJobs([job, ...this.jobList]);
    void this.submitExport(localId, preset, profile);
    return job;
  }

  private async submitExport(localId: string, preset: ExportPreset, profile: ExportProfile) {
    try {
      const snapshot = await this.snapshot();
      const project = snapshot.project;
      const duration = projectDuration(project);
      const canvas = project.canvases.find((c) => c.aspectRatio === preset.orientation);
      const locator = `next-nle-export-${preset.id}-r${snapshot.revision}-${this.newId().slice(0, 8)}.${PROFILE_EXTENSION[profile]}`;
      const spec: Record<string, unknown> = { locator, startMicros: '0', endMicros: formatI64Micros(BigInt(Math.max(0, duration))) };
      if (canvas) spec.canvasId = canvas.id;
      // `profile` is omitted for FFV1 so the request stays valid for shells without delivery profiles.
      if (profile !== 'ffv1') spec.profile = profile;
      const receipt = await this.call<{ jobIds: string[] }>('start_exports', { expectedRevision: snapshot.revision, exports: [spec] });
      const jobId = receipt.jobIds[0];
      if (!jobId) throw { code: 'INTERNAL', message: 'start_exports returned no job id' };
      this.patchJob(localId, { id: jobId, detail: `${PROFILE_LABEL[profile]} · ${preset.width}×${preset.height} · ${locator}`, message: '排队' });
    } catch (e) {
      const err = toCommandError(e);
      const code = nativeCode(e);
      this.patchJob(localId, { state: 'failed', message: `${code}: ${err.message}`, error: { code, message: err.message } });
    }
  }

  dispose() {
    for (const off of this.unlisten.splice(0)) off();
  }
}
