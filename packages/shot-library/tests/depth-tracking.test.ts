/**
 * Depth-layer composition variants and deterministic tracking props for the three
 * core templates. Default props must stay byte-identical to the frozen goldens;
 * behind_subject + tracking must be schema-valid, deterministic and safe-area clean.
 */
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import Ajv from 'ajv';
import addFormats from 'ajv-formats';
import {
  analyzeFrame,
  canonicalViewport,
  collectQcBoxes,
  normalizeTrackingSamples,
  safeRect,
  unitOf,
  validateSchema,
  type Orientation,
  type RenderRequest,
} from '@next-nle/motion-engine';
import { defaultDurationInFrames, getLibraryShot, renderShotFrame, renderShotFrameSvg, sampleRequest } from '../src/index';

const ajv = new Ajv({ allErrors: true, strict: false });
addFormats(ajv);

const SHOTS = ['hero-kinetic-title', 'aroll-smart-callout', 'speaker-lower-third'] as const;
const ORIENTATIONS: readonly Orientation[] = ['16:9', '9:16', '1:1'];
const GOLDEN_FPS = { numerator: 30000, denominator: 1001 } as const;

const GOLDENS: Record<string, { digest: string; renderKey: string; frame: number; durationInFrames: number }> = {
  'hero-kinetic-title|16:9': {
    digest: 'sha256:cb259875a89531b0c4ba693d2cfb59c847b79df3a20c19918d7b5ca966a2b5d6',
    renderKey: 'sha256:2036b7b64e58db8b83478e01adc5eb2591c6b8f0ef142781ba0204c83477cc16',
    frame: 54,
    durationInFrames: 108,
  },
  'hero-kinetic-title|9:16': {
    digest: 'sha256:a056f6693baee83ff1809de46be02a1c4b47456de48f56d9c9dda525ccf2719e',
    renderKey: 'sha256:e09747d04032e1f7593ea79a94cc5257ff28f42344187d1099a871fdb77b891c',
    frame: 54,
    durationInFrames: 108,
  },
  'hero-kinetic-title|1:1': {
    digest: 'sha256:c8eaac02dfd96a3babff4d30b635cfb0ef22b62a3ed91ec5414b6391b581c449',
    renderKey: 'sha256:56486d5ec07ed884e79f0a4ac5c3f149ffc86e6a16185ba180a951b2510a1ddc',
    frame: 54,
    durationInFrames: 108,
  },
  'aroll-smart-callout|16:9': {
    digest: 'sha256:955b4df57183ba8b80e80820262b4eb5f613e955a3a4be6d660cfa4e9a22ab63',
    renderKey: 'sha256:ec865b1e13f4b4e6c8be23c71278ac418afc77271b98ffd25df65e94d7d2314e',
    frame: 67,
    durationInFrames: 135,
  },
  'aroll-smart-callout|9:16': {
    digest: 'sha256:d5d178a866e40cdf28d162559f81a1e79805905608ee355a20a63608eb602c81',
    renderKey: 'sha256:680b099231698eb7973e51ce89dbc12ccaaf05f2184fba7a314ceb42d7b38ebf',
    frame: 67,
    durationInFrames: 135,
  },
  'aroll-smart-callout|1:1': {
    digest: 'sha256:cc1dcd16472720c62a95710ec29522e61f2d37209c452ebe5dc40d012c3bd8bd',
    renderKey: 'sha256:211a46f134f3ee7f13c790514a91fb46d1530f343cd7bc325e94791a5fe26267',
    frame: 67,
    durationInFrames: 135,
  },
  'speaker-lower-third|16:9': {
    digest: 'sha256:db45537bd1bf543440209fddd40b8326216eee49597644b85dc451d67593ab5a',
    renderKey: 'sha256:f10a6ee581566c1c2018d0f59208462bea3f407a1fd111fcf53b4415286f5f25',
    frame: 60,
    durationInFrames: 120,
  },
  'speaker-lower-third|9:16': {
    digest: 'sha256:3f49403c3206484cb7121ef5a8fab69fa44d224de43f706a34e35c716fa20994',
    renderKey: 'sha256:16c7658d25044dcaaf1de5bb2f05621a9d0b3297533cc0b2da2bbfbac3109264',
    frame: 60,
    durationInFrames: 120,
  },
  'speaker-lower-third|1:1': {
    digest: 'sha256:4e5597ea113c60418676d8c98229ec096aecaa0d40a8c5b4be365e46aaf7955d',
    renderKey: 'sha256:5158cf4a1591858cba85a503acd1ef2f1faa787139517a6418bd248521cdecf1',
    frame: 60,
    durationInFrames: 120,
  },
};

