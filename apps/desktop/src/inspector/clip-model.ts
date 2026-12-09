/**
 * Pure clip model for the inspector and QC hints. No React, no DOM, no bridge:
 * every rule here is unit-tested against the demo project.
 */
import type { Project } from '@next-nle/contracts';
import { canonicalViewport, durationInFramesFromMicros, formatSchemaErrors, validateSchema, type Handoff, type SchemaNode } from '@next-nle/motion-engine';
import { getLibraryShot, shotHandoffOut } from '@next-nle/shot-library';

export type AnyClip = Project['tracks'][number]['clips'][number];
export type Track = Project['tracks'][number];
export type MgClip = Extract<AnyClip, { type: 'mg' }>;

export interface ClipLocation {
  trackIndex: number;
  clipIndex: number;
  track: Track;
  clip: AnyClip;
}

export const MICROS = 1_000_000;
/** One microsecond of slack when comparing i64 strings parsed into UI numbers. */
const EPS = 1;

export function locateClip(project: Project, clipId: string | null): ClipLocation | null {
  if (!clipId) return null;
  for (let trackIndex = 0; trackIndex < project.tracks.length; trackIndex += 1) {
    const track = project.tracks[trackIndex]!;
    const clipIndex = track.clips.findIndex((c) => c.id === clipId);
    if (clipIndex >= 0) return { trackIndex, clipIndex, track, clip: track.clips[clipIndex]! };
  }
  return null;
}

export function clipKindLabel(clip: AnyClip): string {
  switch (clip.type) {
    case 'mg':
      return 'Motion';
    case 'footage':
      return 'Footage';
    case 'audio':
      return 'Audio';
    case 'subtitle':
      return 'Caption';
    case 'overlay':
      return 'Overlay';
  }
}

export interface Timing {
  start: number;
  duration: number;
  end: number;
}

export function timingOf(clip: AnyClip): Timing {
  const start = Number(clip.startMicros);
  const duration = Number(clip.durationMicros);
  return { start, duration, end: start + duration };
}

/** The previous MG clip whose end is exactly this clip's start (the continuity chain). */
export function mgIncoming(project: Project, clip: MgClip): { clip: MgClip; location: ClipLocation } | null {
  return mgIncomingAt(project, Number(clip.startMicros), clip.id);
}

/** Chain lookup by time, so insertion can ask before a clip exists. */
export function mgIncomingAt(project: Project, startMicros: number, excludeId: string | null): { clip: MgClip; location: ClipLocation } | null {
  let best: { clip: MgClip; location: ClipLocation } | null = null;
  for (let trackIndex = 0; trackIndex < project.tracks.length; trackIndex += 1) {
    const track = project.tracks[trackIndex]!;
    if (track.kind !== 'mg') continue;
    for (let clipIndex = 0; clipIndex < track.clips.length; clipIndex += 1) {
      const other = track.clips[clipIndex]!;
      if (other.type !== 'mg' || other.id === excludeId) continue;
      if (Math.abs(Number(other.startMicros) + Number(other.durationMicros) - startMicros) > EPS) continue;
      if (!best || Number(other.startMicros) > Number(best.clip.startMicros)) {
        best = { clip: other, location: { trackIndex, clipIndex, track, clip: other } };
      }
    }
  }
  return best;
}

/** True when this clip's incoming handoff carries the producing clip descriptor. */
export function handoffCarriesOutgoing(clip: MgClip, incoming: MgClip | null): boolean {
  if (!incoming) return true;
  const outgoing = clip.handoff['outgoing'] as { shotId?: unknown } | undefined;
  return !!outgoing && outgoing.shotId === incoming.shotId;
}

export type IssueLevel = 'error' | 'warn';

export interface Issue {
  level: IssueLevel;
  code: string;
  text: string;
}

const MIN_CAPTION_MICROS = 800_000;

/**
 * Diagnostics an editor can act on. Error severity blocks quality evidence
 * (constitution §4.9); warnings are advisory.
 */
