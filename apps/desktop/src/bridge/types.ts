/**
 * The UI ↔ backend seam. The workbench depends only on this interface, typed by
 * @next-nle/contracts, so the in-process mock and Agent A's native Tauri
 * commands are interchangeable. Every project mutation still goes through
 * `apply(EditorCommand)`; the optional methods below are read-only media/render
 * services or native project-file operations.
 */
import type { CommandError, EditorCommand, Project, WebSceneRenderResult as ContractWebSceneRenderResult } from '@next-nle/contracts';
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
 * `motion.webscene.render` receipt, exactly as the contract schema defines it
 * (`contracts` rpc-mcp `WebSceneRenderResult`): every field the native v1.3
 * surface must return, including the full `admission` block. The bridge never
 * fabricates one — only the native v1.3 surface issues it — and
 * `checkWebSceneReceipt` is the single gate that lets one through.
 */
export type WebSceneRenderReceipt = ContractWebSceneRenderResult;

/**
 * The receipt type consumed by the UI seam (`CanvasPrepIo.render`). It is the
 * authoritative contract receipt verbatim: no optional v1.3 evidence members
 * remain, so a partial answer cannot typecheck its way into a ready state.
 */
export type WebSceneRenderResult = WebSceneRenderReceipt;

/** `motion_webscene_render` input: one clip on one canvas at one revision. */
export interface MotionWebsceneRenderInput {
  clipId: string;
  canvasId: string;
  expectedRevision: number;
  variantId?: string;
}

/** `motion_template_bake` input: one template MG clip, its canvas and every frame SVG. */
export interface MotionTemplateBakeInput {
  clipId: string;
  canvasId: string;
  expectedRevision: number;
  variantId?: string;
  /** One SVG document per clip frame, in frame order (`svgFrames.length === frameCount`). */
  svgFrames: string[];
}

/**
 * `MgCache` receipt as `motion_template_bake` and `media_cache_ingest_v13`
 * return it (`nle-media` `MgCache` serialized camelCase): the cache key, the
 * re-verified `MgKey` determinants, the frame budget and every baked frame
 * digest. Binding a cache receipt is not a project mutation.
 */
export interface TemplateBakeReceipt {
  key: string;
  determinants: { shotId: string; sourceHash?: string } & Record<string, unknown>;
  frameCount: number;
  relativePath: string;
  encodedRelativePath: string;
  encodedCodec: string;
  rawBytes: number;
  encodedBytes: number;
  frameHashes: string[];
  fallbacks: unknown[];
  codecValidation?: unknown;
}

/** What a cache receipt must prove before the UI may report a clip as bound. */
export interface TemplateBakeExpectation {
  shotId?: string;
  frameCount?: number;
  frameHashes?: readonly string[];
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
  motionWebsceneRender?(input: MotionWebsceneRenderInput): Promise<WebSceneRenderReceipt>;
  /** `media_cache_ingest_v13` — binds an admitted Web Scene render (requires `admissionId`). */
  mediaCacheIngestV13?(input: MediaCacheIngestV13Input): Promise<unknown>;
  /** `motion_template_bake` — rasterizes template SVG frames natively and binds the MG cache. */
  motionTemplateBake?(input: MotionTemplateBakeInput): Promise<TemplateBakeReceipt>;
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

// ── `motion.webscene.render` receipt gate (v1.3) ─────────────────────────────

/** Canonical i64 microseconds as the contract serializes them. */
const MICROS_TEXT = /^(0|[1-9][0-9]*)$/;
/** Admission samples per clip (contract: 1..6). */
const MIN_ADMISSION_SAMPLES = 1;
const MAX_ADMISSION_SAMPLES = 6;
/** Hard frame cap for one Web Scene clip / template bake (600 frames). */
const MAX_WEB_SCENE_FRAMES = 600;
/** Admission evidence arrays: every entry is a recorded violation, so a `pass`
 * admission must carry them empty. */
const ADMISSION_EMPTY_ARRAYS = ['forbiddenApis', 'blockedRequests', 'consoleErrors', 'fontErrors', 'textOverflows'] as const;

function isPlainRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === 'object' && v !== null && !Array.isArray(v);
}

function nonEmptyString(v: unknown): v is string {
  return typeof v === 'string' && v.length > 0;
}

function isSha256(v: unknown): v is string {
  return typeof v === 'string' && SHA256_HASH.test(v);
}

