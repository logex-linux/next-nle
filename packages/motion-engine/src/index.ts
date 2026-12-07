export interface Viewport {
  width: number;
  height: number;
  orientation: '16:9' | '9:16' | '1:1';
}

export interface MotionHandoff {
  focusX: number;
  focusY: number;
  momentum: number;
  [key: string]: unknown;
}

export interface RenderInput {
  frame: number;
  fpsNumerator: number;
  fpsDenominator: number;
  props: Record<string, unknown>;
  viewport: Viewport;
  seed: number;
  handoff: MotionHandoff;
}

export interface RenderOutput {
  frame: number;
  timeMicros: string;
  scene: Record<string, unknown>;
}

export function assertDeterministicRenderInput(input: RenderInput): void {
  if (!Number.isSafeInteger(input.frame) || input.frame < 0) {
    throw new Error('frame must be a non-negative safe integer');
  }
  if (!Number.isSafeInteger(input.fpsNumerator) || input.fpsNumerator <= 0) {
    throw new Error('fpsNumerator must be a positive safe integer');
  }
  if (!Number.isSafeInteger(input.fpsDenominator) || input.fpsDenominator <= 0) {
    throw new Error('fpsDenominator must be a positive safe integer');
  }
  if (!Number.isSafeInteger(input.seed) || input.seed < 0 || input.seed > 0xffffffff) {
    throw new Error('seed must be an unsigned 32-bit integer');
  }
  if (!Number.isSafeInteger(input.viewport.width) || input.viewport.width <= 0) {
    throw new Error('viewport.width must be a positive safe integer');
  }
  if (!Number.isSafeInteger(input.viewport.height) || input.viewport.height <= 0) {
    throw new Error('viewport.height must be a positive safe integer');
  }
  if (input.handoff.focusX < 0 || input.handoff.focusX > 1 || input.handoff.focusY < 0 || input.handoff.focusY > 1) {
    throw new Error('handoff focus coordinates must be normalized');
  }
  if (input.handoff.momentum < 0 || input.handoff.momentum > 1) {
    throw new Error('handoff momentum must be normalized');
  }
}

export function createRenderKey(input: RenderInput): string {
  assertDeterministicRenderInput(input);
  return JSON.stringify([
    input.frame,
    input.fpsNumerator,
    input.fpsDenominator,
    input.props,
    input.viewport,
    input.seed,
    input.handoff,
  ]);
}
