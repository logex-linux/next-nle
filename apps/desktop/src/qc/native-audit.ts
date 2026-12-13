/**
 * Native QC (C06): one pinned native frame, one FFV1 export and one native
 * `quality_audit`, all bound to the same Program pin.
 *
 * Order of evidence, and why each step is required:
 *   1. pin     — the identity comes from the Program registry (`getProgramPin`)
 *                and from nowhere else. QC never pins the session itself: a
 *                missing registry blocks the run. The pin must repeat the
 *                requested project / revision / canvas / variant, or nothing
 *                runs.
 *   2. frame   — `renderPinnedFrame` gives the native RGBA hash of that pin.
 *   3. export  — `start_exports` writes a fresh `exports/*.mkv` (FFV1) for the
 *                same range; an existing locator is never overwritten.
 *   4. audit   — `quality_audit` runs with the outer `snapshotToken` and
 *                `exportJobId`, the same capture window and the same subjectBox.
 *   5. compare — the audit's explicit export `decodedHash` and `referenceHash`
 *                must both equal the native frame's RGBA hash.
 *
 * A pass is only reported when every one of those was actually observed. A
 * missing command, an expired pin, a missing parity frame or an unreadable
 * hash yields `blocked`; contradictory evidence yields `fail`. Nothing here
 * assumes a pass, and nothing falls back to another canvas, variant or revision.
 */
import { invoke } from '@tauri-apps/api/core';
import type { MgClip, Project } from '@next-nle/contracts';
import { SAFE_LOCATOR } from '../bridge/types';
import type { DecodedPinnedFrame, ProgramFrameRecord, RenderPin } from '../bridge/native-render';

export type NativeQcStatus = 'pass' | 'fail' | 'blocked';

export interface NativeQcResult {
  status: NativeQcStatus;
  /** Pin snapshot hash; empty string when the pin was never obtained. */
  snapshotHash: string;
  /** Native RGBA hash of the pinned frame; empty string when it was never rendered. */
  rgbaHash: string;
  /** Export job id; empty string when the export was never accepted. */
  jobId: string;
  /** What was actually observed; absent only when nothing could be observed at all. */
  evidence?: NativeQcEvidence;
}

/** Every field is something a native receipt or the Program registry actually reported. */
export interface NativeQcEvidence {
  status: NativeQcStatus;
  code: string | null;
  projectId: string;
  revision: number | null;
  canvasId: string;
  variantId: string | null;
  timeMicros: string;
  renderedAtMicros: string;
  snapshotHash: string;
  /** SHA-256 of the canvas backing bytes of the painted frame (Program registry). */
  canvasDigest: string | null;
  canvasMatchesNative: boolean | null;
  /** Native frame hash from the registry record the run was bound to. */
  registryFrameHash: string | null;
  nativeFrameHash: string;
  decodedHash: string | null;
  referenceHash: string | null;
  auditSnapshotHash: string | null;
  auditStatus: string | null;
  auditLocator: string | null;
  exportLocator: string;
  jobId: string;
  jobTerminalState: string;
  /** `job_status` is the sole authority in every mode; `event` is never a source. */
  jobTerminalSource: 'job_status' | 'none';
  jobStatusPolls: number;
  progressEvents: number;
  progressSubscribed: boolean;
  pollOnly: boolean;
  /** SHA-256 of the opaque token; the token itself is never stored here. */
  tokenDigest: string;
  tokenEchoes: { frame: boolean; export: boolean; audit: boolean };
}

export interface NativeQcArgs {
  project: Project;
  clip: MgClip;
  canvasId: string;
  variantId: string | null;
  /** Absolute timeline position, decimal i64 microseconds. */
  timeMicros: string;
  /** Normalized subject box (0..1 of the canvas), exactly x/y/width/height. */
  subjectBox: { x: number; y: number; width: number; height: number };
  onProgress?: (text: string) => void;
  /**
   * Diagnostic `仅轮询 job_status`: this run does not subscribe to
   * `nle://job-progress` at all and never falls back to an event.
   */
  pollOnly?: boolean;
}

// ── shapes of the native receipts this file reads ───────────────────────────

/** `job_status` receipt; `nle://job-progress` carries the same shape. */
interface JobProgress {
  jobId?: unknown;
  projectId?: unknown;
  revision?: unknown;
  state?: unknown;
  phase?: unknown;
  locator?: unknown;
  completedFrames?: unknown;
  totalFrames?: unknown;
  renderProgress?: unknown;
  result?: unknown;
  error?: unknown;
}

interface ParityFrame {
  requestedTimeMicros?: unknown;
  alignedTimeMicros?: unknown;
  referenceHash?: unknown;
  decodedHash?: unknown;
  ptsWithinContainerTick?: unknown;
}

interface ParityReport {
  frames?: unknown;
  /** Natively emitted by `export_parity`; both are required echoes. */
  snapshotHash?: unknown;
  exportLocator?: unknown;
}

interface AuditCheck {
  checkId?: unknown;
  status?: unknown;
  severity?: unknown;
  message?: unknown;
}

