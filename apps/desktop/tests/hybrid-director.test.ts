/**
 * M4 Sprint 2A · Hybrid director lane (v1.3).
 *
 * Pure proofs for the anchor resolution (plate evidence domain only), the
 * deterministic `hybrid_aroll_package` recipe, the 3-frame analysis window on
 * the global frame grid, the per-canvas prepare state machine and the compiled
 * command's web-scene clip lookup; plus SSR proofs that the panel renders its
 * anchor status and never enables the one-click action without two approved
 * plate anchors.
 */
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import type { EditorCommand, MgClip, PerceptionRun, Project, SemanticAnchor } from '@next-nle/contracts';
import {
  activeFootageClips,
  buildHybridRecipe,
  defaultHybridWindow,
  hybridAnchorStatus,
  hybridCanvasPair,
  hybridWindow,
  initialFrameStatus,
  markSubmitted,
  plateSubjectObservations,
  prepareCanvasFrame,
  proposedSourcedAnchors,
  resolveApprovedPlateAnchor,
  webSceneClipIdFromCommand,
  windowTimesForClip,
  withCanvasStatus,
} from '../src/director/hybrid';
import { HybridDirectorPanel } from '../src/director/HybridDirectorPanel';
import { buildDemoProject } from '../src/mock/demo-project';
import { app, playhead } from '../src/state/store';
import { m3Project } from './helpers/m3-fixtures';

const RUN_169 = '44444444-4444-4444-8444-4444444444a1';
const RUN_916 = '44444444-4444-4444-8444-4444444444a2';
const OBS_169 = '44444444-4444-4444-8444-4444444444b1';
const OBS_916 = '44444444-4444-4444-8444-4444444444b2';
const ANCHOR_169 = '55555555-5555-4555-8555-5555555555a1';
const ANCHOR_916 = '55555555-5555-4555-8555-5555555555a2';

const reset = (project: Project) => {
  playhead.set({ micros: 0, playing: false });
  app.set((s) => ({ ...s, project, native: true, aspect: '16:9', variantId: null, selection: null, drafts: {}, qcHighlight: null }));
};

function makeRun(project: Project, canvasId: string, runId: string, observationId: string, opts: { evidenceDomain?: 'picture' | 'plate'; classification?: 'semantic' | 'saliency'; kind?: 'subject' | 'object' } = {}): PerceptionRun {
  const base = structuredClone(m3Project().perceptionRuns![0]!);
  return {
    ...base,
    id: runId,
    projectId: project.id,
    sourceRevision: project.revision,
    canvasId,
    analysisMicros: '0',
    selection: { kind: 'base' },
    observations: [
      {
        observationId,
        kind: opts.kind ?? 'subject',
        label: 'performer',
        startMicros: '0',
        endMicros: '5000000',
        confidence: 0.91,
        bbox: { x: 0.1, y: 0.2, width: 0.3, height: 0.4 },
        classification: opts.classification ?? 'semantic',
      },
    ],
    ...(opts.evidenceDomain ? { evidenceDomain: opts.evidenceDomain } : {}),
  };
}

function makeAnchor(
  id: string,
  runId: string,
  observationId: string,
  opts: { status?: 'approved' | 'proposed' | 'rejected'; actor?: string; bbox?: SemanticAnchor['bbox']; startMicros?: string; endMicros?: string } = {},
): SemanticAnchor {
  return {
    id,
    kind: 'subject',
    label: 'performer',
    startMicros: opts.startMicros ?? '0',
    endMicros: opts.endMicros ?? '5000000',
    bbox: opts.bbox ?? { x: 0.1, y: 0.2, width: 0.3, height: 0.4 },
    confidence: 0.91,
    source: { runId, observationId },
    review: { status: opts.status ?? 'approved', actor: opts.actor ?? 'editor' },
  };
}

interface Fixture {
  project: Project;
  footage: Extract<Project['tracks'][number]['clips'][number], { type: 'footage' }>;
  canvas169: string;
  canvas916: string;
  run169: PerceptionRun;
  run916: PerceptionRun;
}

