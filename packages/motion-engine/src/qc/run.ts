/** End-to-end QC of one shot configuration, used by validate:shots, evidence and the in-app debugger. */
import type { RenderRequest } from '../core/input';
import type { Handoff } from '../handoff/protocol';
import type { Rect } from '../math/geometry';
import { safeRect, unitOf } from '../layout/viewport';
import { keyMomentsFor, renderFrame, renderFrameSvg, type ShotRegistry } from '../runtime/render';
import type { KeyMoments } from '../runtime/shot';
import { analyzeFrame, analyzeFreeze, analyzeWindow, collectQcBoxes, summarizeWindow, type QcFinding, type WindowFrame, type WindowMetrics } from './analyze';
import { planContactSheet, type ContactFrame } from './contact-sheet';

export interface ShotQcResult {
  shotId: string;
  orientation: string;
  durationInFrames: number;
  keyMoments: KeyMoments;
  contactFrames: ContactFrame[];
  findings: Array<QcFinding & { occurrences: number }>;
  metrics: WindowMetrics;
  determinism: { pass: boolean; checkedFrames: number[]; mismatches: number[] };
  handoffOut: Handoff;
  heroFirst: Rect | null;
  heroLast: Rect | null;
  /** svg sha256 per key frame. */
  keyFrameDigests: Record<string, string>;
}

export interface ShotQcOptions {
  /** Analyze every n-th frame for static checks (window/jump checks always use every frame). */
  jumpThreshold?: number;
  contactCount?: number;
}

function dedupe(findings: QcFinding[]): Array<QcFinding & { occurrences: number }> {
  const map = new Map<string, QcFinding & { occurrences: number }>();
  for (const f of findings) {
    const key = `${f.checkId}|${f.elementId ?? ''}`;
    const existing = map.get(key);
    if (existing) existing.occurrences += 1;
    else map.set(key, { ...f, occurrences: 1 });
  }
  return [...map.values()];
}

export function runShotQc(registry: ShotRegistry, request: Omit<RenderRequest, 'frame'>, options: ShotQcOptions = {}): ShotQcResult {
  const duration = request.durationInFrames;
  const safe = safeRect(request.viewport);
  const u = unitOf(request.viewport);
  const frames: WindowFrame[] = [];
  const findings: QcFinding[] = [];
  let heroFirst: Rect | null = null;
  let heroLast: Rect | null = null;
  let handoffOut: Handoff | null = null;
  for (let frame = 0; frame < duration; frame += 1) {
    const r = renderFrame(registry, { ...request, frame });
    const boxes = collectQcBoxes(r.scene);
    frames.push({ frame, boxes });
    findings.push(...analyzeFrame(boxes, { frame, safe, u }));
    if (frame === 0) heroFirst = r.heroRect;
    if (frame === duration - 1) {
      heroLast = r.heroRect;
      handoffOut = r.handoffOut;
    }
  }
  const shortSide = Math.min(request.viewport.width, request.viewport.height);
  const windowResult = analyzeWindow(frames, shortSide, options.jumpThreshold);
  findings.push(...windowResult.findings);
  if (frames.length >= 2) {
    findings.push(...analyzeFreeze(frames[frames.length - 2]!.boxes, frames[frames.length - 1]!.boxes, duration - 1));
  }
  const keyMoments = keyMomentsFor(registry, request);
  const contactFrames = planContactSheet(duration, keyMoments, options.contactCount ?? 12);

  // Determinism: key frames rendered twice from structurally cloned inputs must be byte-identical.
  const checked = [...new Set([0, keyMoments.entry, keyMoments.peak, keyMoments.freeze])];
  const mismatches: number[] = [];
  const keyFrameDigests: Record<string, string> = {};
  for (const frame of checked) {
    const a = renderFrameSvg(registry, { ...request, frame });
    const b = renderFrameSvg(registry, JSON.parse(JSON.stringify({ ...request, frame })) as RenderRequest);
    if (a.digest !== b.digest || a.renderKey !== b.renderKey) mismatches.push(frame);
    keyFrameDigests[String(frame)] = a.digest;
  }
  if (mismatches.length) {
    findings.push({ checkId: 'determinism', category: 'determinism', severity: 'error', message: `Repeated renders differ at frames ${mismatches.join(', ')}.` });
  }
  const metrics = summarizeWindow(frames, findings, shortSide);
  return {
    shotId: request.shotId,
    orientation: request.viewport.orientation,
    durationInFrames: duration,
    keyMoments,
    contactFrames,
    findings: dedupe(findings),
    metrics,
    determinism: { pass: mismatches.length === 0, checkedFrames: checked, mismatches },
    handoffOut: handoffOut!,
    heroFirst,
    heroLast,
    keyFrameDigests,
  };
}