interface AuditReceipt {
  audit?: unknown;
  snapshotHash?: unknown;
  exportParity?: unknown;
  /** Echo of the opaque token; only its digest is ever used. */
  snapshotToken?: unknown;
  exportJobId?: unknown;
  exportLocator?: unknown;
  exportSnapshotHash?: unknown;
  /** Where the native side wrote the audit report. */
  relativePath?: unknown;
}

/** Raised locally; `status` decides whether the run is blocked or failed. */
class NativeQcError extends Error {
  constructor(
    readonly status: 'fail' | 'blocked',
    readonly code: string,
    message: string,
  ) {
    super(message);
    this.name = 'NativeQcError';
  }
}

// ── constants ───────────────────────────────────────────────────────────────

const DECIMAL = /^-?(0|[1-9][0-9]*)$/;
const EXPORT_LOCATOR = /^exports\/[A-Za-z0-9._-]+\.mkv$/;
const JOB_POLL_MS = 400;
/** An export that has not finished by then is reported as blocked, never as a pass. */
const JOB_TIMEOUT_MS = 10 * 60 * 1000;
const TERMINAL_OK = new Set(['SUCCEEDED', 'SUCCESS', 'DONE', 'COMPLETED']);
const TERMINAL_BAD = new Set(['FAILED', 'CANCELED', 'CANCELLED', 'ERROR']);
/** Codes that mean "the evidence could not be produced", not "the evidence is wrong". */
const UNAVAILABLE = new Set([
  'UNSUPPORTED',
  'UNSUPPORTED_AUDIT_PLATFORM',
  'COMMAND_NOT_FOUND',
  'NOT_FOUND',
  'SNAPSHOT_EXPIRED',
  'SESSION_CONFLICT',
  'REVISION_CONFLICT',
  'RESOURCE_LIMIT',
  'IO_ERROR',
  'CLOCK_FAILED',
  'CACHE_CORRUPT',
  'JOB_TIMEOUT',
]);

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null;
const isDecimal = (v: unknown): v is string => typeof v === 'string' && DECIMAL.test(v);
const str = (v: unknown): string | null => (typeof v === 'string' && v.length > 0 ? v : null);

function big(v: unknown): bigint | null {
  return isDecimal(v) ? BigInt(v) : null;
}

// ── pinned identity ─────────────────────────────────────────────────────────

interface PinIdentity {
  projectId: string;
  revision: number;
  canvasId: string;
  /** Strict: `null` is the base variant and matches only a base pin. */
  variantId: string | null;
  /** The time the Program canvas must currently be showing. */
  timeMicros: string;
}

type NativeRenderModule = typeof import('../bridge/native-render');
/** The registry entry point is mandatory: QC never pins on its own. */
type NativeRenderWithRegistry = NativeRenderModule & {
  getProgramPin?: (identity: PinIdentity) => RenderPin | null;
  getProgramFrameRecord?: (identity: PinIdentity) => ProgramFrameRecord | null;
  tokenDigestOf?: (token: string) => Promise<string>;
};

async function loadNativeRender(): Promise<NativeRenderWithRegistry> {
  return (await import('../bridge/native-render')) as unknown as NativeRenderWithRegistry;
}

/**
 * The pin every later call uses. It comes only from the Program registry, and
 * only when the requested project / revision / canvas / variant is the one the
 * Program canvas just painted at `timeMicros`. There is no fallback pin: a
 * missing registry, an unpainted canvas or a different identity blocks the run.
 * The full record (canvas digest included) is returned alongside, so frame,
 * canvas and pin evidence all belong to the same paint.
 */
async function acquirePin(native: NativeRenderWithRegistry, identity: PinIdentity): Promise<{ pin: RenderPin; record: ProgramFrameRecord | null }> {
  const registry = typeof native.getProgramPin === 'function' ? native.getProgramPin : null;
  const recordReader = typeof native.getProgramFrameRecord === 'function' ? native.getProgramFrameRecord : null;
  if (!registry) throw new NativeQcError('blocked', 'PIN_UNAVAILABLE', '节目画面未提供 getProgramPin，质检不能自行固定快照');
  const record = recordReader ? recordReader(identity) : null;
  const pin = record && isRecord(record.pin) ? record.pin : registry(identity);
  if (!isRecord(pin)) throw new NativeQcError('blocked', 'PIN_UNAVAILABLE', `节目画面当前没有 ${identity.timeMicros}µs 的原生快照 pin`);
  if (identity.variantId !== null && typeof identity.variantId !== 'string') throw new NativeQcError('fail', 'VALIDATION_FAILED', 'variantId 必须是字符串或 null');
  const resolved: RenderPin = {
    snapshotToken: str(pin.snapshotToken) ?? '',
    snapshotHash: str(pin.snapshotHash) ?? '',
    projectId: str(pin.projectId) ?? '',
    revision: typeof pin.revision === 'number' ? pin.revision : Number.NaN,
    canvasId: str(pin.canvasId) ?? '',
    variantId: pin.variantId === null || pin.variantId === undefined ? null : str(pin.variantId),
  };
  if (!resolved.snapshotToken || !resolved.snapshotHash) throw new NativeQcError('blocked', 'PIN_UNAVAILABLE', 'pin 缺少 snapshotToken 或 snapshotHash');
  if (pin.variantId === undefined) throw new NativeQcError('fail', 'SNAPSHOT_MISMATCH', 'pin 未回显 variantId，无法确认基础变体');
  if (
    resolved.projectId !== identity.projectId ||
    resolved.revision !== identity.revision ||
    resolved.canvasId !== identity.canvasId ||
    resolved.variantId !== identity.variantId
  ) {
    throw new NativeQcError('fail', 'SNAPSHOT_MISMATCH', 'pin 与请求的工程/修订/画布/变体不一致', );
  }
  return { pin: resolved, record: record && isRecord(record) ? record : null };
}