export function continuityIssues(project: Project, clip: AnyClip): Issue[] {
  const issues: Issue[] = [];
  const t = timingOf(clip);

  if (clip.type === 'mg') {
    const incoming = mgIncoming(project, clip);
    if (incoming && !handoffCarriesOutgoing(clip, incoming.clip)) {
      issues.push({
        level: 'error',
        code: 'HANDOFF_OUTGOING_MISSING',
        text: `上一个 MG「${incoming.clip.name}」结束于本镜头起点，但 handoff.outgoing 缺失或不匹配：镜头边界会整场重置。`,
      });
    }
    for (const key of ['focusX', 'focusY'] as const) {
      const v = clip.handoff[key];
      if (typeof v === 'number' && (v < 0 || v > 1)) issues.push({ level: 'warn', code: 'FOCUS_OUTSIDE', text: `${key} = ${v} 超出 0–1，焦点会落在画面外。` });
    }
    const momentum = clip.handoff['momentum'];
    if (typeof momentum === 'number' && (momentum < 0 || momentum > 1)) issues.push({ level: 'warn', code: 'MOMENTUM_RANGE', text: `momentum = ${momentum} 超出 0–1。` });
    const shot = getLibraryShot(clip.shotId);
    if (!shot) {
      issues.push({ level: 'error', code: 'SHOT_UNKNOWN', text: `镜头库中没有 shotId「${clip.shotId}」。` });
    } else {
      const errors = validateSchema(shot.definition.propsSchema as SchemaNode, clip.props);
      if (errors.length) issues.push({ level: 'error', code: 'PROPS_INVALID', text: `props 不符合镜头 schema：${formatSchemaErrors(errors)}` });
    }
  }

  if (clip.type === 'subtitle') {
    if (!clip.text.trim()) issues.push({ level: 'warn', code: 'CAPTION_EMPTY', text: '字幕文本为空。' });
    if (t.duration < MIN_CAPTION_MICROS) issues.push({ level: 'warn', code: 'CAPTION_SHORT', text: `字幕时长 ${(t.duration / 1000).toFixed(0)} ms，低于 800 ms 可读下限。` });
  }

  if (clip.type === 'audio') {
    if (clip.gainDb > 0) issues.push({ level: 'warn', code: 'GAIN_POSITIVE', text: `增益 ${clip.gainDb} dB 为正，可能削波。` });
    if (t.duration <= 0) issues.push({ level: 'error', code: 'DURATION', text: '音量片段时长必须为正。' });
  }

  if (clip.type === 'footage') {
    const probe = project.assets.find((a) => a.id === clip.assetId)?.probe;
    const probeDuration = probe?.durationMicros ? Number(probe.durationMicros) : null;
    if (probe && probeDuration !== null) {
      const rate = clip.playbackRate.numerator / clip.playbackRate.denominator;
      const sourceOut = Number(clip.sourceInMicros) + t.duration * rate;
      if (sourceOut > probeDuration + EPS) {
        issues.push({
          level: 'warn',
          code: 'SOURCE_OVERRUN',
          text: `素材出点 ${(sourceOut / MICROS).toFixed(2)}s 超过源时长 ${(probeDuration / MICROS).toFixed(2)}s。`,
        });
      }
    }
    if (!project.assets.some((a) => a.id === clip.assetId)) issues.push({ level: 'error', code: 'ASSET_MISSING', text: '素材引用不存在。' });
  }

  if (clip.type === 'overlay' && !clip.enabled) issues.push({ level: 'warn', code: 'OVERLAY_DISABLED', text: '叠加层已停用，预览与导出中不可见。' });

  return issues;
}

export function firstClipForAsset(project: Project, assetId: string): AnyClip | null {
  for (const track of project.tracks) for (const clip of track.clips) if ('assetId' in clip && clip.assetId === assetId) return clip;
  return null;
}

export function formatSeconds(micros: number): string {
  return `${(micros / MICROS).toFixed(3)} s`;
}

/** Stable UI seed regeneration: wraps into u32 without touching the render path. */
export function nextSeed(seed: number): number {
  return (seed + 1) % 0x1_0000_0000;
}

/** The outgoing descriptor this clip will hand to its successor (same code path as render). */
export function outgoingHandoff(project: Project, clip: MgClip): { handoff: Handoff | null; error: string | null } {
  const fps = project.timebase.fps;
  try {
    return {
      handoff: shotHandoffOut({
        shotId: clip.shotId,
        fpsNumerator: fps.numerator,
        fpsDenominator: fps.denominator,
        durationInFrames: durationInFramesFromMicros(clip.durationMicros, fps.numerator, fps.denominator),
        props: clip.props,
        viewport: canonicalViewport('16:9'),
        seed: clip.seed,
        handoff: clip.handoff as Handoff,
      }),
      error: null,
    };
  } catch (e) {
    return { handoff: null, error: (e as Error).message };
  }
}
