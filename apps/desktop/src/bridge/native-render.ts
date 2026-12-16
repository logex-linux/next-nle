/**
 * Native-only pinned render adapter (docs/SYNC.md SYNC-20261211-C05,
 * Decision 2 — active-session MG binding, Decision 3 — pinned render snapshot).
 *
 * These calls are additive: `get_snapshot` keeps its old shape unless the
 * opt-ins are present, and `render_frame` keeps its strict `input` while the
 * opaque `snapshotToken` travels in the separate native envelope. Nothing here
 * falls back to another canvas, variant or revision — a mismatch is an error.
 *
 * The pinned frame path decodes only the bytes the native side actually
 * returned; it never re-encodes, pads or synthesizes pixels.
 */
import { invoke } from '@tauri-apps/api/core';
import type { Project } from '@next-nle/contracts';

// ── local DTOs (exact native shapes) ────────────────────────────────────────

/** Opt-in `get_snapshot` response with the activation-scoped session id. */
export interface RenderContext {
  sessionId: string;
  revision: number;
  project: Project;
  projectId: string;
}

/** `renderPin` returned by `get_snapshot` when `pinRender` is requested. */
export interface RenderPin {
  snapshotToken: string;
  snapshotHash: string;
  projectId: string;
  revision: number;
  canvasId: string;
  /** Resolved canvas's variant; a distinct base value when no variant applies. */
  variantId: string | null;
}

/** Pinned `render_frame` receipt: the existing frame receipt plus `snapshotHash`. */
export interface PinnedFrame {
  revision: number;
  timeMicros: string;
  width: number;
  height: number;
  rgbaHash: string;
  /** Straight sRGB RGBA8, row-major. */
  rgbaBase64: string;
  pipeline: string;
  snapshotHash?: string;
  /** Echo of the opaque token the frame was rendered with; must equal the pin's. */
  snapshotToken?: string;
  /** Colour space of the decoded bytes; must be sRGB. */
  colorSpace?: string;
  /** Alpha mode of the decoded bytes; must be straight (unpremultiplied). */
  alphaMode?: string;
}

/** Decoded pinned frame: `rgba` holds exactly the bytes the receipt carried. */
export interface DecodedPinnedFrame {
  revision: number;
  timeMicros: string;
  width: number;
  height: number;
  rgbaHash: string;
  snapshotHash: string;
  pipeline: string;
  /** SHA-256 of the opaque token the native receipt echoed; the token itself is never returned. */
  tokenDigest: string;
  /** width × height × 4 bytes, straight sRGB RGBA8, row-major. */
  rgba: Uint8Array;
}

interface SnapshotResponse {
  sessionId: string;
  revision: number;
  project: Project;
  projectId: string;
  renderPin?: RenderPin;
}

/** `media.cache.ingest` key: full admitted render determinants, forwarded unchanged. */
export interface MediaCacheKey {
  shotId: string;
  sourceHash: string;
  props: Record<string, unknown>;
  viewport: Record<string, unknown>;
  seed: number;
  handoffIn: Record<string, unknown>;
  handoffOut: Record<string, unknown>;
  codec: 'preferred' | 'ffv1' | 'lossless' | 'hevc-alpha' | 'prores4444';
  fps: Record<string, unknown>;
  durationMicros?: string;
  /**
   * v1.3 structured clip overrides (`clip.overrides`), forwarded verbatim.
   * Optional and omitted when empty, exactly like Rust `MgKey::overrides`, so
   * every legacy key keeps its previous bytes. `props` stays the raw
   * `clip.props`: the backend compares the key field by field against the clip.
   */
  overrides?: unknown[];
  /**
   * v1.3 Web Scene identity (`path` + scene/context/overrides digests). The
   * digests are produced by `motion.webscene.render`; the frontend never
   * fabricates them.
   */
  webScene?: Record<string, unknown>;
}

