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
import { createHash } from 'node:crypto';
import { describe, it } from 'node:test';
import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import type { CommandBody, EditorCommand, MgClip, MgOverride, PerceptionRun, Project, SemanticAnchor } from '@next-nle/contracts';
import { durationInFramesFromMicros } from '@next-nle/motion-engine';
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
  prepareCanvasAll,
  prepareCanvasFrame,
  proposedSourcedAnchors,
  reconcileFrameState,
  resolveApprovedPlateAnchor,
  REVISION_MOVED_STATUS,
  templateClipIdsFromCommand,
  templateSvgFrames,
  webSceneClipIdFromCommand,
  windowTimesForClip,
  withCanvasStatus,
  type NativeMgBound,
} from '../src/director/hybrid';
import { HybridDirectorPanel } from '../src/director/HybridDirectorPanel';
import { buildDemoProject } from '../src/mock/demo-project';
import { mgRequest } from '../src/preview/composition';
import { renderPreviewSvg } from '../src/preview/MotionFrame';
import { frameStart } from '../src/timeline/geometry';
import { app, playhead } from '../src/state/store';
import { m3Project } from './helpers/m3-fixtures';

const sha = (seed: string) => `sha256:${createHash('sha256').update(seed).digest('hex')}`;

/** A complete `motion.webscene.render` receipt (all v1.3 evidence members). */
function renderReceipt(args: { clipId: string; canvasId: string; revision: number; admissionId?: string; locator?: string }): Record<string, unknown> {
  const admissionId = args.admissionId ?? 'adm-1';
  const sourceHash = sha(`${admissionId}:source`);
  const scene = { path: 'scenes/intro.html', sha256: sha('scene') };
  const contextHash = sha(`${args.clipId}:${args.canvasId}:${args.revision}`);
  const overridesHash = sha('overrides');
  const frameHashes = [sha(`${admissionId}:0`), sha(`${admissionId}:1`)];
  return {
    clipId: args.clipId,
    canvasId: args.canvasId,
    revision: args.revision,
    scene,
    contextHash,
    overridesHash,
    admissionId,
    locator: args.locator ?? '.motion/webscene/a.rgba',
    sourceHash,
    frameCount: 2,
    frameHashes,
    key: {
      shotId: 'web-scene',
      sourceHash,
      props: { headline: 'Hybrid' },
      viewport: { id: args.canvasId, aspectRatio: '16:9', width: 1920, height: 1080, safeArea: { top: 0.05, right: 0.05, bottom: 0.05, left: 0.05 } },
      seed: 1,
      handoffIn: {},
      handoffOut: {},
      codec: 'preferred',
      fps: { numerator: 30000, denominator: 1001 },
      durationMicros: '2000000',
      webScene: { path: scene.path, sha256: scene.sha256, contextHash, overridesHash },
    },
    admission: {
      status: 'pass',
      algorithm: 'web-scene-admission-v1',
      sampledTimesMicros: ['0', '1666666'],
      orderA: [0, 1],
      orderB: [1, 0],
      samples: [0, 1].map((index) => ({ timeMicros: index === 0 ? '0' : '1666666', frameIndex: index, sha256A: frameHashes[index], sha256B: frameHashes[index], equal: true })),
      forbiddenApis: [],
      blockedRequests: [],
      consoleErrors: [],
      fontErrors: [],
      textOverflows: [],
    },
  };
}