function fixture(): Fixture {
  const project = structuredClone(buildDemoProject());
  const footage = activeFootageClips(project).find((entry) => entry.clip.startMicros === '0')!.clip;
  const canvas169 = project.canvases.find((c) => c.aspectRatio === '16:9')!;
  const canvas916 = project.canvases.find((c) => c.aspectRatio === '9:16')!;
  const run169 = makeRun(project, canvas169.id, RUN_169, OBS_169, { evidenceDomain: 'plate' });
  const run916 = makeRun(project, canvas916.id, RUN_916, OBS_916, { evidenceDomain: 'plate' });
  project.perceptionRuns = [run169, run916];
  project.semanticAnchors = [
    ...project.semanticAnchors,
    makeAnchor(ANCHOR_169, RUN_169, OBS_169),
    makeAnchor(ANCHOR_916, RUN_916, OBS_916),
  ];
  return { project, footage, canvas169: canvas169.id, canvas916: canvas916.id, run169, run916 };
}

describe('hybrid · canvas and anchor resolution', () => {
  it('requires exactly one 16:9 and one 9:16 canvas', () => {
    const { project } = fixture();
    assert.equal(hybridCanvasPair(project).ok, true);
    const missing = structuredClone(project);
    missing.canvases = missing.canvases.filter((c) => c.aspectRatio !== '9:16') as unknown as Project['canvases'];
    const pair = hybridCanvasPair(missing);
    assert.equal(pair.ok, false);
    assert.equal(!pair.ok && pair.code, 'CANVAS_NOT_FOUND');
  });

  it('accepts only an approved semantic subject sourced from a plate run on this canvas', () => {
    const { project, canvas169, canvas916 } = fixture();
    const window = hybridWindow('0', '3000000')!;
    assert.equal(resolveApprovedPlateAnchor(project, canvas169, window), ANCHOR_169);
    assert.equal(resolveApprovedPlateAnchor(project, canvas916, window), ANCHOR_916);

    const picture = structuredClone(project);
    picture.perceptionRuns = picture.perceptionRuns!.map((run) => ({ ...run, evidenceDomain: 'picture' as const }));
    assert.equal(resolveApprovedPlateAnchor(picture, canvas169, window), null, 'a picture-domain run is never plate evidence');

    const legacy = structuredClone(project);
    legacy.perceptionRuns = legacy.perceptionRuns!.map((run) => {
      const { evidenceDomain, ...rest } = run;
      void evidenceDomain;
      return rest;
    });
    assert.equal(resolveApprovedPlateAnchor(legacy, canvas169, window), null, 'an absent evidenceDomain means picture');

    const saliency = structuredClone(project);
    saliency.perceptionRuns = saliency.perceptionRuns!.map((run) => ({
      ...run,
      observations: run.observations.map((o) => ({ ...o, classification: 'saliency' as const })),
    }));
    assert.equal(resolveApprovedPlateAnchor(saliency, canvas169, window), null);

    const proposed = structuredClone(project);
    proposed.semanticAnchors = proposed.semanticAnchors.map((a) => (a.id === ANCHOR_169 ? { ...a, review: { status: 'proposed' as const, actor: 'editor' } } : a));
    assert.equal(resolveApprovedPlateAnchor(proposed, canvas169, window), null);

    const noActor = structuredClone(project);
    noActor.semanticAnchors = noActor.semanticAnchors.map((a) => (a.id === ANCHOR_169 ? { ...a, review: { status: 'approved' as const, actor: '   ' } } : a));
    assert.equal(resolveApprovedPlateAnchor(noActor, canvas169, window), null);

    const badBox = structuredClone(project);
    badBox.semanticAnchors = badBox.semanticAnchors.map((a) => (a.id === ANCHOR_169 ? { ...a, bbox: { x: 0.1, y: 0.2, width: 0, height: 0.4 } } : a));
    assert.equal(resolveApprovedPlateAnchor(badBox, canvas169, window), null);

    const disjoint = structuredClone(project);
    disjoint.semanticAnchors = disjoint.semanticAnchors.map((a) => (a.id === ANCHOR_169 ? { ...a, startMicros: '6000000', endMicros: '7000000' } : a));
    assert.equal(resolveApprovedPlateAnchor(disjoint, canvas169, window), null);

    const wrongCanvas = structuredClone(project);
    wrongCanvas.perceptionRuns = wrongCanvas.perceptionRuns!.map((run) => ({ ...run, canvasId: '99999999-0000-4000-8000-000000000000' }));
    assert.equal(resolveApprovedPlateAnchor(wrongCanvas, canvas169, window), null);
  });

  it('reports per-canvas anchor status for a window', () => {
    const { project } = fixture();
    const status = hybridAnchorStatus(project, hybridWindow('0', '3000000')!);
    assert.equal(status.ok, true);
    assert.equal(status.ok && status.canvas169.approved, true);
    assert.equal(status.ok && status.canvas169.anchorId, ANCHOR_169);
    assert.equal(status.ok && status.canvas916.anchorId, ANCHOR_916);
  });
});

