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
  checkProxyReceipt,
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
  type ProxyProgress,
  type ProxyReceipt,
  type ProxySourceContext,
  type RevisionEventReceipt,
} from './types';

/**
 * Native transport. `input` is the strict DTO; `expectedSessionId` is the
 * separate native envelope C approved for activation-scoped commands:
 * required by `media_proxy_prepare`, optional on `project_save` (a save that
 * names a known active session is checked natively, an absent envelope keeps
 * the legacy path). No other command may carry an envelope field.
 */
export type Invoke = (command: string, args: { input: Record<string, unknown>; expectedSessionId?: string }) => Promise<unknown>;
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
  reason?: string;
}

/** Width-limited MP4 proxy requested for sources WKWebView cannot decode. */
export const PROXY_MAX_WIDTH = 960;

/**
 * File identity one `project_open` / `project_create` established, together
 * with the project its own receipt described. A claim is bound to a snapshot
 * only when both name the same project, so a concurrent activation can never
 * carry a locator or a checksum across projects.
 */
interface FileClaim {
  file: ProjectFileInfo;
  projectId: string | null;
}

/** Capability each external-tool command belongs to (FFmpeg / ffprobe). */
const TOOL_CAPABILITY: Record<string, keyof BridgeStatus['capabilities']> = {
  media_probe: 'mediaImport',
  media_import_probe: 'mediaImport',
  media_proxy_prepare: 'proxyPrepare',
  start_exports: 'jobs',
  render_frame: 'renderFrame',
};
/** Short, visible reason shown while the session stays connected. */
const TOOL_MISSING = 'FFmpeg 缺失：相关媒体与导出能力已停用';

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
    lastRevision: null,
  };
  private projectId: string | null = null;
  private applied = 0;
  private jobList: Job[] = [];
  /** Commands this bridge is applying; their revision events are answered by `apply` itself. */
  private inFlight = new Set<string>();
  private file: ProjectFileInfo | null = null;
  /** Project identity the recorded file identity belongs to (a hash never crosses projects). */
  private fileProjectId: string | null = null;
  /** File identity established by open/create in this call, consumed by the matching `adopt`. */
  private pendingFile: FileClaim | null = null;
  /** Adopt calls started so far; only the newest one may publish this bridge's state. */
  private adoptSeq = 0;
  /** Open / create calls in flight; a save may not be submitted while one runs. */
  private activating = 0;
  /** `project_save` calls in flight; a project switch may not start while one runs. */
  private saving = 0;
  /** Set once the shell reported an external tool as missing; kept visible across adopts. */
  private toolIssue: string | null = null;
  /** Root of the session last observed through `get_snapshot`. */
  private sessionRoot: string | null = null;
  /** Activation-scoped session id from the approved `get_snapshot` opt-in. */
  private sessionId: string | null = null;

  constructor(private readonly options: TauriBridgeOptions = {}) {
    this.invoke = options.invoke ?? defaultInvoke;
    this.listen = options.listen ?? defaultListen;
    this.newId = options.newId ?? (() => crypto.randomUUID());
  }

  private async call<T>(command: string, input: Record<string, unknown>, expectedSessionId?: string): Promise<T> {
    try {
      return (await this.invoke(command, { input, ...(expectedSessionId ? { expectedSessionId } : {}) })) as T;
    } catch (e) {
      this.noteToolFailure(command, e);
      throw e;
    }
  }

  /** Records the file identity one activation established, with the project it belongs to. */
  private claim(file: ProjectFileInfo, projectId: string | null) {
    this.pendingFile = { file, projectId };
  }

  /**
   * A missing FFmpeg / ffprobe is a capability fact, not a transient failure:
   * the affected capability is turned off and the reason stays visible while
   * the session remains connected. No silent fallback is substituted.
   */
  private noteToolFailure(command: string, e: unknown) {
    if (nativeCode(e) !== 'TOOL_NOT_FOUND') return;
    const capability = TOOL_CAPABILITY[command];
    if (!capability) return;
    this.toolIssue = TOOL_MISSING;
    this.setStatus({ capabilities: { ...this.current.capabilities, [capability]: false }, message: TOOL_MISSING });
  }

  private emit(event: BridgeEvent) {
    for (const l of this.listeners) l(event);
  }

  private setStatus(patch: Partial<BridgeStatus>) {
    this.current = { ...this.current, ...patch, applied: this.applied };
    this.emit({ type: 'status', status: this.current });
  }

  private setFile(next: ProjectFileInfo | null, projectId: string | null = this.projectId) {
    this.file = next;
    this.fileProjectId = next ? projectId : null;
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
   * target is opened — but only while this bridge has not established a file
   * identity of its own. Without a target the bridge stays offline and says
   * why. The bridge never substitutes the mock.
   */
  async connect(): Promise<BridgeStatus> {
    this.setStatus({ state: 'connecting' });
    let snapshot: Snapshot;
    const target = this.options.target ?? null;
    try {
      snapshot = await this.snapshot();
    } catch (e) {
      if (nativeCode(e) !== 'NOT_FOUND') return this.fail(e);
      if (this.file || this.pendingFile) return this.fail(e);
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
    await this.adopt(snapshot);
    return this.current;
  }

  /**
   * Binds this bridge to the session in `snapshot`. Root, locator and content
   * hash always travel together: the injected startup target is only a hint for
   * a session this bridge has not identified yet, and a checksum is never
   * carried across a different root, locator or project.
   *
   * A claim from `project_open` / `project_create` is bound only to a snapshot
   * of the project its own receipt described. A concurrent activation may
   * already have replaced the session this snapshot was read from, so a
   * mismatch is fail-closed: the claim is left for the adopt that owns it and
   * no locator or checksum survives here.
   */
  private async adopt(snapshot: Snapshot) {
    const epoch = ++this.adoptSeq;
    const schema = snapshot.project.schemaVersion;
    const compatible = schema.split('.')[0] === CONTRACT_VERSION.split('.')[0];
    this.projectId = snapshot.projectId;
    this.sessionRoot = snapshot.projectRoot;
    const claim = this.pendingFile;
    // A claim is bound only to a snapshot of the project its own receipt described.
    const claimCoherent = !!claim && claim.projectId === snapshot.projectId && claim.file.projectRoot === snapshot.projectRoot;
    const fileCoherent = !!this.file && this.file.projectRoot === snapshot.projectRoot && this.fileProjectId === snapshot.projectId;
    if (claimCoherent) {
      // Established by this activation: keep locator, hash and saved revision exactly as recorded.
      this.pendingFile = null;
      if (claim!.file !== this.file) this.setFile(claim!.file, snapshot.projectId);
      else this.fileProjectId = snapshot.projectId;
    } else if (fileCoherent) {
      // Already identified for this session; a stale claim from another project is left for the adopt that owns it.
    } else if (!this.file && !claim) {
      const target = this.options.target;
      // The injected locator only names a file inside its own root.
      const startup = target && target.projectRoot === snapshot.projectRoot ? (target.locator ?? null) : null;
      // A startup-opened file is in sync with disk until the first edit.
      this.setFile({ projectRoot: snapshot.projectRoot, locator: startup, savedRevision: startup ? snapshot.revision : null, contentHash: null }, snapshot.projectId);
    } else {
      // Another root or project: no locator and no checksum may survive from the previous file.
      this.setFile({ projectRoot: snapshot.projectRoot, locator: null, savedRevision: null, contentHash: null }, snapshot.projectId);
    }
    await this.attachEvents();
    const sessionId = await this.readSessionId();
    // A newer adopt owns this bridge's published state; a stale one must not publish session or revision.
    if (epoch !== this.adoptSeq) return;
    this.sessionId = sessionId;
    this.setStatus({
      state: compatible ? 'connected' : 'error',
      contractVersion: schema,
      serverVersion: 'tauri-native',
      revision: snapshot.revision,
      message: this.toolIssue ?? (compatible ? null : `契约不兼容：工程 ${schema}，界面 ${CONTRACT_VERSION}`),
      capabilities: { ...this.current.capabilities, proxyPrepare: sessionId !== null },
    });
  }

  /**
   * Reads the activation-scoped session id through the approved
   * `get_snapshot({ includeSessionId: true })` opt-in. Proxy preparation is
   * only advertised when the transport actually returned one.
   */
  private async readSessionId(): Promise<string | null> {
    try {
      const raw = await this.call<Snapshot & { sessionId?: unknown }>('get_snapshot', { includeSessionId: true });
      return typeof raw?.sessionId === 'string' && raw.sessionId ? raw.sessionId : null;
    } catch {
      return null;
    }
  }

  /**
   * One atomic read of the live session: its id travels with the identity of
   * the session that answered. A context-free id is never usable, because a
   * concurrent activation may already have replaced the session this caller
   * identified — the new session's id would otherwise be paired with the old
   * locator and defeat the shell's envelope guard. `null` means the shell does
   * not expose the opt-in (legacy), not "some other session".
   */
  private async liveSession(): Promise<{ sessionId: string | null; projectId: string; projectRoot: string; revision: number } | null> {
    try {
      const raw = await this.call<Snapshot & { sessionId?: unknown }>('get_snapshot', { includeSessionId: true });
      if (!raw || typeof raw.projectId !== 'string' || typeof raw.projectRoot !== 'string' || !Number.isInteger(raw.revision)) return null;
      return { sessionId: typeof raw.sessionId === 'string' && raw.sessionId ? raw.sessionId : null, projectId: raw.projectId, projectRoot: raw.projectRoot, revision: raw.revision };
    } catch {
      return null;
    }
  }

  /** Live session identity for activation-scoped commands. */
  private async sessionContext(): Promise<{ sessionId: string; projectId: string; projectRoot: string }> {
    const raw = await this.call<Snapshot & { sessionId?: unknown }>('get_snapshot', { includeSessionId: true });
    const sessionId = typeof raw?.sessionId === 'string' && raw.sessionId ? raw.sessionId : null;
    if (!sessionId) throw { code: 'UNSUPPORTED', message: '原生会话未返回 sessionId（includeSessionId 不可用）', data: {} };
    this.sessionId = sessionId;
    return { sessionId, projectId: raw.projectId, projectRoot: raw.projectRoot };
  }

  /** Records the identity of an `nle://revision` event before any filtering. */
  private noteRevisionEvent(event: RevisionEvent) {
    if (!event || typeof event.projectId !== 'string' || !Number.isInteger(event.revision)) return;
    const receipt: RevisionEventReceipt = {
      projectId: event.projectId,
      revision: event.revision,
      commandId: typeof event.commandId === 'string' ? event.commandId : null,
      reason: typeof event.reason === 'string' ? event.reason : null,
      origin: typeof event.commandId === 'string' && this.inFlight.has(event.commandId) ? 'local' : 'external',
    };
    this.setStatus({ lastRevision: receipt });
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
        this.noteRevisionEvent(event);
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

  /**
   * Saves to `locator` (or the recorded file). When the activation-scoped
   * session id is known, `project_save` carries it in the optional native
   * `expectedSessionId` envelope so the shell refuses a save against a session
   * that is no longer active; without a known id the legacy call is unchanged.
   * The bridge keeps its own invariants either way: an implicit save only runs
   * while the recorded file identity provably belongs to the active session, a
   * save and a project switch exclude each other, and a receipt that arrives
   * after the session changed is never recorded as this file's identity.
   */
  async saveProject(locator?: string): Promise<ProjectFileInfo> {
    if (this.activating > 0) throw { code: 'SESSION_CONFLICT', message: '工程切换进行中，请等待完成后再保存', data: {} };
    const target = locator ?? this.file?.locator;
    if (!target) throw { code: 'VALIDATION_FAILED', message: '尚未指定工程文件路径', data: {} };
    const root = this.sessionRoot ?? this.file?.projectRoot ?? this.options.target?.projectRoot ?? '';
    if (!locator) {
      // An implicit save must never land in a different root than the file the user is looking at.
      if (this.file && this.sessionRoot && this.file.projectRoot !== this.sessionRoot) {
        throw { code: 'SESSION_CONFLICT', message: '当前原生会话目录已变化，请重新打开工程后再保存', data: { expectedProjectRoot: this.file.projectRoot, projectRoot: this.sessionRoot } };
      }
      // …nor write a file identity recorded for another project into this session.
      if (!this.file || this.fileProjectId !== this.projectId) {
        throw { code: 'SESSION_CONFLICT', message: '当前记录的工程文件不属于活动会话，拒绝保存以免覆盖其他工程', data: { fileProjectId: this.fileProjectId, projectId: this.projectId } };
      }
    }
    return this.persist(target, root, this.sessionId);
  }

  /**
   * Writes `locator` in the active session and records the receipt as this
   * file's identity. `sessionId` names the session this save is meant for; it
   * travels in the optional native envelope and is omitted when unknown.
   */
  private async persist(locator: string, root: string, sessionId: string | null = this.sessionId): Promise<ProjectFileInfo> {
    // A checksum may only travel with the exact (root, locator) it was read from or written to, inside this project.
    const known = !!this.file && this.file.locator === locator && this.file.projectRoot === root && this.fileProjectId === this.projectId;
    const revision = this.current.revision ?? 0;
    const identity = { projectId: this.projectId, root: this.sessionRoot };
    this.saving += 1;
    try {
      const receipt = await this.call<{ relativePath: string; contentHash: string; revision: number }>(
        'project_save',
        {
          locator,
          expectedRevision: revision,
          ...(known && this.file?.contentHash ? { expectedContentHash: this.file.contentHash } : {}),
        },
        sessionId ?? undefined,
      );
      if (this.projectId !== identity.projectId || this.sessionRoot !== identity.root) {
        throw { code: 'SESSION_CONFLICT', message: '保存期间工程会话已切换，回执未被记录', data: { expectedProjectId: identity.projectId, projectId: this.projectId } };
      }
      this.setFile({ projectRoot: root, locator: receipt.relativePath, savedRevision: receipt.revision, contentHash: receipt.contentHash });
      return this.file!;
    } catch (e) {
      return rethrow(e);
    } finally {
      this.saving -= 1;
    }
  }

  /** A project switch may not start while a save is still in flight. */
  private assertNotSaving(verb: string) {
    if (this.saving > 0) throw { code: 'SESSION_CONFLICT', message: `${verb}前请等待正在进行的保存完成`, data: {} };
  }

  async openProject(target: Required<ProjectTarget>): Promise<Project> {
    this.assertNotSaving('打开');
    this.activating += 1;
    try {
      const receipt = await this.call<{ projectId?: string; project: Project; revision: number; projectRoot: string; saved: { locator: string; contentHash: string } | null }>('project_open', {
        projectRoot: target.projectRoot,
        locator: target.locator,
      });
      this.jobList = [];
      this.emit({ type: 'jobs', jobs: [] });
      const file: ProjectFileInfo = {
        projectRoot: receipt.projectRoot ?? target.projectRoot,
        locator: receipt.saved?.locator ?? target.locator,
        savedRevision: receipt.revision,
        contentHash: receipt.saved?.contentHash ?? null,
      };
      // The identity the receipt itself describes — never the session a later snapshot happens to show.
      const projectId = receipt.projectId ?? receipt.project?.id ?? null;
      // While attached, verify against a fresh snapshot: a concurrent activation may already have
      // replaced the session, and a stale receipt is never recorded. Before the first connect the
      // claim is verified by that connect's own snapshot instead.
      const snapshot = this.unlisten.length ? await this.snapshot() : null;
      if (!snapshot || (projectId !== null && snapshot.projectId === projectId)) {
        this.setFile(file, projectId);
        this.claim(file, projectId);
        this.sessionRoot = file.projectRoot;
      }
      if (snapshot) await this.adopt(snapshot);
      return receipt.project;
    } catch (e) {
      return rethrow(e);
    } finally {
      this.activating -= 1;
    }
  }

  /** Creates a session from `project`, then persists it to `target.locator`. */
  async createProject(target: Required<ProjectTarget>, project: Project): Promise<Project> {
    this.assertNotSaving('新建');
    this.activating += 1;
    try {
      const receipt = await this.call<{ projectId?: string; project?: Project }>('project_create', { projectRoot: target.projectRoot, project });
      const snapshot = await this.snapshot();
      const projectId = receipt?.projectId ?? snapshot.projectId;
      // Never persist a project into a session that no longer holds it.
      if (projectId !== snapshot.projectId) {
        throw { code: 'SESSION_CONFLICT', message: '新建工程期间会话已被替换，未写入任何文件', data: { expectedProjectId: projectId, projectId: snapshot.projectId } };
      }
      const file: ProjectFileInfo = { projectRoot: snapshot.projectRoot, locator: null, savedRevision: null, contentHash: null };
      this.setFile(file, snapshot.projectId);
      this.claim(file, snapshot.projectId);
      await this.adopt(snapshot);
      // The initial save must name the activation this create just produced, and that id may
      // only come from a read that also proves the session is still that activation: a fresh
      // context-free id could belong to a session that replaced B in the meantime, and pairing
      // it with B's locator would defeat the shell's envelope guard.
      const live = await this.liveSession();
      if (!live || live.projectId !== snapshot.projectId || live.projectRoot !== snapshot.projectRoot || live.revision !== snapshot.revision) {
        throw {
          code: 'SESSION_CONFLICT',
          message: '新建工程期间会话已被替换，未写入任何文件',
          data: { expectedProjectId: snapshot.projectId, expectedProjectRoot: snapshot.projectRoot, expectedRevision: snapshot.revision, projectId: live?.projectId ?? null, projectRoot: live?.projectRoot ?? null, revision: live?.revision ?? null },
        };
      }
      if (live.sessionId) this.sessionId = live.sessionId;
      await this.persist(target.locator, snapshot.projectRoot, live.sessionId);
      return snapshot.project;
    } catch (e) {
      return rethrow(e);
    } finally {
      this.activating -= 1;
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

  /**
   * Prepares a width-limited MP4 proxy through the approved native command
   * `media_proxy_prepare` (`expectedSessionId` envelope + strict `input`). The
   * proxy is a derived compatibility artifact: no project command is applied,
   * no asset identity is rewritten, and the task only becomes ready on a valid
   * four-field receipt. A different file/session source context is refused.
   */
  async prepareProxy(locator: string, onProgress: (p: ProxyProgress) => void, source: ProxySourceContext = {}): Promise<ProxyReceipt> {
    if (!this.current.capabilities.proxyPrepare) throw { code: 'UNSUPPORTED', message: '原生壳层未开放代理构建（media_proxy_prepare 不可用）', data: {} };
    onProgress({ phase: 'transcoding', progress: 0 });
    let context: { sessionId: string; projectId: string; projectRoot: string };
    try {
      context = await this.sessionContext();
    } catch (e) {
      this.unsupported(e, 'proxyPrepare');
      return rethrow(e);
    }
    const conflict = (message: string, data: Record<string, unknown>) => ({ code: 'SESSION_CONFLICT', message, data });
    if (this.projectId && context.projectId !== this.projectId) throw conflict('代理请求的工程与当前原生会话不一致', { expectedProjectId: this.projectId, projectId: context.projectId });
    if (source.projectId && source.projectId !== context.projectId) throw conflict('代理来源工程与当前原生会话不一致', { expectedProjectId: source.projectId, projectId: context.projectId });
    if (source.projectRoot && source.projectRoot !== context.projectRoot) throw conflict('代理来源工程目录与当前原生会话不一致', { expectedProjectRoot: source.projectRoot, projectRoot: context.projectRoot });
    if (this.sessionRoot && context.projectRoot !== this.sessionRoot) throw conflict('当前会话目录已变化', { expectedProjectRoot: this.sessionRoot, projectRoot: context.projectRoot });
    onProgress({ phase: 'proxying', progress: 0.5 });
    let raw: unknown;
    try {
      raw = await this.invoke('media_proxy_prepare', { expectedSessionId: context.sessionId, input: { locator, maxWidth: PROXY_MAX_WIDTH } });
    } catch (e) {
      this.unsupported(e, 'proxyPrepare');
      this.noteToolFailure('media_proxy_prepare', e);
      return rethrow(e);
    }
    const checked = checkProxyReceipt(raw, locator);
    if (!checked.ok) throw { code: 'PROXY_RECEIPT_INVALID', message: checked.reason, data: { locator } };
    return checked.receipt;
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
