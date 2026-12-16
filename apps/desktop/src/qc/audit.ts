/**
 * Director QC: audits one MG clip through the shared render entry and shapes the
 * result as `packages/contracts/quality-audit.schema.json`.
 *
 * This is a *preview* audit: SVG comes from the same entry the preview and the
 * export use and is hashed from those exact bytes, so a finding here is a
 * finding in the export. Agent A's `quality_audit` command produces the
 * authoritative PNG-backed audit; the panel prefers it when the shell exposes
 * it and falls back to this one inside the browser preview.
 */
import { formatI64Micros, type CommandBody, type MgClip, type Project } from '@next-nle/contracts';
import {
  collectQcBoxes,
  digestJson,
  durationInFramesFromMicros,
  createFrameServer,
  MOTION_ENGINE_VERSION,
  renderFrame,
  runShotQc,
  safeRect,
  sceneToSvg,
  sha256,
  VISIBLE_OPACITY,
  type ContactFrame,
  type QcFinding,
  type Rect,
  type Scene,
} from '@next-nle/motion-engine';
import { shotRegistry } from '@next-nle/shot-library';
import { setHandoffBody } from '../bridge/commands';
import { handoffCarriesOutgoing, mgIncoming, outgoingHandoff } from '../inspector/clip-model';
import { mgRequest } from '../preview/composition';
import { boundaryVerdict } from '../preview/transition';
import { isoNow } from '../state/wall-clock';
import { isWebSceneClip, WEB_SCENE_QC_BLOCKED_TEXT } from '../webscene/model';

export type Orientation = '16:9' | '9:16' | '1:1';
export type AuditCategory = 'safe_area' | 'subject_occlusion' | 'layout_jump' | 'continuity' | 'determinism' | 'export_parity';
export type AuditSeverity = 'error' | 'warning' | 'info';

export interface DirectorFix {
  label: string;
  body: CommandBody;
}

export interface DirectorFinding {
  checkId: string;
  category: AuditCategory;
  severity: AuditSeverity;
  status: 'pass' | 'fail' | 'blocked';
  message: string;
  frame: number;
  /** Absolute timeline microseconds, so a click can move the playhead. */
  timeUs: number;
  occurrences: number;
  /** Element box to highlight on the preview, in canvas pixels. */
  rect: Rect | null;
  /** Draw the safe-area outline alongside the box. */
  showSafe: boolean;
  fix?: DirectorFix;
}

interface AuditFrame {
  frameId: string;
  purpose: 'opening' | 'action' | 'result';
  frame: number;
  timeMicros: string;
  path: string;
  sha256: string;
  orientation: Orientation;
}

export interface QualityAudit {
  schemaVersion: '1.1.0';
  auditId: string;
  projectId: string;
  revision: number;
  createdAt: string;
  renderer: { version: string; platform: 'macos-arm64'; fpsNumerator: number; fpsDenominator: number; seed: number; handoffDigest: string; pipeline: 'preview-frame-export-shared' };
  status: 'pass' | 'fail' | 'blocked';
  summary: { passed: number; failed: number; warnings: number; score: number };
  representativeFrames: AuditFrame[];
  motionWindows: Array<{
    windowId: string;
    startFrame: number;
    endFrame: number;
    startTimeMicros: string;
    endTimeMicros: string;
    contactSheetPath: string;
    metrics: { layoutJumpScore: number; subjectOverlapScore: number; temporalStabilityScore: number; safeAreaViolations: number; subjectOcclusions: number };
  }>;
  contactSheets: Array<{ sheetId: string; windowId: string; path: string; sha256: string; frameCount: number }>;
  finalFreezeFrame: { frame: number; timeMicros: string; path: string; sha256: string; orientation: Orientation };
  checks: Array<{ checkId: string; category: AuditCategory; severity: AuditSeverity; status: 'pass' | 'fail' | 'blocked'; message: string; evidencePaths: string[]; windowId: string }>;
}

export interface DirectorAudit {
  clipId: string;
  shotId: string;
  orientation: Orientation;
  audit: QualityAudit;
  findings: DirectorFinding[];
  contact: ContactFrame[];
  /** Opening-frame (cover) readability, reported separately from pass/fail. */
  cover: { readable: boolean; message: string };
}

