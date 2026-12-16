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
import { durationInFramesFromMicros, type Handoff, type RenderRequest } from '@next-nle/motion-engine';
import { renderShotFrameSvg } from '@next-nle/shot-library';
import {
  checkTemplateBakeReceipt,
  checkWebSceneReceipt,
  type MediaCacheIngestV13Input,
  type MotionTemplateBakeInput,
  type MotionWebsceneRenderInput,
  type WebSceneRenderReceipt,
} from '../bridge/types';
import { templateEffectiveProps } from '../preview/composition';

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
  /** Web Scene sub-state of this canvas on the current revision (`none` when the package carries no scene). */
  webScene?: 'none' | 'ready' | 'failed';
  /** Number of template MG clips baked and bound on this canvas. */
  templates?: number;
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
  render: (input: MotionWebsceneRenderInput) => Promise<unknown>;
  ingest: (input: MediaCacheIngestV13Input) => Promise<unknown>;
}

export interface CanvasPrepResult {
  phase: 'ready' | 'failed';
  error?: string;
  clipId: string;
  admissionId?: string;
}

/**
 * Per-canvas Web Scene prepare state machine: `motion.webscene.render` →
 * `media_cache_ingest_v13`. The render answer must pass the complete
 * `checkWebSceneReceipt` gate, and the ingest answer must be an `MgCache`
 * receipt naming the same clip, frame count and admitted frame hashes. Any
 * failure (including an incomplete receipt) is a `failed` phase carrying the
 * backend code and message; a canvas is only `ready` after both receipts came
 * back.
 */
export async function prepareCanvasFrame(
  args: { clipId: string; canvasId: string; expectedRevision: number; variantId?: string },
  io: CanvasPrepIo,
): Promise<CanvasPrepResult> {
  try {
    const raw = await io.render({
      clipId: args.clipId,
      canvasId: args.canvasId,
      expectedRevision: args.expectedRevision,
      ...(args.variantId ? { variantId: args.variantId } : {}),
    });
    const checked = checkWebSceneReceipt(raw);
    if (!checked.ok) {
      return { phase: 'failed', error: `VALIDATION_FAILED · motion.webscene.render 未返回完整准入回执：${checked.reason}`, clipId: args.clipId };
    }
    const rendered: WebSceneRenderReceipt = checked.receipt;
    const ingested = await io.ingest({
      clipId: args.clipId,
      key: rendered.key as unknown as Record<string, unknown>,
      locator: rendered.locator,
      expectedRevision: args.expectedRevision,
      ...(args.variantId ? { variantId: args.variantId } : {}),
      admissionId: rendered.admissionId,
    });
    const cache = checkTemplateBakeReceipt(ingested, {
      shotId: rendered.key.shotId,
      frameCount: rendered.frameCount,
      frameHashes: rendered.frameHashes,
    });
    if (!cache.ok) {
      return { phase: 'failed', error: `VALIDATION_FAILED · media_cache_ingest_v13 未返回完整绑定回执：${cache.reason}`, clipId: args.clipId };
    }
    return { phase: 'ready', clipId: args.clipId, admissionId: rendered.admissionId };
  } catch (e) {
    return { phase: 'failed', error: failureText(e), clipId: args.clipId };
  }
}

/** Hard frame cap of one template bake (`motion_template_bake` budget: 1..=600). */
const MAX_TEMPLATE_BAKE_FRAMES = 600;

function mgClipById(project: Project, clipId: string): MgClip | null {
  for (const track of project.tracks) {
    for (const clip of track.clips) {
      if (clip.id === clipId && clip.type === 'mg') return clip;
    }
  }
  return null;
}

function templateClip(project: Project, clipId: string): MgClip | null {
  const clip = mgClipById(project, clipId);
  return clip && clip.shotId !== 'web-scene' ? clip : null;
}

/** Command bodies of a compiled command, unpacking one level of `transaction.apply`. */
function commandBodies(command: EditorCommand): CommandBody[] {
  const body: CommandBody = command.body;
  return body.type === 'transaction.apply' ? [...body.commands] : [body];
}

/**
 * The template MG clip ids a compiled command manages, in deterministic
 * first-seen order without duplicates: every `insert_clip` whose clip is a
 * template MG (`type: 'mg'`, `shotId !== 'web-scene'`) and every `update_clip`
 * that addresses a template MG clip present in `projectAfter` (an updated
 * managed clip emits one `update_clip` per field, hence the de-duplication).
 */
export function templateClipIdsFromCommand(command: EditorCommand, projectAfter: Project): string[] {
  const ids: string[] = [];
  const seen = new Set<string>();
  const add = (id: string) => {
    if (seen.has(id)) return;
    seen.add(id);
    ids.push(id);
  };
  for (const sub of commandBodies(command)) {
    if (sub.type === 'timeline.insert_clip') {
      if (sub.clip.type === 'mg' && sub.clip.shotId !== 'web-scene') add(sub.clip.id);
    } else if (sub.type === 'timeline.update_clip') {
      if (templateClip(projectAfter, sub.clipId)) add(sub.clipId);
    }
  }
  return ids;
}

