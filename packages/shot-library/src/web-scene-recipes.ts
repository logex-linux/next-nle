/**
 * Clean-room Web Scene v2 recipe registry (`packages/shot-library/web-scenes/`).
 *
 * Each entry describes a standalone deterministic HTML scene built for
 * hybrid live-action compositing through `motion.webscene.render` →
 * `media.cache.ingest`. No runtime side effects; static metadata only.
 */

export type WebSceneGraphicsMode = 'dom' | 'canvas2d' | 'webgl';
export type WebSceneDepthLayer = 'above_subject' | 'behind_subject';

export interface WebSceneMotionBlurConfig {
  enabled: boolean;
  samples: number;
  shutterAngle: number;
}

export interface WebSceneRecipeV2 {
  id: string;
  title: string;
  description: string;
  /** Filename relative to `packages/shot-library/web-scenes/`. */
  filePath: string;
  graphics: WebSceneGraphicsMode;
  defaultDepthLayer: WebSceneDepthLayer;
  recommendedMotionBlur: WebSceneMotionBlurConfig | null;
  overrideKeys: readonly string[];
  defaultProps: Readonly<Record<string, unknown>>;
}

export const WEB_SCENE_RECIPES_V2: readonly WebSceneRecipeV2[] = [
  {
    id: 'kinetic-spring-depth',
    title: 'Kinetic Spring Depth',
    description:
      'Oversized editorial kinetic headline spanning horizontally behind the speaker with anticipation dip, underdamped spring overshoot settle, staggered glyph reveal, and hairline framing rule.',
    filePath: 'kinetic-spring-depth.html',
    graphics: 'dom',
    defaultDepthLayer: 'behind_subject',
    recommendedMotionBlur: {
      enabled: true,
      samples: 8,
      shutterAngle: 180,
    },
    overrideKeys: ['kicker', 'headline', 'subline'],
    defaultProps: {
      kicker: 'DEPTH COMPOSITION',
      headline: '重新定义实时剪辑',
      subline: '确定性物理弹簧 · 逐帧虚实景深融合',
      accentColor: '#F5A623',
      inkColor: '#F4F1EA',
    },
  },
  {
    id: 'precision-ruler-metric',
    title: 'Precision Ruler Metric',
    description:
      'High-DPI Canvas 2D vernier ruler instrument with animated sliding cursor, perspective odometer metric readout, and live evolution progress bar inside a frosted HUD panel avoiding the subject.',
    filePath: 'precision-ruler-metric.html',
    graphics: 'canvas2d',
    defaultDepthLayer: 'above_subject',
    recommendedMotionBlur: {
      enabled: true,
      samples: 4,
      shutterAngle: 120,
    },
    overrideKeys: ['label', 'value', 'unit', 'delta'],
    defaultProps: {
      label: '渲染帧率精度',
      startValue: 42,
      targetValue: 98.6,
      value: 98.6,
      min: 0,
      max: 100,
      decimals: 1,
      unit: 'FPS',
      delta: '+18.4%',
      accentColor: '#F5A623',
    },
  },
  {
    id: 'spotlight-parallax-stage',
    title: 'Spotlight Parallax Stage',
    description:
      'Transparent WebGL Three.js r170 volumetric spotlight beams, parallax floating architectural rings, seeded dust motes, and receding horizon grid orbiting behind the tracked subject.',
    filePath: 'spotlight-parallax-stage.html',
    graphics: 'webgl',
    defaultDepthLayer: 'behind_subject',
    recommendedMotionBlur: {
      enabled: true,
      samples: 4,
      shutterAngle: 150,
    },
    overrideKeys: ['caption', 'accent'],
    defaultProps: {
      accent: 'OPTICAL STAGE · 01',
      caption: '景深光束 · 空间视差',
      primaryColor: '#F5A623',
      secondaryColor: '#4FC3F7',
      intensity: 1,
    },
  },
  {
    id: 'terminal-code-callout',
    title: 'Terminal Code Callout',
    description:
      'High-contrast dark editorial terminal card with deterministic typewriter reveal, syntax highlighting, active-line focus bar, blinking caret, and subject-pointing leader line.',
    filePath: 'terminal-code-callout.html',
    graphics: 'canvas2d',
    defaultDepthLayer: 'above_subject',
    recommendedMotionBlur: null,
    overrideKeys: ['filename', 'code', 'callout'],
    defaultProps: {
      filename: 'motion-gate.ts',
      language: 'TS',
      code: [
        '// pure frame renderer (zero drift)',
        'export function render(t: number, ctx: Ctx) {',
        '  const pose = NLEMotion.spring(t, {',
        '    stiffness: 240, damping: 20',
        '  });',
        '  return { pose, seed: ctx.seed };',
        '}',
      ].join('\n'),
      callout: '确定性物理弹簧 · 零时钟漂移',
      activeLine: 2,
      accentColor: '#F5A623',
    },
  },
] as const;

export function findWebSceneRecipeV2(id: string): WebSceneRecipeV2 | undefined {
  return WEB_SCENE_RECIPES_V2.find((recipe) => recipe.id === id);
}
