import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import {
  carryFrames,
  collectQcBoxes,
  continuousStage,
  createShotRegistry,
  getPalette,
  HANDOFF_SCHEMA,
  rectNode,
  renderFrame,
  stageHandoffOut,
  type Rect,
  type RenderRequest,
  type ShotContext,
  type ShotDefinitionLike,
  type ShotModule,
} from '../src/index';

/** A minimal shot exercising the stage: a hero rect and a labelled card. */
function testShot(id: string, target: Rect): { definition: ShotDefinitionLike; module: ShotModule } {
  const definition: ShotDefinitionLike = {
    shotId: id,
    version: '1.0.0',
    title: id,
    narrativeRole: 'action',
    supportedOrientations: ['16:9', '9:16', '1:1'],
    propsSchema: { type: 'object', additionalProperties: false, properties: { palette: { type: 'string' } } },
    handoffSchema: HANDOFF_SCHEMA,
    defaultProps: { palette: 'ink' },
    defaultHandoff: { focusX: 0.5, focusY: 0.5, momentum: 0.5 },
    continuity: { resetPolicy: 'continuous', acceptsHandoff: true, producesHandoff: true },
    renderHints: { defaultDurationMicros: '1000000', renderer: 'react-svg' },
  };
  const module: ShotModule = {
    shotId: id,
    render(ctx: ShotContext) {
      const palette = getPalette('ink');
      const card = rectNode({ x: 100, y: 100, width: 300, height: 120 }, { fill: palette.surface, qc: { id: 'card', role: 'shape', critical: true, box: { x: 100, y: 100, width: 300, height: 120 } } });
      const stage = continuousStage(ctx, { palette, background: 'field', hero: { rect: target, radius: 8, fill: palette.accent }, content: [card] });
      return { scene: stage.scene, heroRect: stage.heroRect, handoffOut: stageHandoffOut(ctx, { finalRect: target, finalRadius: 8, momentum: 0.5, palette }) };
    },
  };
  return { definition, module };
}

const registry = createShotRegistry([testShot('test-a', { x: 200, y: 600, width: 400, height: 20 }), testShot('test-b', { x: 1400, y: 200, width: 200, height: 200 })]);
const base = (shotId: string): Omit<RenderRequest, 'frame'> => ({
  shotId,
  fpsNumerator: 30,
  fpsDenominator: 1,
  durationInFrames: 60,
  props: {},
  viewport: { width: 1920, height: 1080, orientation: '16:9' },
  seed: 1,
  handoff: { focusX: 0.5, focusY: 0.5, momentum: 0.5 },
});

describe('ContinuousStage', () => {
  it('starts the hero at the incoming focus and lands exactly on the target', () => {
    const first = renderFrame(registry, { ...base('test-a'), frame: 0 });
    const r = first.heroRect!;
    assert.ok(Math.abs(r.x + r.width / 2 - 960) < 0.01 && Math.abs(r.y + r.height / 2 - 540) < 0.01);
    const last = renderFrame(registry, { ...base('test-a'), frame: 59 });
    assert.deepEqual(last.heroRect, { x: 200, y: 600, width: 400, height: 20 });
  });

  it('carries the previous clip content as an outgoing layer that exits during the carry', () => {
    const outA = renderFrame(registry, { ...base('test-a'), frame: 59 }).handoffOut;
    assert.equal(outA.outgoing?.shotId, 'test-a');
    const b0 = renderFrame(registry, { ...base('test-b'), handoff: outA, frame: 0 });
    const ids = collectQcBoxes(b0.scene).map((b) => b.id);
    assert.ok(ids.includes('out:card'), 'previous content present at frame 0');
    const bLast = renderFrame(registry, { ...base('test-b'), handoff: outA, frame: 59 });
    assert.ok(!collectQcBoxes(bLast.scene).some((b) => b.id.startsWith('out:')), 'outgoing layer gone after the carry');
  });

  it('lengthens the carry for long travel so motion never teleports', () => {
    const near = renderFrame(registry, { ...base('test-a'), frame: 0 });
    void near;
    const short = carryFrames({ ...dummyCtx(), handoffIn: { ...dummyCtx().handoffIn, focusX: 0.21, focusY: 0.56 } } as ShotContext, { x: 200, y: 600, width: 400, height: 20 });
    const long = carryFrames({ ...dummyCtx(), handoffIn: { ...dummyCtx().handoffIn, focusX: 0.95, focusY: 0.05 } } as ShotContext, { x: 200, y: 600, width: 400, height: 20 });
    assert.ok(long > short, `${long} > ${short}`);
  });
});

function dummyCtx(): ShotContext {
  return {
    shotId: 'x',
    frame: 0,
    fps: 30,
    fpsRational: { numerator: 30, denominator: 1 },
    durationInFrames: 120,
    lastFrame: 119,
    settleFrame: 100,
    props: {},
    viewport: { width: 1920, height: 1080, orientation: '16:9' },
    width: 1920,
    height: 1080,
    safe: { x: 96, y: 54, width: 1728, height: 972 },
    u: 1,
    orientation: '16:9',
    isPortrait: false,
    isSquare: false,
    isLandscape: true,
    seed: 0,
    handoffIn: { focusX: 0.5, focusY: 0.5, momentum: 0.5, focusW: 0.05, focusH: 0.01, radius: 0, heading: 0, zoom: 1, stageX: 0, stageY: 0, focusFill: 1, focusStroke: 0 },
    transparent: false,
    outgoingScene: () => null,
    time: 0,
    at: (f: number) => Math.round(f * 100),
    beat: () => 0,
    sec: (s: number) => Math.max(1, Math.round(s * 30)),
    random: () => 0.5,
  };
}