interface RectLike {
  x: number;
  y: number;
  width: number;
  height: number;
}

interface TrackingLike {
  clipStartMicros: string;
  samples: Array<{ micros: string; bbox: RectLike; confidence: number; breakBefore?: boolean }>;
  fallback?: 'static' | 'hold';
}

function trackingFor(shotId: (typeof SHOTS)[number], variant: 'near' | 'alt' = 'near'): TrackingLike {
  if (shotId === 'hero-kinetic-title') {
    return variant === 'near'
      ? {
          clipStartMicros: '0',
          samples: [
            { micros: '0', bbox: { x: 0.38, y: 0.2, width: 0.2, height: 0.5 }, confidence: 0.94 },
            { micros: '1000000', bbox: { x: 0.42, y: 0.2, width: 0.2, height: 0.5 }, confidence: 0.92 },
            { micros: '3000000', bbox: { x: 0.44, y: 0.2, width: 0.2, height: 0.5 }, confidence: 0.9, breakBefore: true },
          ],
          fallback: 'hold',
        }
      : {
          clipStartMicros: '0',
          samples: [
            { micros: '0', bbox: { x: 0.1, y: 0.2, width: 0.2, height: 0.5 }, confidence: 0.95 },
            { micros: '3000000', bbox: { x: 0.15, y: 0.2, width: 0.2, height: 0.5 }, confidence: 0.93, breakBefore: true },
          ],
          fallback: 'hold',
        };
  }
  if (shotId === 'aroll-smart-callout') {
    return variant === 'near'
      ? {
          clipStartMicros: '0',
          samples: [
            { micros: '0', bbox: { x: 0.16, y: 0.22, width: 0.24, height: 0.5 }, confidence: 0.94 },
            { micros: '1000000', bbox: { x: 0.2, y: 0.22, width: 0.24, height: 0.5 }, confidence: 0.92 },
            { micros: '3000000', bbox: { x: 0.21, y: 0.22, width: 0.24, height: 0.5 }, confidence: 0.9, breakBefore: true },
          ],
          fallback: 'hold',
        }
      : {
          clipStartMicros: '0',
          samples: [
            { micros: '0', bbox: { x: 0.5, y: 0.28, width: 0.2, height: 0.4 }, confidence: 0.95 },
            { micros: '3000000', bbox: { x: 0.52, y: 0.28, width: 0.2, height: 0.4 }, confidence: 0.93, breakBefore: true },
          ],
          fallback: 'hold',
        };
  }
  return variant === 'near'
    ? {
        clipStartMicros: '0',
        samples: [
          { micros: '0', bbox: { x: 0.31, y: 0.1, width: 0.3, height: 0.62 }, confidence: 0.94 },
          { micros: '1000000', bbox: { x: 0.32, y: 0.1, width: 0.3, height: 0.62 }, confidence: 0.92 },
          { micros: '3000000', bbox: { x: 0.33, y: 0.1, width: 0.3, height: 0.62 }, confidence: 0.9, breakBefore: true },
        ],
        fallback: 'hold',
      }
    : {
        clipStartMicros: '0',
        samples: [
          { micros: '0', bbox: { x: 0.45, y: 0.1, width: 0.3, height: 0.62 }, confidence: 0.95 },
          { micros: '3000000', bbox: { x: 0.46, y: 0.1, width: 0.3, height: 0.62 }, confidence: 0.93, breakBefore: true },
        ],
        fallback: 'hold',
      };
}

function goldenRequest(shotId: (typeof SHOTS)[number], orientation: Orientation): RenderRequest {
  const shot = getLibraryShot(shotId)!;
  const durationInFrames = defaultDurationInFrames(shotId, GOLDEN_FPS.numerator, GOLDEN_FPS.denominator);
  return {
    shotId,
    frame: Math.floor(durationInFrames / 2),
    fpsNumerator: GOLDEN_FPS.numerator,
    fpsDenominator: GOLDEN_FPS.denominator,
    durationInFrames,
    props: { ...shot.definition.defaultProps },
    viewport: canonicalViewport(orientation, 1),
    seed: 1,
    handoff: { ...shot.definition.defaultHandoff } as RenderRequest['handoff'],
  };
}