/** `media_cache_ingest` request body; passed through 1:1 to `media.cache.ingest`. */
export interface MediaCacheIngestInput {
  clipId: string;
  locator: string;
  expectedRevision: number;
  variantId?: string;
  video?: boolean;
  key: MediaCacheKey;
}

/** Native error codes this adapter raises or forwards. */
export type NativeRenderErrorCode =
  | 'SESSION_CONFLICT'
  | 'SNAPSHOT_EXPIRED'
  | 'SNAPSHOT_MISMATCH'
  | 'REVISION_CONFLICT'
  | 'VALIDATION_FAILED'
  | 'INTERNAL';

export class NativeRenderError extends Error {
  constructor(
    readonly code: NativeRenderErrorCode | string,
    message: string,
    readonly data: Record<string, unknown> = {},
  ) {
    super(message);
    this.name = 'NativeRenderError';
  }
}

function fail(code: NativeRenderErrorCode, message: string, data: Record<string, unknown> = {}): never {
  throw new NativeRenderError(code, message, data);
}

function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === 'object' && v !== null;
}

function str(v: unknown, field: string): string {
  if (typeof v !== 'string' || v.length === 0) fail('VALIDATION_FAILED', `原生回执缺少字符串字段 ${field}`);
  return v;
}

function num(v: unknown, field: string): number {
  if (typeof v !== 'number' || !Number.isFinite(v)) fail('VALIDATION_FAILED', `原生回执缺少数值字段 ${field}`);
  return v;
}

function wrap(e: unknown, pinToken?: string): never {
  if (e instanceof NativeRenderError) throw e;
  const code = isRecord(e) && typeof e.code === 'string' ? e.code : 'INTERNAL';
  let message = isRecord(e) && typeof e.message === 'string' ? e.message : String(e);
  const { snapshotToken, ...data } = isRecord(e) && isRecord(e.data) ? e.data : {};
  for (const token of [pinToken, snapshotToken]) {
    if (typeof token === 'string' && token) message = message.replaceAll(token, '[redacted]');
  }
  throw new NativeRenderError(code, message, data);
}

// ── pure helpers ────────────────────────────────────────────────────────────

/**
 * Delayed-result identity check (C05 Decision 3: "UI ignores results for an
 * older identity"). A result that arrived late is usable only when it still
 * carries the revision, project and snapshot hash the current pin owns.
 */
export function matchesPinnedIdentity(
  pin: Pick<RenderPin, 'projectId' | 'revision' | 'snapshotHash'>,
  echoed: { projectId?: string; revision?: number; snapshotHash?: string } | null | undefined,
): boolean {
  if (!echoed) return false;
  if (echoed.revision !== pin.revision) return false;
  if (echoed.snapshotHash !== pin.snapshotHash) return false;
  if (echoed.projectId !== undefined && echoed.projectId !== pin.projectId) return false;
  return true;
}

/** Lower-case hex body of a `sha256:`-prefixed or bare digest; `''` when unusable. */
function hashBody(v: string): string {
  const body = v.toLowerCase().replace(/^sha-?256:/, '');
  return /^[0-9a-f]{64}$/.test(body) ? body : '';
}

/**
 * SHA-256 of the bytes that were actually decoded. There is no fallback: an
 * environment without `crypto.subtle` cannot prove the pixel hash, so it fails.
 */
export async function sha256Hex(bytes: Uint8Array): Promise<string> {
  const subtle = globalThis.crypto?.subtle;
  if (!subtle) fail('VALIDATION_FAILED', '当前环境缺少 crypto.subtle，无法校验帧像素 SHA-256');
  const view = new Uint8Array(bytes.byteLength);
  view.set(bytes);
  const digest = await subtle.digest('SHA-256', view as unknown as BufferSource);
  return Array.from(new Uint8Array(digest))
    .map((b) => b.toString(16).padStart(2, '0'))
    .join('');
}

