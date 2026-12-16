// Adapted from OpenFilm (MIT License, Copyright (c) 2026 OpenFilm contributors); see THIRD_PARTY_NOTICES.md.
/**
 * Hybrid director pure helpers (M4 Sprint 2A v1.3 · `hybrid_aroll_package`).
 *
 * Everything here is a pure function over the project document: canvas
 * resolution, plate-domain approved-anchor resolution, the deterministic
 * recipe, the 3-frame analysis window on the global frame grid and the
 * per-canvas prepare state machine. No clock, no random source, no bridge: the
 * panel turns these results into explicit commands and native calls.
 */
import {
  formatI64Micros,
  isPerceptionRect,
  parseI64Micros,
  type CommandBody,
  type EditorCommand,
  type MgClip,
  type PerceptionObservation,
  type PerceptionRun,
  type Project,
  type SemanticAnchor,
} from '@next-nle/contracts';
import type { MediaCacheIngestV13Input, MotionWebsceneRenderInput, WebSceneRenderResult } from '../bridge/types';

export type CanvasKey = 'canvas169' | 'canvas916';
export const CANVAS_KEYS: readonly CanvasKey[] = ['canvas169', 'canvas916'];

export interface HybridWindow {
  startMicros: bigint;
  endMicros: bigint;
}

export type CanvasPair = { canvas169: Project['canvases'][number]; canvas916: Project['canvases'][number] };
export type CanvasPairResult = { ok: true; pair: CanvasPair } | { ok: false; code: string; message: string };

/** The recipe requires exactly one 16:9 and one 9:16 canvas (same rule as the bridge). */
export function hybridCanvasPair(project: Project): CanvasPairResult {
  const horizontal = project.canvases.filter((c) => c.aspectRatio === '16:9');
  const vertical = project.canvases.filter((c) => c.aspectRatio === '9:16');
  if (horizontal.length !== 1 || vertical.length !== 1) {
    return { ok: false, code: 'CANVAS_NOT_FOUND', message: 'hybrid 编排需要工程中恰好一个 16:9 与一个 9:16 画布' };
  }
  return { ok: true, pair: { canvas169: horizontal[0]!, canvas916: vertical[0]! } };
}

function microsOf(value: unknown): bigint | null {
  if (typeof value !== 'string') return null;
  try {
    return parseI64Micros(value);
  } catch {
    return null;
  }
}

/** Canonical half-open window `[start, start+duration)`, or `null` when the inputs are unusable. */
export function hybridWindow(startMicros: string, durationMicros: string): HybridWindow | null {
  const start = microsOf(startMicros);
  const duration = microsOf(durationMicros);
  if (start === null || duration === null || start < 0n || duration <= 0n) return null;
  return { startMicros: start, endMicros: start + duration };
}

/**
 * The first anchor on `canvasId` that is an explicitly approved semantic
 * subject sourced from a `plate`-domain run of this project/canvas, with a
 * bounded bbox and an interval intersecting the window. `null` when none.
 */
export function resolveApprovedPlateAnchor(project: Project, canvasId: string, window: HybridWindow): string | null {
  const runs = project.perceptionRuns ?? [];
  for (const anchor of project.semanticAnchors) {
    if (anchor.kind !== 'subject') continue;
    if (anchor.review?.status !== 'approved') continue;
    if (typeof anchor.review.actor !== 'string' || anchor.review.actor.trim().length === 0) continue;
    const runId = anchor.source?.runId;
    const observationId = anchor.source?.observationId;
    if (typeof runId !== 'string' || !runId || typeof observationId !== 'string' || !observationId) continue;
    if (!isPerceptionRect(anchor.bbox)) continue;
    const start = microsOf(anchor.startMicros);
    const end = microsOf(anchor.endMicros);
    if (start === null || end === null || end <= start) continue;
    if (end <= window.startMicros || start >= window.endMicros) continue;
    const run = runs.find((candidate) => candidate.id === runId && candidate.projectId === project.id && candidate.canvasId === canvasId && candidate.evidenceDomain === 'plate');
    if (!run) continue;
    const observation = run.observations.find((candidate) => candidate.observationId === observationId && candidate.classification === 'semantic');
    if (!observation) continue;
    return anchor.id;
  }
  return null;
}

export interface CanvasAnchorStatus {
  canvasId: string;
  aspectRatio: string;
  anchorId: string | null;
  approved: boolean;
}

export type HybridAnchorStatus =
  | { ok: true; canvas169: CanvasAnchorStatus; canvas916: CanvasAnchorStatus }
  | { ok: false; code: string; message: string };

