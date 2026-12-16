/**
 * Native Tauri bridge over Agent A's registered commands (docs/SYNC.md
 * SYNC-20261208-A02 and the M2 capture/audit additions). Every call is
 * `invoke(name, { input: DTO })` with camelCase DTOs and no unknown properties;
 * failures reject with `{code, message, data, retryable}` (or a bare string for
 * Tauri protocol errors). State changes arrive as `nle://revision` and
 * `nle://job-progress` events. The UI still mutates only via EditorCommand.
 */
import { CONTRACT_VERSION, formatI64Micros, type CommandError, type EditorCommand, type Project } from '@next-nle/contracts';
import { createPerceptionClient, type PerceptionClient } from '../perception/native-perception';
import { clearProgramFrame } from './native-render';
import {
  checkProxyReceipt,
  checkTemplateBakeReceipt,
  checkWebSceneReceipt,
  NO_CAPABILITIES,
  type ApplyResult,
  type AssetImportReceipt,
  type AssetImportRequest,
  type BridgeEvent,
  type BridgeStatus,
  type EditorBridge,
  type ExportOptions,
  type ExportPreset,
  type ExportProfile,
  type FrameReceipt,
  type Job,
  type JobState,
  type MediaCacheIngestV13Input,
  type MediaProbeReceipt,
  type MotionCompositeCompileInput,
  type MotionTemplateBakeInput,
  type MotionWebsceneRenderInput,
  type ProjectFileInfo,
  type ProjectTarget,
  type ProxyProgress,
  type ProxyReceipt,
  type ProxySourceContext,
  type RevisionEventReceipt,
  type TemplateBakeReceipt,
  type WebSceneRenderReceipt,
} from './types';

type InvokeEnvelope = {
  includeSessionId?: boolean;
  expectedSessionId?: string;
  expectedSourceHash?: string;
  snapshotToken?: string;
  /** v1.2 surface selector; only the M3 perception commands use it. */
  contractVersion?: string;
};

/** Native transport with a strict input DTO and command-specific envelope fields. */
export type Invoke = (command: string, args: InvokeEnvelope & { input: Record<string, unknown> }) => Promise<unknown>;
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
  sessionId?: string;
}

interface Activation extends Snapshot {
  saved: { locator: string; contentHash: string } | null;
}

function sessionIdOf(snapshot: Snapshot): string | null {
  return typeof snapshot.sessionId === 'string' && snapshot.sessionId ? snapshot.sessionId : null;
}

interface RevisionEvent {
  projectId: string;
  revision: number;
  commandId: string | null;
  reason?: string;
  event?: unknown;
}

/** Width-limited MP4 proxy requested for sources WKWebView cannot decode. */
export const PROXY_MAX_WIDTH = 960;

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