/** The `MgCache` receipt a Web Scene ingest / template bake answers with. */
function cacheReceipt(args: { shotId: string; frameCount: number; frameHashes?: string[]; locator?: string }): Record<string, unknown> {
  const frameHashes = args.frameHashes ?? Array.from({ length: args.frameCount }, (_, index) => sha(`${args.shotId}:${index}`));
  return {
    key: sha(`${args.shotId}:${args.frameCount}`),
    determinants: { shotId: args.shotId, sourceHash: sha(`${args.shotId}:provider`) },
    frameCount: args.frameCount,
    relativePath: args.locator ?? '.analysis/providers/a.rgba',
    encodedRelativePath: '.mg-cache/a/frames.mkv',
    encodedCodec: 'ffv1',
    rawBytes: args.frameCount * 64,
    encodedBytes: args.frameCount * 64,
    frameHashes,
    fallbacks: [],
    codecValidation: {},
  };
}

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
    const receipt = renderReceipt({ clipId: 'clip-ws', canvasId: 'canvas-169', revision: 4, admissionId: 'adm-1' });
    const ready = await prepareCanvasFrame(
      { clipId: 'clip-ws', canvasId: 'canvas-169', expectedRevision: 4 },
      {
        render: async (input) => {
          calls.push(`render:${input.clipId}:${input.canvasId}:${input.expectedRevision}`);
          return receipt;
        },
        ingest: async (input) => {
          calls.push(`ingest:${input.clipId}:${input.admissionId}:${input.locator}:${input.expectedRevision}`);
          return cacheReceipt({ shotId: 'web-scene', frameCount: 2, frameHashes: receipt.frameHashes as string[] });
        },
      },
    );
    assert.deepEqual(ready, { phase: 'ready', clipId: 'clip-ws', admissionId: 'adm-1' });
    assert.deepEqual(calls, ['render:clip-ws:canvas-169:4', 'ingest:clip-ws:adm-1:.motion/webscene/a.rgba:4']);
  });

  it('prepareCanvasFrame reports failed with the backend code and never claims ready', async () => {
    const renderFailed = await prepareCanvasFrame(
      { clipId: 'clip-ws', canvasId: 'canvas-169', expectedRevision: 4 },
      {
        render: async () => {
          throw { code: 'WEB_SCENE_UNAVAILABLE', message: 'renderer missing' };
        },
        ingest: async () => cacheReceipt({ shotId: 'web-scene', frameCount: 2 }),
      },
    );
    assert.equal(renderFailed.phase, 'failed');
    assert.match(renderFailed.error ?? '', /WEB_SCENE_UNAVAILABLE · renderer missing/);

    const ingestFailed = await prepareCanvasFrame(
      { clipId: 'clip-ws', canvasId: 'canvas-916', expectedRevision: 4 },
      {
        render: async () => renderReceipt({ clipId: 'clip-ws', canvasId: 'canvas-916', revision: 4, admissionId: 'adm-2' }),
        ingest: async () => {
          throw { code: 'WEB_SCENE_ADMISSION_STALE', message: 'stale receipt' };
        },
      },
    );
    assert.equal(ingestFailed.phase, 'failed');
    assert.match(ingestFailed.error ?? '', /WEB_SCENE_ADMISSION_STALE/);

    // A receipt that carries no v1.3 evidence block is incomplete and must not become ready.
    const missingReceipt = await prepareCanvasFrame(
      { clipId: 'clip-ws', canvasId: 'canvas-916', expectedRevision: 4 },
      {
        render: async () => ({ clipId: 'clip-ws', canvasId: 'canvas-916', revision: 4, admissionId: 'adm-3', locator: '', sourceHash: '', key: {} }),
        ingest: async () => cacheReceipt({ shotId: 'web-scene', frameCount: 2 }),
      },
    );
    assert.equal(missingReceipt.phase, 'failed');
    assert.match(missingReceipt.error ?? '', /VALIDATION_FAILED/);

    // An ingest answer that is not a complete MgCache receipt is also a failure.
    const badIngest = await prepareCanvasFrame(
      { clipId: 'clip-ws', canvasId: 'canvas-916', expectedRevision: 4 },
      {
        render: async () => renderReceipt({ clipId: 'clip-ws', canvasId: 'canvas-916', revision: 4, admissionId: 'adm-4' }),
        ingest: async () => ({ clipId: 'clip-ws', cached: true }),
      },
    );
    assert.equal(badIngest.phase, 'failed');
    assert.match(badIngest.error ?? '', /VALIDATION_FAILED/);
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

describe('hybrid · template MG auto bake (Sprint 2B P1-05)', () => {
  const TEMPLATE_TITLE: MgOverride = { target: 'template', key: 'title', property: 'value', value: 'Effective title' };

  /** Demo project with a 3-frame template clip (kept short so SVG generation stays fast). */
  function templateFixture(withOverride: boolean): { project: Project; clip: MgClip } {
    const project = structuredClone(buildDemoProject());
    const found = project.tracks.flatMap((track) => track.clips).find((c) => c.type === 'mg' && c.shotId === 'hero-kinetic-title');
    assert.ok(found && found.type === 'mg');
    const clip: MgClip = { ...found, durationMicros: '100000', ...(withOverride ? { overrides: [TEMPLATE_TITLE] } : {}) };
    for (const track of project.tracks) track.clips = track.clips.map((c) => (c.id === clip.id ? (clip as never) : c));
    return { project, clip };
  }

  function webSceneClip(id: string): MgClip {
    return {
      type: 'mg',
      id,
      name: 'Hybrid · Web Scene',
      startMicros: '0',
      durationMicros: '2000000',
      shotId: 'web-scene',
      seed: 7,
      props: { headline: 'Hybrid' },
      handoff: {},
      webScene: { path: 'scenes/intro.html' },
    };
  }

  function withWebScene(project: Project, clip: MgClip): Project {
    const next = structuredClone(project);
    next.tracks = [...next.tracks, { id: '99999999-9999-4999-8999-999999999902', kind: 'mg', name: 'Web Scene', muted: false, locked: false, clips: [clip] } as unknown as Project['tracks'][number]];
    return next;
  }

  it('collects the template MG clip ids of a compiled command in deterministic order', () => {
    const { project, clip } = templateFixture(false);
    const canvas = project.canvases.find((c) => c.aspectRatio === '16:9')!;
    const scene = webSceneClip('11111111-0000-4000-8000-0000000000ws');
    const second: MgClip = { ...clip, id: '11111111-0000-4000-8000-0000000000t2', shotId: 'speaker-lower-third' };
    const after = structuredClone(project);
    after.tracks[0]!.clips.push(second as never, scene as never);
    const command: EditorCommand = {
      commandId: 'aaaaaaaa-0000-4000-8000-000000000031',
      expectedRevision: project.revision,
      body: {
        type: 'transaction.apply',
        mode: 'all_or_nothing',
        commands: [
          { type: 'timeline.insert_clip', trackId: project.tracks[0]!.id, clip: clip as never },
          { type: 'timeline.insert_clip', trackId: project.tracks[0]!.id, clip: scene as never },
          { type: 'timeline.update_clip', clipId: second.id, patch: { op: 'replace', path: '/name', value: 'x' } },
          { type: 'timeline.update_clip', clipId: second.id, patch: { op: 'replace', path: '/seed', value: 3 } },
          { type: 'timeline.update_clip', clipId: scene.id, patch: { op: 'replace', path: '/name', value: 'y' } },
          { type: 'timeline.insert_clip', trackId: project.tracks[0]!.id, clip: clip as never },
        ] as never,
      },
    };
    const ids = templateClipIdsFromCommand(command, after);
    assert.deepEqual(ids, [clip.id, second.id], 'inserted + updated template clips, de-duplicated; web-scene excluded');
    assert.equal(ids.includes(scene.id), false);
    assert.equal(canvas.aspectRatio, '16:9');
  });

  it('ignores commands that manage no template MG clip', () => {
    const { project } = templateFixture(false);
    const footage = project.tracks.flatMap((track) => track.clips).find((clip) => clip.type === 'footage');
    assert.ok(footage, 'demo project has a footage clip');
    const command: EditorCommand = {
      commandId: 'aaaaaaaa-0000-4000-8000-000000000032',
      expectedRevision: project.revision,
      body: { type: 'timeline.update_clip', clipId: footage.id, patch: { op: 'replace', path: '/name', value: 'x' } },
    };
    assert.deepEqual(templateClipIdsFromCommand(command, project), []);
  });

  it('renders every frame SVG with effective template props, matching the preview bytes', () => {
    const { project, clip } = templateFixture(true);
    const canvas = project.canvases.find((c) => c.aspectRatio === '16:9')!;
    const fps = project.timebase.fps;
    const frames = templateSvgFrames(project, clip, canvas);
    assert.equal(frames.length, durationInFramesFromMicros(clip.durationMicros, fps.numerator, fps.denominator));
    assert.ok(frames.length > 1);
    for (const svg of frames) assert.ok(svg.startsWith('<svg'), 'each frame is one SVG document');

    // Effective override is baked, the clip itself is untouched.
    assert.ok(frames.some((svg) => svg.includes('>Effective<')), 'the template override reaches the baked frames');
    assert.equal(clip.overrides?.[0]?.value, 'Effective title');
    const raw = { ...clip, overrides: undefined };
    assert.notEqual(JSON.stringify(templateSvgFrames(project, raw, canvas)), JSON.stringify(frames));

    // Same bytes as the preview request for every frame.
    for (let frame = 0; frame < frames.length; frame += 1) {
      const micros = Number(clip.startMicros) + frameStart(frame, fps);
      const preview = renderPreviewSvg(mgRequest(project, clip, micros, '16:9'));
      assert.equal(preview.svg, frames[frame], `frame ${frame} equals the preview SVG`);
    }

    // A 9:16 canvas bakes against its own viewport.
    const vertical = templateSvgFrames(project, clip, project.canvases.find((c) => c.aspectRatio === '9:16')!);
    assert.equal(vertical.length, frames.length);
    assert.notEqual(vertical[0], frames[0]);
  });

  it('prepareCanvasAll auto-bakes every template clip on a canvas without a Web Scene', async () => {
    const { project, clip } = templateFixture(true);
    const canvas = project.canvases.find((c) => c.aspectRatio === '16:9')!;
    const bakes: Array<{ clipId: string; canvasId: string; expectedRevision: number; svgFrames: string[] }> = [];
    const bounds: NativeMgBound[] = [];
    const outcome = await prepareCanvasAll(
      { project, canvasId: canvas.id, expectedRevision: 9, webSceneClipId: null, templateClipIds: [clip.id] },
      {
        templateBake: async (input) => {
          bakes.push(structuredClone({ clipId: input.clipId, canvasId: input.canvasId, expectedRevision: input.expectedRevision, svgFrames: input.svgFrames }));
          return cacheReceipt({ shotId: clip.shotId, frameCount: input.svgFrames.length });
        },
        notifyBound: (bound) => bounds.push(bound),
      },
    );
    assert.equal(outcome.phase, 'ready');
    assert.equal(outcome.webSceneBound, false);
    assert.equal(outcome.templateCount, 1);
    assert.equal(outcome.clipId, clip.id);
    assert.equal(bakes.length, 1);
    assert.equal(bakes[0]!.canvasId, canvas.id);
    assert.equal(bakes[0]!.expectedRevision, 9);
    assert.equal(bakes[0]!.svgFrames.length, templateSvgFrames(project, clip, canvas).length);
    assert.ok(bakes[0]!.svgFrames.some((svg) => svg.includes('>Effective<')), 'baked frames carry the effective props');
    assert.deepEqual(bounds, [{ projectId: project.id, revision: 9, clipId: clip.id, canvasId: canvas.id, variantId: null, source: 'template' }]);
  });

  it('prepareCanvasAll binds the Web Scene first and notifies once per verified clip', async () => {
    const { project, clip } = templateFixture(false);
    const scene = webSceneClip('11111111-0000-4000-8000-0000000000ws');
    const full = withWebScene(project, scene);
    const canvas = full.canvases.find((c) => c.aspectRatio === '16:9')!;
    const calls: string[] = [];
    const bounds: NativeMgBound[] = [];
    let admitted: Record<string, unknown> = {};
    const outcome = await prepareCanvasAll(
      { project: full, canvasId: canvas.id, expectedRevision: 5, variantId: 'variant-1', webSceneClipId: scene.id, templateClipIds: [clip.id] },
      {
        renderWebScene: async (input) => {
          calls.push(`render:${input.clipId}:${input.variantId}`);
          admitted = renderReceipt({ clipId: input.clipId, canvasId: input.canvasId, revision: input.expectedRevision, admissionId: 'adm-1' });
          return admitted;
        },
        ingestWebScene: async (input) => {
          calls.push(`ingest:${input.clipId}:${input.admissionId}`);
          return cacheReceipt({ shotId: 'web-scene', frameCount: Number(admitted.frameCount), frameHashes: admitted.frameHashes as string[] });
        },
        templateBake: async (input) => {
          calls.push(`bake:${input.clipId}:${input.variantId}`);
          return cacheReceipt({ shotId: clip.shotId, frameCount: input.svgFrames.length });
        },
        notifyBound: (bound) => bounds.push(bound),
      },
    );
    assert.equal(outcome.phase, 'ready');
    assert.equal(outcome.clipId, scene.id);
    assert.equal(outcome.admissionId, 'adm-1');
    assert.equal(outcome.webSceneBound, true);
    assert.equal(outcome.templateCount, 1);
    assert.deepEqual(calls, [`render:${scene.id}:variant-1`, `ingest:${scene.id}:adm-1`, `bake:${clip.id}:variant-1`]);
    assert.deepEqual(bounds.map((b) => `${b.source}:${b.clipId}`), [`webscene:${scene.id}`, `template:${clip.id}`]);
    for (const bound of bounds) {
      assert.equal(bound.projectId, full.id);
      assert.equal(bound.revision, 5);
      assert.equal(bound.canvasId, canvas.id);
      assert.equal(bound.variantId, 'variant-1');
    }
  });

  it('prepareCanvasAll fails the canvas when a template bake fails, without announcing it', async () => {
    const { project, clip } = templateFixture(false);
    const canvas = project.canvases.find((c) => c.aspectRatio === '16:9')!;
    const bounds: NativeMgBound[] = [];
    const outcome = await prepareCanvasAll(
      { project, canvasId: canvas.id, expectedRevision: 3, webSceneClipId: null, templateClipIds: [clip.id] },
      {
        templateBake: async () => {
          throw { code: 'TEMPLATE_RASTER_FAILED', message: 'raster failed' };
        },
        notifyBound: (bound) => bounds.push(bound),
      },
    );
    assert.equal(outcome.phase, 'failed');
    assert.match(outcome.error ?? '', /TEMPLATE_RASTER_FAILED · raster failed/);
    assert.equal(outcome.templateCount, 0);
    assert.deepEqual(bounds, [], 'a failed bake never announces a bind');
  });

  it('prepareCanvasAll rejects an incomplete or mismatched bake receipt', async () => {
    const { project, clip } = templateFixture(false);
    const canvas = project.canvases.find((c) => c.aspectRatio === '16:9')!;
    const frameCount = templateSvgFrames(project, clip, canvas).length;

    const wrongCount = await prepareCanvasAll(
      { project, canvasId: canvas.id, expectedRevision: 3, webSceneClipId: null, templateClipIds: [clip.id] },
      { templateBake: async () => cacheReceipt({ shotId: clip.shotId, frameCount: frameCount + 1 }) },
    );
    assert.equal(wrongCount.phase, 'failed');
    assert.match(wrongCount.error ?? '', /VALIDATION_FAILED/);

    const wrongShot = await prepareCanvasAll(
      { project, canvasId: canvas.id, expectedRevision: 3, webSceneClipId: null, templateClipIds: [clip.id] },
      { templateBake: async () => cacheReceipt({ shotId: 'speaker-lower-third', frameCount }) },
    );
    assert.equal(wrongShot.phase, 'failed');
    assert.match(wrongShot.error ?? '', /VALIDATION_FAILED/);

    const empty = await prepareCanvasAll(
      { project, canvasId: canvas.id, expectedRevision: 3, webSceneClipId: null, templateClipIds: [clip.id] },
      { templateBake: async () => ({ ok: false, error: { code: 'UNSUPPORTED', message: 'x' } }) },
    );
    assert.equal(empty.phase, 'failed');
    assert.match(empty.error ?? '', /VALIDATION_FAILED/);
  });

  it('prepareCanvasAll fails explicitly when the bridge has no bake lane or nothing to prepare', async () => {
    const { project, clip } = templateFixture(false);
    const canvas = project.canvases.find((c) => c.aspectRatio === '16:9')!;
    const unsupported = await prepareCanvasAll(
      { project, canvasId: canvas.id, expectedRevision: 3, webSceneClipId: null, templateClipIds: [clip.id] },
      {},
    );
    assert.equal(unsupported.phase, 'failed');
    assert.match(unsupported.error ?? '', /UNSUPPORTED/);

    const nothing = await prepareCanvasAll(
      { project, canvasId: canvas.id, expectedRevision: 3, webSceneClipId: null, templateClipIds: [] },
      { templateBake: async () => cacheReceipt({ shotId: clip.shotId, frameCount: 1 }) },
    );
    assert.equal(nothing.phase, 'failed');
    assert.match(nothing.error ?? '', /VALIDATION_FAILED/);

    const missingClip = await prepareCanvasAll(
      { project, canvasId: canvas.id, expectedRevision: 3, webSceneClipId: null, templateClipIds: ['99999999-0000-4000-8000-000000000000'] },
      { templateBake: async () => cacheReceipt({ shotId: clip.shotId, frameCount: 1 }) },
    );
    assert.equal(missingClip.phase, 'failed');
    assert.match(missingClip.error ?? '', /NOT_FOUND/);
  });

  it('prepareCanvasAll closes the canvas only after the optional pin verification succeeds', async () => {
    const { project, clip } = templateFixture(false);
    const canvas = project.canvases.find((c) => c.aspectRatio === '16:9')!;
    const pinned: string[][] = [];
    const ok = await prepareCanvasAll(
      { project, canvasId: canvas.id, expectedRevision: 3, webSceneClipId: null, templateClipIds: [clip.id] },
      {
        templateBake: async (input) => cacheReceipt({ shotId: clip.shotId, frameCount: input.svgFrames.length }),
        verifyPin: async (pin) => {
          pinned.push(pin.clipIds);
        },
      },
    );
    assert.equal(ok.phase, 'ready');
    assert.deepEqual(pinned, [[clip.id]]);

    const rejected = await prepareCanvasAll(
      { project, canvasId: canvas.id, expectedRevision: 3, webSceneClipId: null, templateClipIds: [clip.id] },
      {
        templateBake: async (input) => cacheReceipt({ shotId: clip.shotId, frameCount: input.svgFrames.length }),
        verifyPin: async () => {
          throw { code: 'MG_CACHE_STALE', message: 'stale pin' };
        },
      },
    );
    assert.equal(rejected.phase, 'failed');
    assert.match(rejected.error ?? '', /MG_CACHE_STALE/);
  });
});

describe('hybrid · per-revision convergence (Sprint 2B P1-05)', () => {
  it('keeps a prepared status while the project stays on the committed revision', () => {
    const state = {
      frameStatus: { canvas169: { phase: 'ready' as const }, canvas916: { phase: 'ready' as const } },
      flowStatus: '两画幅模板与 Web Scene 已就绪',
      mark: { projectId: 'p1', revision: 7 },
    };
    assert.equal(reconcileFrameState(state, { id: 'p1', revision: 7 }), state);
  });

  it('resets the status once the revision or project moved', () => {
    const state = {
      frameStatus: { canvas169: { phase: 'ready' as const, templates: 4 }, canvas916: { phase: 'failed' as const, error: 'x' } },
      flowStatus: '两画幅模板与 Web Scene 已就绪',
      mark: { projectId: 'p1', revision: 7 },
    };
    for (const project of [{ id: 'p1', revision: 8 }, { id: 'p2', revision: 7 }]) {
      const next = reconcileFrameState(state, project);
      assert.deepEqual(next.frameStatus, initialFrameStatus());
      assert.equal(next.flowStatus, REVISION_MOVED_STATUS);
      assert.equal(next.mark, null);
    }
    const noMark = { frameStatus: initialFrameStatus(), flowStatus: null, mark: null };
    assert.equal(reconcileFrameState(noMark, { id: 'p1', revision: 99 }), noMark);
  });
});