/** Per-canvas approved plate anchor status for one window. */
export function hybridAnchorStatus(project: Project, window: HybridWindow): HybridAnchorStatus {
  const pair = hybridCanvasPair(project);
  if (!pair.ok) return pair;
  const statusFor = (canvas: Project['canvases'][number]): CanvasAnchorStatus => {
    const anchorId = resolveApprovedPlateAnchor(project, canvas.id, window);
    return { canvasId: canvas.id, aspectRatio: canvas.aspectRatio, anchorId, approved: anchorId !== null };
  };
  return { ok: true, canvas169: statusFor(pair.pair.canvas169), canvas916: statusFor(pair.pair.canvas916) };
}

export interface HybridRecipeInput {
  project: Project;
  packageId: string;
  footageClipId: string;
  startMicros: string;
  durationMicros: string;
  title: string;
  subtitle?: string;
  calloutLabel: string;
  calloutDetail?: string;
  webScenePath?: string;
}

export type HybridRecipeResult =
  | { ok: true; recipe: Record<string, unknown>; approvedAnchors: Array<{ canvasId: string; anchorId: string }> }
  | { ok: false; code: string; message: string };

const PACKAGE_ID = /^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$/;
const WEB_SCENE_PATH = /^(?!\/)(?!.*[A-Za-z]:)(?!.*\\)(?!.*(?:^|\/)\.\.(?:\/|$))(?!.*\/\/)[^\u0000-\u001f]+\.html?$/i;

/** Footage clips on active (unmuted) video tracks, the only legal `footageClipId` targets. */
export function activeFootageClips(project: Project): Array<{ clip: Extract<Project['tracks'][number]['clips'][number], { type: 'footage' }>; trackIndex: number }> {
  const found: Array<{ clip: Extract<Project['tracks'][number]['clips'][number], { type: 'footage' }>; trackIndex: number }> = [];
  project.tracks.forEach((track, trackIndex) => {
    if (track.kind !== 'video' || track.muted) return;
    for (const clip of track.clips) if (clip.type === 'footage') found.push({ clip, trackIndex });
  });
  return found;
}

/** Default window for one footage clip: its start, capped at three seconds. */
export function defaultHybridWindow(clip: { startMicros: string; durationMicros: string }): { startMicros: string; durationMicros: string } {
  const duration = Number(clip.durationMicros);
  const capped = Number.isFinite(duration) ? Math.min(3_000_000, Math.max(1, duration)) : 3_000_000;
  return { startMicros: clip.startMicros, durationMicros: formatI64Micros(BigInt(Math.round(capped))) };
}

/**
 * Builds the deterministic `hybrid_aroll_package` recipe, refusing anything
 * the bridge would refuse: missing canvas, unapproved/non-plate anchor, a
 * footage clip that does not cover the window, or an unsafe scene path.
 */
export function buildHybridRecipe(input: HybridRecipeInput): HybridRecipeResult {
  const pair = hybridCanvasPair(input.project);
  if (!pair.ok) return pair;
  if (!PACKAGE_ID.test(input.packageId ?? '')) return { ok: false, code: 'VALIDATION_FAILED', message: 'packageId 必须是 1–128 位 [A-Za-z0-9._-] 且以字母数字开头' };
  const title = (input.title ?? '').trim();
  if (title.length === 0 || title.length > 80) return { ok: false, code: 'VALIDATION_FAILED', message: 'title 必填且不超过 80 字符' };
  const subtitle = (input.subtitle ?? '').trim();
  if (subtitle.length > 90) return { ok: false, code: 'VALIDATION_FAILED', message: 'subtitle 不超过 90 字符' };
  const calloutLabel = (input.calloutLabel ?? '').trim();
  if (calloutLabel.length === 0 || calloutLabel.length > 60) return { ok: false, code: 'VALIDATION_FAILED', message: 'callout label 必填且不超过 60 字符' };
  const calloutDetail = (input.calloutDetail ?? '').trim();
  if (calloutDetail.length > 120) return { ok: false, code: 'VALIDATION_FAILED', message: 'callout detail 不超过 120 字符' };
  const window = hybridWindow(input.startMicros, input.durationMicros);
  if (!window) return { ok: false, code: 'VALIDATION_FAILED', message: '窗口时间必须是规范微秒字符串且 duration > 0' };
  if (window.endMicros - window.startMicros > 300_000_000n) return { ok: false, code: 'VALIDATION_FAILED', message: 'hybrid 窗口最长 300 秒' };

  const footage = activeFootageClips(input.project).find((entry) => entry.clip.id === input.footageClipId);
  if (!footage) return { ok: false, code: 'FOOTAGE_RANGE_REQUIRED', message: 'footageClipId 必须是活动未静音视频轨上的 footage 片段' };
  const footageStart = microsOf(footage.clip.startMicros);
  const footageDuration = microsOf(footage.clip.durationMicros);
  if (footageStart === null || footageDuration === null || footageStart > window.startMicros || footageStart + footageDuration < window.endMicros) {
    return { ok: false, code: 'FOOTAGE_RANGE_REQUIRED', message: 'footage 片段必须完整覆盖 hybrid 窗口' };
  }

  const horizontal = resolveApprovedPlateAnchor(input.project, pair.pair.canvas169.id, window);
  if (horizontal === null) return { ok: false, code: 'ANCHOR_NOT_APPROVED', message: '16:9 画幅缺少已批准的 plate 主体锚点' };
  const vertical = resolveApprovedPlateAnchor(input.project, pair.pair.canvas916.id, window);
  if (vertical === null) return { ok: false, code: 'ANCHOR_NOT_APPROVED', message: '9:16 画幅缺少已批准的 plate 主体锚点' };

  const webScenePath = (input.webScenePath ?? '').trim();
  if (webScenePath && !WEB_SCENE_PATH.test(webScenePath)) {
    return { ok: false, code: 'WEB_SCENE_PATH_DENIED', message: 'webScenePath 必须是工程内相对 POSIX .html 路径' };
  }

  const approvedAnchors = [
    { canvasId: pair.pair.canvas169.id, anchorId: horizontal },
    { canvasId: pair.pair.canvas916.id, anchorId: vertical },
  ];
  const recipe: Record<string, unknown> = {
    type: 'hybrid_aroll_package',
    packageId: input.packageId,
    footageClipId: input.footageClipId,
    startMicros: formatI64Micros(window.startMicros),
    durationMicros: formatI64Micros(window.endMicros - window.startMicros),
    title,
    ...(subtitle ? { subtitle } : {}),
    callout: { label: calloutLabel, ...(calloutDetail ? { detail: calloutDetail } : {}) },
    approvedAnchors,
    autoPauseAnalysis: true,
    ...(webScenePath ? { webScenePath } : {}),
  };
  return { ok: true, recipe, approvedAnchors };
}

