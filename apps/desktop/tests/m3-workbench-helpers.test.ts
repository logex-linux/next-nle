/**
 * M3 Sprint 1 · workbench helper filters (Program anchor overlay + adaptive
 * motion derivation from the frozen project document).
 *
 * Acceptance intent:
 *  1. `overlayAnchorViews` only returns sourced anchors whose run matches the
 *     exact Program canvas/selection and whose interval covers the frame.
 *  2. `deriveAdaptiveMotion` maps sourced anchors through their run fingerprint
 *     and refuses raw/proposed/rejected/heuristic anchors; approved anchors
 *     yield bounded avoidance props on the exact canvas/selection/time.
 */
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { canonicalViewport } from '@next-nle/motion-engine';
import { adaptiveAnchorInputs, deriveAdaptiveMotion } from '../src/perception/adaptive-motion';
import { overlayAnchorViews } from '../src/perception/view';
import { qcFixture } from './helpers/m3-fixtures';
import {
  M3_ANCHOR_APPROVED,
  M3_CANVAS_16_9,
  m3Project,
  m3Selection,
  proposedAnchorProject,
  twoApprovedSubjectsProject,
} from './helpers/m3-fixtures';

describe('Program anchor overlay filter', () => {
  it('returns sourced anchors matching the exact canvas, selection and frame interval', () => {
    const project = m3Project();
    const at = { micros: '1000000', canvasId: M3_CANVAS_16_9, selection: m3Selection() };
    const views = overlayAnchorViews(project, at);
    assert.deepEqual(views.map((v) => v.anchorId), [M3_ANCHOR_APPROVED]);
    assert.equal(views[0]!.raw?.label, 'performer');
    assert.equal(views[0]!.raw?.confidence, 0.91);
    assert.equal(views[0]!.review?.status, 'approved');

    // Unsourced manual anchors never enter the run-truth overlay.
    assert.ok(!overlayAnchorViews(project, at).some((v) => v.anchorId === '55555555-5555-4555-8555-555555555554'));
    // Interval end is exclusive.
    assert.deepEqual(overlayAnchorViews(project, { ...at, micros: '2000000' }), []);
    // Another canvas or selection has no matching run.
    assert.deepEqual(overlayAnchorViews(project, { ...at, canvasId: '22222222-2222-4222-8222-222222222223' }), []);
    assert.deepEqual(overlayAnchorViews(project, { ...at, selection: { kind: 'base' } }), []);
    // A malformed micros string fails closed.
    assert.deepEqual(overlayAnchorViews(project, { ...at, micros: '01' }), []);
  });

  it('shows raw rectangles for proposed anchors without inventing approval', () => {
    const project = proposedAnchorProject();
    const views = overlayAnchorViews(project, { micros: '500000', canvasId: M3_CANVAS_16_9, selection: m3Selection() });
    assert.equal(views.length, 1);
    assert.equal(views[0]!.review?.status, 'proposed');
    assert.deepEqual(views[0]!.raw?.bbox, views[0]!.bbox);
  });

  it('lists both approved subjects when two match and never picks one', () => {
    const project = twoApprovedSubjectsProject();
    const views = overlayAnchorViews(project, { micros: '1000000', canvasId: M3_CANVAS_16_9, selection: m3Selection() });
    assert.equal(views.length, 2);
    assert.equal(new Set(views.map((v) => v.anchorId)).size, 2);
  });
});

describe('adaptive motion derivation from project anchors', () => {
  const scopeFor = (project: ReturnType<typeof qcFixture>['project'], micros: string) => {
    const canvas = project.canvases[0]!;
    return {
      canvasId: canvas.id,
      selection: { kind: 'base' as const },
      micros,
      viewport: { width: canvas.width, height: canvas.height, orientation: canvas.aspectRatio, safeArea: canvas.safeArea },
    };
  };

  it('derives bounded avoidance only from approved semantic subjects', () => {
    const fixture = qcFixture();
    const inputs = adaptiveAnchorInputs(fixture.project);
    // heuristic-saliency, orphan-run and manual anchors never enter the adapter input.
    const inputIds = new Set(inputs.map((a) => a.anchorId));
    assert.ok(!inputIds.has(fixture.heuristic), 'a saliency observation cannot become avoidance evidence');
    assert.ok(!inputIds.has(fixture.orphanRun), 'an anchor without its run cannot be derived');
    assert.ok(!inputIds.has(fixture.manualLegacy), 'a manual anchor carries no approved perception chain');
    assert.ok(inputs.every((a) => a.source?.inputFingerprint.length === 64 + 'sha256:'.length));

    const result = deriveAdaptiveMotion(fixture.project, scopeFor(fixture.project, fixture.micros));
    assert.ok(result.props.adaptive, 'approved subjects yield avoidance props');
    assert.deepEqual(result.appliedAnchorIds, [fixture.approvedA, fixture.approvedB]);
    const rect = result.props.adaptive!.avoidRect;
    for (const box of [fixture.project.semanticAnchors.find((a) => a.id === fixture.approvedA)!.bbox!, fixture.project.semanticAnchors.find((a) => a.id === fixture.approvedB)!.bbox!]) {
      assert.equal(rect.x < box.x + box.width && box.x < rect.x + rect.width && rect.y < box.y + box.height && box.y < rect.y + rect.height, false, 'avoid rect never overlaps an approved subject');
    }
  });

  it('produces no props with no approved semantic anchor or outside the interval', () => {
    const fixture = qcFixture();
    const project = fixture.project;
    project.semanticAnchors = project.semanticAnchors.map((a) =>
      a.id === fixture.approvedA || a.id === fixture.approvedB ? { ...a, review: { ...a.review!, status: 'proposed' as const } } : a,
    );
    const result = deriveAdaptiveMotion(project, scopeFor(project, fixture.micros));
    assert.deepEqual(result.props, {});
    assert.deepEqual(result.appliedAnchorIds, []);

    const outside = deriveAdaptiveMotion(fixture.project, scopeFor(fixture.project, '3000000'));
    assert.deepEqual(outside.props, {});
  });

  it('changes the hash for a different selection or viewport and is deterministic', () => {
    const fixture = qcFixture();
    const base = deriveAdaptiveMotion(fixture.project, scopeFor(fixture.project, fixture.micros));
    const repeat = deriveAdaptiveMotion(structuredClone(fixture.project), scopeFor(fixture.project, fixture.micros));
    assert.deepEqual(repeat, base);

    const otherSelection = deriveAdaptiveMotion(fixture.project, { ...scopeFor(fixture.project, fixture.micros), selection: { kind: 'matrix', variantIds: [fixture.project.variants[0]!.id] } });
    assert.deepEqual(otherSelection.props, {}, 'an anchor approved on base never applies to a matrix selection');

    const otherViewport = deriveAdaptiveMotion(fixture.project, { ...scopeFor(fixture.project, fixture.micros), viewport: canonicalViewport('9:16') });
    assert.notEqual(otherViewport.inputHash, base.inputHash);
  });
});
