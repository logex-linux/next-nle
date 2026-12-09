import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import {
  cjkCoverageSize,
  fitText,
  glyphMetric,
  layoutText,
  missingGlyphs,
  sceneToSvg,
  shapeLine,
  resolveStyle,
  textNodes,
  fmt,
  escapeXml,
  group,
  rectNode,
  type Scene,
} from '../src/index';

const display = { face: 'display' as const, weight: 700, size: 100 };

describe('font metrics', () => {
  it('cover GB2312 hanzi, CJK punctuation and Latin', () => {
    assert.ok(cjkCoverageSize() > 7000, `coverage ${cjkCoverageSize()}`);
    assert.equal(glyphMetric('中'.codePointAt(0)!, 'display', 700).source, 'cjk');
    assert.equal(glyphMetric('，'.codePointAt(0)!, 'text', 400).source, 'cjk');
    assert.equal(glyphMetric('A'.codePointAt(0)!, 'display', 700).source, 'latin');
    assert.equal(glyphMetric('中'.codePointAt(0)!, 'display', 700).advance, 1);
  });

  it('reports glyphs no bundled font can render (乱码 guard)', () => {
    assert.deepEqual(missingGlyphs('Hello 世界'), []);
    assert.deepEqual(missingGlyphs('ok 😀'), ['😀']);
  });

  it('tabular digits share one advance', () => {
    const a = glyphMetric('1'.codePointAt(0)!, 'display', 700, true).advance;
    const b = glyphMetric('8'.codePointAt(0)!, 'display', 700, true).advance;
    assert.equal(a, b);
  });
});

describe('mixed CJK/Latin layout', () => {
  it('splits runs by script and inserts a boundary gap', () => {
    const { line } = shapeLine('用AI剪辑', resolveStyle(display));
    assert.deepEqual(line.runs.map((r) => r.text), ['用', 'AI', '剪辑']);
    assert.ok(line.runs[1]!.dx > 0 && line.runs[2]!.dx > 0);
    assert.equal(line.runs[0]!.family, 'NLE CJK');
    assert.equal(line.runs[1]!.family, 'NLE Display');
  });

  it('never starts a line with closing punctuation (kinsoku)', () => {
    const block = layoutText('从素材到成片，一条命令。剪辑、包装、导出，全部自动完成。', { ...display, size: 80 }, { maxWidth: 560 });
    assert.ok(block.lines.length > 1);
    for (const line of block.lines) assert.ok(!/^[，。、；：！？]/.test(line.text), `line starts with punctuation: ${line.text}`);
    for (const line of block.lines) assert.ok(line.width <= 560 + 0.5, `line overflow ${line.width}`);
  });

  it('keeps Latin words whole and breaks over-long words safely', () => {
    const block = layoutText('Deterministic motion engine', { face: 'text', weight: 500, size: 40 }, { maxWidth: 300 });
    assert.ok(block.lines.every((l) => !l.text.startsWith(' ') && !l.text.endsWith(' ')));
    const long = layoutText('Supercalifragilisticexpialidocious', { face: 'text', weight: 500, size: 40 }, { maxWidth: 200 });
    assert.ok(long.lines.length > 1 && long.lines.every((l) => l.width <= 200.5));
  });

  it('fitText shrinks to fit and flags impossible fits', () => {
    const fitted = fitText('高张力动能主标题 Kinetic Title', display, { maxWidth: 700, maxLines: 2, minSize: 40 });
    assert.ok(!fitted.overflow);
    assert.ok(fitted.style.size <= 100 && fitted.style.size >= 40);
    assert.ok(fitted.lines.length <= 2 && fitted.width <= 700.5);
    const impossible = fitText('这是一个非常非常非常非常非常非常长的标题无法放下', display, { maxWidth: 200, maxLines: 1, minSize: 60 });
    assert.equal(impossible.overflow, true);
    assert.ok(impossible.lines[0]!.text.endsWith('…'));
  });

  it('is deterministic for identical inputs', () => {
    const a = layoutText('稳定 Stable 布局', display, { maxWidth: 500 });
    const b = layoutText('稳定 Stable 布局', { ...display }, { maxWidth: 500 });
    assert.deepEqual(a, b);
  });
});

describe('svg serializer', () => {
  it('quantizes numbers and escapes text', () => {
    assert.equal(fmt(1.23456), '1.235');
    assert.equal(fmt(-0.0001), '0');
    assert.equal(escapeXml('<a & "b">'), '&lt;a &amp; &quot;b&quot;&gt;');
    assert.throws(() => fmt(Number.NaN));
  });

  it('serializes a scene byte-identically and emits per-run font families', () => {
    const block = layoutText('Ship 更快 <now>', display, { maxWidth: 1600 });
    const build = (): Scene => ({
      width: 1920,
      height: 1080,
      background: '#000000',
      defs: [],
      root: group([
        rectNode({ x: 10, y: 10, width: 100, height: 50 }, { fill: '#FFFFFF', rx: 8 }),
        group(textNodes(block, { x: 100, y: 100, fill: '#FFFFFF', backdrop: '#000000', id: 't' }), { clip: { x: 0, y: 0, width: 1920, height: 1080 } }),
      ]),
    });
    const a = sceneToSvg(build());
    const b = sceneToSvg(build());
    assert.equal(a, b);
    assert.ok(a.includes('font-family="NLE CJK"'));
    assert.ok(a.includes('&lt;now&gt;'));
    // Ids are namespaced per document (see namespaceSvgIds); the clip reference must resolve.
    const clipRef = /clip-path="url\(#([^)"]+)\)"/.exec(a);
    assert.ok(clipRef, 'clip-path reference missing');
    assert.ok(a.includes(`<clipPath id="${clipRef[1]}">`), `unresolved ${clipRef?.[1]}`);
    assert.ok(!a.includes('NaN'));
  });
});
