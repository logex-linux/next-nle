/**
 * Per-canvas layout props for the three hybrid-capable templates (M4 Sprint 2B).
 * `props.canvasLayout["16:9"]` / `["9:16"]` / `["1:1"]` carry a canvas' own derived subject
 * box and tracking samples, so the two canvases never share or pollute one layout. The props
 * stay optional: without them the frozen default goldens must remain byte-identical.
 */
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import Ajv from 'ajv';
import addFormats from 'ajv-formats';
import {
  canonicalViewport,
  collectQcBoxes,
  validateSchema,
  type Orientation,
  type RenderRequest,
} from '@next-nle/motion-engine';
import { defaultDurationInFrames, getLibraryShot, renderShotFrame, renderShotFrameSvg, sampleRequest } from '../src/index';

const ajv = new Ajv({ allErrors: true, strict: false });
addFormats(ajv);

const SHOTS = ['hero-kinetic-title', 'aroll-smart-callout', 'speaker-lower-third'] as const;
type ShotId = (typeof SHOTS)[number];
const ORIENTATIONS: readonly Orientation[] = ['16:9', '9:16', '1:1'];
const GOLDEN_FPS = { numerator: 30000, denominator: 1001 } as const;

/** Frozen legacy digests (no `canvasLayout`): the new optional props must not move them. */
const GOLDEN_DIGESTS: Record<string, string> = {
  'hero-kinetic-title|16:9': 'sha256:cb259875a89531b0c4ba693d2cfb59c847b79df3a20c19918d7b5ca966a2b5d6',
  'hero-kinetic-title|9:16': 'sha256:a056f6693baee83ff1809de46be02a1c4b47456de48f56d9c9dda525ccf2719e',
  'hero-kinetic-title|1:1': 'sha256:c8eaac02dfd96a3babff4d30b635cfb0ef22b62a3ed91ec5414b6391b581c449',
  'aroll-smart-callout|16:9': 'sha256:ea5499a8eeb24439171eae5d6652289c2d59869349ec1b4b1ea3e22b29ceae19',
  'aroll-smart-callout|9:16': 'sha256:11b6acf40630ade3f16798a8ffeb0884e0e0dbba9c2a7a6068bfee6ca37e5b4b',
  'aroll-smart-callout|1:1': 'sha256:5d8a737ad6b195aa8bd1f06ff4efb2d804bf25f5db29c344f5df8f0524d4b5be',
  'speaker-lower-third|16:9': 'sha256:db45537bd1bf543440209fddd40b8326216eee49597644b85dc451d67593ab5a',
  'speaker-lower-third|9:16': 'sha256:3f49403c3206484cb7121ef5a8fab69fa44d224de43f706a34e35c716fa20994',
  'speaker-lower-third|1:1': 'sha256:4e5597ea113c60418676d8c98229ec096aecaa0d40a8c5b4be365e46aaf7955d',
};

interface RectLike {
  x: number;
  y: number;
  width: number;
  height: number;
}

interface EntryLike {
  target?: RectLike;
  tracking?: {
    clipStartMicros: string;
    samples: Array<{ micros: string; bbox: RectLike; confidence: number; breakBefore?: boolean }>;
    fallback?: 'static' | 'hold';
  };
}

type LayoutMap = Partial<Record<Orientation, EntryLike>>;

/** `hold` fallback with one sample at clip-local 0: deterministic at any frame. */
function holdAt(bbox: RectLike): EntryLike['tracking'] {
  return { clipStartMicros: '0', samples: [{ micros: '0', bbox, confidence: 0.95 }], fallback: 'hold' };
}

/** Two clearly different per-canvas entries plus the square fallback: 16:9, 9:16, 1:1. */
function entriesFor(shotId: ShotId): { landscape: EntryLike; portrait: EntryLike; square: EntryLike } {
  if (shotId === 'hero-kinetic-title') {
    // Tracking offset derives from the subject centre: far right vs far left.
    return {
      landscape: { target: { x: 0.78, y: 0.24, width: 0.16, height: 0.52 }, tracking: holdAt({ x: 0.86, y: 0.25, width: 0.1, height: 0.5 }) },
      portrait: { target: { x: 0.06, y: 0.24, width: 0.16, height: 0.52 }, tracking: holdAt({ x: 0.01, y: 0.25, width: 0.1, height: 0.5 }) },
      square: { target: { x: 0.78, y: 0.24, width: 0.16, height: 0.52 }, tracking: holdAt({ x: 0.86, y: 0.25, width: 0.1, height: 0.5 }) },
    };
  }
  if (shotId === 'aroll-smart-callout') {
    return {
      landscape: { target: { x: 0.08, y: 0.24, width: 0.24, height: 0.5 } },
      portrait: { target: { x: 0.34, y: 0.42, width: 0.42, height: 0.4 } },
      square: { target: { x: 0.1, y: 0.3, width: 0.28, height: 0.45 } },
    };
  }
  // speaker-lower-third: the tracked centre picks the strap side (centre < 0.5 => right).
  return {
    landscape: { target: { x: 0.3, y: 0.2, width: 0.3, height: 0.5 }, tracking: holdAt({ x: 0.15, y: 0.25, width: 0.1, height: 0.5 }) },
    portrait: { target: { x: 0.25, y: 0.45, width: 0.4, height: 0.35 }, tracking: holdAt({ x: 0.75, y: 0.45, width: 0.1, height: 0.35 }) },
    square: { target: { x: 0.32, y: 0.22, width: 0.3, height: 0.5 }, tracking: holdAt({ x: 0.15, y: 0.25, width: 0.1, height: 0.5 }) },
  };
}

