/**
 * EditorCommand builders. The UI never edits project state directly; every
 * gesture ends in exactly one of these serializable commands.
 */
import { formatI64Micros, type CommandBody, type EditorCommand, type JsonPatchOperation, type MgClip, type Project } from '@next-nle/contracts';
import { escapePointer } from './json-patch';

export type IdFactory = () => string;
export const defaultId: IdFactory = () => crypto.randomUUID();

export function command(expectedRevision: number, body: CommandBody, newId: IdFactory = defaultId): EditorCommand {
  return { commandId: newId(), expectedRevision, body };
}

const us = (n: number) => formatI64Micros(BigInt(Math.round(n)));

type AnyClip = Project['tracks'][number]['clips'][number];

export function findClip(project: Project, clipId: string): { trackIndex: number; clipIndex: number; clip: AnyClip } | null {
  for (let ti = 0; ti < project.tracks.length; ti += 1) {
    const ci = project.tracks[ti]!.clips.findIndex((c) => c.id === clipId);
    if (ci >= 0) return { trackIndex: ti, clipIndex: ci, clip: project.tracks[ti]!.clips[ci]! };
  }
  return null;
}

/** Move a clip in time and optionally to another track of the same kind (atomic). */
export function moveClipBody(project: Project, clipId: string, startMicros: number, targetTrackId?: string): CommandBody {
  const found = findClip(project, clipId);
  if (!found) throw new Error(`clip ${clipId} not found`);
  const source = project.tracks[found.trackIndex]!;
  if (!targetTrackId || targetTrackId === source.id) {
    return { type: 'timeline.update_clip', clipId, patch: { op: 'replace', path: '/startMicros', value: us(startMicros) } };
  }
  const moved = { ...found.clip, startMicros: us(startMicros) };
  return {
    type: 'transaction.apply',
    mode: 'all_or_nothing',
    commands: [
      { type: 'timeline.remove_clip', clipId },
      { type: 'timeline.insert_clip', trackId: targetTrackId, clip: moved as never },
    ],
  };
}

/** Trim either edge. Left trims also advance sourceIn so the picture stays put. */
export function trimClipBody(project: Project, clipId: string, edge: 'start' | 'end', startMicros: number, durationMicros: number): CommandBody {
  const found = findClip(project, clipId);
  if (!found) throw new Error(`clip ${clipId} not found`);
  const c = found.clip;
  const ops: CommandBody[] = [];
  if (edge === 'start') {
    const delta = startMicros - Number(c.startMicros);
    ops.push({ type: 'timeline.update_clip', clipId, patch: { op: 'replace', path: '/startMicros', value: us(startMicros) } });
    if ('sourceInMicros' in c) {
      const rate = c.type === 'footage' ? c.playbackRate.numerator / c.playbackRate.denominator : 1;
      ops.push({ type: 'timeline.update_clip', clipId, patch: { op: 'replace', path: '/sourceInMicros', value: us(Math.max(0, Number(c.sourceInMicros) + delta * rate)) } });
    }
  }
  ops.push({ type: 'timeline.update_clip', clipId, patch: { op: 'replace', path: '/durationMicros', value: us(durationMicros) } });
  return ops.length === 1 ? ops[0]! : { type: 'transaction.apply', mode: 'all_or_nothing', commands: ops as [CommandBody, ...CommandBody[]] };
}

/** Set one MG prop (JSON pointer into /props). */
export function setMgPropBody(clip: MgClip, key: string, value: unknown): CommandBody {
  const op: JsonPatchOperation = key in clip.props ? { op: 'replace', path: `/props/${escapePointer(key)}`, value } : { op: 'add', path: `/props/${escapePointer(key)}`, value };
  return { type: 'timeline.update_clip', clipId: clip.id, patch: op };
}

export function setHandoffBody(clipId: string, handoff: Record<string, unknown>): CommandBody {
  return { type: 'timeline.update_clip', clipId, patch: { op: 'replace', path: '/handoff', value: handoff } };
}

export function setSeedBody(clipId: string, seed: number): CommandBody {
  return { type: 'timeline.update_clip', clipId, patch: { op: 'replace', path: '/seed', value: seed >>> 0 } };
}

export function renameClipBody(clipId: string, name: string): CommandBody {
  const trimmed = name.trim();
  if (!trimmed) throw new Error('clip name must not be empty');
  return { type: 'timeline.update_clip', clipId, patch: { op: 'replace', path: '/name', value: trimmed } };
}

/** Set an arbitrary clip field (audio gain, caption text, …). `add` replaces an existing member. */
export function setClipFieldBody(clipId: string, pointer: string, value: unknown): CommandBody {
  return { type: 'timeline.update_clip', clipId, patch: { op: 'add', path: pointer.startsWith('/') ? pointer : `/${pointer}`, value } };
}

export function removeClipBody(clipId: string): CommandBody {
  return { type: 'timeline.remove_clip', clipId };
}

export function insertMgClipBody(
  trackId: string,
  clip: { id: string; name: string; shotId: string; startMicros: number; durationMicros: number; seed: number; props: Record<string, unknown>; handoff: Record<string, unknown> },
): CommandBody {
  return {
    type: 'timeline.insert_clip',
    trackId,
    clip: {
      type: 'mg',
      id: clip.id,
      name: clip.name,
      startMicros: us(clip.startMicros),
      durationMicros: us(clip.durationMicros),
      shotId: clip.shotId,
      seed: clip.seed >>> 0,
      props: clip.props,
      handoff: clip.handoff,
    },
  };
}

export function setTrackFlagBody(project: Project, trackId: string, flag: 'muted' | 'locked', value: boolean): CommandBody {
  const ti = project.tracks.findIndex((t) => t.id === trackId);
  if (ti < 0) throw new Error(`track ${trackId} not found`);
  return { type: 'project.patch', patch: { operations: [{ op: 'replace', path: `/tracks/${ti}/${flag}`, value }] } };
}

export function toggleVariantBody(project: Project, variantId: string, enabled: boolean): CommandBody {
  const v = project.variants.find((x) => x.id === variantId);
  if (!v) throw new Error(`variant ${variantId} not found`);
  return { type: 'variants.upsert', variant: { ...v, enabled } };
}