describe('hybrid · recipe', () => {
  const recipeInput = (project: Project, footageClipId: string, extra: Record<string, unknown> = {}) => ({
    project,
    packageId: 'launch-hybrid-1',
    footageClipId,
    startMicros: '0',
    durationMicros: '3000000',
    title: '发布短片',
    subtitle: 'Hybrid cut',
    calloutLabel: '渲染耗时',
    calloutDetail: '比上代快 2.4×',
    ...extra,
  });

  it('refuses to build without two approved plate anchors', () => {
    const { project, footage } = fixture();
    const bare = structuredClone(project);
    bare.semanticAnchors = bare.semanticAnchors.filter((a) => a.id !== ANCHOR_916);
    const result = buildHybridRecipe(recipeInput(bare, footage.id));
    assert.equal(result.ok, false);
    assert.equal(!result.ok && result.code, 'ANCHOR_NOT_APPROVED');
    assert.match(!result.ok ? result.message : '', /9:16/);
  });

  it('builds the deterministic hybrid_aroll_package recipe with both approved anchors', () => {
    const { project, footage, canvas169, canvas916 } = fixture();
    const result = buildHybridRecipe(recipeInput(project, footage.id));
    assert.equal(result.ok, true, JSON.stringify(result));
    const recipe = result.ok ? result.recipe : {};
    assert.equal(recipe.type, 'hybrid_aroll_package');
    assert.equal(recipe.packageId, 'launch-hybrid-1');
    assert.equal(recipe.footageClipId, footage.id);
    assert.equal(recipe.startMicros, '0');
    assert.equal(recipe.durationMicros, '3000000');
    assert.equal(recipe.title, '发布短片');
    assert.equal(recipe.subtitle, 'Hybrid cut');
    assert.deepEqual(recipe.callout, { label: '渲染耗时', detail: '比上代快 2.4×' });
    assert.deepEqual(recipe.approvedAnchors, [
      { canvasId: canvas169, anchorId: ANCHOR_169 },
      { canvasId: canvas916, anchorId: ANCHOR_916 },
    ]);
    assert.equal(recipe.autoPauseAnalysis, true);
    assert.ok(!('webScenePath' in recipe), 'no scene path unless requested');
  });

  it('adds webScenePath when provided and refuses unsafe paths', () => {
    const { project, footage } = fixture();
    const withScene = buildHybridRecipe(recipeInput(project, footage.id, { webScenePath: 'scenes/intro.html' }));
    assert.equal(withScene.ok, true);
    assert.equal(withScene.ok && withScene.recipe.webScenePath, 'scenes/intro.html');
    for (const bad of ['/abs/scene.html', '../escape.html', 'scenes\\win.html', 'scenes/intro.js']) {
      const refused = buildHybridRecipe(recipeInput(project, footage.id, { webScenePath: bad }));
      assert.equal(refused.ok, false, bad);
      assert.equal(!refused.ok && refused.code, 'WEB_SCENE_PATH_DENIED', bad);
    }
  });

  it('refuses a footage clip that is missing, muted or does not cover the window', () => {
    const { project, footage } = fixture();
    assert.equal(buildHybridRecipe(recipeInput(project, '99999999-0000-4000-8000-000000000000')).ok, false);
    const muted = structuredClone(project);
    for (const track of muted.tracks) if (track.kind === 'video') track.muted = true;
    const mutedResult = buildHybridRecipe(recipeInput(muted, footage.id));
    assert.equal(!mutedResult.ok && mutedResult.code, 'FOOTAGE_RANGE_REQUIRED');
    const tooLong = buildHybridRecipe(recipeInput(project, footage.id, { startMicros: '0', durationMicros: '299000000' }));
    assert.equal(!tooLong.ok && tooLong.code, 'FOOTAGE_RANGE_REQUIRED');
    const badPackage = buildHybridRecipe(recipeInput(project, footage.id, { packageId: 'bad id!' }));
    assert.equal(!badPackage.ok && badPackage.code, 'VALIDATION_FAILED');
  });
});

