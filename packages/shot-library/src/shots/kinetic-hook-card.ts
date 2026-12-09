/**
 * kinetic-hook-card — M0 starter shot kept for fixture compatibility
 * (project.valid.json and command.valid.json reference it). Implemented as a
 * thin adapter over hero-kinetic-title so there is one kinetic-type renderer.
 */
import { HANDOFF_SCHEMA, type ShotContext, type ShotModule } from '@next-nle/motion-engine';
import { heroKineticTitleModule, type HeroKineticTitleProps } from './hero-kinetic-title';
import { ALL_ORIENTATIONS, STANDARD_QUALITY, type LibraryShot } from '../types';

export interface KineticHookCardProps {
  headline: string;
  accent?: string;
}

export const kineticHookCardModule: ShotModule<KineticHookCardProps> = {
  shotId: 'kinetic-hook-card',
  render(ctx) {
    const adapted: HeroKineticTitleProps = {
      eyebrow: '',
      title: ctx.props.headline,
      accentText: '',
      subtitle: '',
      align: 'center',
      palette: 'ink',
      intensity: 0.8,
      accentColor: ctx.props.accent,
    };
    const out = heroKineticTitleModule.render({ ...ctx, props: adapted } as ShotContext<HeroKineticTitleProps>);
    // The outgoing descriptor must reference this shot with its own (validated) props.
    if (out.handoffOut.outgoing) out.handoffOut.outgoing = { ...out.handoffOut.outgoing, props: ctx.props as unknown as Record<string, unknown> };
    return out;
  },
  keyMoments: (ctx) => ({ entry: ctx.at(0.16), peak: ctx.at(0.5), freeze: ctx.lastFrame }),
};

export const kineticHookCard: LibraryShot<KineticHookCardProps> = {
  definition: {
    shotId: 'kinetic-hook-card',
    version: '0.2.0',
    title: 'Kinetic Hook Card',
    category: 'typography',
    narrativeRole: 'hook',
    semanticTags: ['kinetic-type', 'product-launch', 'high-contrast', 'vertical-safe', 'legacy-m0'],
    description: 'A deterministic typographic hook that establishes focus and momentum for the next shot. M0 starter; prefer hero-kinetic-title for new work.',
    propsSchema: {
      type: 'object',
      additionalProperties: false,
      required: ['headline'],
      properties: {
        headline: { type: 'string', minLength: 1, maxLength: 60, title: 'Headline' },
        accent: { type: 'string', pattern: '^#[a-fA-F0-9]{6}$', title: 'Accent' },
      },
    },
    handoffSchema: HANDOFF_SCHEMA as LibraryShot['definition']['handoffSchema'],
    supportedOrientations: ALL_ORIENTATIONS,
    defaultProps: { headline: 'Ship faster', accent: '#5B8CFF' },
    defaultHandoff: { focusX: 0.5, focusY: 0.4, momentum: 0.65 },
    continuity: {
      resetPolicy: 'continuous',
      acceptsHandoff: true,
      producesHandoff: true,
      notes: 'Carry focus and momentum forward; never reset the stage between clips.',
    },
    renderHints: {
      defaultDurationMicros: '2000000',
      renderer: 'react-svg',
      motionStyle: 'kinetic',
      camera: 'push-in',
      palette: ['#0B1020', '#F4F7FF', '#5B8CFF'],
    },
    qualityRequirements: { representativeFrames: 3, motionWindows: 2, contactSheet: true, finalFreezeFrame: true },
  },
  module: kineticHookCardModule,
  samples: {
    zh: { headline: '更快交付' },
    en: {},
    stress: { headline: 'Ship faster with deterministic motion — 更快交付' },
  },
};
