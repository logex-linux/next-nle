/**
 * Continuous handoff inspection: the frames around a cut between two MG clips,
 * rendered through the shared entry, plus the boundary verdict (does anything
 * vanish or jump, i.e. is this a stage reset?).
 */
import type { MgClip, Project } from '@next-nle/contracts';
import { analyzeBoundary, collectQcBoxes, renderFrame, type Orientation, type QcFinding } from '@next-nle/motion-engine';
import { shotRegistry } from '@next-nle/shot-library';
import { mgIncoming } from '../inspector/clip-model';
import { mgRequest } from './composition';

export interface TransitionFrame {
  micros: number;
  /** 'out' = last frames of the previous clip, 'in' = first frames of this one. */
  side: 'out' | 'in';
  /** Frames from the cut (negative = before). */
  offset: number;
  clipId: string;
  label: string;
}

export interface TransitionWindow {
  previous: MgClip | null;
  current: MgClip;
  /** Cut time: end of the previous clip == start of this one. */
  boundaryMicros: number;
  frames: TransitionFrame[];
}

const FRAME_STEP_LIMIT = 12;

/**
 * `count` frames on each side of the cut, one frame apart, clamped to each
 * clip's own span (a short predecessor contributes fewer frames, never a wrap).
 */
export function transitionWindow(project: Project, clip: MgClip, count = 3): TransitionWindow {
  const fps = project.timebase.fps;
  const frameMicros = (1_000_000 * fps.denominator) / fps.numerator;
  const previous = mgIncoming(project, clip)?.clip ?? null;
  const boundaryMicros = Number(clip.startMicros);
  const n = Math.max(1, Math.min(FRAME_STEP_LIMIT, Math.round(count)));
  const frames: TransitionFrame[] = [];
  if (previous) {
    const last = Number(previous.startMicros) + Number(previous.durationMicros);
    for (let i = n; i >= 1; i -= 1) {
      const micros = Math.max(Number(previous.startMicros), last - i * frameMicros);
      frames.push({ micros, side: 'out', offset: -i, clipId: previous.id, label: `${previous.name} · 末 ${i}` });
    }
  }
  const end = Number(clip.startMicros) + Number(clip.durationMicros);
  for (let i = 0; i < n; i += 1) {
    frames.push({ micros: Math.min(end - 1, boundaryMicros + i * frameMicros), side: 'in', offset: i, clipId: clip.id, label: i === 0 ? `${clip.name} · 首帧` : `${clip.name} · 第 ${i} 帧` });
  }
  return { previous, current: clip, boundaryMicros, frames };
}

/** Scene boxes at a transition frame, for the boundary comparison. */
export function boxesAt(project: Project, clip: MgClip, micros: number, orientation: Orientation) {
  const request = mgRequest(project, clip, micros, orientation);
  try {
    const scene = renderFrame(shotRegistry, request).scene;
    return collectQcBoxes(scene);
  } catch {
    return [];
  }
}

export interface BoundaryVerdict {
  findings: QcFinding[];
  /** True when every element of the outgoing settled frame is present at the cut with continuity. */
  continuous: boolean;
  previousShotId: string | null;
  currentShotId: string;
  /** Carried focus displacement in normalized units (what the eye tracks across the cut). */
  focusShift: number | null;
}

/**
 * Compares the last frame of the outgoing clip with the first frame of the
 * incoming one, after the incoming shot has had its handoff applied. A jump or
 * disappearance means the stage reset instead of relaying.
 */
export function boundaryVerdict(project: Project, clip: MgClip, orientation: Orientation): BoundaryVerdict {
  const previous = mgIncoming(project, clip)?.clip ?? null;
  const currentShotId = clip.shotId;
  if (!previous) return { findings: [], continuous: true, previousShotId: null, currentShotId, focusShift: null };
  const last = Number(previous.startMicros) + Number(previous.durationMicros);
  const prevBoxes = boxesAt(project, previous, last - 1, orientation);
  const inBoxes = boxesAt(project, clip, Number(clip.startMicros), orientation);
  const findings = analyzeBoundary(prevBoxes, inBoxes);
  const prevFocus = previous.handoff;
  const curFocus = clip.handoff as { focusX?: number; focusY?: number };
  const shift =
    typeof curFocus.focusX === 'number' && typeof curFocus.focusY === 'number' && typeof prevFocus.focusX === 'number' && typeof prevFocus.focusY === 'number'
      ? Math.hypot(curFocus.focusX - prevFocus.focusX, curFocus.focusY - prevFocus.focusY)
      : null;
  return {
    findings,
    continuous: findings.every((f) => f.severity !== 'error'),
    previousShotId: previous.shotId,
    currentShotId,
    focusShift: shift,
  };
}
