/**
 * Frame and motion-window QC computed from the scene graph (no pixels needed):
 * safe area, text overflow / containment, glyph coverage (乱码), WCAG contrast,
 * subject occlusion, layout jumps, final-freeze stability and continuity.
 */
import { compositeHex, contrastRatio, isHexColor } from '../math/color';
import { applyMatrix, containsRect, IDENTITY, intersectRect, multiply, rectArea, transformRect, type Matrix, type Rect } from '../math/geometry';
import type { Scene, SceneNode, Transform } from '../scene/types';

export type QcCategory =
  | 'safe_area'
  | 'subject_occlusion'
  | 'layout_jump'
  | 'continuity'
  | 'determinism'
  | 'export_parity'
  | 'text_overflow'
  | 'contrast'
  | 'glyph_coverage'
  | 'freeze_stability';

export type QcSeverity = 'error' | 'warning' | 'info';

export interface QcFinding {
  checkId: string;
  category: QcCategory;
  severity: QcSeverity;
  message: string;
  frame?: number;
  elementId?: string;
}

export interface QcBox {
  id: string;
  role: string;
  critical: boolean;
  rect: Rect;
  /** Visible part after clipping (null if fully clipped). */
  visible: Rect | null;
  opacity: number;
  text?: string;
  fontSize?: number;
  fill?: string;
  backdrop?: string;
  overflow?: boolean;
  missingGlyphs?: string[];
  container?: Rect;
  slack?: number;
}