export type WindowTimesResult = { ok: true; analysisMicros: string; windowTimesMicros: string[] } | { ok: false; code: string; message: string };

/**
 * Three consecutive global-frame times starting at the frame that contains
 * `startMicros`, with `analysisMicros === windowTimesMicros[0]` (the bridge
 * requires the analysis time to be the first window frame). A non-grid start is
 * snapped down to its frame start, exactly like the native capture sampling.
 */
export function windowTimesForClip(
  project: Project,
  clip: { startMicros: string; durationMicros: string },
  startMicros: string,
): WindowTimesResult {
  const fps = project.timebase.fps;
  if (!Number.isSafeInteger(fps.numerator) || !Number.isSafeInteger(fps.denominator) || fps.numerator <= 0 || fps.denominator <= 0) {
    return { ok: false, code: 'VALIDATION_FAILED', message: '时间基不可用，无法计算帧网格' };
  }
  const clipStart = microsOf(clip.startMicros);
  const clipDuration = microsOf(clip.durationMicros);
  const start = microsOf(startMicros);
  if (clipStart === null || clipDuration === null || start === null || clipStart < 0n || clipDuration <= 0n) {
    return { ok: false, code: 'VALIDATION_FAILED', message: '窗口或片段起止时间不是规范微秒' };
  }
  const clipEnd = clipStart + clipDuration;
  if (start < clipStart || start >= clipEnd) {
    return { ok: false, code: 'FOOTAGE_RANGE_REQUIRED', message: '分析起点超出 footage 片段范围' };
  }
  const numerator = BigInt(fps.numerator);
  const denominator = 1_000_000n * BigInt(fps.denominator);
  const frameAt = (time: bigint) => (time * numerator) / denominator;
  const frameStart = (index: bigint) => (index * denominator + numerator - 1n) / numerator;
  const frame = frameAt(start);
  const times = [frameStart(frame), frameStart(frame + 1n), frameStart(frame + 2n)];
  if (times[0]! < clipStart || times[2]! >= clipEnd) {
    return { ok: false, code: 'FOOTAGE_RANGE_REQUIRED', message: '3 帧窗口超出 footage 片段范围' };
  }
  const canonical = times.map((t) => formatI64Micros(t));
  return { ok: true, analysisMicros: canonical[0]!, windowTimesMicros: canonical };
}

/** Every plate-domain run with a semantic subject observation, for the propose picker. */
export function plateSubjectObservations(project: Project): Array<{ run: PerceptionRun; observation: PerceptionObservation }> {
  const listed: Array<{ run: PerceptionRun; observation: PerceptionObservation }> = [];
  for (const run of project.perceptionRuns ?? []) {
    if (run.evidenceDomain !== 'plate' || run.projectId !== project.id) continue;
    for (const observation of run.observations) {
      if (observation.kind === 'subject' && observation.classification === 'semantic') listed.push({ run, observation });
    }
  }
  return listed;
}