describe('hybrid · analysis window and prepare state machine', () => {
  const gridProject = (): Project => {
    const project = structuredClone(buildDemoProject());
    project.timebase = { unit: 'microsecond', fps: { numerator: 30, denominator: 1 } };
    return project;
  };

  it('returns three consecutive global-frame times starting at the aligned frame', () => {
    const project = gridProject();
    const clip = { startMicros: '0', durationMicros: '10000000' };
    const aligned = windowTimesForClip(project, clip, '500000');
    assert.equal(aligned.ok, true);
    assert.deepEqual(aligned.ok && aligned.windowTimesMicros, ['500000', '533334', '566667']);
    assert.equal(aligned.ok && aligned.analysisMicros, '500000');

    const offGrid = windowTimesForClip(project, clip, '500001');
    assert.equal(offGrid.ok, true);
    assert.equal(offGrid.ok && offGrid.analysisMicros, '500000', 'a non-grid start snaps down to its frame start');
    assert.equal(offGrid.ok && offGrid.windowTimesMicros[0], '500000');

    const outside = windowTimesForClip(project, clip, '10000000');
    assert.equal(!outside.ok && outside.code, 'FOOTAGE_RANGE_REQUIRED');
    const tooShort = windowTimesForClip(project, { startMicros: '0', durationMicros: '50000' }, '0');
    assert.equal(!tooShort.ok && tooShort.code, 'FOOTAGE_RANGE_REQUIRED');
  });

  it('defaults the window to the clip start and at most three seconds', () => {
    const project = structuredClone(buildDemoProject());
    const clip = activeFootageClips(project)[0]!.clip;
    const defaults = defaultHybridWindow(clip);
    assert.equal(defaults.startMicros, clip.startMicros);
    assert.equal(Number(defaults.durationMicros), Math.min(3_000_000, Number(clip.durationMicros)));
  });

  it('prepareCanvasFrame renders then ingests with the admission receipt before reporting ready', async () => {
    const calls: string[] = [];
    const ready = await prepareCanvasFrame(
      { clipId: 'clip-ws', canvasId: 'canvas-169', expectedRevision: 4 },
      {
        render: async (input) => {
          calls.push(`render:${input.clipId}:${input.canvasId}:${input.expectedRevision}`);
          return { clipId: input.clipId, canvasId: input.canvasId, revision: 4, admissionId: 'adm-1', locator: '.motion/ws.rgba', sourceHash: 'sha256:src', key: { shotId: 'web-scene' } };
        },
        ingest: async (input) => {
          calls.push(`ingest:${input.clipId}:${input.admissionId}:${input.locator}:${input.expectedRevision}`);
          return { cached: true };
        },
      },
    );
    assert.deepEqual(ready, { phase: 'ready', clipId: 'clip-ws', admissionId: 'adm-1' });
    assert.deepEqual(calls, ['render:clip-ws:canvas-169:4', 'ingest:clip-ws:adm-1:.motion/ws.rgba:4']);
  });

  it('prepareCanvasFrame reports failed with the backend code and never claims ready', async () => {
    const renderFailed = await prepareCanvasFrame(
      { clipId: 'clip-ws', canvasId: 'canvas-169', expectedRevision: 4 },
      {
        render: async () => {
          throw { code: 'WEB_SCENE_UNAVAILABLE', message: 'renderer missing' };
        },
        ingest: async () => ({ cached: true }),
      },
    );
    assert.equal(renderFailed.phase, 'failed');
    assert.match(renderFailed.error ?? '', /WEB_SCENE_UNAVAILABLE · renderer missing/);

    const ingestFailed = await prepareCanvasFrame(
      { clipId: 'clip-ws', canvasId: 'canvas-916', expectedRevision: 4 },
      {
        render: async (input) => ({ clipId: input.clipId, canvasId: input.canvasId, revision: 4, admissionId: 'adm-2', locator: '.motion/ws.rgba', sourceHash: 'sha256:src', key: {} }),
        ingest: async () => {
          throw { code: 'WEB_SCENE_ADMISSION_STALE', message: 'stale receipt' };
        },
      },
    );
    assert.equal(ingestFailed.phase, 'failed');
    assert.match(ingestFailed.error ?? '', /WEB_SCENE_ADMISSION_STALE/);

    const missingReceipt = await prepareCanvasFrame(
      { clipId: 'clip-ws', canvasId: 'canvas-916', expectedRevision: 4 },
      {
        render: async (input) => ({ clipId: input.clipId, canvasId: input.canvasId, revision: 4, admissionId: '', locator: '', sourceHash: '', key: {} }),
        ingest: async () => ({ cached: true }),
      },
    );
    assert.equal(missingReceipt.phase, 'failed');
    assert.match(missingReceipt.error ?? '', /VALIDATION_FAILED/);
  });

  it('tracks per-canvas phase transitions', () => {
    const initial = initialFrameStatus();
    assert.deepEqual(initial, { canvas169: { phase: 'idle' }, canvas916: { phase: 'idle' } });
    const submitted = markSubmitted();
    assert.equal(submitted.canvas169.phase, 'submitted');
    assert.equal(submitted.canvas916.phase, 'submitted');
    const next = withCanvasStatus(submitted, 'canvas169', { phase: 'ready', clipId: 'clip-ws', admissionId: 'adm-1' } as never);
    assert.equal(next.canvas169.phase, 'ready');
    assert.equal(next.canvas916.phase, 'submitted');
    const failed = withCanvasStatus(next, 'canvas916', { phase: 'failed', error: 'WEB_SCENE_ADMISSION_REQUIRED · x' });
    assert.equal(failed.canvas916.phase, 'failed');
    assert.equal(failed.canvas169.phase, 'ready');
  });
});