/** The export-side entry for this registry, used to prove preview/export byte parity. */
const frameServer = createFrameServer(shotRegistry);

/** The schema's categories are closed; editor-only checks fold into the nearest one. */
const CATEGORY: Record<QcFinding['category'], AuditCategory> = {
  safe_area: 'safe_area',
  text_overflow: 'safe_area',
  contrast: 'safe_area',
  glyph_coverage: 'safe_area',
  subject_occlusion: 'subject_occlusion',
  layout_jump: 'layout_jump',
  freeze_stability: 'layout_jump',
  continuity: 'continuity',
  determinism: 'determinism',
  export_parity: 'export_parity',
};

/**
 * An element occludes the subject when more than this fraction of *its own* area
 * sits on the subject. Measuring against the subject instead would make a
 * full-frame (or wide) subject report nothing, because a small lower third can
 * never cover 18% of a whole frame.
 */
export const SUBJECT_OVERLAP_LIMIT = 0.18;

const frameToMicros = (frame: number, num: number, den: number) => Math.round((frame * 1_000_000 * den) / num);

function uuidFromDigest(seed: string): string {
  const hex = sha256(seed).slice('sha256:'.length);
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-4${hex.slice(13, 16)}-8${hex.slice(17, 20)}-${hex.slice(20, 32)}`;
}

function intersectionArea(a: Rect, b: Rect): number {
  const w = Math.min(a.x + a.width, b.x + b.width) - Math.max(a.x, b.x);
  const h = Math.min(a.y + a.height, b.y + b.height) - Math.max(a.y, b.y);
  return w > 0 && h > 0 ? w * h : 0;
}

/** Share of `a` (the element) that lies on `b` (the subject). */
function overlapOfElement(a: Rect, b: Rect): number {
  return intersectionArea(a, b) / Math.max(1, a.width * a.height);
}

/**
 * Every subject box active at a timeline time, in canvas pixels. Project `bbox`
 * values are `NormalizedRect` (0..1 of the canvas) while QC boxes are canvas
 * pixels, so they must be converted before they can be compared at all. All
 * active anchors are returned: a frame can hold more than one subject, and
 * taking only the first silently ignored every other one.
 */
function subjectRectsAt(project: Project, absoluteMicros: number, canvas: { width: number; height: number }): Rect[] {
  return project.semanticAnchors
    .filter((a) => a.kind === 'subject' && a.bbox && Number(a.startMicros) <= absoluteMicros && absoluteMicros < Number(a.endMicros))
    .map((a) => {
      const b = a.bbox!;
      return { x: b.x * canvas.width, y: b.y * canvas.height, width: b.width * canvas.width, height: b.height * canvas.height };
    });
}

function sceneAt(project: Project, clip: MgClip, micros: number, orientation: Orientation): Scene {
  return renderFrame(shotRegistry, mgRequest(project, clip, micros, orientation)).scene;
}

/**
 * Raised when a Web Scene clip is sent to the template audit path. A Web Scene
 * is never rendered through the shot registry: it needs native admission and
 * render evidence, so template QC cannot produce a verdict for it (blocked,
 * never a fabricated pass).
 */
export class WebSceneAuditBlocked extends Error {
  readonly code = 'WEB_SCENE_QC_BLOCKED';

  constructor() {
    super(WEB_SCENE_QC_BLOCKED_TEXT);
    this.name = 'WebSceneAuditBlocked';
  }
}

/** Audits one MG clip at the given canvas. Pure: same project + clip + canvas → same audit. */
export function runDirectorAudit(project: Project, clip: MgClip, orientation: Orientation): DirectorAudit {
  if (isWebSceneClip(clip)) throw new WebSceneAuditBlocked();
  const fps = project.timebase.fps;
  const start = Number(clip.startMicros);
  const request = mgRequest(project, clip, start, orientation);
  const { frame: _frame, ...withoutFrame } = request;
  void _frame;
  const durationInFrames = durationInFramesFromMicros(clip.durationMicros, fps.numerator, fps.denominator);
  // A clip whose props or handoff no longer validate cannot be rendered at all.
  // Reporting that as a finding is the point; throwing would hide it from the director.
  let unrenderable: string | null = null;
  try {
    sceneAt(project, clip, start, orientation);
  } catch (e) {
    unrenderable = (e as Error).message;
  }
  const qc = unrenderable ? null : runShotQc(shotRegistry, withoutFrame, { contactCount: 12 });
  const moments = qc?.keyMoments ?? { entry: 0, peak: Math.max(0, (durationInFrames - 1) >> 1), freeze: Math.max(0, durationInFrames - 1) };
  const contact = qc?.contactFrames ?? [{ frame: 0, label: 'entry' as const }];
  const digests = qc?.keyFrameDigests ?? {};
  const metrics = qc?.metrics ?? { layoutJumpScore: 0, subjectOverlapScore: 0, temporalStabilityScore: 0, safeAreaViolations: 0, subjectOcclusions: 0 };
  const toTime = (frame: number) => start + frameToMicros(frame, fps.numerator, fps.denominator);
  const findings: DirectorFinding[] = [];
  const push = (f: Omit<DirectorFinding, 'timeUs' | 'occurrences'> & { occurrences?: number }) => {
    findings.push({ ...f, timeUs: toTime(f.frame), occurrences: f.occurrences ?? 1 });
  };

  // 1. Rendered-frame checks: safe area, containment, contrast, glyphs, jumps, freeze.
  for (const f of qc?.findings ?? []) {
    push({
      checkId: `${CATEGORY[f.category]}-${f.checkId}`,
      category: CATEGORY[f.category],
      severity: f.severity,
      status: f.severity === 'error' ? 'fail' : 'pass',
      message: f.message,
      frame: f.frame ?? 0,
      rect: null,
      showSafe: f.category === 'safe_area' || f.category === 'text_overflow',
      occurrences: f.occurrences,
    });
  }

  // 2. Subject occlusion: MG elements covering the shot's subject box.
  const canvas = { width: request.viewport.width, height: request.viewport.height };
  const samples = [...new Set([0, moments.entry, moments.peak, moments.freeze])];
  for (const frame of qc ? samples : []) {
    const subjects = subjectRectsAt(project, toTime(frame), canvas);
    if (!subjects.length) continue;
    for (const box of collectQcBoxes(sceneAt(project, clip, toTime(frame), orientation))) {
      if (!box.critical || !box.visible || box.opacity < VISIBLE_OPACITY) continue;
      // The worst subject on screen is the one worth reporting.
      const subject = subjects.reduce((worst, s) => (overlapOfElement(box.visible!, s) > overlapOfElement(box.visible!, worst) ? s : worst));
      const ov = overlapOfElement(box.visible, subject);
      if (ov <= SUBJECT_OVERLAP_LIMIT) continue;
      const fail = ov > 2 * SUBJECT_OVERLAP_LIMIT;
      const subjectShare = (intersectionArea(box.visible, subject) / Math.max(1, subject.width * subject.height)) * 100;
      push({
        checkId: 'subject_occlusion-overlap',
        category: 'subject_occlusion',
        severity: fail ? 'error' : 'warning',
        status: fail ? 'fail' : 'pass',
        message: `元素 ${box.id} 有 ${(ov * 100).toFixed(0)}% 落在主体上（占主体 ${subjectShare.toFixed(0)}%，元素上限 ${(SUBJECT_OVERLAP_LIMIT * 100).toFixed(0)}%）。`,
        frame,
        rect: box.visible,
        showSafe: false,
      });
    }
  }

  // 3. Continuity across the incoming cut: relay, not a stage reset.
  for (const f of boundaryVerdict(project, clip, orientation).findings) {
    push({ checkId: `continuity-${f.checkId}`, category: 'continuity', severity: f.severity, status: f.severity === 'error' ? 'fail' : 'pass', message: f.message, frame: 0, rect: null, showSafe: false });
  }
  const incoming = mgIncoming(project, clip);
  if (incoming && !handoffCarriesOutgoing(clip, incoming.clip)) {
    const relay = outgoingHandoff(project, incoming.clip);
    push({
      checkId: 'continuity-handoff-outgoing',
      category: 'continuity',
      severity: 'error',
      status: 'fail',
      message: `handoff 未携带「${incoming.clip.name}」的 outgoing，切点会整场重置${relay.error ? `（${relay.error}）` : ''}。`,
      frame: 0,
      rect: null,
      showSafe: false,
      fix: relay.handoff ? { label: '从上一镜头接力', body: setHandoffBody(clip.id, relay.handoff as unknown as Record<string, unknown>) } : undefined,
    });
  }

  // 4. Handoff ranges: a value outside 0–1 puts the entrance focus off-screen; clamping is exact.
  const handoff = clip.handoff as Record<string, unknown>;
  for (const key of ['focusX', 'focusY', 'momentum'] as const) {
    const v = handoff[key];
    if (typeof v !== 'number' || (v >= 0 && v <= 1)) continue;
    const clamped = Math.min(1, Math.max(0, v));
    push({
      checkId: `safe_area-handoff-${key}`,
      category: 'safe_area',
      severity: 'error',
      status: 'fail',
      message: `handoff.${key} = ${v} 超出 0–1，入场焦点在画面外。`,
      frame: 0,
      rect: null,
      showSafe: true,
      fix: { label: `钳制 ${key} 到 ${clamped}`, body: setHandoffBody(clip.id, { ...handoff, [key]: clamped }) },
    });
  }

  // 5. Props that no longer satisfy the shot schema: the shot's own defaults are the fix.
  const shot = shotRegistry.get(clip.shotId);
  if (unrenderable) {
    push({
      checkId: 'safe_area-props-invalid',
      category: 'safe_area',
      severity: 'error',
      status: 'fail',
      message: `镜头参数无法渲染：${unrenderable}`,
      frame: 0,
      rect: null,
      showSafe: false,
      ...(shot ? { fix: { label: '恢复镜头默认参数', body: { type: 'timeline.update_clip' as const, clipId: clip.id, patch: { op: 'replace' as const, path: '/props', value: { ...shot.definition.defaultProps } } } } } : {}),
    });
  }

  // 6. Determinism and preview/export byte parity, measured rather than asserted.
  if (qc && !qc.determinism.pass) {
    push({ checkId: 'determinism-render', category: 'determinism', severity: 'error', status: 'fail', message: `重复渲染结果不一致：帧 ${qc.determinism.mismatches.join(', ')}。`, frame: qc.determinism.mismatches[0] ?? 0, rect: null, showSafe: false });
  }
  const freeze = moments.freeze;
  const parity = unrenderable ? null : sceneToSvg(sceneAt(project, clip, toTime(freeze), orientation)) === frameServer.renderFrame({ ...withoutFrame, frame: freeze }).svg;
  if (parity === false) {
    push({ checkId: 'export_parity-frame-bytes', category: 'export_parity', severity: 'error', status: 'fail', message: '预览与导出路径的定格帧字节不一致。', frame: freeze, rect: null, showSafe: false });
  }

  // 7. Opening-frame (cover) readability: a cover frame needs something readable on frame 0.
  const firstBoxes = unrenderable ? [] : collectQcBoxes(sceneAt(project, clip, start, orientation));
  const readable = firstBoxes.some((b) => b.critical && b.role === 'text' && b.opacity >= VISIBLE_OPACITY && (b.text ?? '').trim().length > 0 && !b.overflow);
  const cover = { readable, message: readable ? '首帧有完整可读文字，可作为封面帧。' : '首帧没有完整可读的文字，作为封面帧偏空。' };
  if (!readable) push({ checkId: 'continuity-opening-readability', category: 'continuity', severity: 'warning', status: 'pass', message: cover.message, frame: 0, rect: null, showSafe: true });

  const failedChecks = findings.filter((f) => f.status === 'fail');
  const passedChecks = findings.filter((f) => f.status === 'pass');
  // Mirrors Agent A's audit summary: counts of check statuses, warnings counted by
  // severity, score = 100 × passed / total. A silent "100" next to a warning would
  // misreport the evidence, so warnings are counted and reported explicitly.
  const warnings = findings.filter((f) => f.severity === 'warning').length;
  const total = findings.length;
  const score = total ? Math.round((passedChecks.length / total) * 100) : 100;
  const rel = (label: string, frame: number) => `.analysis/${clip.id}/qc/${label}-${frame}.svg`;
  const windowId = `${clip.id}-window`;
  const freezeDigest = digests[String(freeze)] ?? digestJson({ clip: clip.id, frame: freeze });

  const audit: QualityAudit = {
    schemaVersion: '1.1.0',
    auditId: uuidFromDigest(`${project.id}:${clip.id}:${clip.shotId}:${orientation}:${project.revision}`),
    projectId: project.id,
    revision: project.revision,
    createdAt: isoNow(),
    renderer: {
      version: MOTION_ENGINE_VERSION,
      platform: 'macos-arm64',
      fpsNumerator: fps.numerator,
      fpsDenominator: fps.denominator,
      seed: clip.seed,
      handoffDigest: digestJson(clip.handoff),
      pipeline: 'preview-frame-export-shared',
    },
    status: failedChecks.length ? 'fail' : 'pass',
    summary: { passed: passedChecks.length, failed: failedChecks.length, warnings, score },
    representativeFrames: representativeFrames(clip, moments, digests, toTime, rel, orientation),
    motionWindows: [
      {
        windowId,
        startFrame: 0,
        endFrame: durationInFrames - 1,
        startTimeMicros: formatI64Micros(BigInt(start)),
        endTimeMicros: formatI64Micros(BigInt(start + Number(clip.durationMicros))),
        contactSheetPath: rel('sheet', 0),
        metrics: {
          layoutJumpScore: metrics.layoutJumpScore,
          subjectOverlapScore: metrics.subjectOverlapScore,
          temporalStabilityScore: metrics.temporalStabilityScore,
          safeAreaViolations: failedChecks.filter((f) => f.category === 'safe_area').length,
          subjectOcclusions: failedChecks.filter((f) => f.category === 'subject_occlusion').length,
        },
      },
    ],
    contactSheets: [{ sheetId: `${clip.id}-sheet`, windowId, path: rel('sheet', 0), sha256: digestJson(contact.map((c) => c.frame)), frameCount: contact.length }],
    finalFreezeFrame: { frame: freeze, timeMicros: formatI64Micros(BigInt(toTime(freeze))), path: rel('freeze', freeze), sha256: freezeDigest, orientation },
    checks: findings.map((f) => ({ checkId: f.checkId, category: f.category, severity: f.severity, status: f.status, message: f.message, evidencePaths: [rel('sheet', f.frame)], windowId })),
  };

  return { clipId: clip.id, shotId: clip.shotId, orientation, audit, findings, contact, cover };
}

/** Entry / action peak / final freeze, the three frames a contact sheet must carry. */
function representativeFrames(
  clip: MgClip,
  moments: { entry: number; peak: number; freeze: number },
  digests: Record<string, string>,
  toTime: (frame: number) => number,
  rel: (label: string, frame: number) => string,
  orientation: Orientation,
): AuditFrame[] {
  const picks: Array<{ purpose: AuditFrame['purpose']; frame: number }> = [
    { purpose: 'opening', frame: moments.entry },
    { purpose: 'action', frame: moments.peak },
    { purpose: 'result', frame: moments.freeze },
  ];
  return picks.map(({ purpose, frame }) => ({
    frameId: `${clip.id}-${purpose}`,
    purpose,
    frame,
    timeMicros: formatI64Micros(BigInt(toTime(frame))),
    path: rel(purpose, frame),
    sha256: digests[String(frame)] ?? digestJson({ clip: clip.id, frame }),
    orientation,
  }));
}

/** Canvas size and safe-area rectangle, for the preview highlight. */
export function safeRectOf(project: Project, orientation: Orientation) {
  const canvas = project.canvases.find((c) => c.aspectRatio === orientation) ?? project.canvases[0]!;
  return { width: canvas.width, height: canvas.height, rect: safeRect({ width: canvas.width, height: canvas.height, orientation, safeArea: canvas.safeArea }) };
}
