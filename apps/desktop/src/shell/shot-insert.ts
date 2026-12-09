/** Pure insertion planning for the shot browser: track choice, overlap, chain handoff. */
import { formatI64Micros, type Project } from '@next-nle/contracts';
import { canonicalViewport, durationInFramesFromMicros, type Handoff } from '@next-nle/motion-engine';
import { getLibraryShot, sampleProps, shotHandoffOut } from '@next-nle/shot-library';
import { mgIncomingAt, type MgClip } from '../inspector/clip-model';

export interface InsertPlan {
  trackId: string;
  clip: MgClip;
  /** Human-readable handoff origin for the toast/inspector. */
  chainedFrom: string | null;
}

export type InsertResult = { ok: true; plan: InsertPlan } | { ok: false; error: string };

/**
 * Plan an MG insert at `startMicros`. The new clip receives the previous MG
 * clip's handoffOut when the clips abut, so the boundary stays continuous.
 */
export function planInsert(project: Project, shotId: string, startMicros: number, id: string, seed: number): InsertResult {
  const shot = getLibraryShot(shotId);
  if (!shot) return { ok: false, error: `未知镜头「${shotId}」` };
  const tracks = project.tracks.filter((t) => t.kind === 'mg' && !t.locked);
  if (!tracks.length) return { ok: false, error: '没有可写的 MG 轨道（全部被锁定）' };

  const durationMicros = Number(shot.definition.renderHints.defaultDurationMicros);
  const start = Math.max(0, Math.round(startMicros));
  const end = start + durationMicros;
  // Prefer the base MG track, but fall back to an overlay lane when it is busy.
  const free = tracks
    .map((track) => ({ track, clash: track.clips.find((c) => Number(c.startMicros) < end && Number(c.startMicros) + Number(c.durationMicros) > start) }))
    .find((entry) => !entry.clash);
  if (!free) {
    const first = tracks
      .map((track) => ({ track, clash: track.clips.find((c) => Number(c.startMicros) < end && Number(c.startMicros) + Number(c.durationMicros) > start) }))
      .find((entry) => entry.clash);
    return { ok: false, error: `播放头处已有片段「${first?.clash?.name ?? 'MG'}」，请移到空白位置` };
  }
  const track = free.track;

  const fps = project.timebase.fps;
  const props = sampleProps(shotId, 'zh');
  const prev = mgIncomingAt(project, start, null);
  let handoff: Handoff = { ...(shot.definition.defaultHandoff as Handoff) };
  let chainedFrom: string | null = null;
  if (prev) {
    try {
      const durationInFrames = durationInFramesFromMicros(prev.clip.durationMicros, fps.numerator, fps.denominator);
      handoff = shotHandoffOut({
        shotId: prev.clip.shotId,
        fpsNumerator: fps.numerator,
        fpsDenominator: fps.denominator,
        durationInFrames,
        props: prev.clip.props,
        viewport: canonicalViewport('16:9'),
        seed: prev.clip.seed,
        handoff: prev.clip.handoff as Handoff,
      });
      chainedFrom = prev.clip.name;
    } catch {
      handoff = { ...(shot.definition.defaultHandoff as Handoff) };
    }
  }

  const title = shot.definition.title.split(' / ')[0] ?? shotId;
  const clip: MgClip = {
    type: 'mg',
    id,
    name: title,
    startMicros: formatI64Micros(BigInt(start)),
    durationMicros: formatI64Micros(BigInt(durationMicros)),
    shotId,
    seed: seed >>> 0,
    props,
    handoff: handoff as unknown as Record<string, unknown>,
  };
  return { ok: true, plan: { trackId: track.id, clip, chainedFrom } };
}

/** Deterministic seed for a fresh insert (no Math.random in the UI path). */
export function seedFor(shotId: string, micros: number): number {
  let h = 2166136261;
  const s = `${shotId}:${Math.round(micros)}`;
  for (let i = 0; i < s.length; i += 1) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}