function entryForOrientation(shotId: ShotId, orientation: Orientation): EntryLike {
  const entries = entriesFor(shotId);
  return orientation === '16:9' ? entries.landscape : orientation === '9:16' ? entries.portrait : entries.square;
}

function fullLayout(shotId: ShotId): LayoutMap {
  const entries = entriesFor(shotId);
  return { '16:9': entries.landscape, '9:16': entries.portrait, '1:1': entries.square };
}

function defaultProps(shotId: ShotId): Record<string, unknown> {
  return { ...getLibraryShot(shotId)!.definition.defaultProps };
}

function goldenRequest(shotId: ShotId, orientation: Orientation): RenderRequest {
  const shot = getLibraryShot(shotId)!;
  const durationInFrames = defaultDurationInFrames(shotId, GOLDEN_FPS.numerator, GOLDEN_FPS.denominator);
  return {
    shotId,
    frame: Math.floor(durationInFrames / 2),
    fpsNumerator: GOLDEN_FPS.numerator,
    fpsDenominator: GOLDEN_FPS.denominator,
    durationInFrames,
    props: defaultProps(shotId),
    viewport: canonicalViewport(orientation, 1),
    seed: 1,
    handoff: { ...shot.definition.defaultHandoff } as RenderRequest['handoff'],
  };
}

/** Mid-clip request at 30 fps for a given orientation and canvas layout. */
function canvasRequest(shotId: ShotId, orientation: Orientation, canvasLayout?: LayoutMap): RenderRequest {
  const base = sampleRequest(shotId, orientation, 'zh', { seed: 1 });
  return {
    ...base,
    shotId,
    frame: Math.floor(base.durationInFrames / 2),
    props: { ...base.props, ...(canvasLayout ? { canvasLayout } : {}) },
  };
}

function digestOf(request: RenderRequest): string {
  return renderShotFrameSvg(request).digest;
}

