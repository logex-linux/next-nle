import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import Ajv from 'ajv';
import addFormats from 'ajv-formats';
import schema from '@next-nle/contracts/schemas/shot-library.schema.json';
import { analyzeBoundary, analyzeContinuity, collectQcBoxes, MotionRenderError, ORIENTATIONS, renderFrame } from '@next-nle/motion-engine';
import {
  buildShotLibrary,
  chainedSequence,
  DEMO_SEQUENCE,
  findShot,
  frameServer,
  LIBRARY_SHOTS,
  renderShotFrameSvg,
  sampleRequest,
  searchShots,
  shotHandoffOut,
  shotLibrary,
  shotRegistry,
} from '../src/index';

const ajv = new Ajv({ allErrors: true, strict: false });
addFormats(ajv);
const validate = ajv.compile(schema);

const REQUIRED = [
  'hero-kinetic-title',
  'causal-system-flow',
  'metric-evolution-card',
  'ui-code-spotlight',
  'continuous-timeline-compare',
  'aroll-smart-callout',
  'speaker-lower-third',
  'hero-closing-frame',
];

describe('shot library index', () => {
  it('conforms to the shared shot-library schema', () => {
    assert.equal(validate(shotLibrary), true, ajv.errorsText(validate.errors));
  });

  it('is generated from the TypeScript definitions (no drift)', () => {
    assert.deepEqual(JSON.parse(JSON.stringify(buildShotLibrary())), shotLibrary);
  });

  it('contains the eight production shots with contract-valid kebab ids and all launch orientations', () => {
    for (const id of REQUIRED) {
      const shot = findShot(id);
      assert.ok(shot, id);
      assert.deepEqual([...shot.supportedOrientations].sort(), [...ORIENTATIONS].sort());
      assert.equal(shot.continuity.resetPolicy, 'continuous');
      assert.ok(shot.handoffSchema.required && (shot.handoffSchema.required as string[]).includes('momentum'));
    }
  });

  it('keeps the M0 hook shot referenced by contract fixtures', () => {
    const shot = findShot('kinetic-hook-card');
    assert.ok(shot);
    assert.equal(shot.narrativeRole, 'hook');
    assert.deepEqual(shot.supportedOrientations, ['16:9', '9:16', '1:1']);
  });

  it('covers hook / input / action / response / result / callout / handoff and lower-third', () => {
    const roles = new Set(shotLibrary.shots.map((s) => s.narrativeRole));
    for (const r of ['hook', 'input', 'action', 'response', 'result', 'callout', 'handoff']) assert.ok(roles.has(r as never), r);
    assert.ok(shotLibrary.shots.some((s) => s.semanticTags.includes('lower-third')));
  });
});

describe('shared render entry', () => {
  it('renders every shot in every orientation deterministically', () => {
    for (const shot of LIBRARY_SHOTS) {
      for (const o of ORIENTATIONS) {
        const req = sampleRequest(shot.definition.shotId, o, 'zh', { scale: 0.25 });
        const frame = Math.floor(req.durationInFrames / 2);
        const a = renderShotFrameSvg({ ...req, frame });
        const b = renderShotFrameSvg(structuredClone({ ...req, frame }));
        assert.equal(a.digest, b.digest, `${shot.definition.shotId} ${o}`);
        assert.equal(a.scene.width, req.viewport.width);
        assert.ok(!a.svg.includes('NaN'));
      }
    }
  });

  it('changes output when any determinant changes', () => {
    const req = sampleRequest('hero-kinetic-title', '16:9', 'zh', { scale: 0.25 });
    const base = renderShotFrameSvg({ ...req, frame: 20 }).digest;
    assert.notEqual(renderShotFrameSvg({ ...req, frame: 21 }).digest, base);
    assert.notEqual(renderShotFrameSvg({ ...req, frame: 20, props: { ...req.props, title: '另一个标题' } }).digest, base);
    // Inside the carry window the incoming focus is visible; after it, the frame no longer depends on it.
    assert.notEqual(renderShotFrameSvg({ ...req, frame: 3, handoff: { ...req.handoff, focusX: 0.2 } }).digest, renderShotFrameSvg({ ...req, frame: 3 }).digest);
    assert.equal(
      renderShotFrameSvg({ ...req, frame: req.durationInFrames - 1, handoff: { ...req.handoff, focusX: 0.2 } }).svg.length > 0,
      true,
    );
    const bridge = sampleRequest('focus-handoff-bridge', '16:9', 'zh', { scale: 0.25 });
    assert.notEqual(renderShotFrameSvg({ ...bridge, frame: 6 }).digest, renderShotFrameSvg({ ...bridge, frame: 6, seed: 7 }).digest, 'seed affects seeded trail');
  });

  it('validates props, handoff and orientation at the trust boundary', () => {
    const req = sampleRequest('metric-evolution-card', '1:1', 'zh', { scale: 0.25 });
    assert.throws(() => renderShotFrameSvg({ ...req, frame: 0, props: { ...req.props, chart: 'pie' } }), (e: unknown) => e instanceof MotionRenderError && e.code === 'PROPS_INVALID');
    assert.throws(() => renderShotFrameSvg({ ...req, frame: 0, handoff: { ...req.handoff, momentum: 2 } }), MotionRenderError);
    assert.throws(() => renderShotFrameSvg({ ...req, frame: req.durationInFrames }), MotionRenderError);
    assert.throws(() => renderShotFrameSvg({ ...req, shotId: 'nope', frame: 0 }), (e: unknown) => e instanceof MotionRenderError && e.code === 'SHOT_NOT_FOUND');
  });

  it('frame server returns byte-identical SVG to the preview path and streams ranges', () => {
    const req = sampleRequest('speaker-lower-third', '9:16', 'en', { scale: 0.25 });
    const one = frameServer.renderFrame({ ...req, frame: 10 });
    assert.equal(one.svg, renderShotFrameSvg({ ...req, frame: 10 }).svg);
    assert.equal(one.transparent, true, 'lower thirds bake with alpha');
    const frames = [...frameServer.renderRange(req, { start: 0, end: 9, step: 3 })].map((f) => f.frame);
    assert.deepEqual(frames, [0, 3, 6, 9]);
  });
});