describe('hybrid · compiled command lookup', () => {
  const webSceneClip = (id: string): MgClip => ({
    type: 'mg',
    id,
    name: 'Hybrid · Web Scene',
    startMicros: '0',
    durationMicros: '3000000',
    shotId: 'web-scene',
    seed: 1,
    props: { palette: 'ink' },
    handoff: {},
    webScene: { path: 'scenes/intro.html' },
  });

  it('finds the inserted web-scene clip id inside a compiled transaction', () => {
    const project = structuredClone(buildDemoProject());
    const command: EditorCommand = {
      commandId: 'aaaaaaaa-0000-4000-8000-000000000021',
      expectedRevision: project.revision,
      body: {
        type: 'transaction.apply',
        mode: 'all_or_nothing',
        commands: [
          { type: 'timeline.update_clip', clipId: project.tracks[0]!.clips[0]!.id, patch: { op: 'replace', path: '/name', value: 'x' } },
          { type: 'timeline.insert_clip', trackId: project.tracks[0]!.id, clip: webSceneClip('11111111-0000-4000-8000-0000000000ws') as never },
        ],
      },
    };
    assert.equal(webSceneClipIdFromCommand(command, project), '11111111-0000-4000-8000-0000000000ws');
  });

  it('resolves an updated existing web-scene clip and returns null otherwise', () => {
    const project = structuredClone(buildDemoProject());
    const existing = webSceneClip('11111111-0000-4000-8000-0000000000aa');
    project.tracks[0]!.clips.push(existing as never);
    const update: EditorCommand = {
      commandId: 'aaaaaaaa-0000-4000-8000-000000000022',
      expectedRevision: project.revision,
      body: { type: 'timeline.update_clip', clipId: existing.id, patch: { op: 'replace', path: '/props', value: { palette: 'ink' } } },
    };
    assert.equal(webSceneClipIdFromCommand(update, project), existing.id);
    const unrelated: EditorCommand = {
      commandId: 'aaaaaaaa-0000-4000-8000-000000000023',
      expectedRevision: project.revision,
      body: { type: 'timeline.update_clip', clipId: project.tracks[0]!.clips[0]!.id, patch: { op: 'replace', path: '/name', value: 'x' } },
    };
    assert.equal(webSceneClipIdFromCommand(unrelated, project), null);
  });
});