/** Sourced anchors still waiting for an explicit approval (the approve picker). */
export function proposedSourcedAnchors(project: Project): SemanticAnchor[] {
  return project.semanticAnchors.filter((anchor) => anchor.source && anchor.review?.status === 'proposed');
}

export interface CanvasFrameStatus {
  phase: 'idle' | 'submitted' | 'ready' | 'failed';
  error?: string;
  admissionId?: string;
}

export interface HybridFrameStatus {
  canvas169: CanvasFrameStatus;
  canvas916: CanvasFrameStatus;
}

export function initialFrameStatus(): HybridFrameStatus {
  return { canvas169: { phase: 'idle' }, canvas916: { phase: 'idle' } };
}

/** Marks both canvases as submitted once the single atomic edit committed. */
export function markSubmitted(): HybridFrameStatus {
  return { canvas169: { phase: 'submitted' }, canvas916: { phase: 'submitted' } };
}

export function withCanvasStatus(status: HybridFrameStatus, key: CanvasKey, next: CanvasFrameStatus): HybridFrameStatus {
  return { ...status, [key]: next };
}

function failureText(e: unknown): string {
  if (e && typeof e === 'object' && 'code' in e) {
    const { code, message } = e as { code?: unknown; message?: unknown };
    return `${String(code)} · ${typeof message === 'string' ? message : '失败'}`;
  }
  return e instanceof Error ? e.message : String(e);
}

export interface CanvasPrepIo {
  render: (input: MotionWebsceneRenderInput) => Promise<WebSceneRenderResult>;
  ingest: (input: MediaCacheIngestV13Input) => Promise<unknown>;
}

export interface CanvasPrepResult {
  phase: 'ready' | 'failed';
  error?: string;
  clipId: string;
  admissionId?: string;
}

/**
 * Per-canvas prepare state machine: `motion.webscene.render` → `media_cache_ingest_v13`.
 * Any failure on either call is a `failed` phase carrying the backend code and
 * message; a canvas is only `ready` after the ingest receipt came back.
 */
export async function prepareCanvasFrame(
  args: { clipId: string; canvasId: string; expectedRevision: number; variantId?: string },
  io: CanvasPrepIo,
): Promise<CanvasPrepResult> {
  try {
    const rendered = await io.render({
      clipId: args.clipId,
      canvasId: args.canvasId,
      expectedRevision: args.expectedRevision,
      ...(args.variantId ? { variantId: args.variantId } : {}),
    });
    if (!rendered || typeof rendered.admissionId !== 'string' || !rendered.admissionId || typeof rendered.locator !== 'string' || !rendered.locator) {
      return { phase: 'failed', error: 'VALIDATION_FAILED · motion.webscene.render 未返回准入回执', clipId: args.clipId };
    }
    await io.ingest({
      clipId: args.clipId,
      key: rendered.key,
      locator: rendered.locator,
      expectedRevision: args.expectedRevision,
      ...(args.variantId ? { variantId: args.variantId } : {}),
      admissionId: rendered.admissionId,
    });
    return { phase: 'ready', clipId: args.clipId, admissionId: rendered.admissionId };
  } catch (e) {
    return { phase: 'failed', error: failureText(e), clipId: args.clipId };
  }
}

/**
 * The Web Scene clip id inside a compiled `hybrid_aroll_package` command:
 * an `insert_clip` whose clip is the `web-scene` shot, or an `update_clip`
 * that addresses a web-scene clip already in the project. `null` when the
 * command does not manage one.
 */
export function webSceneClipIdFromCommand(command: EditorCommand, project: Project): string | null {
  const existing = new Set<string>();
  for (const track of project.tracks) {
    for (const clip of track.clips) {
      if (clip.type === 'mg' && clip.shotId === 'web-scene') existing.add(clip.id);
    }
  }
  const body: CommandBody = command.body;
  const bodies: CommandBody[] = body.type === 'transaction.apply' ? [...body.commands] : [body];
  for (const sub of bodies) {
    if (sub.type === 'timeline.insert_clip' && sub.clip.type === 'mg' && sub.clip.shotId === 'web-scene') return sub.clip.id;
  }
  for (const sub of bodies) {
    if (sub.type === 'timeline.update_clip' && existing.has(sub.clipId)) return sub.clipId;
  }
  return null;
}

/** The `webScene` member of a clip, when present (for the director's clip lookup). */
export function webSceneClip(project: Project, clipId: string): MgClip | null {
  for (const track of project.tracks) {
    for (const clip of track.clips) {
      if (clip.id === clipId && clip.type === 'mg') return clip;
    }
  }
  return null;
}