/**
 * SHA-256 of an opaque native token (UTF-8 bytes). Only this digest may be
 * compared, logged or shown: the token itself never leaves memory.
 */
export async function tokenDigestOf(token: string): Promise<string> {
  return sha256Hex(new TextEncoder().encode(token));
}

/** Decodes base64 to the exact bytes it encodes; no padding or re-encoding. */
export function decodeBase64(base64: string): Uint8Array {
  const bin = atob(base64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i += 1) out[i] = bin.charCodeAt(i);
  return out;
}

// ── native calls ────────────────────────────────────────────────────────────

/** Reads the active session and its current revision (`includeSessionId` opt-in). */
export async function getRenderContext(variantId?: string): Promise<RenderContext> {
  try {
    const input: Record<string, unknown> = { includeSessionId: true };
    if (variantId !== undefined) input.variantId = variantId;
    const raw = (await invoke('get_snapshot', { input })) as SnapshotResponse;
    if (!isRecord(raw)) fail('VALIDATION_FAILED', 'get_snapshot 未返回对象');
    return {
      sessionId: str(raw.sessionId, 'sessionId'),
      revision: num(raw.revision, 'revision'),
      project: raw.project,
      projectId: str(raw.projectId, 'projectId'),
    };
  } catch (e) {
    return wrap(e);
  }
}

/**
 * Pins the snapshot at `context.revision` for one canvas (and variant). The
 * pin is bound to this activation; any later edit requires a fresh pin.
 */
export async function pinNativeRender(context: RenderContext, canvasId: string, variantId?: string): Promise<RenderPin> {
  try {
    const input: Record<string, unknown> = {
      includeSessionId: true,
      pinRender: { expectedSessionId: context.sessionId, expectedRevision: context.revision, canvasId },
    };
    if (variantId !== undefined) input.variantId = variantId;
    const raw = (await invoke('get_snapshot', { input })) as SnapshotResponse;
    if (!isRecord(raw) || !isRecord(raw.renderPin)) fail('VALIDATION_FAILED', 'get_snapshot 未返回 renderPin');
    const pin = raw.renderPin;
    const resolved: RenderPin = {
      snapshotToken: str(pin.snapshotToken, 'renderPin.snapshotToken'),
      snapshotHash: str(pin.snapshotHash, 'renderPin.snapshotHash'),
      projectId: str(pin.projectId, 'renderPin.projectId'),
      revision: num(pin.revision, 'renderPin.revision'),
      canvasId: str(pin.canvasId, 'renderPin.canvasId'),
      variantId: pin.variantId === null ? null : str(pin.variantId, 'renderPin.variantId'),
    };
    if (resolved.canvasId !== canvasId || resolved.variantId !== (variantId ?? null)) {
      fail('SNAPSHOT_MISMATCH', 'renderPin 与请求的画布或变体不一致');
    }
    if (resolved.revision !== context.revision || resolved.projectId !== context.projectId) {
      fail('SNAPSHOT_MISMATCH', 'renderPin 与请求的会话修订不一致', {
        expectedRevision: context.revision,
        revision: resolved.revision,
        expectedProjectId: context.projectId,
        projectId: resolved.projectId,
      });
    }
    return resolved;
  } catch (e) {
    return wrap(e);
  }
}

/**
 * Renders one frame from the pinned snapshot and verifies every echoed field
 * before decoding. The receipt must repeat the pin's revision and snapshot
 * hash, the requested time, and exactly `width × height × 4` sRGB RGBA bytes.
 */