/** v1.2 command bodies (including nested transactions) use the explicit 1.2.0 native lane. */
function requiresV12Command(body: EditorCommand['body']): boolean {
  switch (body.type) {
    case 'perception.runs.record':
    case 'anchors.propose':
    case 'anchors.review':
    case 'anchors.override':
    case 'cue.accept_suggestion':
    case 'variants.rebase':
      return true;
    case 'transaction.apply':
      return Array.isArray(body.commands) && body.commands.some(requiresV12Command);
    default:
      return false;
  }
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
  private attaching: Promise<void> | null = null;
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

  private async call<T>(command: string, input: Record<string, unknown>, envelope: InvokeEnvelope = {}): Promise<T> {
    try {
      return (await this.invoke(command, { input, ...envelope })) as T;
    } catch (e) {
      this.noteToolFailure(command, e);
      throw e;
    }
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

  private setFile(next: ProjectFileInfo) {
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

  sessionIdentity(): string | null {
    return this.sessionId;
  }

  /**
   * The narrow, read-only M3 perception surface. It only ever sends the four
   * documented v1.2 commands with a session-confined, versioned envelope; every
   * mutation still travels as an `EditorCommand` through `apply`.
   */
  perception(): PerceptionClient {
    return createPerceptionClient({ invoke: this.invoke, sessionId: () => this.sessionId, projectId: () => this.projectId ?? '' });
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
    const target = this.options.target ?? null;
    try {
      await this.attachEvents();
      const observedSessionId = this.sessionId;
      const snapshot = await this.snapshot(true);
      if (this.sessionId !== observedSessionId && this.sessionId !== sessionIdOf(snapshot)) return this.current;
      const locator = !this.file && target?.projectRoot === snapshot.projectRoot ? target.locator ?? null : null;
      this.adopt(snapshot, locator ? { projectRoot: snapshot.projectRoot, locator, savedRevision: snapshot.revision, contentHash: null } : undefined);
    } catch (e) {
      if (nativeCode(e) !== 'NOT_FOUND' || this.file) return this.fail(e);
      if (!target?.locator) {
        this.setStatus({ state: 'offline', message: target ? '原生工程目录已注入，但未指定工程文件' : '原生壳层没有注入工程（window.__NLE_PROJECT__）' });
        return this.current;
      }
      try {
        await this.openProject({ projectRoot: target.projectRoot, locator: target.locator });
      } catch (err) {
        return this.fail(err);
      }
    }
    return this.current;
  }

  private adopt(snapshot: Snapshot, file?: ProjectFileInfo) {
    const schema = snapshot.project.schemaVersion;
    const compatible = schema.split('.')[0] === CONTRACT_VERSION.split('.')[0];
    const sessionId = sessionIdOf(snapshot);
    const sameActivation = this.sessionId === sessionId && this.projectId === snapshot.projectId && this.sessionRoot === snapshot.projectRoot;
    this.projectId = snapshot.projectId;
    this.sessionRoot = snapshot.projectRoot;
    this.sessionId = sessionId;
    if (file || !sameActivation || !this.file) {
      this.setFile(file ?? { projectRoot: snapshot.projectRoot, locator: null, savedRevision: null, contentHash: null });
    }
    if (!sameActivation) {
      clearProgramFrame();
      if (this.jobList.length) this.publishJobs([]);
    }
    this.setStatus({
      state: compatible ? 'connected' : 'error',
      contractVersion: schema,
      serverVersion: 'tauri-native',
      revision: snapshot.revision,
      message: this.toolIssue ?? (compatible ? null : `契约不兼容：工程 ${schema}，界面 ${CONTRACT_VERSION}`),
      capabilities: { ...this.current.capabilities, proxyPrepare: sessionId !== null },
    });
  }

  private async adoptActivation(receipt: Activation, file?: ProjectFileInfo): Promise<Project> {
    const observedSessionId = this.sessionId;
    const snapshot = await this.snapshot(true);
    if (this.sessionId !== observedSessionId && this.sessionId !== snapshot.sessionId) {
      throw { code: 'SESSION_CONFLICT', message: '工程切换回执已被更新的会话取代', data: {} };
    }
    if (!sessionIdOf(receipt) || receipt.sessionId !== snapshot.sessionId || receipt.projectId !== snapshot.projectId || receipt.projectRoot !== snapshot.projectRoot) {
      this.adopt(snapshot);
      throw { code: 'SESSION_CONFLICT', message: '工程切换回执与活动会话不一致', data: {} };
    }
    this.adopt(snapshot, file);
    return snapshot.project;
  }

  /** Records the identity of an `nle://revision` event before any filtering. */
  private noteRevisionEvent(event: RevisionEvent) {
    if (!event || typeof event.projectId !== 'string' || !Number.isInteger(event.revision)) return;
    const receipt: RevisionEventReceipt = {
      projectId: event.projectId,
      revision: event.revision,
      commandId: typeof event.commandId === 'string' ? event.commandId : null,
      reason: typeof event.reason === 'string' ? event.reason : null,
      event: event.event ?? null,
      origin: typeof event.commandId === 'string' && this.inFlight.has(event.commandId) ? 'local' : 'external',
    };
    this.setStatus({ lastRevision: receipt });
  }

  private fail(e: unknown): BridgeStatus {
    const err = toCommandError(e);
    this.setStatus({ state: 'offline', message: `${nativeCode(e)}: ${err.message}` });
    return this.current;
  }

  private attachEvents(): Promise<void> {
    this.attaching ??= this.listenToEvents().finally(() => (this.attaching = null));
    return this.attaching;
  }

  private async listenToEvents() {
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

  private snapshot(includeSessionId = false): Promise<Snapshot> {
    return this.call<Snapshot>('get_snapshot', includeSessionId ? { includeSessionId } : {});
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
      if (body.type === 'perception.runs.record') {
        // The v1.2 admitted-run lane is the only surface that accepts this body:
        // it is session-confined, explicitly versioned, and answers with the
        // authoritative snapshot itself, so no second read is issued here.
        if (!this.sessionId) throw { code: 'SESSION_CONFLICT', message: '没有活动的原生会话，无法记录感知运行', data: {} };
        const snapshot = await this.call<Snapshot>('perception_runs_record', { command }, { expectedSessionId: this.sessionId, contractVersion: '1.2.0' });
        this.applied += 1;
        this.setStatus({ state: 'connected', revision: snapshot.revision });
        return { ok: true, revision: snapshot.revision, project: snapshot.project };
      }
      if (body.type === 'history.undo' || body.type === 'history.redo') {
        await this.call(body.type === 'history.undo' ? 'undo' : 'redo', { commandId: command.commandId, expectedRevision: command.expectedRevision });
      } else if (requiresV12Command(body)) {
        // v1.2 bodies are refused on the legacy 1.1 surface; route them through the
        // session-confined, explicitly versioned `core.command.apply` wrapper.
        if (!this.sessionId) throw { code: 'SESSION_CONFLICT', message: '没有活动的原生会话，无法提交 v1.2 命令', data: {} };
        await this.call('dispatch_v12', { command }, { expectedSessionId: this.sessionId, contractVersion: '1.2.0' });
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

  // ── v1.3 surface ───────────────────────────────────────────────────────────

  /**
   * `dispatch_v13` — the session-confined v1.3 mutation lane. Same command and
   * `ApplyResult` semantics as `apply`, but v1.3 bodies (`webScene`, `overrides`,
   * `evidenceDomain`, …) are only reachable through this explicit `1.3.0`
   * surface; the legacy `dispatch` / `dispatch_v12` lanes stay frozen.
   */
  async dispatchV13(command: EditorCommand): Promise<ApplyResult> {
    this.setStatus({ state: 'syncing' });
    this.inFlight.add(command.commandId);
    try {
      if (!this.sessionId) throw { code: 'SESSION_CONFLICT', message: '没有活动的原生会话，无法提交 v1.3 命令', data: {} };
      await this.call('dispatch_v13', { command }, { expectedSessionId: this.sessionId, contractVersion: '1.3.0' });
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

  /**
   * `motion_webscene_render` — renders one Web Scene clip under the offline
   * sandbox. The answer is the bridge's admission receipt (opaque `admissionId`,
   * locator, MgKey and the full `pass` admission block); `checkWebSceneReceipt`
   * rejects every incomplete or self-contradictory answer as
   * `VALIDATION_FAILED`, never as a claimed success.
   */
  async motionWebsceneRender(input: MotionWebsceneRenderInput): Promise<WebSceneRenderReceipt> {
    const sessionId = this.sessionId;
    if (!sessionId) throw { code: 'SESSION_CONFLICT', message: '没有活动的原生会话，无法渲染 Web Scene', data: {} };
    try {
      const raw = await this.call<unknown>('motion_webscene_render', { ...input }, { expectedSessionId: sessionId });
      const checked = checkWebSceneReceipt(raw);
      if (!checked.ok) {
        throw { code: 'VALIDATION_FAILED', message: `motion_webscene_render 回执不完整：${checked.reason}`, data: { reason: checked.reason } };
      }
      return checked.receipt;
    } catch (e) {
      return rethrow(e);
    }
  }

  /** `media_cache_ingest_v13` — the additive v1.3 ingest lane (carries `admissionId`). */
  async mediaCacheIngestV13(input: MediaCacheIngestV13Input): Promise<unknown> {
    const sessionId = this.sessionId;
    if (!sessionId) throw { code: 'SESSION_CONFLICT', message: '没有活动的原生会话，无法执行 v1.3 ingest', data: {} };
    try {
      return await this.call<unknown>('media_cache_ingest_v13', { ...input }, { expectedSessionId: sessionId });
    } catch (e) {
      return rethrow(e);
    }
  }

  /**
   * `motion_template_bake` — rasterizes the supplied template SVG frames offline
   * into a transparent RGBA provider and binds it to the native session. The
   * strict envelope is `{ input, expectedSessionId }`; binding a cache receipt
   * is not a project mutation (no revision event). The answer must be a complete
   * `MgCache` receipt whose frame budget matches the frames we sent, otherwise
   * the bridge rejects it as `VALIDATION_FAILED` instead of claiming a bake.
   */
  async motionTemplateBake(input: MotionTemplateBakeInput): Promise<TemplateBakeReceipt> {
    const sessionId = this.sessionId;
    if (!sessionId) throw { code: 'SESSION_CONFLICT', message: '没有活动的原生会话，无法烘焙模板 MG', data: {} };
    try {
      const raw = await this.call<unknown>('motion_template_bake', { ...input }, { expectedSessionId: sessionId });
      const checked = checkTemplateBakeReceipt(raw, { frameCount: input.svgFrames.length });
      if (!checked.ok) {
        throw { code: 'VALIDATION_FAILED', message: `motion_template_bake 回执不完整：${checked.reason}`, data: { reason: checked.reason } };
      }
      return checked.receipt;
    } catch (e) {
      return rethrow(e);
    }
  }

  /**
   * `motion_composite_compile` — compiles one v1.3 recipe into a single atomic
   * `EditorCommand`. Compiling is read-only: the command is never applied here.
   */
  async motionCompositeCompile(input: MotionCompositeCompileInput): Promise<EditorCommand> {
    const sessionId = this.sessionId;
    if (!sessionId) throw { code: 'SESSION_CONFLICT', message: '没有活动的原生会话，无法编译编排', data: {} };
    try {
      const raw = await this.call<unknown>('motion_composite_compile', { ...input }, { expectedSessionId: sessionId });
      if (typeof raw !== 'object' || raw === null || Array.isArray(raw)) throw { code: 'VALIDATION_FAILED', message: 'motion_composite_compile 未返回对象', data: {} };
      const record = raw as Record<string, unknown>;
      const candidate = typeof record.command === 'object' && record.command !== null ? (record.command as Record<string, unknown>) : record;
      if (typeof candidate.commandId !== 'string' || typeof candidate.body !== 'object' || candidate.body === null) {
        throw { code: 'VALIDATION_FAILED', message: 'motion_composite_compile 未返回 EditorCommand', data: {} };
      }
      return candidate as unknown as EditorCommand;
    } catch (e) {
      return rethrow(e);
    }
  }

  // ── project files ──────────────────────────────────────────────────────────

  /**
   * The native save binds the locator and optional checksum to its activation.
   * A save and a project switch exclude each other in this renderer.
   */
  async saveProject(locator?: string): Promise<ProjectFileInfo> {
    if (this.activating > 0) throw { code: 'SESSION_CONFLICT', message: '工程切换进行中，请等待完成后再保存', data: {} };
    const target = locator ?? this.file?.locator;
    if (!target) throw { code: 'VALIDATION_FAILED', message: '尚未指定工程文件路径', data: {} };
    return this.persist(target, this.current.revision ?? 0, this.sessionId);
  }

  private async persist(locator: string, revision: number, owner: string | null): Promise<ProjectFileInfo> {
    const { sessionId, sessionRoot: root, projectId } = this;
    if (!owner || owner !== sessionId || !root) throw { code: 'SESSION_CONFLICT', message: '保存目标没有匹配的原生会话', data: {} };
    const contentHash = this.file?.locator === locator ? this.file.contentHash : null;
    this.saving += 1;
    try {
      const receipt = await this.call<{ relativePath: string; contentHash: string; revision: number }>(
        'project_save',
        {
          locator,
          expectedRevision: revision,
          ...(contentHash ? { expectedContentHash: contentHash } : {}),
        },
        { expectedSessionId: owner },
      );
      if (this.sessionId !== sessionId || this.sessionRoot !== root || this.projectId !== projectId) {
        throw { code: 'SESSION_CONFLICT', message: '保存期间工程会话已切换，回执未被记录', data: {} };
      }
      const file = { projectRoot: root, locator: receipt.relativePath, savedRevision: receipt.revision, contentHash: receipt.contentHash };
      this.setFile(file);
      return file;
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
      await this.attachEvents();
      const receipt = await this.call<Activation>('project_open', { projectRoot: target.projectRoot, locator: target.locator }, { includeSessionId: true });
      return await this.adoptActivation(receipt, {
        projectRoot: receipt.projectRoot,
        locator: receipt.saved?.locator ?? target.locator,
        savedRevision: receipt.revision,
        contentHash: receipt.saved?.contentHash ?? null,
      });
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
      await this.attachEvents();
      const receipt = await this.call<Activation>('project_create', { projectRoot: target.projectRoot, project }, { includeSessionId: true });
      const activated = await this.adoptActivation(receipt);
      await this.persist(target.locator, receipt.revision, sessionIdOf(receipt));
      return activated;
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
    const owner = this.sessionId;
    this.inFlight.add(request.commandId);
    try {
      const receipt = await this.call<{ asset: AssetImportReceipt['asset']; probeBackend: string }>('media_import_probe', {
        locator: request.locator,
        assetId: request.assetId,
        kind: request.kind,
        commandId: request.commandId,
        expectedRevision: request.expectedRevision,
      });
      const snapshot = await this.snapshot(true);
      if (this.sessionId !== owner || sessionIdOf(snapshot) !== owner) {
        throw { code: 'SESSION_CONFLICT', message: '导入期间原生会话已切换', data: {} };
      }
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
    const { sessionId, projectId, sessionRoot } = this;
    if ((source.sessionId !== undefined && source.sessionId !== sessionId)
      || (source.projectId !== undefined && source.projectId !== projectId)
      || (source.projectRoot !== undefined && source.projectRoot !== sessionRoot)) {
      throw { code: 'SESSION_CONFLICT', message: '代理来源与当前原生会话不一致', data: { projectId, projectRoot: sessionRoot } };
    }
    if (!sessionId || !this.current.capabilities.proxyPrepare) throw { code: 'UNSUPPORTED', message: '原生壳层未开放代理构建（media_proxy_prepare 不可用）', data: {} };
    onProgress({ phase: 'transcoding', progress: 0 });
    onProgress({ phase: 'proxying', progress: 0.5 });
    let raw: unknown;
    try {
      raw = await this.call('media_proxy_prepare', { locator, maxWidth: PROXY_MAX_WIDTH }, {
        expectedSessionId: sessionId,
        ...(source.expectedSourceHash === undefined ? {} : { expectedSourceHash: source.expectedSourceHash }),
      });
    } catch (e) {
      this.unsupported(e, 'proxyPrepare');
      return rethrow(e);
    }
    if (this.sessionId !== sessionId) throw { code: 'SESSION_CONFLICT', message: '代理构建期间原生会话已切换', data: {} };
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
  startExport(preset: ExportPreset, options: ExportOptions = {}): Job {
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
    if (!options.program) {
      job.state = 'failed';
      job.message = '当前 Program 帧尚未就绪';
      job.error = { code: 'PROGRAM_FRAME_UNAVAILABLE', message: job.message };
    }
    this.publishJobs([job, ...this.jobList]);
    if (options.program) void this.submitExport(localId, preset, profile, options.program);
    return job;
  }

  private async submitExport(localId: string, preset: ExportPreset, profile: ExportProfile, { pin, durationMicros }: NonNullable<ExportOptions['program']>) {
    try {
      const locator = `next-nle-export-${preset.id}-r${pin.revision}-${this.newId().slice(0, 8)}.${PROFILE_EXTENSION[profile]}`;
      const spec = {
        locator,
        startMicros: '0',
        endMicros: formatI64Micros(BigInt(durationMicros)),
        canvasId: pin.canvasId,
        ...(pin.variantId === null ? {} : { variantId: pin.variantId }),
        ...(profile === 'ffv1' ? {} : { profile }),
      };
      const receipt = await this.call<{ jobIds: string[]; revision: number; snapshotHash: string; snapshotToken: string }>(
        'start_exports', { expectedRevision: pin.revision, exports: [spec] }, { snapshotToken: pin.snapshotToken },
      );
      if (receipt.revision !== pin.revision || receipt.snapshotHash !== pin.snapshotHash || receipt.snapshotToken !== pin.snapshotToken) {
        throw { code: 'SNAPSHOT_MISMATCH', message: '导出回执与当前 Program 帧的快照不一致' };
      }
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
