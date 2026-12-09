/** Sample requests for QC, evidence, demos and the desktop mock project. */
import { canonicalViewport, type Handoff, type Orientation, type RenderRequest } from '@next-nle/motion-engine';
import { defaultDurationInFrames, getLibraryShot, shotHandoffOut } from './library';

export type SampleLocale = 'zh' | 'en' | 'stress';
export const SAMPLE_LOCALES: readonly SampleLocale[] = ['zh', 'en', 'stress'];

/** QC timebase: integer 30 fps keeps frame↔µs exact; production projects may use 30000/1001. */
export const QC_FPS = { numerator: 30, denominator: 1 } as const;

export function sampleProps(shotId: string, locale: SampleLocale): Record<string, unknown> {
  const shot = getLibraryShot(shotId);
  if (!shot) throw new Error(`Unknown shot ${shotId}`);
  return { ...shot.definition.defaultProps, ...(shot.samples[locale] as Record<string, unknown>) };
}

export interface SampleOptions {
  fps?: { numerator: number; denominator: number };
  handoff?: Handoff;
  seed?: number;
  scale?: number;
  durationInFrames?: number;
}

export function sampleRequest(shotId: string, orientation: Orientation, locale: SampleLocale, options: SampleOptions = {}): Omit<RenderRequest, 'frame'> {
  const shot = getLibraryShot(shotId);
  if (!shot) throw new Error(`Unknown shot ${shotId}`);
  const fps = options.fps ?? QC_FPS;
  return {
    shotId,
    fpsNumerator: fps.numerator,
    fpsDenominator: fps.denominator,
    durationInFrames: options.durationInFrames ?? defaultDurationInFrames(shotId, fps.numerator, fps.denominator),
    props: sampleProps(shotId, locale),
    viewport: canonicalViewport(orientation, options.scale ?? 1),
    seed: options.seed ?? 42,
    handoff: options.handoff ?? (shot.definition.defaultHandoff as Handoff),
  };
}

/** The demo narrative used for continuity QC and the mock project: hook → … → closing. */
export const DEMO_SEQUENCE: readonly string[] = [
  'hero-kinetic-title',
  'ui-code-spotlight',
  'causal-system-flow',
  'focus-handoff-bridge',
  'continuous-timeline-compare',
  'metric-evolution-card',
  'hero-closing-frame',
];

/** Requests for a sequence where each clip receives the previous clip's handoffOut. */
export function chainedSequence(shotIds: readonly string[], orientation: Orientation, locale: SampleLocale, options: SampleOptions = {}): Array<Omit<RenderRequest, 'frame'>> {
  const out: Array<Omit<RenderRequest, 'frame'>> = [];
  let handoff: Handoff | undefined = options.handoff;
  for (const id of shotIds) {
    const req = sampleRequest(id, orientation, locale, { ...options, handoff });
    out.push(req);
    handoff = shotHandoffOut(req);
  }
  return out;
}
