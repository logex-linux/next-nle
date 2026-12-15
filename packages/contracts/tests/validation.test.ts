import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import {
  ContractBoundaryError,
  assertConfidence,
  assertNormalizedRect,
  isConfidence,
  isNormalizedRect,
} from '../src/index';

describe('contract runtime boundary checks', () => {
  it('accepts only finite confidences inside [0, 1]', () => {
    for (const value of [0, 1, 0.5, 1e-9]) {
      assert.equal(isConfidence(value), true);
      assert.equal(assertConfidence(value), value);
    }
    for (const value of [-0.0001, 1.0001, Number.NaN, Number.POSITIVE_INFINITY, '0.5', null, undefined]) {
      assert.equal(isConfidence(value), false);
      assert.throws(() => assertConfidence(value), ContractBoundaryError);
    }
  });

  it('rejects rectangles with out-of-range coordinates', () => {
    assert.equal(isNormalizedRect({ x: 0, y: 0, width: 1, height: 1 }), true);
    for (const rect of [
      { x: -0.01, y: 0, width: 0.5, height: 0.5 },
      { x: 0, y: 1.01, width: 0.5, height: 0.5 },
      { x: 0, y: 0, width: 1.5, height: 0.5 },
      { x: 0, y: 0, width: 0.5, height: -1 }
    ]) {
      assert.equal(isNormalizedRect(rect), false);
    }
  });

  it('rejects total-bounds overflow that draft-07 cannot express', () => {
    assert.equal(isNormalizedRect({ x: 0.9, y: 0.2, width: 0.2, height: 0.2 }), false);
    assert.equal(isNormalizedRect({ x: 0.2, y: 0.9, width: 0.2, height: 0.2 }), false);
    assert.equal(isNormalizedRect({ x: 0.5, y: 0.5, width: 0.5, height: 0.5 }), true);
    assert.throws(
      () => assertNormalizedRect({ x: 0.9, y: 0.2, width: 0.2, height: 0.2 }),
      (error: unknown) =>
        error instanceof ContractBoundaryError && error.message.includes('x + width exceeds 1')
    );
    assert.throws(
      () => assertNormalizedRect({ x: 0.2, y: 0.9, width: 0.2, height: 0.2 }),
      (error: unknown) =>
        error instanceof ContractBoundaryError && error.message.includes('y + height exceeds 1')
    );
  });

  it('enforces positive size only when the caller requires a measurement', () => {
    const zeroSized = { x: 0.5, y: 0.5, width: 0, height: 0 };
    assert.equal(isNormalizedRect(zeroSized), true);
    assert.equal(isNormalizedRect(zeroSized, { requirePositiveSize: true }), false);
    assert.throws(
      () => assertNormalizedRect(zeroSized, { requirePositiveSize: true, path: 'observation.bbox' }),
      (error: unknown) =>
        error instanceof ContractBoundaryError && error.path === 'observation.bbox'
    );
  });

  it('rejects non-finite numbers, extra keys and non-objects', () => {
    assert.equal(isNormalizedRect({ x: 0, y: 0, width: Number.NaN, height: 0.5 }), false);
    assert.equal(isNormalizedRect({ x: 0, y: 0, width: 0.5, height: Number.POSITIVE_INFINITY }), false);
    assert.equal(isNormalizedRect({ x: 0, y: 0, width: 0.5, height: 0.5, extra: 1 }), false);
    assert.equal(isNormalizedRect([0, 0, 0.5, 0.5]), false);
    assert.equal(isNormalizedRect(null), false);
    assert.throws(() => assertNormalizedRect([0, 0, 0.5, 0.5]), ContractBoundaryError);
  });

  it('returns a detached rectangle and never mutates the input', () => {
    const input = { x: 0.1, y: 0.2, width: 0.3, height: 0.4 };
    const result = assertNormalizedRect(input);
    assert.deepEqual(result, input);
    assert.notEqual(result, input);
  });
});
