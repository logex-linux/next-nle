/**
 * M3 Sprint 1 · workbench mounting (read-only SSR of the real components).
 *
 * These renders prove the perception workspace is actually part of the Inspector,
 * the Program overlay is mounted and filtered, and the adaptive panel is derived
 * from approved anchors. No click is simulated and no project is written; the
 * mutation path is covered by the command/native tests.
 */
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { buildDemoProject } from '../src/mock/demo-project';
import { AdaptiveMotionPanel } from '../src/perception/AdaptiveMotionPanel';
import { InspectorPanel } from '../src/inspector/InspectorPanel';
import { PreviewPanel } from '../src/preview/PreviewPanel';
import { app, playhead } from '../src/state/store';
import { m3Project, M3_ANCHOR_APPROVED } from './helpers/m3-fixtures';

const reset = (project = m3Project(), selection: string | null = null) => {
  playhead.set({ micros: 1_000_000, playing: false });
  app.set((s) => ({ ...s, project, native: false, aspect: '16:9', variantId: null, selection, qcHighlight: null }));
};

describe('M3 workbench mounting', () => {
  it('renders the perception workspace inside the real Inspector', () => {
    reset();
    const html = renderToStaticMarkup(React.createElement(InspectorPanel));
    assert.match(html, /data-perception-workspace="m3"/);
    for (const label of ['感知结果', '审核与覆写', '感知分析与 Cue', '有序变体矩阵']) {
      assert.ok(html.includes(label), `${label} is missing from the Inspector`);
    }
    assert.ok(html.includes('感知操作者 actor'));
  });

  it('mounts the Program anchor overlay with the exact canvas/selection/frame filter', () => {
    const project = m3Project();
    project.perceptionRuns![0]!.selection = { kind: 'base' };
    reset(project);
    const html = renderToStaticMarkup(React.createElement(PreviewPanel));
    assert.match(html, /data-anchor-overlay-count="1"/);
    assert.match(html, /data-source="raw"/);
    assert.ok(html.includes(`data-anchor-id="${M3_ANCHOR_APPROVED}"`));

    const offFrame = structuredClone(project);
    playhead.set({ micros: 5_000_000, playing: false });
    app.set((s) => ({ ...s, project: offFrame }));
    const later = renderToStaticMarkup(React.createElement(PreviewPanel));
    assert.match(later, /data-anchor-overlay-count="0"/, 'no anchor is drawn outside its interval');

    const otherSelection = structuredClone(project);
    app.set((s) => ({ ...s, project: otherSelection, variantId: 'aaaaaaaa-0000-4000-8000-000000000001' }));
    playhead.set({ micros: 1_000_000, playing: false });
    const single = renderToStaticMarkup(React.createElement(PreviewPanel));
    assert.match(single, /data-anchor-overlay-count="0"/, 'a base run never leaks onto a single-variant Program');

    // Native variants wait for the authoritative evaluated snapshot instead of using a local patch.
    app.set((s) => ({ ...s, project: m3Project(), native: true, variantId: 'aaaaaaaa-0000-4000-8000-000000000001' }));
    const pending = renderToStaticMarkup(React.createElement(PreviewPanel));
    assert.ok(pending.includes('正在获取原生权威变体工程'), pending.slice(0, 400));
    assert.ok(!pending.includes('原生 · pin'), 'no native pin is claimed before the authoritative answer');
  });

  it('renders the adaptive panel from approved anchors and offers the explicit save command', () => {
    const project = buildDemoProject();
    const canvas = project.canvases.find((c) => c.aspectRatio === '16:9') ?? project.canvases[0]!;
    const clip = project.tracks.flatMap((t) => t.clips).find((c) => c.type === 'mg' && c.shotId === 'aroll-smart-callout');
    assert.ok(clip && clip.type === 'mg', 'the library callout clip exists');
    const runId = '44444444-4444-4444-8444-4444444444a4';
    const observationId = '44444444-4444-4444-8444-4444444444a5';
    project.perceptionRuns = [{
      ...m3Project().perceptionRuns![0]!,
      id: runId,
      projectId: project.id,
      sourceRevision: project.revision,
      canvasId: canvas.id,
      selection: { kind: 'base' },
      analysisMicros: '0',
      observations: [{
        observationId,
        kind: 'subject',
        label: 'performer',
        startMicros: '0',
        endMicros: '90000000',
        confidence: 0.91,
        bbox: { x: 0.1, y: 0.2, width: 0.3, height: 0.4 },
        classification: 'semantic',
      }],
    }];
    project.semanticAnchors = [...project.semanticAnchors, {
      id: M3_ANCHOR_APPROVED,
      kind: 'subject',
      label: 'performer (approved)',
      startMicros: '0',
      endMicros: '90000000',
      bbox: { x: 0.1, y: 0.2, width: 0.3, height: 0.4 },
      confidence: 0.91,
      source: { runId, observationId },
      review: { status: 'approved', actor: 'editor' },
    }];
    reset(project, clip.id);
    const html = renderToStaticMarkup(React.createElement(AdaptiveMotionPanel, { project, clip }));
    assert.match(html, /data-adaptive-motion/);
    assert.match(html, /data-adaptive-applied="1"/);
    assert.ok(html.includes('保存避让 props（EditorCommand）'));
    assert.ok(html.includes('预览不修改工程'), 'the panel states the preview is not a project write');
    assert.ok(html.includes(`data-adaptive-hash`));
  });
});