function transformMatrix(t: Transform | undefined): Matrix {
  if (!t) return IDENTITY;
  const sx = (t.scaleX ?? 1) * (t.scale ?? 1);
  const sy = (t.scaleY ?? 1) * (t.scale ?? 1);
  const ox = t.originX ?? 0;
  const oy = t.originY ?? 0;
  const rad = ((t.rotate ?? 0) * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  let m: Matrix = [1, 0, 0, 1, t.x ?? 0, t.y ?? 0];
  m = multiply(m, [1, 0, 0, 1, ox, oy]);
  m = multiply(m, [cos, sin, -sin, cos, 0, 0]);
  m = multiply(m, [sx, 0, 0, sy, 0, 0]);
  m = multiply(m, [1, 0, 0, 1, -ox, -oy]);
  return m;
}

export function collectQcBoxes(scene: Scene): QcBox[] {
  const out: QcBox[] = [];
  const viewportRect: Rect = { x: 0, y: 0, width: scene.width, height: scene.height };
  const walk = (node: SceneNode, m: Matrix, opacity: number, clip: Rect | null) => {
    const alpha = opacity * (node.opacity ?? 1);
    if (alpha <= 0.0005) return;
    if (node.kind === 'group') {
      const gm = multiply(m, transformMatrix(node.transform));
      let gclip = clip;
      if (node.clip) {
        const c = transformRect(gm, node.clip);
        gclip = gclip ? intersectRect(gclip, c) : c;
        if (!gclip) return;
      }
      for (const child of node.children) walk(child, gm, alpha, gclip);
      return;
    }
    if (!node.qc) return;
    const rect = transformRect(m, node.qc.box);
    const bounded = clip ? intersectRect(rect, clip) : rect;
    out.push({
      id: node.qc.id,
      role: node.qc.role,
      critical: node.qc.critical,
      rect,
      visible: bounded ? intersectRect(bounded, viewportRect) : null,
      opacity: alpha,
      text: node.qc.text,
      fontSize: node.qc.fontSize !== undefined ? node.qc.fontSize * Math.hypot(m[0], m[1]) : undefined,
      fill: node.qc.fill,
      backdrop: node.qc.backdrop,
      overflow: node.qc.overflow,
      missingGlyphs: node.qc.missingGlyphs,
      container: node.qc.container ? transformRect(m, node.qc.container) : undefined,
      slack: node.qc.slack !== undefined ? node.qc.slack * Math.hypot(m[0], m[1]) : undefined,
    });
  };
  walk(scene.root, IDENTITY, 1, null);
  return out;
}

/** Elements at or above this opacity are treated as "fully visible" for hard checks. */
export const VISIBLE_OPACITY = 0.98;

export interface FrameQcOptions {
  frame: number;
  safe: Rect;
  /** Pixels per responsive unit; large-text threshold scales with it. */
  u: number;
}

export function analyzeFrame(boxes: QcBox[], options: FrameQcOptions): QcFinding[] {
  const findings: QcFinding[] = [];
  const { frame, safe } = options;
  const subjects = boxes.filter((b) => b.role === 'subject');
  for (const box of boxes) {
    if (box.role === 'subject') continue;
    const visible = box.visible;
    const solid = box.opacity >= VISIBLE_OPACITY && visible && rectArea(visible) > 0;
    if (box.missingGlyphs && box.missingGlyphs.length > 0) {
      findings.push({ checkId: 'glyph-coverage', category: 'glyph_coverage', severity: 'error', frame, elementId: box.id, message: `Missing glyphs ${box.missingGlyphs.join(' ')} would render as tofu.` });
    }
    if (box.overflow) {
      findings.push({ checkId: 'text-overflow', category: 'text_overflow', severity: 'error', frame, elementId: box.id, message: `Text "${box.text ?? ''}" does not fit its layout box.` });
    }
    if (!solid || !visible) continue;
    if (box.critical && !containsRect(safe, visible, 1)) {
      findings.push({ checkId: 'safe-area', category: 'safe_area', severity: 'error', frame, elementId: box.id, message: `Critical element leaves the safe area (${fmtRect(visible)} vs ${fmtRect(safe)}).` });
    }
    if (box.container && !containsRect(box.container, box.rect, 1)) {
      findings.push({ checkId: 'container-overflow', category: 'text_overflow', severity: 'error', frame, elementId: box.id, message: `Element overflows its container (${fmtRect(box.rect)} vs ${fmtRect(box.container)}).` });
    }
    if (box.role === 'text' && box.fill && box.backdrop && isHexColor(box.fill) && isHexColor(box.backdrop)) {
      const effective = compositeHex(box.fill, box.backdrop, Math.min(1, box.opacity));
      const ratio = contrastRatio(effective, box.backdrop);
      const large = (box.fontSize ?? 0) >= 36 * options.u;
      const min = large ? 3 : 4.5;
      if (ratio < min) {
        findings.push({ checkId: 'contrast', category: 'contrast', severity: 'error', frame, elementId: box.id, message: `Contrast ${ratio.toFixed(2)}:1 < ${min}:1 for "${box.text ?? ''}".` });
      }
    }
    if (box.critical && box.role !== 'hero') {
      for (const subject of subjects) {
        const sv = subject.visible ?? subject.rect;
        const overlap = rectArea(intersectRect(sv, visible));
        if (overlap / Math.max(1, rectArea(sv)) > 0.02) {
          findings.push({ checkId: 'subject-occlusion', category: 'subject_occlusion', severity: 'error', frame, elementId: box.id, message: `Element covers ${(100 * overlap / rectArea(sv)).toFixed(1)}% of subject ${subject.id}.` });
        }
      }
    }
  }
  return findings;
}

function fmtRect(r: Rect): string {
  return `[${r.x.toFixed(1)},${r.y.toFixed(1)} ${r.width.toFixed(1)}×${r.height.toFixed(1)}]`;
}

function center(r: Rect) {
  return applyMatrix(IDENTITY, { x: r.x + r.width / 2, y: r.y + r.height / 2 });
}

export interface WindowFrame {
  frame: number;
  boxes: QcBox[];
}

export interface WindowMetrics {
  /** Largest per-frame displacement of a fully visible element, as a fraction of the short side. */
  layoutJumpScore: number;
  /** Largest fraction of a subject covered by a critical element. */
  subjectOverlapScore: number;
  /** 1 − mean normalized per-frame displacement (1 = perfectly stable). */
  temporalStabilityScore: number;
  safeAreaViolations: number;
  subjectOcclusions: number;
}

/**
 * Layout-jump detection over consecutive frames: a fully visible element must
 * not teleport (displacement > `jumpThreshold` × short side in one frame) and
 * must not pop from invisible to fully visible in a single frame.
 */
export function analyzeWindow(frames: WindowFrame[], shortSide: number, jumpThreshold = 0.12): { findings: QcFinding[]; metrics: Omit<WindowMetrics, 'safeAreaViolations' | 'subjectOcclusions' | 'subjectOverlapScore'> } {
  const findings: QcFinding[] = [];
  let maxJump = 0;
  let sum = 0;
  let count = 0;
  for (let i = 1; i < frames.length; i += 1) {
    const prev = new Map(frames[i - 1]!.boxes.map((b) => [b.id, b]));
    const contiguous = frames[i]!.frame - frames[i - 1]!.frame === 1;
    for (const box of frames[i]!.boxes) {
      const before = prev.get(box.id);
      if (!before) continue;
      if (before.opacity >= VISIBLE_OPACITY && box.opacity >= VISIBLE_OPACITY && before.visible && box.visible) {
        const a = center(before.rect);
        const b = center(box.rect);
        const d = Math.hypot(b.x - a.x, b.y - a.y) / shortSide;
        if (contiguous) {
          maxJump = Math.max(maxJump, d);
          sum += d;
          count += 1;
          if (d > jumpThreshold) {
            findings.push({ checkId: 'layout-jump', category: 'layout_jump', severity: 'error', frame: frames[i]!.frame, elementId: box.id, message: `Element jumped ${(d * 100).toFixed(1)}% of the short side in one frame.` });
          }
        }
      }
      if (contiguous && box.critical && before.opacity < 0.02 && box.opacity >= VISIBLE_OPACITY && box.role === 'text') {
        findings.push({ checkId: 'pop-in', category: 'layout_jump', severity: 'warning', frame: frames[i]!.frame, elementId: box.id, message: 'Text popped from invisible to fully visible in one frame.' });
      }
    }
  }
  const mean = count ? sum / count : 0;
  return { findings, metrics: { layoutJumpScore: Math.min(1, maxJump), temporalStabilityScore: Math.max(0, Math.min(1, 1 - mean * 10)) } };
}

/** The final freeze must be pixel-stable: nothing moves or fades in the last frames. */
export function analyzeFreeze(beforeLast: QcBox[], last: QcBox[], frame: number): QcFinding[] {
  const findings: QcFinding[] = [];
  const prev = new Map(beforeLast.map((b) => [b.id, b]));
  for (const box of last) {
    const before = prev.get(box.id);
    if (!before) {
      if (box.opacity > 0.02) findings.push({ checkId: 'freeze-stability', category: 'freeze_stability', severity: 'error', frame, elementId: box.id, message: 'Element appears on the final frame.' });
      continue;
    }
    const moved = Math.abs(before.rect.x - box.rect.x) + Math.abs(before.rect.y - box.rect.y) + Math.abs(before.rect.width - box.rect.width) + Math.abs(before.rect.height - box.rect.height);
    if (moved > 0.5 || Math.abs(before.opacity - box.opacity) > 0.01) {
      findings.push({ checkId: 'freeze-stability', category: 'freeze_stability', severity: 'error', frame, elementId: box.id, message: `Final freeze not settled (moved ${moved.toFixed(2)} px, opacity Δ ${(box.opacity - before.opacity).toFixed(3)}).` });
    }
    if (box.critical && box.role === 'text' && box.opacity < VISIBLE_OPACITY) {
      findings.push({ checkId: 'freeze-complete', category: 'freeze_stability', severity: 'error', frame, elementId: box.id, message: 'Critical text is not fully visible on the final freeze frame.' });
    }
  }
  return findings;
}

/** Continuity across a shot boundary: next shot's frame-0 hero must start where the previous ended. */
export function analyzeContinuity(prevLastHero: Rect | null, nextFirstHero: Rect | null, tolerancePx = 1.5): QcFinding[] {
  if (!prevLastHero) return [];
  if (!nextFirstHero) {
    return [{ checkId: 'handoff-continuity', category: 'continuity', severity: 'error', message: 'Next shot does not render the incoming focal object (stage reset).' }];
  }
  const d =
    Math.abs(prevLastHero.x - nextFirstHero.x) +
    Math.abs(prevLastHero.y - nextFirstHero.y) +
    Math.abs(prevLastHero.width - nextFirstHero.width) +
    Math.abs(prevLastHero.height - nextFirstHero.height);
  if (d > tolerancePx * 4) {
    return [{ checkId: 'handoff-continuity', category: 'continuity', severity: 'error', message: `Focal object discontinuity of ${d.toFixed(2)} px at the shot boundary.` }];
  }
  return [];
}

/**
 * Whole-scene continuity across a cut: every element visible on the previous
 * shot's last frame must still be on the next shot's frame 0 (as its "out:" copy)
 * at the same place and opacity — i.e. no stage reset, nothing vanishes.
 */
export function analyzeBoundary(prevLast: QcBox[], nextFirst: QcBox[], tolerancePx = 1.5): QcFinding[] {
  const findings: QcFinding[] = [];
  const next = new Map(nextFirst.map((b) => [b.id, b]));
  for (const box of prevLast) {
    if (box.role === 'subject' || box.role === 'hero' || box.opacity < 0.05 || !box.visible) continue;
    const carried = next.get(`out:${box.id}`);
    if (!carried || carried.opacity < box.opacity - 0.05) {
      findings.push({ checkId: 'boundary-vanish', category: 'continuity', severity: 'error', elementId: box.id, message: `Element ${box.id} disappears at the cut (stage reset).` });
      continue;
    }
    const d = Math.abs(carried.rect.x - box.rect.x) + Math.abs(carried.rect.y - box.rect.y) + Math.abs(carried.rect.width - box.rect.width) + Math.abs(carried.rect.height - box.rect.height);
    if (d > tolerancePx * 4) {
      findings.push({ checkId: 'boundary-jump', category: 'continuity', severity: 'error', elementId: box.id, message: `Element ${box.id} jumps ${d.toFixed(2)} px at the cut.` });
    }
  }
  return findings;
}

export function summarizeWindow(frames: WindowFrame[], findings: QcFinding[], shortSide: number): WindowMetrics {
  const { metrics } = analyzeWindow(frames, shortSide);
  let overlap = 0;
  for (const f of frames) {
    const subjects = f.boxes.filter((b) => b.role === 'subject');
    for (const s of subjects) {
      for (const b of f.boxes) {
        if (!b.critical || b.role === 'subject' || b.role === 'hero' || !b.visible || b.opacity < VISIBLE_OPACITY) continue;
        overlap = Math.max(overlap, rectArea(intersectRect(s.rect, b.visible)) / Math.max(1, rectArea(s.rect)));
      }
    }
  }
  return {
    ...metrics,
    subjectOverlapScore: Math.min(1, overlap),
    safeAreaViolations: findings.filter((f) => f.category === 'safe_area' && f.severity === 'error').length,
    subjectOcclusions: findings.filter((f) => f.category === 'subject_occlusion' && f.severity === 'error').length,
  };
}
