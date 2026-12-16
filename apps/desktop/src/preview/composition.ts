/** Pure preview composition: which clips are on screen at time t, and the exact MG render requests. */
import type { FootageClip, MgClip, Project, SubtitleClip } from '@next-nle/contracts';
import {
  durationInFramesFromMicros,
  resolveTemplateEffectiveProps,
  type Handoff,
  type Orientation,
  type RenderRequest,
} from '@next-nle/motion-engine';
import { getLibraryShot } from '@next-nle/shot-library';
import { applyPatch } from '../bridge/json-patch';
import { frameAt } from '../timeline/geometry';
import { isWebSceneClip } from '../webscene/model';

export interface MgLayer {
  clip: MgClip;
  trackIndex: number;
  request: RenderRequest;
}

export interface Composition {
  footage: { clip: FootageClip; trackIndex: number; sourceMicros: number } | null;
  /** Bottom-most first (paint order). */
  mg: MgLayer[];
  subtitle: SubtitleClip | null;
  subject: { x: number; y: number; width: number; height: number } | null;
  canvas: Project['canvases'][number];
}

export function canvasFor(project: Project, orientation: Orientation): Project['canvases'][number] {
  return project.canvases.find((c) => c.aspectRatio === orientation) ?? project.canvases[0];
}

/**
 * Effective template props of one MG clip (Sprint 2B P1-07): `baseProps` with
 * the clip's `target: 'template'` overrides applied, validated against the
 * shot's `propsSchema` (motion-engine `resolveTemplateEffectiveProps`).
 *
 * - `target: 'scene'` overrides are ignored: they address the Web Scene DOM and
 *   are applied by the admitted backend frame, never to template props.
 * - A Web Scene clip keeps `baseProps` verbatim.
 * - A clip without overrides — and an unknown shot, whose error belongs to the
 *   render entry — returns `baseProps` unchanged (no schema validation, so the
 *   legacy determinant/cache bytes cannot move).
 * Throws `WebSceneError('OVERRIDE_INVALID')` for invalid overrides.
 */
export function templateEffectiveProps(clip: MgClip, baseProps: Record<string, unknown>): Record<string, unknown> {
  if (isWebSceneClip(clip)) return baseProps;
  const overrides: unknown = clip.overrides;
  if (!Array.isArray(overrides) || overrides.length === 0) return baseProps;
  const shot = getLibraryShot(clip.shotId);
  if (!shot) return baseProps;
  return resolveTemplateEffectiveProps(baseProps, overrides, shot.definition.propsSchema);
}

/**
 * Preview/QC guard: an invalid override is rejected by the backend before it
 * can reach a project, so a malformed one must never take down the preview
 * render — it falls back to the raw base props for this frame.
 */
function previewEffectiveProps(clip: MgClip, baseProps: Record<string, unknown>): Record<string, unknown> {
  try {
    return templateEffectiveProps(clip, baseProps);
  } catch {
    return baseProps;
  }
}

/** MG render request for a clip at a timeline time (frame mapping uses exact rational math). */
export function mgRequest(project: Project, clip: MgClip, micros: number, orientation: Orientation, propsOverride?: Record<string, unknown>): RenderRequest {
  const fps = project.timebase.fps;
  const durationInFrames = durationInFramesFromMicros(clip.durationMicros, fps.numerator, fps.denominator);
  const local = Math.max(0, micros - Number(clip.startMicros));
  const frame = Math.min(durationInFrames - 1, frameAt(local, fps));
  const canvas = canvasFor(project, orientation);
  // Drafts (`propsOverride`) are a live base edit; clip template overrides are
  // applied on top of that base, exactly once, so preview and native bake agree.
  const baseProps = { ...clip.props, ...(propsOverride ?? {}) };
  return {
    shotId: clip.shotId,
    frame,
    fpsNumerator: fps.numerator,
    fpsDenominator: fps.denominator,
    durationInFrames,
    props: previewEffectiveProps(clip, baseProps),
    viewport: { width: canvas.width, height: canvas.height, orientation, safeArea: canvas.safeArea },
    seed: clip.seed,
    handoff: clip.handoff as Handoff,
  };
}

export function compose(project: Project, micros: number, orientation: Orientation, drafts: Record<string, Record<string, unknown>> = {}): Composition {
  let footage: Composition['footage'] = null;
  let subtitle: SubtitleClip | null = null;
  const mg: MgLayer[] = [];
  // tracks[0] is the top layer; walk bottom-up so paint order is natural.
  for (let ti = project.tracks.length - 1; ti >= 0; ti -= 1) {
    const track = project.tracks[ti]!;
    if (track.muted) continue;
    for (const clip of track.clips) {
      const start = Number(clip.startMicros);
      const end = start + Number(clip.durationMicros);
      if (micros < start || micros >= end) continue;
      if (clip.type === 'footage') footage = { clip, trackIndex: ti, sourceMicros: Number(clip.sourceInMicros) + (micros - start) };
      else if (clip.type === 'subtitle') subtitle = clip;
      else if (clip.type === 'mg') mg.push({ clip, trackIndex: ti, request: mgRequest(project, clip, micros, orientation, drafts[clip.id]) });
    }
  }
  const anchor = project.semanticAnchors.find((a) => a.kind === 'subject' && a.bbox && Number(a.startMicros) <= micros && micros < Number(a.endMicros));
  return { footage, mg, subtitle, subject: anchor?.bbox ?? null, canvas: canvasFor(project, orientation) };
}

export function nativeVariantAvailable(variant: Project['variants'][number], revision: number): boolean {
  return variant.enabled && variant.baseRevision === revision;
}

/** Read-only preview of a variant overlay (the kernel owns real evaluation/rebase). */
export function previewVariant(project: Project, variantId: string | null, native = false): { project: Project; error: string | null } {
  if (!variantId) return { project, error: null };
  const v = project.variants.find((x) => x.id === variantId);
  if (!v) return { project, error: 'variant not found' };
  const stale = v.baseRevision !== project.revision ? `基于修订 ${v.baseRevision}，当前 ${project.revision}（需由内核 rebase）` : null;
  if (native && !nativeVariantAvailable(v, project.revision)) return { project, error: stale ?? '变体已停用' };
  try {
    const next = applyPatch(structuredClone(project), v.overrides as never);
    return { project: { ...next, revision: project.revision }, error: stale };
  } catch (e) {
    return { project, error: (e as Error).message };
  }
}

export function projectDuration(project: Project): number {
  let end = 0;
  for (const t of project.tracks) for (const c of t.clips) end = Math.max(end, Number(c.startMicros) + Number(c.durationMicros));
  return end;
}
