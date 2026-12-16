/**
 * The UI ↔ backend seam. The workbench depends only on this interface, typed by
 * @next-nle/contracts, so the in-process mock and Agent A's native Tauri
 * commands are interchangeable. Every project mutation still goes through
 * `apply(EditorCommand)`; the optional methods below are read-only media/render
 * services or native project-file operations.
 */
import type { CommandError, EditorCommand, Project } from '@next-nle/contracts';
import type { PerceptionClient } from '../perception/native-perception';
import type { RenderPin } from './native-render';

export type BridgeKind = 'mock' | 'tauri';
export type ConnectionState = 'connecting' | 'connected' | 'syncing' | 'offline' | 'error';

export interface BridgeCapabilities {
  /** Project-relative probe + atomic asset append (`media_probe` / `media_import_probe`). */
  mediaImport: boolean;
  /** Proxy/transcode preparation. Native exposes it only over RPC today, so the desktop reports it as unavailable. */
  proxyPrepare: boolean;
  /** Export jobs with progress events. */
  jobs: boolean;
  /** Backend single-frame render through the shared preview/frame/export pipeline (`render_frame`). */
  renderFrame: boolean;
  /** Motion-window capture with contact sheets (`capture_motion_window`). */
  motionCapture: boolean;
  /** Schema-validated quality audit (`quality_audit`). */
  qualityAudit: boolean;
  /** Open / create / save project files under a native project root. */
  projectFiles: boolean;
}

export interface BridgeStatus {
  kind: BridgeKind;
  state: ConnectionState;
  contractVersion: string | null;
  serverVersion: string | null;
  revision: number | null;
  message: string | null;
  capabilities: BridgeCapabilities;
  /** Count of commands applied through this bridge in the session. */
  applied: number;
  /** Identity of the last `nle://revision` event received (no token, no command input). */
  lastRevision?: RevisionEventReceipt | null;
}

/**
 * Read-only receipt of one `nle://revision` event: the identity the backend
 * actually emitted. It carries no snapshot token and no command input, and it
 * is recorded before the bridge filters stale or already-answered events.
 */
export interface RevisionEventReceipt {
  projectId: string;
  revision: number;
  commandId: string | null;
  reason: string | null;
  event: unknown;
  /** `local` when the event answers a command this bridge is applying; otherwise another writer. */
  origin: 'local' | 'external';
}

export type ApplyResult = { ok: true; revision: number; project: Project } | { ok: false; error: CommandError };

/**
 * Structural `motion.webscene.render` receipt (contracts rpc-mcp
 * `WebSceneRenderResult`): the opaque admission id, the rendered locator and
 * the exact MgKey the cache ingest must forward. The bridge never fabricates
 * one: only the native v1.3 surface issues it.
 */
export interface WebSceneRenderResult {
  clipId: string;
  canvasId: string;
  revision: number;
  admissionId: string;
  locator: string;
  sourceHash: string;
  key: Record<string, unknown>;
  contextHash?: string;
  overridesHash?: string;
  frameCount?: number;
  frameHashes?: string[];
  scene?: { path: string; sha256: string };
  admission?: Record<string, unknown>;
}

/** `motion_webscene_render` input: one clip on one canvas at one revision. */
export interface MotionWebsceneRenderInput {
  clipId: string;
  canvasId: string;
  expectedRevision: number;
  variantId?: string;
}

/** `media_cache_ingest_v13` input: the additive v1.3 ingest lane (carries `admissionId`). */
export interface MediaCacheIngestV13Input {
  clipId: string;
  key: Record<string, unknown>;
  locator: string;
  expectedRevision: number;
  variantId?: string;
  video?: boolean;
  admissionId?: string;
}

/** `motion_composite_compile` input: one deterministic composite recipe. */
export interface MotionCompositeCompileInput {
  commandId: string;
  expectedRevision: number;
  recipe: Record<string, unknown>;
}

export type AssetKind = 'footage' | 'audio' | 'image';

export interface MediaProbeReceipt {
  relativePath: string;
  contentHash: string;
  probe: NonNullable<Project['assets'][number]['probe']>;
  /** `ffprobe`, or `ffmpeg-diagnostic-degraded` when only ffmpeg diagnostics were available. */
  probeBackend: string;
}

