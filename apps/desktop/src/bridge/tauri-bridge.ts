/**
 * Native Tauri bridge over Agent A's registered commands (docs/SYNC.md
 * SYNC-20261208-A02). Every call is `invoke(name, { input: DTO })` with
 * camelCase DTOs and no unknown properties; failures reject with
 * `{code, message, data, retryable}`. State changes arrive as `nle://revision`
 * and `nle://job-progress` events. The UI still mutates only via EditorCommand.
 */
import { CONTRACT_VERSION, formatI64Micros, type CommandError, type EditorCommand, type Project } from '@next-nle/contracts';
import { projectDuration } from '../preview/composition';
import type { ApplyResult, BridgeEvent, BridgeStatus, EditorBridge, ExportPreset, Job, JobState } from './types';
import { NO_CAPABILITIES } from './types';

export type Invoke = (command: string, args: { input: Record<string, unknown> }) => Promise<unknown>;
export type Listen = (event: string, handler: (event: { payload: unknown }) => void) => Promise<() => void>;

export interface NativeProjectTarget {
  /** Existing directory on disk that confines every project/media/export path. */
  projectRoot: string;
  /** Project-relative project file to open; when absent a new project is created from `seed`. */
  locator?: string;
}

export interface TauriBridgeOptions {
  invoke?: Invoke;
  listen?: Listen;
  target?: NativeProjectTarget | null;
  /** Project used for `project_create` when no locator is given. */
  seed?: () => Project;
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

interface JobProgress {
  jobId: string;
  projectId: string;
  state: 'QUEUED' | 'RUNNING' | 'SUCCEEDED' | 'FAILED';
  phase: string;
  locator: string;
  completedFrames: number;
  totalFrames: number;
  renderProgress: number;
  error?: { code: string; message: string };
}

const CONTRACT_CODES = new Set(['TRANSACTION_CONFLICT', 'VALIDATION_FAILED', 'NOT_FOUND', 'UNSUPPORTED', 'INTERNAL']);
/** Export spans accepted by `start_exports` (exclusive of zero, at most 300 s). */
export const MAX_EXPORT_MICROS = 300_000_000;

function isNativeError(e: unknown): e is NativeError {
  return typeof e === 'object' && e !== null && typeof (e as NativeError).code === 'string' && typeof (e as NativeError).message === 'string';
}

/** Maps a native rejection onto the contract `CommandError`; non-contract codes keep their name in `data.nativeCode`. */
export function toCommandError(e: unknown): CommandError {
  if (!isNativeError(e)) return { code: 'INTERNAL', message: e instanceof Error ? e.message : String(e) };
  const data = e.data ?? {};
  if (e.code === 'REVISION_CONFLICT') {
    return { code: 'REVISION_CONFLICT', message: e.message, data: data as never, retryable: false };
  }
  if (CONTRACT_CODES.has(e.code)) {
    return { code: e.code as Exclude<CommandError['code'], 'REVISION_CONFLICT'>, message: e.message, data, retryable: e.retryable ?? false };
  }
  return { code: 'INTERNAL', message: e.message, data: { ...data, nativeCode: e.code }, retryable: e.retryable ?? false };
}

const JOB_STATE: Record<JobProgress['state'], JobState> = { QUEUED: 'queued', RUNNING: 'running', SUCCEEDED: 'done', FAILED: 'failed' };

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
    capabilities: { ...NO_CAPABILITIES, jobs: true },
    applied: 0,
  };
  private projectId: string | null = null;
  private applied = 0;
  private jobList: Job[] = [];
  /** Commands this bridge is applying; their revision events are answered by `apply` itself. */
  private inFlight = new Set<string>();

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

  status(): BridgeStatus {
    return this.current;
  }

  subscribe(listener: (e: BridgeEvent) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  /** Attach to the active native session, or create/open one from `target`. */
  async connect(): Promise<BridgeStatus> {
    this.setStatus({ state: 'connecting' });
    let snapshot: Snapshot;
    try {
      snapshot = await this.snapshot();
    } catch (e) {
      if (!isNativeError(e) || e.code !== 'NOT_FOUND') return this.fail(e);
      const target = this.options.target;
      if (!target) {
        this.setStatus({ state: 'offline', message: '原生后端没有打开的项目，且未提供 projectRoot' });
        return this.current;
      }
      try {
        if (target.locator) await this.call('project_open', { projectRoot: target.projectRoot, locator: target.locator });
        else {
          if (!this.options.seed) throw new Error('project_create requires a seed project');
          await this.call('project_create', { projectRoot: target.projectRoot, project: this.options.seed() });
        }
        snapshot = await this.snapshot();
      } catch (err) {
        return this.fail(err);
      }
    }
    const schema = snapshot.project.schemaVersion;
    const compatible = schema.split('.')[0] === CONTRACT_VERSION.split('.')[0];
    this.projectId = snapshot.projectId;
    await this.attachEvents();
    this.setStatus({
      state: compatible ? 'connected' : 'error',
      contractVersion: schema,
      serverVersion: 'tauri-native',
      revision: snapshot.revision,
      message: compatible ? null : `Contract mismatch: project ${schema}, UI ${CONTRACT_VERSION}`,
    });
    return this.current;
  }

  private fail(e: unknown): BridgeStatus {
    const err = toCommandError(e);
    this.setStatus({ state: 'offline', message: `${(err.data as { nativeCode?: string } | undefined)?.nativeCode ?? err.code}: ${err.message}` });
    return this.current;
  }

  private async attachEvents() {
    if (this.unlisten.length) return;
    this.unlisten.push(
      await this.listen('nle://revision', ({ payload }) => {
        const event = payload as RevisionEvent;
        if (event.projectId !== this.projectId || event.revision <= (this.current.revision ?? -1)) return;
        if (event.commandId && this.inFlight.has(event.commandId)) return;
        void this.getProject().then((project) => this.emit({ type: 'project', project }));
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

  private onJob(event: JobProgress) {
    if (event.projectId !== this.projectId || !this.jobList.some((j) => j.id === event.jobId)) return;
    this.patchJob(event.jobId, {
      state: JOB_STATE[event.state],
      progress: event.state === 'SUCCEEDED' ? 1 : Math.max(0, Math.min(1, event.renderProgress)),
      done: event.completedFrames,
      total: event.totalFrames,
      message: event.error ? `${event.error.code}: ${event.error.message}` : event.phase,
    });
  }

  /** Queues a reference export (FFV1 + PCM `.mkv`) of the whole programme on the matching canvas. */
  startExport(preset: ExportPreset): Job {
    const localId = `pending-${this.newId()}`;
    const job: Job = { id: localId, kind: 'export', label: preset.label, detail: `FFV1 · ${preset.width}×${preset.height}`, state: 'queued', progress: 0, done: 0, total: 0 };
    this.publishJobs([job, ...this.jobList]);
    void this.submitExport(localId, preset);
    return job;
  }

  private async submitExport(localId: string, preset: ExportPreset) {
    try {
      const snapshot = await this.snapshot();
      const project = snapshot.project;
      const duration = projectDuration(project);
      if (duration <= 0 || duration > MAX_EXPORT_MICROS) {
        throw { code: 'INVALID_EXPORT', message: `programme length ${(duration / 1e6).toFixed(1)} s is outside the 0–300 s export window` };
      }
      const canvas = project.canvases.find((c) => c.aspectRatio === preset.orientation);
      const locator = `next-nle-export-${preset.id}-r${snapshot.revision}-${this.newId().slice(0, 8)}.mkv`;
      const spec: Record<string, unknown> = { locator, startMicros: '0', endMicros: formatI64Micros(BigInt(duration)) };
      if (canvas) spec.canvasId = canvas.id;
      const receipt = await this.call<{ jobIds: string[] }>('start_exports', { expectedRevision: snapshot.revision, exports: [spec] });
      const jobId = receipt.jobIds[0];
      if (!jobId) throw { code: 'INTERNAL', message: 'start_exports returned no job id' };
      this.patchJob(localId, { id: jobId, detail: `FFV1 · ${preset.width}×${preset.height} · ${locator}` });
    } catch (e) {
      const err = toCommandError(e);
      this.patchJob(localId, { state: 'failed', message: `${(err.data as { nativeCode?: string } | undefined)?.nativeCode ?? err.code}: ${err.message}` });
    }
  }

  dispose() {
    for (const off of this.unlisten.splice(0)) off();
  }
}

/**
 * Where the native session should live: `?projectRoot=&locator=` (dev),
 * `window.__NLE_PROJECT__` (injected by the shell), or `VITE_NLE_PROJECT_ROOT`.
 */
export function nativeTarget(params: URLSearchParams, injected?: { projectRoot?: string; locator?: string }, envRoot?: string): NativeProjectTarget | null {
  const projectRoot = params.get('projectRoot') ?? injected?.projectRoot ?? envRoot ?? null;
  if (!projectRoot) return null;
  const locator = params.get('locator') ?? injected?.locator ?? undefined;
  return locator ? { projectRoot, locator } : { projectRoot };
}
