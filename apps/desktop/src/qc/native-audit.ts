/**
 * Native QC (C06): one pinned native frame, one FFV1 export and one native
 * `quality_audit`, all bound to the same Program pin.
 *
 * Order of evidence, and why each step is required:
 *   1. paint   — bind the run to the exact paint in the Program registry.
 *   2. frame   — verify the native RGBA hash for that paint's pin and time.
 *   3. export  — start a fresh FFV1 export at the Program time.
 *   4. audit   — sample adjacent global frames in the selected clip and
 *                request export parity only at the Program time.
 *   5. compare — match both parity hashes to the native frame's RGBA hash.
 *
 * A pass is only reported when every one of those was actually observed. A
 * missing command, an expired pin, a missing parity frame or an unreadable
 * hash yields `blocked`; contradictory evidence yields `fail`. Nothing here
 * assumes a pass, and nothing falls back to another canvas, variant or revision.
 */
import { invoke } from '@tauri-apps/api/core';
import { formatI64Micros, parseI64Micros, type MgClip, type Project, type SubjectEvidence, type SubjectEvidenceMode, type VariantSelection } from '@next-nle/contracts';
import { getProgramFrameRecord, getProgramPaintId, renderPinnedFrame, tokenDigestOf, type DecodedPinnedFrame, type ProgramPinQuery, type RenderPin } from '../bridge/native-render';
import { SAFE_LOCATOR } from '../bridge/types';
import { locateClip } from '../inspector/clip-model';
import { subjectEvidenceFor, type SubjectEvidenceRequest } from './subject-evidence';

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
  /** Evidence class the caller submitted (`missing` until it is validated). */
  subjectEvidence: SubjectEvidenceMode;
  /** Evidence class the native audit actually reported; absent until an audit ran. */
  subjectEvidenceObserved?: SubjectEvidenceMode;
}

export interface NativeQcArgs {
  /** Project and clip resolved for the Program variant. */
  project: Project;
  clip: MgClip;
  canvasId: string;
  variantId: string | null;
  /** Paint observed by the caller when it started this run. */
  paintId?: number;
  signal?: AbortSignal;
  /** Absolute timeline position, decimal i64 microseconds. */
  timeMicros: string;
  /**
   * Legacy normalized subject box (0..1 of the canvas), exactly x/y/width/height.
   * Mutually exclusive with `subjectEvidence`; it is a reviewed human
   * measurement and is reported as `manual` evidence.
   */
  subjectBox?: { x: number; y: number; width: number; height: number };
  /**
   * M3 discriminated evidence. `approved_anchor` carries only an anchor id, so
   * no UI rectangle can ever impersonate an approved bbox.
   */
  subjectEvidence?: SubjectEvidence;
  onProgress?: (text: string) => void;
  /**
   * Diagnostic `仅轮询 job_status`: this run does not subscribe to
   * `nle://job-progress` at all and never falls back to an event.
   */
  pollOnly?: boolean;
  /**
   * v1.3 waveform opt-in for the capture window (`CaptureOptions.waveform`).
   * Omitted or `false` keeps the legacy wire shape byte-identical; `true` adds
   * the bottom waveform strip and its `motionWindows[].waveform` metadata.
   */
  waveform?: boolean;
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
  subjectEvidence?: unknown;
}

