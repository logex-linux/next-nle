import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { interpolateTracking, normalizeTrackingSamples, type TrackingSample } from '../src/perception/tracking';

const samples: TrackingSample[] = [
  { micros: '0', bbox: { x: 0.1, y: 0.2, width: 0.2, height: 0.3 }, confidence: 0.9 },
  { micros: '2000000', bbox: { x: 0.3, y: 0.2, width: 0.2, height: 0.3 }, confidence: 0.7 },
  { micros: '4000000', bbox: { x: 0.5, y: 0.2, width: 0.2, height: 0.3 }, confidence: 0.8, breakBefore: true },
];

describe('deterministic temporal tracking', () => {
  it('interpolates linearly inside a continuous segment', () => {
    const a = interpolateTracking(samples, '1000000');
    const b = interpolateTracking(samples, '1000000');
    assert.deepEqual(a, b);
    assert.ok(a);
    assert.ok(Math.abs(a.bbox.x - 0.2) < 1e-12);
    assert.equal(a.confidence, 0.7);
    assert.equal(a.interpolated, true);
  });
  it('never interpolates across an explicit low-confidence breakpoint', () => {
    assert.equal(interpolateTracking(samples, '3000000'), null);
    assert.equal(interpolateTracking(samples, '4000000')?.interpolated, false);
  });
  it('interpolates timestamps beyond Number safe integer range using BigInt ratios', () => {
    const large: TrackingSample[] = [
      { micros: '9007199254740993', bbox: { x: 0, y: 0, width: 0.1, height: 0.1 }, confidence: 0.9 },
      { micros: '9007199254741003', bbox: { x: 0.8, y: 0, width: 0.1, height: 0.1 }, confidence: 0.9 },
    ];
    const mid = interpolateTracking(large, '9007199254740998');
    assert.ok(mid);
    assert.ok(Math.abs(mid.bbox.x - 0.4) < 1e-9);
    assert.throws(() => interpolateTracking(large, '9223372036854775808'));
  });
  it('returns null outside the observed interval and rejects malformed input', () => {
    assert.equal(interpolateTracking(samples, '5000000'), null);
    assert.throws(() => interpolateTracking(samples, '01'));
    assert.throws(() => normalizeTrackingSamples([samples[1]!, samples[0]!, samples[0]!]));
  });
});