describe('per-canvas layout props', () => {
  it('keeps the frozen default goldens byte-identical without canvasLayout', () => {
    for (const shotId of SHOTS) {
      const props = defaultProps(shotId);
      assert.equal('canvasLayout' in props, false, `${shotId}: default props carry no canvasLayout`);
      for (const orientation of ORIENTATIONS) {
        const key = `${shotId}|${orientation}`;
        const req = goldenRequest(shotId, orientation);
        assert.equal(digestOf(req), GOLDEN_DIGESTS[key], `${key} SVG digest drifted`);
        // An explicit absent map is the same render path as the default props.
        assert.equal(digestOf({ ...req, props: { ...props } }), GOLDEN_DIGESTS[key], `${key} drifted with a copied props object`);
      }
    }
  });

  it('validates per-canvas layouts through validateSchema and Ajv and rejects invalid maps', () => {
    for (const shotId of SHOTS) {
      const shot = getLibraryShot(shotId)!;
      assert.ok('canvasLayout' in (shot.definition.propsSchema.properties ?? {}), `${shotId}: schema exposes canvasLayout`);
      const validateAjv = ajv.compile(shot.definition.propsSchema);
      const base = defaultProps(shotId);
      const entries = entriesFor(shotId);

      const tracking: NonNullable<EntryLike['tracking']> = holdAt({ x: 0.2, y: 0.2, width: 0.2, height: 0.2 })!;
      const valid: LayoutMap = {
        '16:9': { ...entries.landscape },
        '9:16': { target: entries.portrait.target },
        '1:1': { target: entries.landscape.target, tracking },
      };
      for (const canvasLayout of [valid, { '16:9': entries.landscape } as LayoutMap, { '9:16': { tracking } } as LayoutMap]) {
        const props = { ...base, canvasLayout };
        assert.deepEqual(validateSchema(shot.definition.propsSchema, props), [], `${shotId}: valid map rejected`);
        assert.equal(validateAjv(props), true, `${shotId}: ${ajv.errorsText(validateAjv.errors)}`);
      }

      const invalid: Array<[string, unknown]> = [
        ['unknown orientation key', { '4:3': entries.landscape }],
        ['unknown entry property', { '16:9': { ...entries.landscape, avoid: true } }],
        ['out-of-range target', { '9:16': { target: { x: -0.2, y: 0.1, width: 0.3, height: 0.4 } } }],
        ['target too small', { '16:9': { target: { x: 0.2, y: 0.2, width: 0.001, height: 0.4 } } }],
        ['empty tracking samples', { '16:9': { tracking: { clipStartMicros: '0', samples: [] } } }],
        ['confidence above one', { '16:9': { tracking: { clipStartMicros: '0', samples: [{ micros: '0', bbox: { x: 0.2, y: 0.2, width: 0.2, height: 0.2 }, confidence: 1.5 }] } } }],
        ['negative sample micros', { '16:9': { tracking: { clipStartMicros: '0', samples: [{ micros: '-1', bbox: { x: 0.2, y: 0.2, width: 0.2, height: 0.2 }, confidence: 0.9 }] } } }],
        ['non-object layout', []],
      ];
      for (const [label, canvasLayout] of invalid) {
        const props = { ...base, canvasLayout };
        assert.ok(validateSchema(shot.definition.propsSchema, props).length > 0, `${shotId}: ${label} must fail validateSchema`);
        assert.equal(validateAjv(props), false, `${shotId}: ${label} must fail Ajv`);
      }
    }
  });

  it('fails closed to the static layout when a per-canvas tracking sequence is unusable', () => {
    // Strictly increasing sample times are a runtime contract (normalizeTrackingSamples / the
    // core tracking check), not expressible in JSON Schema: a bad sequence must never throw,
    // it must fall back to the canvas' static target exactly like absent tracking.
    for (const shotId of SHOTS) {
      for (const orientation of ORIENTATIONS) {
        const duplicate = {
          clipStartMicros: '0',
          samples: [
            { micros: '0', bbox: { x: 0.2, y: 0.2, width: 0.2, height: 0.2 }, confidence: 0.95 },
            { micros: '0', bbox: { x: 0.3, y: 0.2, width: 0.2, height: 0.2 }, confidence: 0.95 },
          ],
          fallback: 'static' as const,
        };
        const base = canvasRequest(shotId, orientation);
        const withDuplicates = { ...base, props: { ...base.props, canvasLayout: { [orientation]: { tracking: duplicate } } } };
        assert.equal(
          digestOf(withDuplicates),
          digestOf(base),
          `${shotId} ${orientation}: unusable tracking sequence must fail closed to the legacy static layout`,
        );
      }
    }
  });

  it('renders each canvas from its own layout and keeps the two canvases isolated', () => {
    for (const shotId of SHOTS) {
      const entries = entriesFor(shotId);
      for (const orientation of ORIENTATIONS) {
        const own = entryForOrientation(shotId, orientation);
        const other = orientation === '9:16' ? entries.landscape : entries.portrait;

        // Determinism: the same props render the same digest.
        const single: LayoutMap = { [orientation]: own };
        const full = fullLayout(shotId);
        const first = digestOf(canvasRequest(shotId, orientation, full));
        const second = digestOf(structuredClone(canvasRequest(shotId, orientation, full)));
        assert.equal(first, second, `${shotId} ${orientation}: deterministic`);

        // Isolation: the other canvas' entry never changes this canvas' render.
        assert.equal(first, digestOf(canvasRequest(shotId, orientation, single)), `${shotId} ${orientation}: other canvas leaked in`);
        const swapped: LayoutMap = { [orientation]: other };
        assert.notEqual(first, digestOf(canvasRequest(shotId, orientation, swapped)), `${shotId} ${orientation}: this canvas ignored its own entry`);
      }
      // The two canvases render from different entries.
      assert.notEqual(
        digestOf(canvasRequest(shotId, '16:9', { '16:9': entries.landscape })),
        digestOf(canvasRequest(shotId, '9:16', { '9:16': entries.portrait })),
        `${shotId}: both canvases rendered identically`,
      );
      // The 16:9 entry is actually applied on top of the legacy default layout.
      assert.notEqual(
        digestOf(canvasRequest(shotId, '16:9', fullLayout(shotId))),
        digestOf(canvasRequest(shotId, '16:9')),
        `${shotId}: the 16:9 per-canvas layout was ignored`,
      );
    }
  });

  it('routes the per-canvas subject box into the callout and lower-third QC boxes', () => {
    for (const shotId of ['aroll-smart-callout', 'speaker-lower-third'] as const) {
      for (const orientation of ORIENTATIONS) {
        const target = entryForOrientation(shotId, orientation).target!;
        const req = canvasRequest(shotId, orientation, fullLayout(shotId));
        const rendered = renderShotFrame(req);
        const subject = collectQcBoxes(rendered.scene).find((box) => box.id === 'subject');
        assert.ok(subject, `${shotId} ${orientation}: subject QC box present`);
        const viewport = canonicalViewport(orientation, 1);
        assert.ok(Math.abs(subject.rect.x - target.x * viewport.width) < 2, `${shotId} ${orientation}: x`);
        assert.ok(Math.abs(subject.rect.y - target.y * viewport.height) < 2, `${shotId} ${orientation}: y`);
        assert.ok(Math.abs(subject.rect.width - target.width * viewport.width) < 2, `${shotId} ${orientation}: width`);
        assert.ok(Math.abs(subject.rect.height - target.height * viewport.height) < 2, `${shotId} ${orientation}: height`);
      }
    }
  });
});