interface AuditReceipt {
  audit?: unknown;
  capture?: unknown;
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
const EVIDENCE_MODES = new Set(['approved_anchor', 'manual', 'heuristic', 'missing']);
const isDecimal = (v: unknown): v is string => typeof v === 'string' && DECIMAL.test(v);
const str = (v: unknown): string | null => (typeof v === 'string' && v.length > 0 ? v : null);

function big(v: unknown): bigint | null {
  if (!isDecimal(v)) return null;
  try {
    return parseI64Micros(v);
  } catch {
    return null;
  }
}

// ── capture / export inputs ─────────────────────────────────────────────────

/** Public copy of the exact adjacent-frame sampling used by NativeQc capture. */
export function captureTimesForClip(clip: Pick<MgClip, 'id' | 'startMicros' | 'durationMicros'>, fps: Project['timebase']['fps'], renderedAt: string): string[] {
  const start = big(clip.startMicros);
  const duration = big(clip.durationMicros);
  const end = start === null || duration === null ? null : big((start + duration).toString());
  if (start === null || start < 0n || end === null || end <= start) {
    throw new NativeQcError('fail', 'VALIDATION_FAILED', '片段的起止时间不是合法的 i64 微秒');
  }
  const at = parseI64Micros(renderedAt);
  if (at < start || at >= end) throw new NativeQcError('blocked', 'PARITY_UNAVAILABLE', '节目画面时间超出所选片段范围');
  if (!fps || !Number.isSafeInteger(fps.numerator) || !Number.isSafeInteger(fps.denominator) || fps.numerator <= 0 || fps.denominator <= 0) {
    throw new NativeQcError('blocked', 'PARITY_UNAVAILABLE', '时间基不可用，无法确定节目画面帧');
  }
  const numerator = BigInt(fps.numerator);
  const denominator = 1_000_000n * BigInt(fps.denominator);
  if (numerator > denominator) throw new NativeQcError('blocked', 'INVALID_ARGUMENTS', '时间基超出微秒帧网格精度');
  const frameAt = (time: bigint) => (time * numerator) / denominator;
  const frameStart = (index: bigint) => (index * denominator + numerator - 1n) / numerator;
  const selected = frameAt(at);
  if (frameStart(selected).toString() !== renderedAt) {
    throw new NativeQcError('blocked', 'GRID_TIME_MISMATCH', `节目画面时间 ${renderedAt}µs 不在全局帧网格上`);
  }
  const first = start === 0n ? 0n : frameAt(start - 1n) + 1n;
  const last = frameAt(end - 1n);
  if (last <= first) throw new NativeQcError('blocked', 'INSUFFICIENT_CAPTURE_SAMPLES', '所选片段内不足两个相邻帧，无法测量画面变化');
  let from = selected > first ? selected - 1n : first;
  if (from + 2n > last) from = last - 2n > first ? last - 2n : first;
  const timesMicros: string[] = [];
  for (let index = from; index <= last && index < from + 3n; index += 1n) {
    timesMicros.push(formatI64Micros(frameStart(index)));
  }
  return timesMicros;
}

/** Audits up to three consecutive global frame starts inside the clip. */
function captureOptions(clip: MgClip, fps: Project['timebase']['fps'], renderedAt: string, pin: RenderPin, waveform = false) {
  const start = big(clip.startMicros);
  const duration = big(clip.durationMicros);
  const end = start === null || duration === null ? null : big((start + duration).toString());
  if (start === null || start < 0n || end === null || end <= start) {
    throw new NativeQcError('fail', 'VALIDATION_FAILED', '片段的起止时间不是合法的 i64 微秒');
  }
  const at = parseI64Micros(renderedAt);
  if (at < start || at >= end) throw new NativeQcError('blocked', 'PARITY_UNAVAILABLE', '节目画面时间超出所选片段范围');
  if (!fps || !Number.isSafeInteger(fps.numerator) || !Number.isSafeInteger(fps.denominator) || fps.numerator <= 0 || fps.denominator <= 0) {
    throw new NativeQcError('blocked', 'PARITY_UNAVAILABLE', '时间基不可用，无法确定节目画面帧');
  }
  const numerator = BigInt(fps.numerator);
  const denominator = 1_000_000n * BigInt(fps.denominator);
  if (numerator > denominator) throw new NativeQcError('blocked', 'PARITY_UNAVAILABLE', '时间基超出微秒帧网格精度');
  const frameAt = (time: bigint) => (time * numerator) / denominator;
  const frameStart = (index: bigint) => (index * denominator + numerator - 1n) / numerator;
  const selected = frameAt(at);
  if (frameStart(selected).toString() !== renderedAt) {
    throw new NativeQcError('blocked', 'GRID_TIME_MISMATCH', `节目画面时间 ${renderedAt}µs 不在全局帧网格上`);
  }

  // Clip boundaries can cut through a frame. Keep every sample inside [start, end).
  const first = start === 0n ? 0n : frameAt(start - 1n) + 1n;
  const last = frameAt(end - 1n);
  if (last <= first) throw new NativeQcError('blocked', 'INSUFFICIENT_CAPTURE_SAMPLES', '所选片段内不足两个相邻帧，无法测量画面变化');
  let from = selected > first ? selected - 1n : first;
  if (from + 2n > last) from = last - 2n > first ? last - 2n : first;
  const timesMicros: string[] = [];
  for (let index = from; index <= last && index < from + 3n; index += 1n) {
    timesMicros.push(formatI64Micros(frameStart(index)));
  }
  return {
    clipId: clip.id,
    startMicros: clip.startMicros,
    endMicros: formatI64Micros(end),
    timesMicros,
    canvasId: pin.canvasId,
    expectedRevision: pin.revision,
    ...(pin.variantId === null ? {} : { variantId: pin.variantId }),
    ...(waveform ? { waveform: true } : {}),
  };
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
async function waitForJob(jobId: string, report: (text: string) => void, pollOnly: boolean, stats: { polls: number; events: number; subscribed: boolean }, assertCurrent: () => void): Promise<JobWaitResult> {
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
      assertCurrent();
      const status = (await invoke('job_status', { input: { jobId } })) as JobProgress;
      polls += 1;
      stats.polls = polls;
      assertCurrent();
      if (!isRecord(status)) throw new NativeQcError('blocked', 'JOB_UNAVAILABLE', 'job_status 未返回对象');
      if (str(status.jobId) !== jobId) throw new NativeQcError('fail', 'EXPORT_MISMATCH', 'job_status 回执的 jobId 与提交的作业不一致');
      report(describeJob(status));
      assertCurrent();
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

/** The unique parity frame explicitly requested at the selected Program time. */
function parityFrameAt(parity: unknown, timeMicros: string): ParityFrame | null {
  if (!isRecord(parity) || !Array.isArray(parity.frames)) return null;
  const matches = parity.frames.filter((frame): frame is ParityFrame => isRecord(frame) && frame.requestedTimeMicros === timeMicros);
  return matches.length === 1 ? matches[0] ?? null : null;
}

// ── entry point ─────────────────────────────────────────────────────────────

export async function runNativeQc(args: NativeQcArgs): Promise<NativeQcResult> {
  const { project, clip, canvasId, variantId, timeMicros } = args;
  const subjectBox = args.subjectBox;
  const requestedEvidence = args.subjectEvidence;
  const identity: ProgramPinQuery = { projectId: project.id, revision: project.revision, canvasId, variantId, timeMicros };
  let paintId = args.paintId;
  const isCurrent = () => !args.signal?.aborted && (paintId === undefined || getProgramPaintId(identity) === paintId);
  const stalePaint = () => new NativeQcError('blocked', 'PROGRAM_PAINT_CHANGED', '节目画面或质检输入已变化，需要重新运行');
  const assertCurrent = () => {
    if (!isCurrent()) throw stalePaint();
  };
  const pollOnly = args.pollOnly === true;
  let pin: RenderPin | null = null;
  const redact = (text: string) => pin ? text.replaceAll(pin.snapshotToken, '[redacted]') : text;
  const report = (text: string) => {
    if (!isCurrent()) return;
    try {
      args.onProgress?.(redact(text));
    } catch {
      // A progress sink must never decide the verdict.
    }
  };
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
    subjectEvidence: 'missing',
  };
  try {
    // Evidence is resolved before anything leaves the renderer: a blocked
    // request never reaches the audit and never substitutes a box.
    if (subjectBox !== undefined && requestedEvidence !== undefined) {
      throw new NativeQcError('blocked', 'SUBJECT_EVIDENCE_CONFLICT', 'legacy subjectBox 与 M3 subjectEvidence 不能同时提交');
    }
    let subjectSelector: { subjectBox: { x: number; y: number; width: number; height: number } } | { subjectEvidence: SubjectEvidence };
    if (requestedEvidence !== undefined) {
      let resolved: SubjectEvidence;
      try {
        const selection: VariantSelection = variantId === null ? { kind: 'base' } : { kind: 'single', variantId };
        resolved = subjectEvidenceFor(requestedEvidence as SubjectEvidenceRequest, { project, canvasId, selection, micros: timeMicros });
      } catch (e) {
        const code = isRecord(e) && typeof e.code === 'string' ? e.code : 'SUBJECT_EVIDENCE_INVALID';
        throw new NativeQcError('blocked', code, isRecord(e) && typeof e.message === 'string' ? e.message : code);
      }
      ev.subjectEvidence = resolved.mode === 'approved_anchor' ? 'approved_anchor' : 'manual';
      subjectSelector = { subjectEvidence: resolved };
    } else if (subjectBox !== undefined) {
      for (const key of ['x', 'y', 'width', 'height'] as const) {
        const v = subjectBox[key];
        if (typeof v !== 'number' || !Number.isFinite(v) || v < 0 || v > 1) throw new NativeQcError('fail', 'VALIDATION_FAILED', `subjectBox.${key} 必须是 0..1 的归一化数值`);
      }
      if (subjectBox.width <= 0 || subjectBox.height <= 0 || subjectBox.x + subjectBox.width > 1 || subjectBox.y + subjectBox.height > 1) {
        throw new NativeQcError('fail', 'VALIDATION_FAILED', 'subjectBox 必须是正尺寸且完全落在画面内');
      }
      ev.subjectEvidence = 'manual';
      subjectSelector = { subjectBox: { x: subjectBox.x, y: subjectBox.y, width: subjectBox.width, height: subjectBox.height } };
    } else {
      throw new NativeQcError('blocked', 'SUBJECT_EVIDENCE_MISSING', '未选择主体证据：既没有已批准锚点，也没有显式的人工框');
    }

    assertCurrent();
    const at = big(timeMicros);
    if (at === null || at < 0n) throw new NativeQcError('fail', 'VALIDATION_FAILED', `timeMicros 不是合法的 i64 微秒：${timeMicros}`);
    if (!Number.isInteger(project.revision) || project.revision < 0) throw new NativeQcError('fail', 'VALIDATION_FAILED', '工程修订非法');

    // Bind the run to the verified paint before the first await.
    const record = getProgramFrameRecord(identity);
    if (!record) throw new NativeQcError('blocked', 'PIN_UNAVAILABLE', `节目画面当前没有 ${timeMicros}µs 的原生快照 pin`);
    paintId = record.paintId;
    pin = record.pin;
    ev.snapshotHash = pin.snapshotHash;
    report('核对节目画面快照…');
    assertCurrent();
    const pinTokenDigest = await tokenDigestOf(pin.snapshotToken);
    assertCurrent();
    ev.tokenDigest = pinTokenDigest;

    if (!record.canvasDigest) {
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

    const location = locateClip(project, clip.id);
    const currentClip = location?.clip;
    if (currentClip?.type !== 'mg' || location?.track.muted || currentClip.startMicros !== clip.startMicros || currentClip.durationMicros !== clip.durationMicros) {
      throw new NativeQcError('blocked', 'CLIP_UNAVAILABLE', '所选片段已变化，或未出现在当前节目画面中');
    }
    const renderedAt = record.timeMicros;
    const capture = captureOptions(currentClip, project.timebase?.fps, renderedAt, pin, args.waveform === true);
    report('渲染原生帧…');
    assertCurrent();
    frame = await renderPinnedFrame(pin, renderedAt);
    assertCurrent();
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
    if (record.width !== frame.width || record.height !== frame.height || normalizedHash(ev.registryFrameHash) !== normalizedHash(frame.rgbaHash)) {
      throw new NativeQcError('fail', 'SNAPSHOT_MISMATCH', '节目画面登记的原生帧尺寸或哈希与重新渲染的帧不一致');
    }

    const locator = exportLocator(clip, pin.revision);
    ev.exportLocator = locator;
    if (await locatorExists(locator)) throw new NativeQcError('blocked', 'LOCATOR_EXISTS', `导出路径已存在，拒绝覆盖：${locator}`);
    report('提交 FFV1 导出…');
    // Native FFV1 uses a grid relative to its start. Frame zero therefore
    // lands exactly on this paint, including rounded 30000/1001 boundaries.
    const spec = { locator, startMicros: renderedAt, endMicros: capture.endMicros, canvasId, profile: 'ffv1', ...(variantId === null ? {} : { variantId }) };
    assertCurrent();
    const started = await invoke('start_exports', { input: { expectedRevision: pin.revision, exports: [spec] }, snapshotToken: pin.snapshotToken });
    assertCurrent();
    // Fail closed: the export session must echo the very pin it was started with, or its job proves nothing.
    const startedRecord = isRecord(started) ? started : {};
    const startedHash = str(startedRecord.snapshotHash);
    const startedToken = str(startedRecord.snapshotToken);
    if (startedHash !== pin.snapshotHash) {
      throw new NativeQcError(startedHash === null ? 'blocked' : 'fail', 'SNAPSHOT_MISMATCH', '导出会话未回显 pin 的 snapshotHash');
    }
    if (startedToken === null) throw new NativeQcError('blocked', 'TOKEN_ECHO_MISSING', '导出会话未回显 snapshotToken');
    const exportTokenDigest = await tokenDigestOf(startedToken);
    assertCurrent();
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
    const waited = await waitForJob(jobId, report, pollOnly, stats, assertCurrent);
    assertCurrent();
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

    report('原生质量审计…');
    const auditInput = { capture, exportLocator: locator, exportProfile: 'ffv1', exportStartMicros: spec.startMicros, exportTimesMicros: [renderedAt], ...subjectSelector };
    assertCurrent();
    const receipt = (await invoke('quality_audit', { input: auditInput, snapshotToken: pin.snapshotToken, exportJobId: jobId })) as AuditReceipt;
    assertCurrent();
    if (!isRecord(receipt) || !isRecord(receipt.audit)) throw new NativeQcError('blocked', 'AUDIT_UNAVAILABLE', 'quality_audit 未返回 audit 报告');
    const auditToken = str(receipt.snapshotToken);
    if (auditToken === null) throw new NativeQcError('blocked', 'TOKEN_ECHO_MISSING', '审计回执未回显 snapshotToken');
    const auditTokenDigest = await tokenDigestOf(auditToken);
    assertCurrent();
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
    // The evidence class is what the native check reports, never what the UI claimed.
    const observed = new Set<SubjectEvidenceMode>();
    for (const check of checks) {
      const value = check.subjectEvidence;
      if (typeof value === 'string' && EVIDENCE_MODES.has(value)) observed.add(value as SubjectEvidenceMode);
    }
    if (observed.size > 1) throw new NativeQcError('blocked', 'SUBJECT_EVIDENCE_INCONSISTENT', '审计报告对主体证据类别给出了互相矛盾的结论');
    ev.subjectEvidenceObserved = observed.size === 1 ? [...observed][0]! : 'missing';
    if (ev.subjectEvidence === 'approved_anchor' && ev.subjectEvidenceObserved !== 'approved_anchor') {
      throw new NativeQcError('blocked', 'SUBJECT_EVIDENCE_NOT_APPROVED', `原生审计报告的主体证据是 ${ev.subjectEvidenceObserved}，不能声称已批准锚点`);
    }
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
    if (parity.alignedTimeMicros !== renderedAt) {
      throw new NativeQcError('blocked', 'PARITY_FRAME_UNKNOWN', `导出帧对齐时间 ${String(parity.alignedTimeMicros)} 与节目画面时间 ${renderedAt} 不一致或缺失，无法归因`);
    }
    if (parity.ptsWithinContainerTick !== true) throw new NativeQcError('blocked', 'PARITY_FRAME_UNKNOWN', '导出帧未回显 ptsWithinContainerTick=true，无法归因');
    if (str(parity.decodedHash) === null || str(parity.referenceHash) === null) {
      throw new NativeQcError('blocked', 'PARITY_UNAVAILABLE', '导出帧缺少 decodedHash 或 referenceHash');
    }
    ev.decodedHash = str(parity.decodedHash);
    ev.referenceHash = str(parity.referenceHash);
    if (!isRecord(receipt.capture) || receipt.capture.candidateFrameCount !== capture.timesMicros.length) {
      throw new NativeQcError('blocked', 'INSUFFICIENT_CAPTURE_SAMPLES', '原生审计未确认所请求的相邻帧样本数');
    }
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
    assertCurrent();
    ev.status = status;
    return { status, snapshotHash: pin.snapshotHash, rgbaHash: frame.rgbaHash, jobId, evidence: finalizeEvidence(ev, stats) };
  } catch (e) {
    const error = isCurrent() ? e : stalePaint();
    const { status, text } = classify(error);
    report(`原生质检${status === 'fail' ? '未通过' : '受阻'}：${text}`);
    ev.status = status;
    ev.code = isRecord(error) && typeof error.code === 'string' ? redact(error.code) : null;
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
