/**
 * Contract v1.1 ripple edits for the mock backend. This is a line-by-line port of
 * the kernel's `crates/nle-core/src/ripple.rs` so UI behaviour matches the real
 * service: downstream clips on the edited track move, linked groups move with
 * them, anchors/cues/checkpoints inside a removed span collapse to its start, and
 * every failure is a TRANSACTION_CONFLICT. Operates on a private clone.
 */
import { parseI64Micros, type CommandBody, type Project } from '@next-nle/contracts';

export class RippleConflict extends Error {
  constructor(
    message: string,
    readonly path: string,
  ) {
    super(message);
    this.name = 'RippleConflict';
  }
}

type RippleBody = Extract<CommandBody, { type: 'timeline.ripple_insert' | 'timeline.ripple_remove' | 'timeline.ripple_trim' }>;
type AnyClip = Project['tracks'][number]['clips'][number];

const conflict = (message: string, path: string): never => {
  throw new RippleConflict(message, path);
};

function us(value: unknown, path: string): bigint {
  if (typeof value !== 'string') return conflict('canonical i64 microseconds required', path);
  try {
    return parseI64Micros(value);
  } catch {
    return conflict('canonical i64 microseconds required', path);
  }
}

const I64_MAX = (1n << 63n) - 1n;

function interval(clip: { startMicros: string; durationMicros: string }): [bigint, bigint] {
  const start = us(clip.startMicros, '/body/clip');
  const duration = us(clip.durationMicros, '/body/clip');
  if (start < 0n || duration <= 0n) conflict('invalid ripple interval', '/body/clip');
  const end = start + duration;
  if (end > I64_MAX) conflict('time overflow', '/body/clip');
  return [start, end];
}

function assertUnlocked(track: Project['tracks'][number]): void {
  if (track.locked !== false) conflict('ripple affects a locked or malformed track', '/tracks');
}

function shifted(time: bigint, delta: bigint): bigint {
  const next = time + delta;
  if (next < 0n || next > I64_MAX) conflict('ripple time outside nonnegative i64', '/body/timeMicros');
  return next;
}

function mapTime(time: bigint, from: bigint, to: bigint, delta: bigint): bigint {
  if (time >= to) return shifted(time, delta);
  if (time >= from) return from;
  return time;
}

function moveDownstream(p: Project, ti: number, from: bigint, to: bigint, delta: bigint, excluded: Set<string>, removeCues: boolean): void {
  const groups = new Set<string>();
  for (const clip of p.tracks[ti]!.clips) {
    if (!excluded.has(clip.id) && interval(clip)[0] >= to && clip.linkGroupId) groups.add(clip.linkGroupId);
  }
  p.tracks.forEach((track, index) => {
    const changes = track.clips.filter((clip) => {
      if (excluded.has(clip.id)) return false;
      const linked = clip.linkGroupId !== undefined && groups.has(clip.linkGroupId);
      const downstream = index === ti && us(clip.startMicros, '/tracks') >= to;
      return linked || downstream;
    });
    if (changes.length) assertUnlocked(track);
    for (const clip of changes) clip.startMicros = shifted(us(clip.startMicros, '/tracks'), delta).toString();
  });

  const removedAnchors = new Set<string>();
  p.semanticAnchors = p.semanticAnchors.filter((anchor) => {
    const contained = from < to && us(anchor.startMicros, '/semanticAnchors') >= from && us(anchor.endMicros, '/semanticAnchors') <= to;
    if (contained) removedAnchors.add(anchor.id);
    return !contained;
  });
  for (const anchor of p.semanticAnchors) {
    anchor.startMicros = mapTime(us(anchor.startMicros, '/semanticAnchors'), from, to, delta).toString();
    anchor.endMicros = mapTime(us(anchor.endMicros, '/semanticAnchors'), from, to, delta).toString();
  }

  p.cueToSfx = p.cueToSfx.filter((cue) => !removedAnchors.has(cue.cueId) && !(removeCues && excluded.has(cue.cueId)));
  for (const cue of p.cueToSfx) cue.atMicros = mapTime(us(cue.atMicros, '/cueToSfx'), from, to, delta).toString();

  for (const checkpoint of p.checkpoints ?? []) {
    checkpoint.timeMicros = mapTime(us(checkpoint.timeMicros, '/checkpoints'), from, to, delta).toString();
  }
}