/** `{ path, sha256, contextHash, overridesHash }` — the MgKey `webScene` identity. */
function webSceneIdentityProblem(v: unknown, label: string): string | null {
  if (!isPlainRecord(v)) return `${label} 必须是对象`;
  if (!nonEmptyString(v.path)) return `${label}.path 缺失`;
  for (const field of ['sha256', 'contextHash', 'overridesHash'] as const) {
    if (!isSha256(v[field])) return `${label}.${field} 不是 sha256`;
  }
  return null;
}

function admissionSampleProblem(v: unknown, index: number, times: readonly string[]): string | null {
  if (!isPlainRecord(v)) return `admission.samples[${index}] 必须是对象`;
  if (typeof v.timeMicros !== 'string' || !MICROS_TEXT.test(v.timeMicros)) return `admission.samples[${index}].timeMicros 不是 canonical 微秒字符串`;
  if (v.timeMicros !== times[index]) return `admission.samples[${index}].timeMicros 与 sampledTimesMicros 不一致`;
  if (typeof v.frameIndex !== 'number' || !Number.isInteger(v.frameIndex) || v.frameIndex < 0) return `admission.samples[${index}].frameIndex 必须是非负整数`;
  if (!isSha256(v.sha256A) || !isSha256(v.sha256B)) return `admission.samples[${index}] 缺少 sha256A/sha256B`;
  if (v.sha256A !== v.sha256B) return `admission.samples[${index}] 两次渲染的帧哈希不同`;
  if (v.equal !== true) return `admission.samples[${index}].equal 必须为 true`;
  return null;
}

/** `orderA`/`orderB`: each is a permutation of the sampled frame indices (not sample slots). */
function admissionOrderProblem(v: unknown, label: string, frames: readonly number[]): string | null {
  if (!Array.isArray(v)) return `${label} 缺失或不是数组`;
  if (v.length !== frames.length) return `${label} 长度 ${v.length} 与采样数 ${frames.length} 不一致`;
  const allowed = new Set(frames);
  const seen = new Set<number>();
  for (const entry of v) {
    if (typeof entry !== 'number' || !Number.isInteger(entry) || !allowed.has(entry)) return `${label} 含不属于采样帧集合的索引 ${String(entry)}`;
    if (seen.has(entry)) return `${label} 重复覆盖样本 ${entry}`;
    seen.add(entry);
  }
  return null;
}

function admissionProblem(v: unknown): string | null {
  if (!isPlainRecord(v)) return 'admission 缺失';
  if (v.status !== 'pass') return `admission.status 必须为 pass，实际为 ${JSON.stringify(v.status)}`;
  if (v.algorithm !== 'web-scene-admission-v1') return `admission.algorithm 必须为 web-scene-admission-v1，实际为 ${JSON.stringify(v.algorithm)}`;
  const times = v.sampledTimesMicros;
  if (!Array.isArray(times) || times.length < MIN_ADMISSION_SAMPLES || times.length > MAX_ADMISSION_SAMPLES) {
    return `admission.sampledTimesMicros 必须是 ${MIN_ADMISSION_SAMPLES}..${MAX_ADMISSION_SAMPLES} 项数组`;
  }
  for (const time of times) {
    if (typeof time !== 'string' || !MICROS_TEXT.test(time)) return `admission.sampledTimesMicros 含非法微秒值 ${String(time)}`;
  }
  const values = times as string[];
  if (!Array.isArray(v.samples)) return 'admission.samples 缺失或不是数组';
  if (v.samples.length !== values.length) return `admission.samples 长度 ${v.samples.length} 与采样数 ${values.length} 不一致`;
  for (let index = 0; index < v.samples.length; index += 1) {
    const problem = admissionSampleProblem(v.samples[index], index, values);
    if (problem) return problem;
  }
  const sampleFrames = (v.samples as Array<Record<string, unknown>>).map((sample) => sample.frameIndex as number);
  if (new Set(sampleFrames).size !== sampleFrames.length) return 'admission.samples 的 frameIndex 必须互不重复';
  for (const label of ['orderA', 'orderB'] as const) {
    const problem = admissionOrderProblem(v[label], `admission.${label}`, sampleFrames);
    if (problem) return problem;
  }
  if (values.length > 1 && (v.orderA as number[]).join(',') === (v.orderB as number[]).join(',')) {
    return 'admission.orderA 与 orderB 在多帧场景下必须不同';
  }
  for (const field of ADMISSION_EMPTY_ARRAYS) {
    const value = v[field];
    if (!Array.isArray(value)) return `admission.${field} 必须是数组`;
    if (value.length > 0) return `admission.status=pass 但 admission.${field} 记录了 ${value.length} 条违规`;
  }
  return null;
}