export async function renderPinnedFrame(pin: RenderPin, timeMicros: string): Promise<DecodedPinnedFrame> {
  try {
    const raw = (await invoke('render_frame', { input: { timeMicros }, snapshotToken: pin.snapshotToken })) as PinnedFrame;
    if (!isRecord(raw)) fail('VALIDATION_FAILED', 'render_frame 未返回对象');
    const revision = num(raw.revision, 'revision');
    const echoedTime = str(raw.timeMicros, 'timeMicros');
    const width = num(raw.width, 'width');
    const height = num(raw.height, 'height');
    const rgbaHash = str(raw.rgbaHash, 'rgbaHash');
    const rgbaBase64 = str(raw.rgbaBase64, 'rgbaBase64');
    const pipeline = str(raw.pipeline, 'pipeline');
    const snapshotHash = typeof raw.snapshotHash === 'string' ? raw.snapshotHash : '';
    // The receipt has to echo the token it was rendered with, plus the pixel
    // format it decoded to; a silent re-encode or premultiply is a mismatch.
    const snapshotToken = str(raw.snapshotToken, 'snapshotToken');
    const colorSpace = str(raw.colorSpace, 'colorSpace').toLowerCase();
    const alphaMode = str(raw.alphaMode, 'alphaMode').toLowerCase();

    if (snapshotToken !== pin.snapshotToken) {
      // Digest only: a rejection must never carry either token.
      const expectedTokenDigest = await tokenDigestOf(pin.snapshotToken);
      const actualTokenDigest = await tokenDigestOf(snapshotToken);
      fail('SNAPSHOT_MISMATCH', '帧回执未回显当前 pin 的 snapshotToken（仅比较摘要）', { expectedTokenDigest, actualTokenDigest });
    }
    const tokenDigest = await tokenDigestOf(snapshotToken);
    if (colorSpace !== 'srgb') {
      fail('SNAPSHOT_MISMATCH', '帧回执色彩空间不是 sRGB', { expected: 'srgb', actual: colorSpace });
    }
    if (alphaMode !== 'straight') {
      fail('SNAPSHOT_MISMATCH', '帧回执 alpha 模式不是 straight', { expected: 'straight', actual: alphaMode });
    }

    if (revision !== pin.revision) {
      fail('SNAPSHOT_MISMATCH', '帧回执修订与快照不一致', { expected: pin.revision, actual: revision });
    }
    if (echoedTime !== timeMicros) {
      fail('SNAPSHOT_MISMATCH', '帧回执时间与请求不一致', { expected: timeMicros, actual: echoedTime });
    }
    if (snapshotHash !== pin.snapshotHash) {
      fail('SNAPSHOT_MISMATCH', '帧回执缺少匹配的 snapshotHash', { expected: pin.snapshotHash, actual: snapshotHash || null });
    }
    if (!Number.isInteger(width) || !Number.isInteger(height) || width <= 0 || height <= 0) {
      fail('VALIDATION_FAILED', '帧尺寸非法', { width, height });
    }
    const rgba = decodeBase64(rgbaBase64);
    if (rgba.length !== width * height * 4) {
      fail('SNAPSHOT_MISMATCH', '帧像素长度与尺寸不符', { expected: width * height * 4, actual: rgba.length });
    }
    // The hash has to belong to these bytes, not to whatever the receipt claims.
    const actualHash = await sha256Hex(rgba);
    const claimedHash = hashBody(rgbaHash);
    if (!claimedHash || claimedHash !== actualHash) {
      fail('SNAPSHOT_MISMATCH', '帧像素的实际 SHA-256 与回执 rgbaHash 不一致', { expected: rgbaHash, actual: actualHash });
    }
    return { revision, timeMicros: echoedTime, width, height, rgbaHash, snapshotHash, pipeline, tokenDigest, rgba };
  } catch (e) {
    return wrap(e, pin.snapshotToken);
  }
}

/**
 * `media_cache_ingest` with the required native `expectedSessionId` envelope.
 * The request body is forwarded unchanged; the receipt is returned unmodified.
 */
export async function mediaCacheIngest(context: RenderContext, input: MediaCacheIngestInput): Promise<unknown> {
  try {
    return await invoke('media_cache_ingest', { expectedSessionId: context.sessionId, input });
  } catch (e) {
    return wrap(e);
  }
}