function rate(clip: AnyClip): [bigint, bigint] {
  const [n, d] = clip.type === 'footage' ? [BigInt(clip.playbackRate.numerator), BigInt(clip.playbackRate.denominator)] : [1n, 1n];
  if (n <= 0n || d <= 0n) conflict('invalid playback rate', '/playbackRate');
  return [n, d];
}

function sourceShift(clip: AnyClip, amount: bigint): bigint {
  const [n, d] = rate(clip);
  const scaled = amount * n;
  if (scaled % d !== 0n) conflict('trim edge is not exactly representable in source microseconds', '/body/timeMicros');
  return scaled / d;
}

/** Minimal source out point that covers the timeline duration (ceil), as in `timeline::source_range`. */
function requiredSourceOut(clip: Extract<AnyClip, { type: 'footage' | 'audio' }>): bigint {
  const input = us(clip.sourceInMicros, '/sourceInMicros');
  const duration = us(clip.durationMicros, '/durationMicros');
  const [n, d] = rate(clip);
  if (input < 0n || duration <= 0n) conflict('source range/rate must be positive', '/sourceInMicros');
  return input + (duration * n + d - 1n) / d;
}

/** Applies one ripple body in place on `p` (callers pass a clone). */
export function applyRipple(p: Project, body: RippleBody): void {
  const ti = p.tracks.findIndex((t) => t.id === body.trackId);
  if (ti < 0) conflict('ripple track missing', '/body/trackId');
  const track = p.tracks[ti]!;
  assertUnlocked(track);

  if (body.type === 'timeline.ripple_insert') {
    const [from, end] = interval(body.clip);
    for (const clip of track.clips) {
      const [start, out] = interval(clip);
      if (start < from && from < out) conflict('ripple insertion requires a clip boundary or gap', '/body/clip/startMicros');
    }
    moveDownstream(p, ti, from, from, end - from, new Set(), false);
    p.tracks[ti]!.clips.push(structuredClone(body.clip) as AnyClip);
    return;
  }

  const ci = track.clips.findIndex((c) => c.id === body.clipId);
  if (ci < 0) conflict('clip is not on requested ripple track', '/body/clipId');
  const selected = track.clips[ci]!;
  const [start, end] = interval(selected);
  const remove = body.type === 'timeline.ripple_remove';
  const group = selected.linkGroupId;
  const targets: AnyClip[] = [];
  const excluded = new Set<string>();
  p.tracks.forEach((t, index) => {
    t.clips.forEach((clip, indexClip) => {
      const linked = group !== undefined && clip.linkGroupId === group;
      const media = clip.type === 'footage' || clip.type === 'audio';
      const sameSpan = () => {
        const [s, e] = interval(clip);
        return s === start && e === end;
      };
      if ((index === ti && indexClip === ci) || (linked && (remove || (media && sameSpan())))) {
        assertUnlocked(t);
        targets.push(clip);
        excluded.add(clip.id);
      }
    });
  });

  if (remove) {
    for (const t of p.tracks) t.clips = t.clips.filter((c) => !excluded.has(c.id));
    moveDownstream(p, ti, start, end, start - end, excluded, true);
    return;
  }

  const edge = us(body.timeMicros, '/body/timeMicros');
  const isIn = body.edge === 'in';
  if (edge < 0n || (isIn && edge >= end) || (!isIn && edge <= start)) {
    conflict('trim must leave a positive nonnegative timeline interval', '/body/timeMicros');
  }
  const amount = isIn ? edge - start : edge - end;
  const duration = isIn ? end - edge : edge - start;
  for (const clip of targets) {
    if (clip.type === 'footage' || clip.type === 'audio') {
      if (isIn) clip.sourceInMicros = shifted(us(clip.sourceInMicros, '/sourceInMicros'), sourceShift(clip, amount)).toString();
      clip.durationMicros = duration.toString();
      if (!isIn && clip.sourceOutMicros !== undefined) {
        clip.sourceOutMicros = requiredSourceOut({ ...clip, sourceOutMicros: undefined }).toString();
      }
    } else {
      clip.durationMicros = duration.toString();
    }
  }
  const [from, to, delta] = isIn
    ? amount >= 0n
      ? [start, edge, -amount]
      : [start, start, -amount]
    : amount >= 0n
      ? [end, end, amount]
      : [edge, end, amount];
  moveDownstream(p, ti, from, to, delta, excluded, false);
}