/**
 * The one gate a `motion.webscene.render` answer must pass before the bridge
 * reports it as an admission receipt. The receipt must be the *complete*
 * contract receipt (`contracts` rpc-mcp `WebSceneRenderResult`) and
 * self-consistent — there is no loose minimal lane:
 *
 * - identity: `clipId`, `canvasId`, integer `revision`, `admissionId`, a
 *   project-relative `locator`, `sourceHash`, the MgKey `key` with
 *   `shotId: 'web-scene'` and `key.sourceHash` echoing `sourceHash`;
 * - scene block: `scene {path, sha256}`, `contextHash`, `overridesHash` and
 *   `key.webScene` carrying exactly those digests;
 * - frames: `frameCount` in 1..600 with `frameHashes` of the same length, all
 *   sha256;
 * - admission: `status: 'pass'`, `algorithm: 'web-scene-admission-v1'`,
 *   `orderA`/`orderB` permuting the sampled set (distinct for multi-frame
 *   scenes), `samples` agreeing byte-for-byte across both render orders, and
 *   every violation array present and empty.
 */
export function checkWebSceneReceipt(raw: unknown): { ok: true; receipt: WebSceneRenderReceipt } | { ok: false; reason: string } {
  if (!isPlainRecord(raw)) return { ok: false, reason: 'motion_webscene_render 未返回对象' };
  const r = raw;
  // ── core identity ──
  for (const field of ['clipId', 'canvasId', 'admissionId'] as const) {
    if (!nonEmptyString(r[field])) return { ok: false, reason: `回执缺少 ${field}` };
  }
  if (typeof r.revision !== 'number' || !Number.isInteger(r.revision) || r.revision < 0) return { ok: false, reason: '回执 revision 必须是非负整数' };
  if (typeof r.locator !== 'string' || !SAFE_LOCATOR.test(r.locator)) return { ok: false, reason: `回执 locator 不是工程内相对路径：${String(r.locator)}` };
  if (!isSha256(r.sourceHash)) return { ok: false, reason: '回执 sourceHash 不是 sha256' };
  if (!Array.isArray(r.frameHashes) || r.frameHashes.length === 0) return { ok: false, reason: '回执缺少 frameHashes' };
  if (!r.frameHashes.every(isSha256)) return { ok: false, reason: '回执 frameHashes 含非 sha256 项' };
  if (!isPlainRecord(r.key)) return { ok: false, reason: '回执缺少 key' };
  if (r.key.shotId !== 'web-scene') return { ok: false, reason: `回执 key.shotId 必须为 web-scene，实际为 ${JSON.stringify(r.key.shotId)}` };
  // ── scene identity block ──
  if (!isPlainRecord(r.scene)) return { ok: false, reason: '回执缺少 scene' };
  if (!nonEmptyString(r.scene.path)) return { ok: false, reason: '回执 scene.path 缺失' };
  if (!isSha256(r.scene.sha256)) return { ok: false, reason: '回执 scene.sha256 不是 sha256' };
  if (!isSha256(r.contextHash)) return { ok: false, reason: '回执 contextHash 不是 sha256' };
  if (!isSha256(r.overridesHash)) return { ok: false, reason: '回执 overridesHash 不是 sha256' };
  // ── frame budget ──
  if (typeof r.frameCount !== 'number' || !Number.isInteger(r.frameCount) || r.frameCount < 1 || r.frameCount > MAX_WEB_SCENE_FRAMES) {
    return { ok: false, reason: `回执 frameCount 必须是 1..${MAX_WEB_SCENE_FRAMES} 的整数` };
  }
  if (r.frameHashes.length !== r.frameCount) {
    return { ok: false, reason: `回执 frameHashes 长度 ${r.frameHashes.length} 与 frameCount ${r.frameCount} 不一致` };
  }
  // ── MgKey identity ──
  if (r.key.sourceHash !== r.sourceHash) return { ok: false, reason: '回执 key.sourceHash 与回执 sourceHash 不一致' };
  const sceneProblem = webSceneIdentityProblem(r.key.webScene, 'key.webScene');
  if (sceneProblem) return { ok: false, reason: sceneProblem };
  const keyScene = r.key.webScene as Record<string, unknown>;
  if (keyScene.path !== r.scene.path || keyScene.sha256 !== r.scene.sha256) return { ok: false, reason: '回执 key.webScene 与 scene 不一致' };
  if (keyScene.contextHash !== r.contextHash || keyScene.overridesHash !== r.overridesHash) {
    return { ok: false, reason: '回执 key.webScene 摘要与回执 contextHash/overridesHash 不一致' };
  }
  if (r.key.overrides !== undefined) {
    if (!Array.isArray(r.key.overrides)) return { ok: false, reason: '回执 key.overrides 必须是数组' };
    if (r.key.overrides.length > 64) return { ok: false, reason: '回执 key.overrides 最多 64 条' };
  }
  // ── admission evidence ──
  const admissionIssue = admissionProblem(r.admission);
  if (admissionIssue) return { ok: false, reason: admissionIssue };
  return { ok: true, receipt: r as unknown as WebSceneRenderReceipt };
}