/**
 * Every SVG frame of one template MG clip on one canvas: the exact
 * `RenderRequest` the preview uses (`mgRequest` determinants: shot id, frame,
 * fps, duration in frames, effective props, viewport, seed, handoff) rendered
 * through the shared `renderShotFrameSvg` entry, so the natively rasterized
 * frames and the preview bytes come from one serializer. The effective props
 * are the raw `clip.props` with the clip's template overrides applied on top
 * (`templateEffectiveProps`); the clip itself is never modified, and an invalid
 * override fails the bake instead of silently falling back to raw props.
 */
export function templateSvgFrames(project: Project, clip: MgClip, canvas: Project['canvases'][number]): string[] {
  const fps = project.timebase.fps;
  const durationInFrames = durationInFramesFromMicros(clip.durationMicros, fps.numerator, fps.denominator);
  if (durationInFrames < 1 || durationInFrames > MAX_TEMPLATE_BAKE_FRAMES) {
    throw { code: 'VALIDATION_FAILED', message: `模板 clip 需要 ${durationInFrames} 帧，超出一键烘焙 1..=${MAX_TEMPLATE_BAKE_FRAMES} 帧预算` };
  }
  const props = templateEffectiveProps(clip, { ...clip.props });
  const viewport = { width: canvas.width, height: canvas.height, orientation: canvas.aspectRatio, safeArea: canvas.safeArea };
  const frames: string[] = [];
  for (let frame = 0; frame < durationInFrames; frame += 1) {
    const request: RenderRequest = {
      shotId: clip.shotId,
      frame,
      fpsNumerator: fps.numerator,
      fpsDenominator: fps.denominator,
      durationInFrames,
      props: { ...props },
      viewport,
      seed: clip.seed,
      handoff: clip.handoff as Handoff,
    };
    frames.push(renderShotFrameSvg(request).svg);
  }
  return frames;
}

/** One successful native bind notification (the panel turns it into `next-nle:native-mg-bound`). */
export interface NativeMgBound {
  projectId: string;
  revision: number;
  clipId: string;
  canvasId: string;
  variantId: string | null;
  /** `webscene` for the admitted Web Scene clip, `template` for a baked template MG clip. */
  source: 'webscene' | 'template';
}

export interface CanvasPrepAllArgs {
  project: Project;
  canvasId: string;
  expectedRevision: number;
  variantId?: string;
  /** The Web Scene clip of this package, or `null`/absent when the package has none. */
  webSceneClipId?: string | null;
  /** Every template MG clip the compiled command manages (never the Web Scene clip). */
  templateClipIds: string[];
}

export interface CanvasPrepAllIo {
  renderWebScene?: (input: MotionWebsceneRenderInput) => Promise<unknown>;
  ingestWebScene?: (input: MediaCacheIngestV13Input) => Promise<unknown>;
  templateBake?: (input: MotionTemplateBakeInput) => Promise<unknown>;
  /** Called once per clip right after its ingest/bake receipt was verified. */
  notifyBound?: (bound: NativeMgBound) => void;
  /** Optional post-bind proof (e.g. a native pin re-check); must resolve when provided. */
  verifyPin?: (pin: { projectId: string; revision: number; canvasId: string; variantId: string | null; clipIds: string[] }) => Promise<unknown>;
}

export interface CanvasPrepAllResult {
  phase: 'ready' | 'failed';
  error?: string;
  clipId: string;
  admissionId?: string;
  webSceneBound: boolean;
  templateCount: number;
}

/**
 * Per-canvas one-click prepare: the Web Scene clip (when the package has one)
 * is rendered + admitted + ingested, then every template MG clip is baked from
 * its SVG frames through `motion_template_bake`. Every receipt is verified
 * before anything is announced: a successful ingest/bake calls `notifyBound`
 * with the exact identity, an incomplete receipt or any backend error fails the
 * whole canvas (never a partial `ready`).
 */