// ── capture / export inputs ─────────────────────────────────────────────────

/** Capture window of the clip; `timesMicros` is only sent when it is valid. */
function captureOptions(clip: MgClip, canvasId: string, variantId: string | null, timeMicros: string, revision: number): Record<string, unknown> {
  const start = big(clip.startMicros);
  const duration = big(clip.durationMicros);
  if (start === null || duration === null || duration <= 0n) throw new NativeQcError('fail', 'VALIDATION_FAILED', '片段的起止时间不是合法的 i64 微秒');
  const end = start + duration;
  const at = big(timeMicros);
  const capture: Record<string, unknown> = {
    clipId: clip.id,
    startMicros: clip.startMicros,
    endMicros: end.toString(),
    canvasId,
    expectedRevision: revision,
  };
  if (variantId !== null) capture.variantId = variantId;
  if (at !== null && at >= start && at < end) capture.timesMicros = [timeMicros];
  return capture;
}

/**
 * Time of the export frame that contains `timeMicros`, on the frame grid
 * anchored at the export start. Uses the same integer arithmetic as the native
 * export (`index = floor((t - start) × num / (1e6 × den))`,
 * `time = start + ceil(index × 1e6 × den / num)`), so the hashes compared
 * below belong to the same frame on both sides. `null` when the time lies
 * outside the exported range or the timebase is unusable — then no hash can be
 * attributed to a frame and the run stays blocked.
 */
function exportGridTime(clip: MgClip, startMicros: string, timeMicros: string, project: Project): string | null {
  const start = big(startMicros);
  const at = big(timeMicros);
  const clipStart = big(clip.startMicros);
  const clipDuration = big(clip.durationMicros);
  const fps = project.timebase?.fps as { numerator?: number; denominator?: number } | undefined;
  const num = fps?.numerator;
  const den = fps?.denominator;
  if (start === null || at === null || clipStart === null || clipDuration === null) return null;
  if (!Number.isInteger(num) || !Number.isInteger(den) || (num as number) <= 0 || (den as number) <= 0) return null;
  if (at < start || at >= clipStart + clipDuration) return null;
  const n = BigInt(num as number);
  const d = BigInt(den as number);
  const index = ((at - start) * n) / (1_000_000n * d);
  const delta = (index * 1_000_000n * d + n - 1n) / n;
  return (start + delta).toString();
}

/** A fresh `exports/*.mkv` locator: valid, project-relative and never reused. */
function exportLocator(clip: MgClip, revision: number): string {
  const slug = clip.id.replace(/[^A-Za-z0-9_-]/g, '-').slice(0, 48) || 'clip';
  // Fail closed: no entropy source, no export. The native frame hash already
  // needs a secure context (`crypto.subtle`), so `randomUUID` is available in
  // every environment that can reach this path — a silent fallback would risk
  // reusing a locator and overwriting an existing export.
  const uuid = globalThis.crypto?.randomUUID?.();
  if (!uuid) throw new NativeQcError('blocked', 'CRYPTO_UNAVAILABLE', '当前环境缺少 crypto.randomUUID，无法生成唯一的导出路径');
  const suffix = uuid.replace(/-/g, '').slice(0, 8);
  const locator = `exports/${slug}-r${revision}-${suffix}.mkv`;
  if (!EXPORT_LOCATOR.test(locator) || !SAFE_LOCATOR.test(locator)) throw new NativeQcError('fail', 'VALIDATION_FAILED', `导出路径非法：${locator}`);
  return locator;
}

/**
 * Read-only pre-check: an existing output must not be overwritten, and the
 * backend refuses colliding locators anyway. A probe that cannot run at all is
 * not evidence of presence, so it does not block the export.
 */
async function locatorExists(locator: string): Promise<boolean> {
  try {
    await invoke('media_probe', { input: { locator } });
    return true;
  } catch {
    return false;
  }
}

function describeJob(job: JobProgress): string {
  const phase = str(job.phase) ?? '';
  const done = typeof job.completedFrames === 'number' ? job.completedFrames : null;
  const total = typeof job.totalFrames === 'number' ? job.totalFrames : null;
  const frames = done !== null && total !== null && total > 0 ? ` ${done}/${total}` : '';
  return `FFV1 导出中${phase ? ` · ${phase}` : ''}${frames}`;
}

const isTerminal = (job: JobProgress): boolean => {
  const state = (str(job.state) ?? '').toUpperCase();
  return TERMINAL_OK.has(state) || TERMINAL_BAD.has(state);
};

