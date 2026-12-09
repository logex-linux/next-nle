/** Pure timeline geometry: no DOM, fully unit-tested. Times are integer µs (UI-internal numbers). */
import type { Project } from '@next-nle/contracts';
import { trackCategory, type TrackCategory } from '../design-system/tokens';

export const RULER_H = 28;
export const MARKER_H = 20;
export const TRACK_GAP = 1;
export const HEADER_W = 196;
export const EDGE_HANDLE_PX = 6;

const TRACK_HEIGHT: Record<TrackCategory, number> = { video: 52, mg: 46, overlay: 30, subtitle: 32, audio: 46, sfx: 36 };

export interface Fps {
  numerator: number;
  denominator: number;
}

export interface ClipItem {
  id: string;
  trackId: string;
  trackIndex: number;
  type: Project['tracks'][number]['clips'][number]['type'];
  name: string;
  start: number;
  end: number;
  category: TrackCategory;
  shotId?: string;
  assetId?: string;
  sourceIn: number;
  text?: string;
  /** Has an incoming handoff from an abutting MG clip on the timeline. */
  chainedIn: boolean;
}

export interface TrackRow {
  id: string;
  index: number;
  name: string;
  kind: string;
  category: TrackCategory;
  muted: boolean;
  locked: boolean;
  y: number;
  height: number;
  /** Sorted by start; same-track clips never overlap, so also sorted by end. */
  clips: ClipItem[];
}

export interface Marker {
  id: string;
  at: number;
  end: number;
  kind: 'anchor' | 'cue';
  label: string;
  subkind: string;
}

export interface TimelineModel {
  rows: TrackRow[];
  markers: Marker[];
  duration: number;
  contentHeight: number;
  fps: Fps;
}

export function buildModel(project: Project): TimelineModel {
  let y = 0;
  let duration = 0;
  const rows: TrackRow[] = project.tracks.map((t, index) => {
    const category = trackCategory(t.kind, t.name);
    const height = TRACK_HEIGHT[category];
    const clips: ClipItem[] = t.clips
      .map((c) => {
        const start = Number(c.startMicros);
        const end = start + Number(c.durationMicros);
        duration = Math.max(duration, end);
        return {
          id: c.id,
          trackId: t.id,
          trackIndex: index,
          type: c.type,
          name: c.name,
          start,
          end,
          category,
          shotId: c.type === 'mg' ? c.shotId : undefined,
          assetId: 'assetId' in c ? c.assetId : undefined,
          sourceIn: 'sourceInMicros' in c ? Number(c.sourceInMicros) : 0,
          text: c.type === 'subtitle' ? c.text : undefined,
          chainedIn: false,
        };
      })
      .sort((a, b) => a.start - b.start);
    const row: TrackRow = { id: t.id, index, name: t.name, kind: t.kind, category, muted: t.muted, locked: t.locked, y, height, clips };
    y += height + TRACK_GAP;
    return row;
  });
  // Mark MG clips whose start abuts the end of another MG clip (continuity chain).
  const mgEnds = new Set(rows.flatMap((r) => (r.kind === 'mg' ? r.clips.map((c) => c.end) : [])));
  for (const r of rows) if (r.kind === 'mg') for (const c of r.clips) c.chainedIn = mgEnds.has(c.start);
  const markers: Marker[] = [
    ...project.semanticAnchors.map((a) => ({ id: a.id, at: Number(a.startMicros), end: Number(a.endMicros), kind: 'anchor' as const, label: a.label, subkind: a.kind })),
    ...project.cueToSfx.map((c) => ({ id: c.id, at: Number(c.atMicros), end: Number(c.atMicros), kind: 'cue' as const, label: c.cueId, subkind: 'sfx' })),
  ].sort((a, b) => a.at - b.at);
  return { rows, markers, duration, contentHeight: y, fps: project.timebase.fps };
}

export interface View {
  /** Pixels per second. */
  pps: number;
  /** Horizontal scroll in px (time 0 at x = -scrollX). */
  scrollX: number;
  scrollY: number;
  width: number;
  height: number;
}

export const MIN_PPS = 2;
export const MAX_PPS = 2400;