export interface AssetImportRequest {
  locator: string;
  assetId: string;
  kind: AssetKind;
  commandId: string;
  expectedRevision: number;
}

export interface AssetImportReceipt {
  asset: Project['assets'][number];
  probeBackend: string;
  revision: number;
  project: Project;
}

export interface ProxyProgress {
  phase: 'transcoding' | 'proxying';
  progress: number;
}

/** `media_proxy_prepare` receipt: the derived artifact the backend actually wrote. */
export interface ProxyReceipt {
  /** Project-relative POSIX path of the generated artifact (never the source itself). */
  relativePath: string;
  contentHash: string;
  encoder: string;
  fallbacks: unknown[];
}

/** Session / file context a proxy request must still match when it is prepared. */
export interface ProxySourceContext {
  sessionId?: string | null;
  projectId?: string;
  projectRoot?: string;
  expectedSourceHash?: string;
}

export interface FrameReceipt {
  revision: number;
  timeMicros: string;
  width: number;
  height: number;
  rgbaHash: string;
  /** Straight RGBA8, row-major. */
  rgbaBase64: string;
  pipeline: string;
}

export type JobKind = 'transcode' | 'export';
export type JobState = 'queued' | 'running' | 'done' | 'failed' | 'canceled';

export interface Job {
  id: string;
  kind: JobKind;
  label: string;
  detail: string;
  state: JobState;
  progress: number;
  /** Frames processed / total (for export) or bytes for transcode. */
  done: number;
  total: number;
  /** Backend phase (`queued`, `render`, `mixAudio`, `encode`, …) or a short status line. */
  message?: string;
  /** Structured failure exactly as reported by the backend. */
  error?: { code: string; message: string };
  /** Export output receipt (project-relative path and content hash). */
  result?: { relativePath?: string; contentHash?: string; frameCount?: number };
  /** False when the backend cannot cancel this job. */
  cancelable?: boolean;
}

export type ExportProfile = 'ffv1' | 'h264' | 'hevc';

export interface ExportOptions {
  profile?: ExportProfile;
  program?: { pin: RenderPin; durationMicros: number };
}

export interface ExportPreset {
  id: string;
  label: string;
  orientation: '16:9' | '9:16' | '1:1';
  codec: string;
  width: number;
  height: number;
}

/** Native project file identity (absent for the in-process mock). */
export interface ProjectFileInfo {
  projectRoot: string;
  locator: string | null;
  /** Revision and content hash last written to / read from `locator`. */
  savedRevision: number | null;
  contentHash: string | null;
}

export interface ProjectTarget {
  /** Existing native directory confining every project/media/export path. */
  projectRoot: string;
  /** Project-relative project file. */
  locator?: string;
}

export type BridgeEvent =
  | { type: 'status'; status: BridgeStatus }
  /** `origin: 'external'` marks a revision committed by another writer (agent, CLI, second window). */
  | { type: 'project'; project: Project; origin?: 'local' | 'external' }
  | { type: 'jobs'; jobs: Job[] }
  | { type: 'file'; file: ProjectFileInfo | null };

export interface EditorBridge {
  readonly kind: BridgeKind;
  connect(): Promise<BridgeStatus>;
  status(): BridgeStatus;
  subscribe(listener: (event: BridgeEvent) => void): () => void;
  getProject(): Promise<Project>;
  /** The only mutation entry point. */
  apply(command: EditorCommand): Promise<ApplyResult>;
  /**
   * The v1.3 mutation lane (`dispatch_v13`, explicit `1.3.0` surface). Same
   * `EditorCommand` shape and `ApplyResult` as `apply`, but v1.3 bodies and
   * documents with v1.3 MgClip members are only reachable here.
   */
  dispatchV13?(command: EditorCommand): Promise<ApplyResult>;
  /** `motion.webscene.render` — admitted Web Scene frames + one-time admission id. */
  motionWebsceneRender?(input: MotionWebsceneRenderInput): Promise<WebSceneRenderResult>;
  /** `media_cache_ingest_v13` — binds an admitted Web Scene render (requires `admissionId`). */
  mediaCacheIngestV13?(input: MediaCacheIngestV13Input): Promise<unknown>;
  /** `motion.composite.compile` — compiles a v1.3 recipe into one atomic EditorCommand (never applies it). */
  motionCompositeCompile?(input: MotionCompositeCompileInput): Promise<EditorCommand>;