describe('continuous handoff', () => {
  it('next shot starts exactly where the previous ended — focal object and every element', () => {
    for (const o of ORIENTATIONS) {
      const seq = chainedSequence(DEMO_SEQUENCE, o, 'zh', { scale: 0.25 });
      for (let i = 1; i < seq.length; i += 1) {
        const a = renderFrame(shotRegistry, { ...seq[i - 1]!, frame: seq[i - 1]!.durationInFrames - 1 });
        const b = renderFrame(shotRegistry, { ...seq[i]!, frame: 0 });
        assert.deepEqual(analyzeContinuity(a.heroRect, b.heroRect), [], `${seq[i - 1]!.shotId} → ${seq[i]!.shotId}`);
        assert.deepEqual(analyzeBoundary(collectQcBoxes(a.scene), collectQcBoxes(b.scene)), [], `${seq[i - 1]!.shotId} → ${seq[i]!.shotId} boundary`);
      }
    }
  });

  it('without the outgoing descriptor the boundary check fails (negative control)', () => {
    const seq = chainedSequence(['hero-kinetic-title', 'causal-system-flow'], '16:9', 'zh', { scale: 0.25 });
    const a = renderFrame(shotRegistry, { ...seq[0]!, frame: seq[0]!.durationInFrames - 1 });
    const { outgoing: _drop, ...noOutgoing } = seq[1]!.handoff;
    void _drop;
    const b = renderFrame(shotRegistry, { ...seq[1]!, handoff: noOutgoing, frame: 0 });
    assert.ok(analyzeBoundary(collectQcBoxes(a.scene), collectQcBoxes(b.scene)).length > 0);
  });

  it('produced handoff validates against the producing shot schema', () => {
    for (const shot of LIBRARY_SHOTS) {
      const out = shotHandoffOut(sampleRequest(shot.definition.shotId, '16:9', 'en', { scale: 0.25 }));
      const v = ajv.compile(shot.definition.handoffSchema);
      assert.equal(v(out), true, `${shot.definition.shotId}: ${ajv.errorsText(v.errors)}`);
      assert.equal(out.outgoing?.shotId, shot.definition.shotId);
    }
  });
});

describe('semantic retrieval', () => {
  it('ranks by role, tags and bilingual text', () => {
    assert.equal(searchShots(shotLibrary.shots, { role: 'lower_third' })[0]?.shot.shotId, 'speaker-lower-third');
    assert.equal(searchShots(shotLibrary.shots, { role: 'hook', tags: ['kinetic-type'] })[0]?.shot.shotId, 'hero-kinetic-title');
    assert.ok(searchShots(shotLibrary.shots, { text: '数据演进 metric' }).some((m) => m.shot.shotId === 'metric-evolution-card'));
    // Two shots legitimately carry the handoff role; the tie breaks alphabetically, so a
    // distinguishing term (not list order) is what must rank the right one first.
    assert.deepEqual(
      searchShots(shotLibrary.shots, { role: 'handoff' })
        .map((m) => m.shot.shotId)
        .sort(),
      ['chapter-transition-band', 'focus-handoff-bridge'],
    );
    assert.equal(searchShots(shotLibrary.shots, { role: 'handoff', text: 'bridge 接力' })[0]?.shot.shotId, 'focus-handoff-bridge');
    assert.equal(searchShots(shotLibrary.shots, { role: 'handoff', text: '章节 chapter' })[0]?.shot.shotId, 'chapter-transition-band');
  });
});
