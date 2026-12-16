/**
 * @next-nle/motion-engine — deterministic Vibe Motion runtime.
 *
 * A frame is a pure function of (frame, fps, durationInFrames, props, viewport,
 * seed, handoff). No Math.random, wall clock, or free-running CSS animation is
 * used anywhere in the render path.
 */
export * from './core/input';
export * from './math/prng';
export * from './math/easing';
export * from './math/spring';
export * from './math/geometry';
export * from './math/color';
export * from './hash/sha256';
export * from './schema/validate';
export * from './text/metrics';
export * from './text/layout';
export * from './scene/types';
export * from './scene/build';
export * from './scene/svg';
export * from './layout/viewport';
export * from './perception/adaptive';
export * from './perception/tracking';
export * from './stage/palettes';
export * from './stage/continuous-stage';
export * from './handoff/protocol';
export * from './runtime/shot';
export * from './runtime/render';
export * from './runtime/determinant';
export * from './runtime/rgba';
export * from './qc/analyze';
export * from './qc/contact-sheet';
export * from './qc/run';
export * from './bridge/frame-server';
export * from './web-scene';
export { FONT_METRICS_SOURCE } from './text/font-metrics.generated';

export interface RenderOutput {
  frame: number;
  timeMicros: string;
  scene: Record<string, unknown>;
}