describe('hybrid · SSR panel', () => {
  it('shows both anchor statuses as approved(plate) and enables one-click when compliant', () => {
    const { project } = fixture();
    reset(project);
    const html = renderToStaticMarkup(React.createElement(HybridDirectorPanel, { project }));
    assert.match(html, /data-hybrid-director/);
    assert.equal((html.match(/已批准\(plate\)/g) ?? []).length, 2);
    assert.ok(html.includes(ANCHOR_169));
    assert.ok(html.includes(ANCHOR_916));
    const button = html.match(/<button[^>]*data-hybrid-oneclick[^>]*>/);
    assert.ok(button, 'the one-click button is rendered');
    assert.ok(!/\bdisabled\b/.test(button![0]), 'one-click is enabled with two approved plate anchors');
    assert.ok(!html.includes('data-hybrid-reason'), 'no blocking reason is shown');
  });

  it('keeps one-click disabled with a reason when a canvas has no approved plate anchor', () => {
    const { project } = fixture();
    const bare = structuredClone(project);
    bare.semanticAnchors = bare.semanticAnchors.filter((a) => a.id !== ANCHOR_916);
    reset(bare);
    const html = renderToStaticMarkup(React.createElement(HybridDirectorPanel, { project: bare }));
    assert.match(html, /data-hybrid-anchor="canvas916" data-approved="false"/);
    assert.ok(html.includes('未批准'));
    const button = html.match(/<button[^>]*data-hybrid-oneclick[^>]*>/);
    assert.ok(button && /\bdisabled\b/.test(button[0]), 'one-click is disabled without both anchors');
    assert.match(html, /data-hybrid-reason/);
    assert.ok(html.includes('画幅未批准：9:16'));
  });

  it('shows an error when the 9:16 canvas is missing', () => {
    const { project } = fixture();
    const missing = structuredClone(project);
    missing.canvases = missing.canvases.filter((c) => c.aspectRatio !== '9:16') as unknown as Project['canvases'];
    reset(missing);
    const html = renderToStaticMarkup(React.createElement(HybridDirectorPanel, { project: missing }));
    assert.match(html, /data-hybrid-error/);
    assert.ok(html.includes('CANVAS_NOT_FOUND'));
    const button = html.match(/<button[^>]*data-hybrid-oneclick[^>]*>/);
    assert.ok(button && /\bdisabled\b/.test(button[0]));
  });

  it('never auto-proposes or auto-approves: propose/approve need an explicit selection', () => {
    const { project } = fixture();
    const withProposed = structuredClone(project);
    withProposed.semanticAnchors = withProposed.semanticAnchors.map((a) =>
      a.id === ANCHOR_916 ? { ...a, review: { status: 'proposed' as const, actor: 'editor' } } : a,
    );
    assert.equal(plateSubjectObservations(withProposed).length, 2);
    assert.deepEqual(proposedSourcedAnchors(withProposed).map((a) => a.id), [ANCHOR_916]);
    reset(withProposed);
    const html = renderToStaticMarkup(React.createElement(HybridDirectorPanel, { project: withProposed }));
    const propose = html.match(/<button[^>]*data-hybrid-propose[^>]*>/);
    const approve = html.match(/<button[^>]*data-hybrid-approve[^>]*>/);
    assert.ok(propose && /\bdisabled\b/.test(propose[0]), 'propose stays disabled until an observation is selected');
    assert.ok(approve && /\bdisabled\b/.test(approve[0]), 'approve stays disabled until a proposed anchor is selected');
    assert.ok(html.includes(OBS_169), 'the plate observation is offered as an explicit option');
    assert.ok(html.includes(ANCHOR_916), 'the proposed anchor is offered as an explicit option');
    assert.ok(html.includes('未批准'), 'the proposed anchor is not shown as approved');
  });
});