/** What decided the job's terminal state, and how much was actually observed. */
interface JobWaitResult {
  job: JobProgress;
  /** Always `job_status`: progress events never decide a terminal state. */
  source: 'job_status';
  /** Successful `job_status` receipts. */
  polls: number;
  /** `nle://job-progress` payloads for this job (progress text only). */
  events: number;
  subscribed: boolean;
}

/**
 * Waits for the export through `nle://job-progress` events and `job_status`
 * polls. Events give live progress only; `job_status` is the sole authority in
 * every mode, so a terminal event can never stand in for a job_status receipt —
 * a failing or unknown `job_status` is the answer, with no terminal fallback.
 *
 * With `pollOnly` (the `仅轮询 job_status` diagnostic) this run does not
 * subscribe to progress at all.
 */
async function waitForJob(jobId: string, report: (text: string) => void, pollOnly: boolean, stats: { polls: number; events: number; subscribed: boolean }): Promise<JobWaitResult> {
  let unlisten: (() => void) | null = null;
  let wake: (() => void) | null = null;
  let events = 0;
  let polls = 0;
  let subscribed = false;
  stats.polls = 0;
  stats.events = 0;
  stats.subscribed = false;
  if (!pollOnly) {
    try {
      const { listen } = await import('@tauri-apps/api/event');
      unlisten = await listen('nle://job-progress', (event: { payload: unknown }) => {
        const payload = event?.payload;
        if (!isRecord(payload) || payload.jobId !== jobId) return;
        events += 1;
        stats.events = events;
        report(describeJob(payload as JobProgress));
        wake?.();
      });
      subscribed = true;
      stats.subscribed = true;
    } catch {
      // No event channel in this environment: polling alone still decides.
    }
  }
  // The deadline is a timer, not a sampled clock: it is monotonic by
  // construction and cannot be moved by a wall-clock jump. It only decides when
  // to give up; `job_status` stays the sole authority on the job's state.
  let timedOut = false;
  const deadlineTimer = setTimeout(() => {
    timedOut = true;
    wake?.();
  }, JOB_TIMEOUT_MS);
  try {
    for (;;) {
      let status: JobProgress;
      try {
        status = (await invoke('job_status', { input: { jobId } })) as JobProgress;
        polls += 1;
        stats.polls = polls;
      } catch (e) {
        // No terminal fallback, in any mode: an unreadable job_status is the answer.
        throw e;
      }
      if (!isRecord(status)) throw new NativeQcError('blocked', 'JOB_UNAVAILABLE', 'job_status 未返回对象');
      if (str(status.jobId) !== jobId) throw new NativeQcError('fail', 'EXPORT_MISMATCH', 'job_status 回执的 jobId 与提交的作业不一致');
      report(describeJob(status));
      if (isTerminal(status)) return { job: status, source: 'job_status', polls, events, subscribed };
      if (timedOut) throw new NativeQcError('blocked', 'JOB_TIMEOUT', 'FFV1 导出超时，未取得可核对的输出');
      await new Promise<void>((resolve) => {
        const timer = setTimeout(resolve, JOB_POLL_MS);
        wake = () => {
          clearTimeout(timer);
          resolve();
        };
      });
      wake = null;
    }
  } finally {
    clearTimeout(deadlineTimer);
    unlisten?.();
  }
}

// ── audit report ────────────────────────────────────────────────────────────

/** Strips an algorithm prefix so `sha256:ab…` and `ab…` compare as one value. */
function normalizedHash(v: unknown): string | null {
  const raw = str(v);
  if (!raw) return null;
  const body = raw.toLowerCase().replace(/^sha-?256:/, '');
  return /^[0-9a-f]{16,128}$/.test(body) ? body : null;
}

/** The parity frame the audit reported for `timeMicros`, by request or aligned time. */
function parityFrameAt(parity: unknown, timeMicros: string): ParityFrame | null {
  if (!isRecord(parity) || !Array.isArray(parity.frames)) return null;
  const wanted = big(timeMicros);
  if (wanted === null) return null;
  const frames = parity.frames.filter(isRecord) as ParityFrame[];
  const hit = frames.find((f) => big(f.requestedTimeMicros) === wanted) ?? frames.find((f) => big(f.alignedTimeMicros) === wanted);
  return hit ?? null;
}

// ── entry point ─────────────────────────────────────────────────────────────