// ── Program canvas state registry ───────────────────────────────────────────

/**
 * The one Program frame the preview canvas last painted. QC and export read
 * their pin from here instead of pinning again, so they can only ever run on
 * the snapshot that is actually on screen right now.
 */
interface ProgramFrameState {
  paintId: number;
  pin: RenderPin;
  timeMicros: string;
  rgbaHash: string;
  canvas: ProgramCanvasEvidence | null;
}

/** Proof that these exact bytes are on the canvas backing store right now. */
export interface ProgramCanvasEvidence {
  /** SHA-256 (bare lower-case hex) of the `getImageData` bytes of the painted frame. */
  canvasDigest: string;
  /** True when those bytes hash to the native frame's pixel hash for this paint. */
  canvasMatchesNative: boolean;
  width: number;
  height: number;
  /**
   * True when every alpha byte of the native frame is 255. A non-opaque frame
   * read back through a premultiplied canvas store is lossy, so a mismatch is
   * unprovable rather than contradictory; `undefined` means "not reported".
   */
  nativeOpaque?: boolean | null;
}

/** The registry record QC runs on: one pin, one time, one painted frame. */
export interface ProgramFrameRecord {
  /** Identifies one paint even when the pin and pixels repeat. */
  paintId: number;
  pin: RenderPin;
  timeMicros: string;
  rgbaHash: string;
  /** `null` when the Program never proved the canvas backing bytes. */
  canvasDigest: string | null;
  canvasMatchesNative: boolean | null;
  /** `null` when the Program did not report the native frame's opacity. */
  nativeOpaque: boolean | null;
  width: number | null;
  height: number | null;
}

/** Identity a consumer must repeat exactly to obtain the painted pin. */
export interface ProgramPinQuery {
  projectId: string;
  revision: number;
  canvasId: string;
  /** Strict: `null` is the base variant and matches only a base pin. */
  variantId: string | null;
  /** Frame-snapped timeline position, decimal i64 microseconds. */
  timeMicros: string;
}

let programFrame: ProgramFrameState | null = null;
let nextPaintId = 0;
const programFrameListeners = new Set<() => void>();

export function subscribeProgramFrame(listener: () => void): () => void {
  programFrameListeners.add(listener);
  return () => { programFrameListeners.delete(listener); };
}

function publishProgramFrame(frame: ProgramFrameState | null): void {
  programFrame = frame;
  for (const listener of programFrameListeners) listener();
}

function copyPin(pin: RenderPin): RenderPin {
  return {
    snapshotToken: pin.snapshotToken,
    snapshotHash: pin.snapshotHash,
    projectId: pin.projectId,
    revision: pin.revision,
    canvasId: pin.canvasId,
    variantId: pin.variantId,
  };
}

/**
 * Called by the Program canvas right after `putImageData` succeeded: the entry
 * then describes bytes that are on screen. Anything malformed is not recorded,
 * so a later `getProgramPin` returns `null` instead of an unproven pin.
 *
 * `canvas` is the proof that the canvas backing bytes were hashed for this
 * exact paint; when it is supplied it must be well formed, otherwise nothing is
 * recorded. Omitting it keeps the older three-argument call working (the
 * record then carries no canvas evidence and QC blocks on it).
 */