// ── template MG bake / Web Scene ingest cache receipt gate (v1.3) ────────────

/**
 * The one gate an `motion_template_bake` / `media_cache_ingest_v13` answer must
 * pass before the UI reports a clip as bound: an `MgCache` receipt naming the
 * cache key, the re-verified determinants (`shotId`), the frame budget and one
 * sha256 digest per baked frame. `expected` cross-checks the receipt against
 * the request (the clip's `shotId`, the frame count and — after a Web Scene
 * ingest — the admitted frame hashes).
 */
export function checkTemplateBakeReceipt(
  raw: unknown,
  expected: TemplateBakeExpectation = {},
): { ok: true; receipt: TemplateBakeReceipt } | { ok: false; reason: string } {
  if (!isPlainRecord(raw)) return { ok: false, reason: '烘焙未返回对象回执' };
  const r = raw;
  if (!nonEmptyString(r.key)) return { ok: false, reason: '回执缺少缓存 key' };
  if (!isPlainRecord(r.determinants)) return { ok: false, reason: '回执缺少 determinants' };
  if (!nonEmptyString(r.determinants.shotId)) return { ok: false, reason: '回执 determinants.shotId 缺失' };
  if (expected.shotId !== undefined && r.determinants.shotId !== expected.shotId) {
    return { ok: false, reason: `回执 determinants.shotId=${JSON.stringify(r.determinants.shotId)} 与 clip 的 ${JSON.stringify(expected.shotId)} 不一致` };
  }
  if (typeof r.frameCount !== 'number' || !Number.isInteger(r.frameCount) || r.frameCount < 1 || r.frameCount > MAX_WEB_SCENE_FRAMES) {
    return { ok: false, reason: `回执 frameCount 必须是 1..${MAX_WEB_SCENE_FRAMES} 的整数` };
  }
  if (expected.frameCount !== undefined && r.frameCount !== expected.frameCount) {
    return { ok: false, reason: `回执 frameCount ${r.frameCount} 与请求的 ${expected.frameCount} 帧不一致` };
  }
  if (!Array.isArray(r.frameHashes) || r.frameHashes.length !== r.frameCount) {
    return { ok: false, reason: `回执 frameHashes 长度 ${Array.isArray(r.frameHashes) ? r.frameHashes.length : '缺失'} 与 frameCount ${r.frameCount} 不一致` };
  }
  if (!r.frameHashes.every(isSha256)) return { ok: false, reason: '回执 frameHashes 含非 sha256 项' };
  if (expected.frameHashes !== undefined) {
    if (r.frameHashes.length !== expected.frameHashes.length || r.frameHashes.some((hash, index) => hash !== expected.frameHashes![index])) {
      return { ok: false, reason: '回执 frameHashes 与准入帧哈希不一致' };
    }
  }
  if (typeof r.relativePath !== 'string' || !SAFE_LOCATOR.test(r.relativePath)) {
    return { ok: false, reason: `回执 relativePath 不是工程内相对路径：${String(r.relativePath)}` };
  }
  if (typeof r.encodedRelativePath !== 'string' || !SAFE_LOCATOR.test(r.encodedRelativePath)) {
    return { ok: false, reason: `回执 encodedRelativePath 不是工程内相对路径：${String(r.encodedRelativePath)}` };
  }
  if (!Array.isArray(r.fallbacks)) return { ok: false, reason: '回执缺少 fallbacks' };
  return { ok: true, receipt: r as unknown as TemplateBakeReceipt };
}
