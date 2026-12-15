/**
 * Project → adaptive motion derivation (M3 Sprint 1, C01 §"Approved subject
 * consumption and deterministic motion").
 *
 * Pure mapping from the frozen project perception truth to the motion-engine
 * adapter: a sourced anchor carries its run's fingerprint, canvas and tagged
 * selection, so only an approved subject anchor on the exact Program scope can
 * contribute. Nothing here mutates the project, touches a clock, or chooses an
 * anchor by order; persisting the result is a separate explicit EditorCommand
 * issued by the caller.
 */
import { isPerceptionRect, type Project, type VariantSelection } from '@next-nle/contracts';
import { deriveApprovedPerceptionProps, type AdaptiveAnchorInput, type AdaptivePropsResult, type Viewport } from '@next-nle/motion-engine';

export interface AdaptiveMotionScope {
  readonly canvasId: string;
  readonly selection: VariantSelection;
  /** Exact frame time, canonical i64 microseconds. */
  readonly micros: string;
  readonly viewport: Viewport;
}

/** Every sourced anchor with the immutable run context the adapter needs. */
export function adaptiveAnchorInputs(project: Project): AdaptiveAnchorInput[] {
  const runs = new Map((project.perceptionRuns ?? []).map((run) => [run.id, run]));
  const anchors: AdaptiveAnchorInput[] = [];
  for (const anchor of project.semanticAnchors) {
    if (!anchor.source) continue;
    const run = runs.get(anchor.source.runId);
    if (!run) continue;
    const observation = run.observations.find((candidate) => candidate.observationId === anchor.source?.observationId);
    if (!observation || observation.kind !== anchor.kind) continue;
    // A saliency (heuristic) observation can never become avoidance evidence.
    if (anchor.kind === 'subject' && observation.classification !== 'semantic') continue;
    anchors.push({
      anchorId: anchor.id,
      kind: anchor.kind,
      label: anchor.label,
      startMicros: anchor.startMicros,
      endMicros: anchor.endMicros,
      ...(anchor.bbox !== undefined && isPerceptionRect(anchor.bbox) ? { bbox: { x: anchor.bbox.x, y: anchor.bbox.y, width: anchor.bbox.width, height: anchor.bbox.height } } : {}),
      confidence: anchor.confidence,
      ...(anchor.review
        ? {
            review: {
              status: anchor.review.status,
              actor: anchor.review.actor,
              ...(anchor.review.overriddenFields ? { overriddenFields: [...anchor.review.overriddenFields] } : {}),
            },
          }
        : {}),
      source: { runId: run.id, observationId: anchor.source.observationId, inputFingerprint: run.inputFingerprint },
      canvasId: run.canvasId,
      selection: structuredClone(run.selection),
    });
  }
  return anchors;
}

/** Derives bounded avoidance props for one exact canvas/selection/frame scope. */
export function deriveAdaptiveMotion(project: Project, scope: AdaptiveMotionScope): AdaptivePropsResult {
  return deriveApprovedPerceptionProps({
    anchors: adaptiveAnchorInputs(project),
    viewport: scope.viewport,
    micros: scope.micros,
    canvasId: scope.canvasId,
    selection: scope.selection,
  });
}
