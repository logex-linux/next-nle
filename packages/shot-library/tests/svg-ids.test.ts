/**
 * Regression: SVG ids are document-global. Two scenes embedded on one page must
 * not share id names, or `url(#clip0)` resolves to another layer's clip path.
 */
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { renderShotFrameSvg, sampleRequest } from '../src/index';

const svgAt = (shotId: string, orientation: '16:9' | '9:16' | '1:1', frame: number) =>
  renderShotFrameSvg({ ...sampleRequest(shotId, orientation, 'zh'), frame }).svg;

const ids = (svg: string) => new Set([...svg.matchAll(/\sid="([^"]+)"/g)].map((m) => m[1]!));
const refs = (svg: string) => [...svg.matchAll(/url\(#([^)]+)\)/g)].map((m) => m[1]!);

describe('svg id namespacing', () => {
  it('keeps ids disjoint between two different scenes', () => {
    const a = svgAt('hero-kinetic-title', '16:9', 75);
    const b = svgAt('causal-system-flow', '16:9', 60);
    const shared = [...ids(a)].filter((id) => ids(b).has(id));
    assert.deepEqual(shared, []);
  });

  it('resolves every url(#…) reference inside the same document', () => {
    for (const [shotId, frame] of [
      ['hero-kinetic-title', 75],
      ['continuous-timeline-compare', 90],
      ['metric-evolution-card', 45],
    ] as const) {
      const svg = svgAt(shotId, '16:9', frame);
      const defined = ids(svg);
      for (const ref of refs(svg)) assert.ok(defined.has(ref), `${shotId}: dangling url(#${ref})`);
    }
  });

  it('is byte-identical on re-render (hashable output)', () => {
    assert.equal(svgAt('ui-code-spotlight', '9:16', 40), svgAt('ui-code-spotlight', '9:16', 40));
  });
});