export function recordProgramFrame(pin: RenderPin, timeMicros: string, rgbaHash: string, canvas?: ProgramCanvasEvidence | null): void {
  if (!isRecord(pin)) return;
  if (typeof pin.snapshotToken !== 'string' || pin.snapshotToken.length === 0) return;
  if (typeof pin.snapshotHash !== 'string' || pin.snapshotHash.length === 0) return;
  if (typeof pin.projectId !== 'string' || pin.projectId.length === 0) return;
  if (typeof pin.canvasId !== 'string' || pin.canvasId.length === 0) return;
  if (typeof pin.revision !== 'number' || !Number.isInteger(pin.revision)) return;
  if (pin.variantId !== null && (typeof pin.variantId !== 'string' || pin.variantId.length === 0)) return;
  if (typeof timeMicros !== 'string' || timeMicros.length === 0) return;
  if (typeof rgbaHash !== 'string' || rgbaHash.length === 0) return;
  let evidence: ProgramCanvasEvidence | null = null;
  if (canvas !== undefined && canvas !== null) {
    if (!isRecord(canvas)) return;
    if (typeof canvas.canvasDigest !== 'string' || hashBody(canvas.canvasDigest) === '') return;
    if (typeof canvas.canvasMatchesNative !== 'boolean') return;
    if (!Number.isInteger(canvas.width) || !Number.isInteger(canvas.height) || canvas.width <= 0 || canvas.height <= 0) return;
    if (canvas.nativeOpaque !== undefined && typeof canvas.nativeOpaque !== 'boolean') return;
    evidence = { canvasDigest: hashBody(canvas.canvasDigest), canvasMatchesNative: canvas.canvasMatchesNative, width: canvas.width, height: canvas.height, nativeOpaque: typeof canvas.nativeOpaque === 'boolean' ? canvas.nativeOpaque : null };
  }
  publishProgramFrame({ paintId: ++nextPaintId, pin: copyPin(pin), timeMicros, rgbaHash, canvas: evidence });
}

/**
 * Drops the painted frame. With a pin, only that pin's entry is dropped, so a
 * late cleanup of an older identity cannot erase a newer painted frame.
 */
export function clearProgramFrame(pin?: RenderPin): void {
  const state = programFrame;
  if (!state) return;
  if (pin && (state.pin.snapshotToken !== pin.snapshotToken || state.pin.snapshotHash !== pin.snapshotHash)) return;
  publishProgramFrame(null);
}

/** Paint snapshot for subscribers. Only the matching paint ID leaves the registry. */
export function getProgramPaintId(query: ProgramPinQuery): number | null {
  return matchingProgramFrame(query)?.paintId ?? null;
}

/**
 * The pin of the Program canvas, but only when that exact canvas/variant just
 * painted this exact time at this exact project/revision. Every other case —
 * no paint, a different time, a different canvas or variant, a stale revision —
 * yields `null`; there is no fallback pin and no coercion of the base variant.
 */
export function getProgramPin(query: ProgramPinQuery): RenderPin | null {
  const record = getProgramFrameRecord(query);
  return record ? record.pin : null;
}

/**
 * The same registry entry `getProgramPin` answers with, plus the evidence the
 * Program collected for that paint (native receipt hash and, when it was
 * proven, the SHA-256 of the canvas backing bytes). QC runs on this record, so
 * frame, canvas and pin evidence can never come from different paints.
 */
export function getProgramFrameRecord(query: ProgramPinQuery): ProgramFrameRecord | null {
  const state = matchingProgramFrame(query);
  if (!state) return null;
  return {
    paintId: state.paintId,
    pin: copyPin(state.pin),
    timeMicros: state.timeMicros,
    rgbaHash: state.rgbaHash,
    canvasDigest: state.canvas?.canvasDigest ?? null,
    canvasMatchesNative: state.canvas?.canvasMatchesNative ?? null,
    nativeOpaque: state.canvas?.nativeOpaque ?? null,
    width: state.canvas?.width ?? null,
    height: state.canvas?.height ?? null,
  };
}

function matchingProgramFrame(query: ProgramPinQuery): ProgramFrameState | null {
  const state = programFrame;
  if (!state || !isRecord(query)) return null;
  if (state.timeMicros !== query.timeMicros) return null;
  if (state.pin.projectId !== query.projectId) return null;
  if (state.pin.revision !== query.revision) return null;
  if (state.pin.canvasId !== query.canvasId) return null;
  if (state.pin.variantId !== query.variantId) return null;
  return state;
}
