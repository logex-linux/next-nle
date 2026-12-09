/** Shot library assembly: definitions + implementations + the shared render entry. */
import type { ShotLibrary } from '@next-nle/contracts';
import {
  createFrameServer,
  createShotRegistry,
  durationInFramesFromMicros,
  keyMomentsFor,
  renderFrame,
  renderFrameSvg,
  resolveHandoffOut,
  type Handoff,
  type RenderRequest,
  type RenderResult,
  type SvgOptions,
  type SvgRenderResult,
} from '@next-nle/motion-engine';
import { arollSmartCallout } from './shots/aroll-smart-callout';
import { chapterTransitionBand } from './shots/chapter-transition-band';
import { causalSystemFlow } from './shots/causal-system-flow';
import { continuousTimelineCompare } from './shots/continuous-timeline-compare';
import { focusHandoffBridge } from './shots/focus-handoff-bridge';
import { heroClosingFrame } from './shots/hero-closing-frame';
import { heroKineticTitle } from './shots/hero-kinetic-title';
import { keyDataChecklist } from './shots/key-data-checklist';
import { kineticHookCard } from './shots/kinetic-hook-card';
import { metricEvolutionCard } from './shots/metric-evolution-card';
import { speakerLowerThird } from './shots/speaker-lower-third';
import { splitScreenCompare } from './shots/split-screen-compare';
import { uiCodeSpotlight } from './shots/ui-code-spotlight';
import type { LibraryShot } from './types';

export const LIBRARY_NAME = 'next-nle vibe motion library';
export const LIBRARY_VERSION = '1.0.0';

/** Ordered by narrative flow: hook → input → action → response → result → callouts → handoff → legacy. */
export const LIBRARY_SHOTS: ReadonlyArray<LibraryShot<any>> = [
  heroKineticTitle,
  uiCodeSpotlight,
  causalSystemFlow,
  continuousTimelineCompare,
  splitScreenCompare,
  metricEvolutionCard,
  keyDataChecklist,
  chapterTransitionBand,
  arollSmartCallout,
  speakerLowerThird,
  heroClosingFrame,
  focusHandoffBridge,
  kineticHookCard,
];

/** Builds the contract-shaped index that is published as shot-library.json. */
export function buildShotLibrary(): ShotLibrary {
  return {
    schemaVersion: '1.0.0',
    name: LIBRARY_NAME,
    version: LIBRARY_VERSION,
    shots: LIBRARY_SHOTS.map((s) => s.definition) as unknown as ShotLibrary['shots'],
  };
}

export const shotRegistry = createShotRegistry(LIBRARY_SHOTS.map((s) => ({ definition: s.definition, module: s.module })));

export function getLibraryShot(shotId: string): LibraryShot<any> | undefined {
  return LIBRARY_SHOTS.find((s) => s.definition.shotId === shotId);
}

/** The single shared render entry for preview, inspection and export. */
export function renderShotFrame(request: RenderRequest): RenderResult {
  return renderFrame(shotRegistry, request);
}

export function renderShotFrameSvg(request: RenderRequest, options?: SvgOptions): SvgRenderResult {
  return renderFrameSvg(shotRegistry, request, options);
}

export function shotKeyMoments(request: Omit<RenderRequest, 'frame'>) {
  return keyMomentsFor(shotRegistry, request);
}

export function shotHandoffOut(request: Omit<RenderRequest, 'frame'>): Handoff {
  return resolveHandoffOut(shotRegistry, request);
}

export function defaultDurationInFrames(shotId: string, fpsNumerator: number, fpsDenominator: number): number {
  const shot = getLibraryShot(shotId);
  if (!shot) throw new Error(`Unknown shot ${shotId}`);
  return durationInFramesFromMicros(shot.definition.renderHints.defaultDurationMicros, fpsNumerator, fpsDenominator);
}

export const frameServer = createFrameServer(shotRegistry);