  probeMedia?(locator: string): Promise<MediaProbeReceipt>;
  importAsset?(request: AssetImportRequest): Promise<AssetImportReceipt>;
  /**
   * Prepares a derived proxy for `locator`. `source` names the session/file
   * context the source was imported into; a context that no longer matches the
   * active session is an error, never a silent re-target.
   */
  prepareProxy?(locator: string, onProgress: (p: ProxyProgress) => void, source?: ProxySourceContext): Promise<ProxyReceipt>;
  renderFrame?(timeMicros: string, options?: { canvasId?: string; variantId?: string }): Promise<FrameReceipt>;

  jobs?(): Job[];
  startExport?(preset: ExportPreset, options?: ExportOptions): Job;
  cancelJob?(id: string): void;
  /** Re-query active jobs when progress events may have been missed. */
  refreshJobs?(): Promise<void>;
  /** Advance simulated work by n display frames (mock only; real jobs report progress). */
  tick?(frames: number): void;

  /** Opaque identity of the native activation currently observed by the bridge. */
  sessionIdentity?(): string | null;
  /**
   * Narrow, read-only M3 perception surface (v1.2). Absent when the backend has
   * no perception lane; the client itself reports an explicit `UNSUPPORTED`
   * when the shell does not register a command. There is no local fallback.
   */
  perception?(): PerceptionClient;
  fileInfo?(): ProjectFileInfo | null;
  saveProject?(locator?: string): Promise<ProjectFileInfo>;
  openProject?(target: Required<ProjectTarget>): Promise<Project>;
  createProject?(target: Required<ProjectTarget>, project: Project): Promise<Project>;
}

export const NO_CAPABILITIES: BridgeCapabilities = {
  mediaImport: false,
  proxyPrepare: false,
  jobs: false,
  renderFrame: false,
  motionCapture: false,
  qualityAudit: false,
  projectFiles: false,
};

/** Project-relative POSIX locator, same rule as the contract's `relativePath`. */
export const SAFE_LOCATOR = /^(?!\/)(?!.*[A-Za-z]:)(?!.*\\)(?!.*(?:^|\/)\.\.(?:\/|$))(?!.*\/\/)(?!.*[\u0000-\u001f]).+$/;

export const SHA256_HASH = /^sha256:[a-f0-9]{64}$/;

/**
 * Validates a `media_proxy_prepare` receipt. A proxy is a derived artifact: it
 * has to be a project-relative POSIX path inside the project, it may never be
 * the source file itself, and the four receipt fields have to be present. An
 * invalid receipt is an error — the caller must not report the task as ready.
 */
export function checkProxyReceipt(raw: unknown, source: string): { ok: true; receipt: ProxyReceipt } | { ok: false; reason: string } {
  if (!raw || typeof raw !== 'object') return { ok: false, reason: '代理回执不是对象' };
  const r = raw as Record<string, unknown>;
  if (typeof r.relativePath !== 'string' || !SAFE_LOCATOR.test(r.relativePath)) return { ok: false, reason: `代理回执 relativePath 不是工程内相对路径：${String(r.relativePath)}` };
  if (r.relativePath === source) return { ok: false, reason: '代理回执指向源文件本身，源素材身份不得被改写' };
  if (typeof r.contentHash !== 'string' || !SHA256_HASH.test(r.contentHash)) return { ok: false, reason: '代理回执 contentHash 不是 sha256' };
  if (typeof r.encoder !== 'string' || !r.encoder) return { ok: false, reason: '代理回执缺少 encoder' };
  if (!Array.isArray(r.fallbacks)) return { ok: false, reason: '代理回执缺少 fallbacks' };
  return { ok: true, receipt: { relativePath: r.relativePath, contentHash: r.contentHash, encoder: r.encoder, fallbacks: r.fallbacks } };
}