export function timeToX(micros: number, view: Pick<View, 'pps' | 'scrollX'>): number {
  return (micros / 1e6) * view.pps - view.scrollX;
}

export function xToTime(x: number, view: Pick<View, 'pps' | 'scrollX'>): number {
  return ((x + view.scrollX) / view.pps) * 1e6;
}

/** Zoom around an anchor x so the time under the cursor stays fixed. */
export function zoomAt(view: View, factor: number, anchorX: number): View {
  const pps = Math.min(MAX_PPS, Math.max(MIN_PPS, view.pps * factor));
  const t = xToTime(anchorX, view);
  const scrollX = Math.max(0, (t / 1e6) * pps - anchorX);
  return { ...view, pps, scrollX };
}

export function fitView(view: View, duration: number, padding = 48): View {
  const pps = Math.min(MAX_PPS, Math.max(MIN_PPS, (view.width - padding) / Math.max(1, duration / 1e6)));
  return { ...view, pps, scrollX: 0 };
}

/** Frame index containing `micros` (exact rational math). */
export function frameAt(micros: number, fps: Fps): number {
  return Number((BigInt(Math.max(0, Math.round(micros))) * BigInt(fps.numerator)) / (1_000_000n * BigInt(fps.denominator)));
}

/** Start time (µs) of a frame. */
export function frameStart(frame: number, fps: Fps): number {
  return Number((BigInt(frame) * 1_000_000n * BigInt(fps.denominator) + BigInt(fps.numerator) - 1n) / BigInt(fps.numerator));
}

export function snapToFrame(micros: number, fps: Fps): number {
  return frameStart(frameAt(micros, fps), fps);
}

/** HH:MM:SS:FF (non-drop-frame, nominal rate). */
export function timecode(micros: number, fps: Fps): string {
  const nominal = Math.round(fps.numerator / fps.denominator);
  const frame = frameAt(micros, fps);
  const ff = frame % nominal;
  const totalSeconds = Math.floor(frame / nominal);
  const ss = totalSeconds % 60;
  const mm = Math.floor(totalSeconds / 60) % 60;
  const hh = Math.floor(totalSeconds / 3600);
  const p = (n: number) => String(n).padStart(2, '0');
  return `${p(hh)}:${p(mm)}:${p(ss)}:${p(ff)}`;
}

export interface Tick {
  x: number;
  micros: number;
  major: boolean;
  label: string | null;
}

/** Adaptive ruler: major ticks at least `minMajorPx` apart, labelled; minor subdivisions. */
export function rulerTicks(view: View, fps: Fps, minMajorPx = 96): Tick[] {
  const frameUs = (1e6 * fps.denominator) / fps.numerator;
  const nominal = Math.round(fps.numerator / fps.denominator);
  const candidates: Array<{ us: number; minor: number; frames: boolean }> = [
    { us: frameUs, minor: 1, frames: true },
    { us: frameUs * 2, minor: 2, frames: true },
    { us: frameUs * 5, minor: 5, frames: true },
    { us: frameUs * 10, minor: 5, frames: true },
    ...[1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800, 3600].map((sec) => ({ us: sec * 1e6, minor: sec === 1 ? Math.min(nominal, 6) : sec % 5 === 0 ? 5 : 4, frames: false })),
  ];
  const step = candidates.find((c) => (c.us / 1e6) * view.pps >= minMajorPx) ?? candidates[candidates.length - 1]!;
  const ticks: Tick[] = [];
  const t0 = Math.max(0, xToTime(0, view));
  const t1 = xToTime(view.width, view);
  const first = Math.floor(t0 / step.us) * step.us;
  for (let major = first; major <= t1 + step.us; major += step.us) {
    const x = timeToX(major, view);
    if (x >= -1 && x <= view.width + 1) ticks.push({ x, micros: major, major: true, label: step.frames ? timecode(major, fps) : shortTime(major) });
    for (let k = 1; k < step.minor; k += 1) {
      const m = major + (step.us * k) / step.minor;
      const mx = timeToX(m, view);
      if (mx >= 0 && mx <= view.width) ticks.push({ x: mx, micros: m, major: false, label: null });
    }
  }
  return ticks;
}

