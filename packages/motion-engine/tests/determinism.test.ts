import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { assertDeterministicRenderInput, createRenderKey, type RenderInput } from '../src/index';

const input: RenderInput = {
  frame: 42,
  fpsNumerator: 30,
  fpsDenominator: 1,
  props: { headline: 'Ship faster' },
  viewport: { width: 1080, height: 1920, orientation: '9:16' },
  seed: 42,
  handoff: { focusX: 0.5, focusY: 0.4, momentum: 0.65 },
};

describe('deterministic motion input', () => {
  it('produces the same key for identical inputs', () => {
    assert.equal(createRenderKey(input), createRenderKey(structuredClone(input)));
  });

  it('changes the key when any render determinant changes', () => {
    assert.notEqual(createRenderKey({ ...input, frame: 43 }), createRenderKey(input));
    assert.notEqual(createRenderKey({ ...input, seed: 43 }), createRenderKey(input));
    assert.notEqual(
      createRenderKey({ ...input, handoff: { ...input.handoff, momentum: 0.2 } }),
      createRenderKey(input),
    );
  });

  it('rejects invalid frame and viewport input', () => {
    assert.throws(() => assertDeterministicRenderInput({ ...input, frame: -1 }));
    assert.throws(() =>
      assertDeterministicRenderInput({ ...input, viewport: { ...input.viewport, width: 0 } }),
    );
  });
});