export async function runNativeQc(args: NativeQcArgs): Promise<NativeQcResult> {
  const { project, clip, canvasId, variantId, timeMicros, subjectBox } = args;
  const pollOnly = args.pollOnly === true;
  const report = (text: string) => {
    try {
      args.onProgress?.(text);
    } catch {
      // A progress sink must never decide the verdict.
    }
  };
  let pin: RenderPin | null = null;
  let frame: DecodedPinnedFrame | null = null;
  let jobId = '';
  const stats = { polls: 0, events: 0, subscribed: false };
  const ev: NativeQcEvidence = {
    status: 'blocked',
    code: null,
    projectId: project.id,
    revision: Number.isInteger(project.revision) ? project.revision : null,
    canvasId,
    variantId,
    timeMicros,
    renderedAtMicros: '',
    snapshotHash: '',
    canvasDigest: null,
    canvasMatchesNative: null,
    registryFrameHash: null,
    nativeFrameHash: '',
    decodedHash: null,
    referenceHash: null,
    auditSnapshotHash: null,
    auditStatus: null,
    auditLocator: null,
    exportLocator: '',
    jobId: '',
    jobTerminalState: '',
    jobTerminalSource: 'none',
    jobStatusPolls: 0,
    progressEvents: 0,
    progressSubscribed: false,
    pollOnly,
    tokenDigest: '',
    tokenEchoes: { frame: false, export: false, audit: false },
  };
  try {
    if (!isDecimal(timeMicros) || BigInt(timeMicros) < 0n) throw new NativeQcError('fail', 'VALIDATION_FAILED', `timeMicros 不是合法的 i64 微秒：${timeMicros}`);
    if (!Number.isInteger(project.revision) || project.revision < 0) throw new NativeQcError('fail', 'VALIDATION_FAILED', '工程修订非法');
    for (const key of ['x', 'y', 'width', 'height'] as const) {
      const v = subjectBox?.[key];
      if (typeof v !== 'number' || !Number.isFinite(v) || v < 0 || v > 1) throw new NativeQcError('fail', 'VALIDATION_FAILED', `subjectBox.${key} 必须是 0..1 的归一化数值`);
    }
    if (subjectBox.width <= 0 || subjectBox.height <= 0 || subjectBox.x + subjectBox.width > 1 || subjectBox.y + subjectBox.height > 1) {
      throw new NativeQcError('fail', 'VALIDATION_FAILED', 'subjectBox 必须是正尺寸且完全落在画面内');
    }
    const box = { x: subjectBox.x, y: subjectBox.y, width: subjectBox.width, height: subjectBox.height };

    // 1. Pin: the identity every later call is bound to — and the registry
    //    record of the exact paint it belongs to.
    report('固定原生快照…');
    const native = await loadNativeRender();
    const acquired = await acquirePin(native, { projectId: project.id, revision: project.revision, canvasId, variantId, timeMicros });
    pin = acquired.pin;
    ev.snapshotHash = pin.snapshotHash;
    const digestOf = typeof native.tokenDigestOf === 'function' ? native.tokenDigestOf : null;
    if (!digestOf) throw new NativeQcError('blocked', 'PIN_UNAVAILABLE', '渲染模块未提供 tokenDigestOf，无法在不暴露 token 的前提下核对回执');
    const pinTokenDigest = await digestOf(pin.snapshotToken);
    ev.tokenDigest = pinTokenDigest;

    // 1b. Canvas evidence of that same paint: the Program must have hashed the
    //     backing bytes it actually put on screen.
    const record = acquired.record;
    if (!record || typeof record.canvasDigest !== 'string' || record.canvasDigest.length === 0) {
      throw new NativeQcError('blocked', 'CANVAS_EVIDENCE_MISSING', '节目画面未提供该帧的画布后备字节摘要，质检不能声称画布与原生帧一致');
    }
    ev.canvasDigest = record.canvasDigest;
    ev.canvasMatchesNative = record.canvasMatchesNative === true;
    ev.registryFrameHash = str(record.rgbaHash);
    const digestBody = normalizedHash(record.canvasDigest);
    const digestMatchesRegistry = digestBody !== null && digestBody === normalizedHash(ev.registryFrameHash);
    if (digestBody === null) throw new NativeQcError('fail', 'CANVAS_DIGEST_MISMATCH', '画布后备字节摘要不是可核对的 SHA-256');
    if (!ev.canvasMatchesNative || !digestMatchesRegistry) {
      // A non-opaque native frame read back through a premultiplied canvas store
      // is lossy: the mismatch cannot be proven either way, so it blocks. An
      // opaque frame (or an unreported opacity) that does not match is a real
      // contradiction and fails.
      if (record.nativeOpaque === false) {
        throw new NativeQcError('blocked', 'CANVAS_PROOF_UNAVAILABLE', '非不透明原生帧的画布回读受预乘 alpha 往返影响，无法证明与原生帧一致');
      }
      throw new NativeQcError('fail', 'CANVAS_DIGEST_MISMATCH', '画布后备字节的 SHA-256 与该帧原生像素哈希不一致');
    }

    // 2. The native frame whose RGBA hash the export has to reproduce. The
    //    export decodes whole frames on the project grid, so the frame the
    //    parity sample can be attributed to is the grid frame containing the
    //    requested time. Fail closed: when that grid time is not exactly the
    //    Program time, no export frame belongs to the painted frame.
    const capture = captureOptions(clip, canvasId, variantId, timeMicros, pin.revision);
    const gridTime = exportGridTime(clip, capture.startMicros as string, timeMicros, project);
    if (gridTime === null) throw new NativeQcError('blocked', 'PARITY_UNAVAILABLE', '请求时间不在导出范围或时间基不可用，无法确定导出帧');
    if (gridTime !== timeMicros) {
      throw new NativeQcError('blocked', 'GRID_TIME_MISMATCH', `导出帧网格时间 ${gridTime}µs 与节目画面时间 ${timeMicros}µs 不一致，拒绝归因`);
    }
    const renderedAt = timeMicros;
    report('渲染原生帧…');
    frame = await native.renderPinnedFrame(pin, renderedAt);
    ev.renderedAtMicros = renderedAt;
    ev.nativeFrameHash = frame.rgbaHash;
    if (frame.revision !== pin.revision || frame.snapshotHash !== pin.snapshotHash || frame.timeMicros !== renderedAt) {
      throw new NativeQcError('fail', 'SNAPSHOT_MISMATCH', '帧回执与 pin 不一致');
    }
    const frameTokenDigest = typeof frame.tokenDigest === 'string' ? frame.tokenDigest : '';
    if (!frameTokenDigest) throw new NativeQcError('blocked', 'TOKEN_ECHO_MISSING', '帧回执未提供 token 摘要，无法核对');
    ev.tokenEchoes.frame = frameTokenDigest === pinTokenDigest;
    if (!ev.tokenEchoes.frame) throw new NativeQcError('fail', 'SNAPSHOT_MISMATCH', '帧回执的 token 摘要与 pin 不一致');
    // Same pin, same time ⇒ the same native bytes the Program painted.
    if (normalizedHash(ev.registryFrameHash) !== normalizedHash(frame.rgbaHash)) {
      throw new NativeQcError('fail', 'SNAPSHOT_MISMATCH', '节目画面登记的原生帧哈希与重新渲染的帧不一致');
    }

    // 3. FFV1 export of the same range, at the same revision.
    const locator = exportLocator(clip, pin.revision);
    ev.exportLocator = locator;
    if (await locatorExists(locator)) throw new NativeQcError('blocked', 'LOCATOR_EXISTS', `导出路径已存在，拒绝覆盖：${locator}`);
    report('提交 FFV1 导出…');
    const spec: Record<string, unknown> = { locator, startMicros: capture.startMicros, endMicros: capture.endMicros, canvasId, profile: 'ffv1' };
    if (variantId !== null) spec.variantId = variantId;
    const started = await invoke('start_exports', { input: { expectedRevision: pin.revision, exports: [spec] }, snapshotToken: pin.snapshotToken });
    // Fail closed: the export session must echo the very pin it was started with, or its job proves nothing.
    const startedRecord = isRecord(started) ? started : {};
    const startedHash = str(startedRecord.snapshotHash);
    const startedToken = str(startedRecord.snapshotToken);
    if (startedHash !== pin.snapshotHash) {
      throw new NativeQcError(startedHash === null ? 'blocked' : 'fail', 'SNAPSHOT_MISMATCH', '导出会话未回显 pin 的 snapshotHash');
    }
    if (startedToken === null) throw new NativeQcError('blocked', 'TOKEN_ECHO_MISSING', '导出会话未回显 snapshotToken');
    const exportTokenDigest = await digestOf(startedToken);
    ev.tokenEchoes.export = exportTokenDigest === pinTokenDigest;
    if (!ev.tokenEchoes.export) throw new NativeQcError('fail', 'SNAPSHOT_MISMATCH', '导出会话的 token 摘要与 pin 不一致');
    if (typeof startedRecord.revision !== 'number') throw new NativeQcError('blocked', 'EXPORT_RECEIPT_INCOMPLETE', '导出会话未回显 revision');
    if (startedRecord.revision !== pin.revision) {
      throw new NativeQcError('fail', 'REVISION_CONFLICT', '导出会话修订与 pin 不一致');
    }
    const ids = isRecord(started) && Array.isArray(started.jobIds) ? started.jobIds : [];
    jobId = str(ids[0]) ?? (isRecord(started) ? (str(started.jobId) ?? str(started.id) ?? '') : '');
    if (!jobId) throw new NativeQcError('blocked', 'JOB_UNAVAILABLE', 'start_exports 未返回 jobId');
    ev.jobId = jobId;

    // 4. Wait for the export; progress events are advisory, job_status decides.
    const waited = await waitForJob(jobId, report, pollOnly, stats);
    const job = waited.job;
    ev.jobTerminalSource = waited.source;
    const state = (str(job.state) ?? '').toUpperCase();
    ev.jobTerminalState = state;
    if (!TERMINAL_OK.has(state)) {
      const err = isRecord(job.error) ? `${str(job.error.code) ?? ''} ${str(job.error.message) ?? ''}`.trim() : '';
      throw new NativeQcError('fail', 'EXPORT_FAILED', `FFV1 导出未成功（${state || '未知状态'}）${err ? `：${err}` : ''}`);
    }
    // Accountable job fields the native `media.export.status` item really carries.
    if (str(job.projectId) === null || typeof job.revision !== 'number' || str(job.locator) === null) {
      throw new NativeQcError('blocked', 'JOB_RECEIPT_INCOMPLETE', 'job_status 回执缺少 projectId / revision / locator，无法归因');
    }
    if (str(job.projectId) !== project.id) throw new NativeQcError('fail', 'SNAPSHOT_MISMATCH', '导出工程与 pin 不一致');
    if (job.revision !== pin.revision) throw new NativeQcError('fail', 'REVISION_CONFLICT', '导出修订与 pin 不一致');
    if (str(job.locator) !== locator) throw new NativeQcError('fail', 'EXPORT_MISMATCH', '导出回执 locator 与请求不一致');
    const written = isRecord(job.result) ? str(job.result.relativePath) : null;
    if (written === null) throw new NativeQcError('blocked', 'JOB_RECEIPT_INCOMPLETE', 'job_status 回执缺少 result.relativePath，无法定位导出文件');
    if (written !== locator) throw new NativeQcError('fail', 'EXPORT_MISMATCH', `导出回执路径与请求不一致：${written}`);

    // 5. Native audit on the same pin, same capture window, same subject box.
    report('原生质量审计…');
    const auditInput: Record<string, unknown> = { capture, exportLocator: locator, exportProfile: 'ffv1', exportStartMicros: capture.startMicros, subjectBox: box };
    if (Array.isArray(capture.timesMicros)) auditInput.exportTimesMicros = capture.timesMicros;
    const receipt = (await invoke('quality_audit', { input: auditInput, snapshotToken: pin.snapshotToken, exportJobId: jobId })) as AuditReceipt;
    if (!isRecord(receipt) || !isRecord(receipt.audit)) throw new NativeQcError('blocked', 'AUDIT_UNAVAILABLE', 'quality_audit 未返回 audit 报告');
    const auditToken = str(receipt.snapshotToken);
    if (auditToken === null) throw new NativeQcError('blocked', 'TOKEN_ECHO_MISSING', '审计回执未回显 snapshotToken');
    const auditTokenDigest = await digestOf(auditToken);
    ev.tokenEchoes.audit = auditTokenDigest === pinTokenDigest;
    if (!ev.tokenEchoes.audit) throw new NativeQcError('fail', 'SNAPSHOT_MISMATCH', '审计回执的 token 摘要与 pin 不一致');
    const receiptHash = str(receipt.snapshotHash);
    if (receiptHash === null) throw new NativeQcError('blocked', 'AUDIT_UNAVAILABLE', '审计回执缺少 snapshotHash');
    ev.auditSnapshotHash = receiptHash;
    if (receiptHash !== pin.snapshotHash) throw new NativeQcError('fail', 'SNAPSHOT_MISMATCH', '审计回执的快照与 pin 不一致');
    // The pinned audit echoes the job it verified; native emits all three.
    const auditJobId = str(receipt.exportJobId);
    if (auditJobId === null) throw new NativeQcError('blocked', 'AUDIT_UNAVAILABLE', '审计回执缺少 exportJobId');
    if (auditJobId !== jobId) throw new NativeQcError('fail', 'EXPORT_MISMATCH', '审计回执的 exportJobId 与提交的作业不一致');
    const auditExportLocator = str(receipt.exportLocator);
    if (auditExportLocator === null) throw new NativeQcError('blocked', 'AUDIT_UNAVAILABLE', '审计回执缺少 exportLocator');
    if (auditExportLocator !== locator) throw new NativeQcError('fail', 'EXPORT_MISMATCH', '审计回执的 exportLocator 与请求不一致');
    const auditExportSnapshot = str(receipt.exportSnapshotHash);
    if (auditExportSnapshot === null) throw new NativeQcError('blocked', 'AUDIT_UNAVAILABLE', '审计回执缺少 exportSnapshotHash');
    if (auditExportSnapshot !== pin.snapshotHash) {
      throw new NativeQcError('fail', 'SNAPSHOT_MISMATCH', '导出作业所属快照与 pin 不一致');
    }
    const auditLocator = str(receipt.relativePath);
    if (auditLocator === null) throw new NativeQcError('blocked', 'AUDIT_UNAVAILABLE', '审计回执缺少 relativePath，无法定位审计文件');
    ev.auditLocator = auditLocator;

    // 6. Read the report's actual fields and compare them with the native frame.
    report('核对导出解码哈希…');
    const audit = receipt.audit;
    if (str(audit.projectId) !== project.id || audit.revision !== pin.revision) {
      throw new NativeQcError('fail', 'SNAPSHOT_MISMATCH', '审计报告的工程或修订与 pin 不一致');
    }
    ev.auditStatus = str(audit.status);
    const checks = Array.isArray(audit.checks) ? (audit.checks.filter(isRecord) as AuditCheck[]) : [];
    if (checks.length === 0) throw new NativeQcError('blocked', 'AUDIT_UNAVAILABLE', '审计报告没有任何检查项');
    const parityReport = receipt.exportParity as ParityReport;
    const parity = parityFrameAt(parityReport, timeMicros);
    if (!parity) throw new NativeQcError('blocked', 'PARITY_UNAVAILABLE', `审计未返回 ${timeMicros}µs 的导出解码帧`);
    // Parity report echoes native emits (`export_parity`): snapshot, locator, frame coords.
    const paritySnapshot = str(parityReport.snapshotHash);
    if (paritySnapshot === null) throw new NativeQcError('blocked', 'PARITY_UNAVAILABLE', '导出比对报告缺少 snapshotHash');
    if (paritySnapshot !== pin.snapshotHash) throw new NativeQcError('fail', 'SNAPSHOT_MISMATCH', '导出比对报告的快照与 pin 不一致');
    const parityLocator = str(parityReport.exportLocator);
    if (parityLocator === null) throw new NativeQcError('blocked', 'PARITY_UNAVAILABLE', '导出比对报告缺少 exportLocator');
    if (parityLocator !== locator) throw new NativeQcError('fail', 'EXPORT_MISMATCH', '导出比对报告的 exportLocator 与请求不一致');
    if (!isDecimal(parity.alignedTimeMicros) || big(parity.alignedTimeMicros) !== BigInt(timeMicros)) {
      throw new NativeQcError('blocked', 'PARITY_FRAME_UNKNOWN', `导出帧对齐时间 ${String(parity.alignedTimeMicros)} 与节目画面时间 ${timeMicros} 不一致或缺失，无法归因`);
    }
    if (!isDecimal(parity.requestedTimeMicros) || big(parity.requestedTimeMicros) !== BigInt(timeMicros)) {
      throw new NativeQcError('blocked', 'PARITY_FRAME_UNKNOWN', `导出帧请求时间 ${String(parity.requestedTimeMicros)} 与当前时间 ${timeMicros} 不一致或缺失，无法归因`);
    }
    if (parity.ptsWithinContainerTick !== true) throw new NativeQcError('blocked', 'PARITY_FRAME_UNKNOWN', '导出帧未回显 ptsWithinContainerTick=true，无法归因');
    if (str(parity.decodedHash) === null || str(parity.referenceHash) === null) {
      throw new NativeQcError('blocked', 'PARITY_UNAVAILABLE', '导出帧缺少 decodedHash 或 referenceHash');
    }
    ev.decodedHash = str(parity.decodedHash);
    ev.referenceHash = str(parity.referenceHash);
    // All sides must carry exactly the expected current-time hash: the native
    // frame that was just rendered, the decoded export frame and the audit's
    // own reference. No prefix tolerance, no fuzzy match, no missing side.
    const expectedHash = normalizedHash(frame.rgbaHash);
    if (expectedHash === null) throw new NativeQcError('blocked', 'PARITY_UNAVAILABLE', '原生帧 rgbaHash 不是可核对的 SHA-256');
    const decodedOk = normalizedHash(parity.decodedHash) === expectedHash;
    const referenceOk = normalizedHash(parity.referenceHash) === expectedHash;
    const failedChecks = checks.filter((c) => c.status === 'fail');
    const blockedChecks = checks.filter((c) => c.status === 'blocked');

    let status: NativeQcStatus;
    if (!decodedOk || !referenceOk) status = 'fail';
    else if (failedChecks.length > 0 || str(audit.status) === 'fail') status = 'fail';
    else if (blockedChecks.length > 0 || str(audit.status) !== 'pass') status = 'blocked';
    else status = 'pass';

    const first = failedChecks[0] ?? blockedChecks[0];
    report(status === 'pass' ? '原生质检通过：导出解码帧与原生帧哈希一致。' : `原生质检${status === 'fail' ? '未通过' : '受阻'}：${str(first?.checkId) ?? (decodedOk && referenceOk ? (str(audit.status) ?? '未知') : '导出帧哈希与原生帧不一致')}`);
    ev.status = status;
    return { status, snapshotHash: pin.snapshotHash, rgbaHash: frame.rgbaHash, jobId, evidence: finalizeEvidence(ev, stats) };
  } catch (e) {
    const { status, text } = classify(e);
    report(`原生质检${status === 'fail' ? '未通过' : '受阻'}：${text}`);
    ev.status = status;
    ev.code = e instanceof NativeQcError ? e.code : isRecord(e) && typeof e.code === 'string' ? e.code : null;
    return { status, snapshotHash: pin?.snapshotHash ?? '', rgbaHash: frame?.rgbaHash ?? '', jobId, evidence: finalizeEvidence(ev, stats) };
  }
}

/** Copies the observed counters into the evidence; nothing is invented. */
function finalizeEvidence(ev: NativeQcEvidence, stats: { polls: number; events: number; subscribed: boolean }): NativeQcEvidence {
  return { ...ev, jobStatusPolls: stats.polls, progressEvents: stats.events, progressSubscribed: stats.subscribed };
}

/** A missing capability blocks; contradictory or malformed evidence fails. */
function classify(e: unknown): { status: 'fail' | 'blocked'; text: string } {
  if (e instanceof NativeQcError) return { status: e.status, text: e.message };
  const code = isRecord(e) && typeof e.code === 'string' ? e.code : null;
  const message = isRecord(e) && typeof e.message === 'string' ? e.message : e instanceof Error ? e.message : String(e);
  const text = code ? `${code}：${message}` : message;
  if (code === null) return { status: 'blocked', text };
  if (UNAVAILABLE.has(code) || code.startsWith('UNSUPPORTED') || /not found|not registered|unsupported/i.test(message)) return { status: 'blocked', text };
  return { status: 'fail', text };
}