function withDepthAndTracking(req: Omit<RenderRequest, 'frame'>, options: { depth?: boolean; tracking?: TrackingLike } = {}): Record<string, unknown> {
  return {
    ...req.props,
    ...(options.depth === false ? {} : { depthLayer: 'behind_subject' }),
    ...(options.tracking ? { tracking: options.tracking } : {}),
  };
}

describe('frozen default goldens', () => {
  it('keeps legacy default props byte-identical for all 9 shot × orientation configs', () => {
    for (const shotId of SHOTS) {
      for (const orientation of ORIENTATIONS) {
        const key = `${shotId}|${orientation}`;
        const expected = GOLDENS[key]!;
        const req = goldenRequest(shotId, orientation);
        assert.equal(req.durationInFrames, expected.durationInFrames, key);
        assert.equal(req.frame, expected.frame, key);
        const rendered = renderShotFrameSvg(req);
        assert.equal(rendered.digest, expected.digest, `${key} SVG digest drifted`);
        assert.equal(rendered.renderKey, expected.renderKey, `${key} renderKey drifted`);
      }
    }
  });

  it('absent depthLayer/tracking keys keep the default props schema path', () => {
    for (const shotId of SHOTS) {
      const shot = getLibraryShot(shotId)!;
      const props = shot.definition.defaultProps as Record<string, unknown>;
      assert.equal('depthLayer' in props, false);
      assert.equal('tracking' in props, false);
      assert.deepEqual(validateSchema(shot.definition.propsSchema, props), []);
      for (const orientation of ORIENTATIONS) {
        const req = goldenRequest(shotId, orientation);
        assert.equal(renderShotFrameSvg({ ...req, props: { ...props } }).digest, GOLDENS[`${shotId}|${orientation}`]!.digest);
      }
    }
  });
});

