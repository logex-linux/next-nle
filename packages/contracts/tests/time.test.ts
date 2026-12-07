import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { formatI64Micros, parseI64Micros } from '../src/time';

describe('i64 microsecond wire format', () => {
  it('round-trips values beyond JavaScript safe integer range', () => {
    const value = 9007199254740993n;
    assert.equal(parseI64Micros(formatI64Micros(value)), value);
  });

  it('accepts i64 boundaries', () => {
    assert.equal(parseI64Micros('-9223372036854775808'), -(1n << 63n));
    assert.equal(parseI64Micros('9223372036854775807'), (1n << 63n) - 1n);
  });

  it('rejects overflow, leading zeroes, and non-integers', () => {
    assert.throws(() => parseI64Micros('9223372036854775808'));
    assert.throws(() => parseI64Micros('01'));
    assert.throws(() => parseI64Micros('1.5'));
  });
});