export async function prepareCanvasAll(args: CanvasPrepAllArgs, io: CanvasPrepAllIo): Promise<CanvasPrepAllResult> {
  const canvas = args.project.canvases.find((candidate) => candidate.id === args.canvasId);
  const variantId = args.variantId ?? null;
  const webSceneClipId = args.webSceneClipId ?? null;
  if (!canvas) return { phase: 'failed', error: `NOT_FOUND · 工程中没有画布 ${args.canvasId}`, clipId: '', webSceneBound: false, templateCount: 0 };
  if (!webSceneClipId && args.templateClipIds.length === 0) {
    return { phase: 'failed', error: 'VALIDATION_FAILED · 没有可准备的模板或 Web Scene clip', clipId: '', webSceneBound: false, templateCount: 0 };
  }
  let admissionId: string | undefined;
  let templateCount = 0;
  if (webSceneClipId) {
    if (!io.renderWebScene || !io.ingestWebScene) {
      return { phase: 'failed', error: 'UNSUPPORTED · 当前后端未开放 Web Scene 准入渲染', clipId: webSceneClipId, webSceneBound: false, templateCount: 0 };
    }
    const outcome = await prepareCanvasFrame(
      { clipId: webSceneClipId, canvasId: args.canvasId, expectedRevision: args.expectedRevision, ...(args.variantId ? { variantId: args.variantId } : {}) },
      { render: io.renderWebScene, ingest: io.ingestWebScene },
    );
    if (outcome.phase === 'failed') {
      return { phase: 'failed', error: outcome.error ?? '失败', clipId: webSceneClipId, webSceneBound: false, templateCount: 0 };
    }
    admissionId = outcome.admissionId;
    io.notifyBound?.({ projectId: args.project.id, revision: args.expectedRevision, clipId: webSceneClipId, canvasId: args.canvasId, variantId, source: 'webscene' });
  }
  for (const clipId of args.templateClipIds) {
    const clip = templateClip(args.project, clipId);
    if (!clip) {
      return { phase: 'failed', error: `NOT_FOUND · 模板 clip ${clipId} 不在工程中`, clipId, webSceneBound: Boolean(webSceneClipId), templateCount, ...(admissionId ? { admissionId } : {}) };
    }
    if (!io.templateBake) {
      return { phase: 'failed', error: 'UNSUPPORTED · 当前后端未开放模板 MG 原生烘焙（motion_template_bake）', clipId, webSceneBound: Boolean(webSceneClipId), templateCount, ...(admissionId ? { admissionId } : {}) };
    }
    try {
      const svgFrames = templateSvgFrames(args.project, clip, canvas);
      const raw = await io.templateBake({
        clipId,
        canvasId: args.canvasId,
        expectedRevision: args.expectedRevision,
        ...(args.variantId ? { variantId: args.variantId } : {}),
        svgFrames,
      });
      const checked = checkTemplateBakeReceipt(raw, { shotId: clip.shotId, frameCount: svgFrames.length });
      if (!checked.ok) {
        return { phase: 'failed', error: `VALIDATION_FAILED · motion_template_bake 回执不完整：${checked.reason}`, clipId, webSceneBound: Boolean(webSceneClipId), templateCount, ...(admissionId ? { admissionId } : {}) };
      }
      templateCount += 1;
      io.notifyBound?.({ projectId: args.project.id, revision: args.expectedRevision, clipId, canvasId: args.canvasId, variantId, source: 'template' });
    } catch (e) {
      return { phase: 'failed', error: failureText(e), clipId, webSceneBound: Boolean(webSceneClipId), templateCount, ...(admissionId ? { admissionId } : {}) };
    }
  }
  if (io.verifyPin) {
    try {
      await io.verifyPin({ projectId: args.project.id, revision: args.expectedRevision, canvasId: args.canvasId, variantId, clipIds: [...(webSceneClipId ? [webSceneClipId] : []), ...args.templateClipIds] });
    } catch (e) {
      return { phase: 'failed', error: failureText(e), clipId: webSceneClipId ?? args.templateClipIds[0] ?? '', webSceneBound: Boolean(webSceneClipId), templateCount, ...(admissionId ? { admissionId } : {}) };
    }
  }
  return {
    phase: 'ready',
    clipId: webSceneClipId ?? args.templateClipIds[0] ?? '',
    ...(admissionId ? { admissionId } : {}),
    webSceneBound: Boolean(webSceneClipId),
    templateCount,
  };
}

/** The revision a one-click edit committed, bound to the project it committed in. */
export interface EditCommitMark {
  projectId: string;
  revision: number;
}

export interface FrameReconcileState {
  frameStatus: HybridFrameStatus;
  flowStatus: string | null;
  mark: EditCommitMark | null;
}

/** Text shown once the project moved past the committed revision. */
export const REVISION_MOVED_STATUS = '修订已变化：画幅需重新准备';

/**
 * Per-revision reconciliation: a committed one-click edit only describes the
 * exact revision it committed (`mark.revision` of `mark.projectId`). As soon as
 * the project's revision (or project) moves — a later edit, Undo/Redo, an
 * external writer — the per-canvas status is reset and the reason is shown.
 * Returns the input state unchanged while the mark is current.
 */
export function reconcileFrameState(state: FrameReconcileState, project: { id: string; revision: number }): FrameReconcileState {
  if (!state.mark) return state;
  if (project.id === state.mark.projectId && project.revision === state.mark.revision) return state;
  return { frameStatus: initialFrameStatus(), flowStatus: REVISION_MOVED_STATUS, mark: null };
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
  const bodies = commandBodies(command);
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