function shortTime(micros: number): string {
  const total = Math.round(micros / 1e6);
  const m = Math.floor(total / 60);
  const s = total % 60;
  return m > 0 ? `${m}:${String(s).padStart(2, '0')}` : `${s}s`;
}

/** Index of the first clip whose end > t (clips sorted, non-overlapping). */
function lowerBoundByEnd(clips: ClipItem[], t: number): number {
  let lo = 0;
  let hi = clips.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (clips[mid]!.end <= t) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/** O(log n + k) culling of the clips intersecting [t0, t1]. */
export function visibleClips(row: TrackRow, t0: number, t1: number): ClipItem[] {
  const out: ClipItem[] = [];
  for (let i = lowerBoundByEnd(row.clips, t0); i < row.clips.length; i += 1) {
    const c = row.clips[i]!;
    if (c.start > t1) break;
    out.push(c);
  }
  return out;
}

export function clipAt(row: TrackRow, t: number): ClipItem | null {
  const i = lowerBoundByEnd(row.clips, t);
  const c = row.clips[i];
  return c && c.start <= t ? c : null;
}

export function rowAtY(model: TimelineModel, y: number): TrackRow | null {
  for (const r of model.rows) if (y >= r.y && y < r.y + r.height) return r;
  return null;
}

export type HitPart = 'body' | 'start' | 'end';

export interface Hit {
  clip: ClipItem;
  row: TrackRow;
  part: HitPart;
}

/** Hit-test in track-area coordinates (x relative to canvas, y relative to the first track). */
export function hitTest(model: TimelineModel, view: View, x: number, y: number): Hit | null {
  const row = rowAtY(model, y);
  if (!row) return null;
  const t = xToTime(x, view);
  const slop = (EDGE_HANDLE_PX / view.pps) * 1e6;
  for (const clip of visibleClips(row, t - slop, t + slop)) {
    const x0 = timeToX(clip.start, view);
    const x1 = timeToX(clip.end, view);
    if (x < x0 - EDGE_HANDLE_PX || x > x1 + EDGE_HANDLE_PX) continue;
    const width = x1 - x0;
    const handle = Math.min(EDGE_HANDLE_PX, width / 3);
    if (Math.abs(x - x0) <= handle) return { clip, row, part: 'start' };
    if (Math.abs(x - x1) <= handle) return { clip, row, part: 'end' };
    if (x >= x0 && x <= x1) return { clip, row, part: 'body' };
  }
  return null;
}

/** Snap candidates: project start, playhead, every clip edge (minus excluded clip), anchors and cues. */
export function snapTargets(model: TimelineModel, playhead: number, excludeClipId?: string): number[] {
  const set = new Set<number>([0, playhead]);
  for (const r of model.rows) for (const c of r.clips) if (c.id !== excludeClipId) set.add(c.start).add(c.end);
  for (const m of model.markers) set.add(m.at);
  return [...set].sort((a, b) => a - b);
}

/** Nearest target within `thresholdPx` of any of the candidate edges; returns the delta to apply. */
export function snap(edges: number[], targets: number[], view: Pick<View, 'pps'>, thresholdPx = 8): { delta: number; at: number } | null {
  const limit = (thresholdPx / view.pps) * 1e6;
  let best: { delta: number; at: number } | null = null;
  for (const e of edges) {
    let lo = 0;
    let hi = targets.length - 1;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (targets[mid]! < e) lo = mid + 1;
      else hi = mid;
    }
    for (const i of [lo - 1, lo]) {
      const t = targets[i];
      if (t === undefined) continue;
      const d = t - e;
      if (Math.abs(d) <= limit && (!best || Math.abs(d) < Math.abs(best.delta))) best = { delta: d, at: t };
    }
  }
  return best;
}

/** Would [start, end) overlap another clip on the row? */
export function overlaps(row: TrackRow, start: number, end: number, ignoreId?: string): boolean {
  for (const c of visibleClips(row, start, end)) {
    if (c.id === ignoreId) continue;
    if (c.start < end && c.end > start) return true;
  }
  return false;
}