describe('depthLayer + tracking props', () => {
  it('validates the optional schema through validateSchema and Ajv, and rejects invalid tracking', () => {
    for (const shotId of SHOTS) {
      const shot = getLibraryShot(shotId)!;
      const validateAjv = ajv.compile(shot.definition.propsSchema);
      for (const variant of ['near', 'alt'] as const) {
        const props = { ...shot.definition.defaultProps, depthLayer: 'behind_subject', tracking: trackingFor(shotId, variant) };
        assert.deepEqual(validateSchema(shot.definition.propsSchema, props), [], `${shotId} ${variant}`);
        assert.equal(validateAjv(props), true, `${shotId} ${variant}: ${ajv.errorsText(validateAjv.errors)}`);
      }
      // Explicit above_subject is also a valid enum value.
      const above = { ...shot.definition.defaultProps, depthLayer: 'above_subject' };
      assert.deepEqual(validateSchema(shot.definition.propsSchema, above), []);

      const base = trackingFor(shotId, 'near');
      const badBbox = {
        ...shot.definition.defaultProps,
        tracking: { ...base, samples: [{ ...base.samples[0]!, bbox: { x: -0.1, y: 0, width: 0.2, height: 0.2 } }] },
      };
      assert.ok(validateSchema(shot.definition.propsSchema, badBbox).length > 0, `${shotId}: out-of-range bbox must fail schema`);
      assert.equal(validateAjv(badBbox), false, `${shotId}: Ajv must reject out-of-range bbox`);

      const badConfidence = {
        ...shot.definition.defaultProps,
        tracking: { ...base, samples: [{ ...base.samples[0]!, confidence: 1.2 }] },
      };
      assert.ok(validateSchema(shot.definition.propsSchema, badConfidence).length > 0, `${shotId}: confidence > 1 must fail schema`);
      assert.equal(validateAjv(badConfidence), false, `${shotId}: Ajv must reject confidence > 1`);

      const badMicros = {
        ...shot.definition.defaultProps,
        tracking: { ...base, samples: [{ ...base.samples[0]!, micros: '-1' }] },
      };
      assert.ok(validateSchema(shot.definition.propsSchema, badMicros).length > 0, `${shotId}: negative sample micros must fail schema`);
    }
  });

  it('reroutes deterministic tracking to callout target, lower-third side and title accent offset', () => {
    assert.throws(
      () =>
        normalizeTrackingSamples([
          { micros: '0', bbox: { x: 0.1, y: 0.1, width: 0.2, height: 0.2 }, confidence: 1 },
          { micros: '0', bbox: { x: 0.2, y: 0.1, width: 0.2, height: 0.2 }, confidence: 1 },
        ]),
      /TRACKING_DUPLICATE_TIME/,
    );
    assert.throws(
      () => normalizeTrackingSamples([{ micros: '0', bbox: { x: 0.9, y: 0.1, width: 0.2, height: 0.2 }, confidence: 1 }]),
      /TRACKING_INVALID_RECT/,
    );

    for (const shotId of SHOTS) {
      for (const orientation of ORIENTATIONS) {
        const req = sampleRequest(shotId, orientation, 'zh', { seed: 1, scale: 0.5 });
        const frame = Math.floor(req.durationInFrames / 2);
        const tracking = trackingFor(shotId, 'near');
        const behindTracking = { ...req, frame, props: withDepthAndTracking(req, { tracking }) };
        const a = renderShotFrameSvg(behindTracking);
        const b = renderShotFrameSvg(structuredClone(behindTracking));
        assert.equal(a.digest, b.digest, `${shotId} ${orientation}: deterministic`);
        assert.equal(a.renderKey, b.renderKey, `${shotId} ${orientation}: deterministic renderKey`);

        const behindStatic = renderShotFrameSvg({ ...req, frame, props: withDepthAndTracking(req) });
        assert.notEqual(a.digest, behindStatic.digest, `${shotId} ${orientation}: tracking must move the composition`);
        assert.notEqual(a.digest, renderShotFrameSvg({ ...req, frame, props: withDepthAndTracking(req, { tracking: trackingFor(shotId, 'alt') }) }).digest, `${shotId} ${orientation}: different samples must change output`);
        assert.notEqual(a.digest, renderShotFrameSvg({ ...req, frame, props: withDepthAndTracking(req, { depth: false, tracking }) }).digest, `${shotId} ${orientation}: behind_subject must change the visual style`);

        const otherFrame = Math.min(req.durationInFrames - 1, frame + 7);
        assert.notEqual(renderShotFrameSvg({ ...req, frame: otherFrame, props: withDepthAndTracking(req, { tracking }) }).digest, a.digest, `${shotId} ${orientation}: frames differ`);

        // Duplicate tracking samples must not crash rendering: fail closed to the static fallback.
        const duplicate = {
          ...req,
          frame,
          props: withDepthAndTracking(req, {
            depth: false,
            tracking: {
              clipStartMicros: '0',
              samples: [
                { micros: '0', bbox: { x: 0.2, y: 0.2, width: 0.2, height: 0.2 }, confidence: 0.9 },
                { micros: '0', bbox: { x: 0.3, y: 0.2, width: 0.2, height: 0.2 }, confidence: 0.9 },
              ],
            },
          }),
        };
        assert.equal(renderShotFrameSvg(duplicate).digest, renderShotFrameSvg({ ...req, frame, props: withDepthAndTracking(req, { depth: false }) }).digest);
      }
    }
  });

  it('stays inside the safe area across representative frames in all orientations', () => {
    for (const shotId of SHOTS) {
      for (const orientation of ORIENTATIONS) {
        const req = sampleRequest(shotId, orientation, 'zh', { seed: 1 });
        const props = withDepthAndTracking(req, { tracking: trackingFor(shotId, 'near') });
        const frames = [0, Math.floor(req.durationInFrames * 0.25), Math.floor(req.durationInFrames / 2), Math.floor(req.durationInFrames * 0.75), req.durationInFrames - 1];
        for (const frame of frames) {
          const rendered = renderShotFrame({ ...req, frame, props, shotId });
          assert.ok(rendered.shotId === shotId);
          const findings = analyzeFrame(collectQcBoxes(rendered.scene), {
            frame,
            safe: safeRect(req.viewport),
            u: unitOf(req.viewport),
          }).filter((f) => f.severity === 'error');
          assert.deepEqual(findings, [], `${shotId} ${orientation} frame ${frame}`);
        }
      }
    }
  });
});
