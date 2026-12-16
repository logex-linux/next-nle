import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, it } from 'node:test';
import Ajv from 'ajv';
import addFormats from 'ajv-formats';
import { assertNormalizedRect, isNormalizedRect, isPerceptionRect } from '../src/index';

const here = path.dirname(fileURLToPath(import.meta.url));
const fixturesDir = path.resolve(here, '../fixtures');
const schemasDir = path.resolve(here, '../schemas');

const ajv = new Ajv({ allErrors: true, strict: false, allowUnionTypes: true });
addFormats(ajv);

const schemaFiles = [
  'project.schema.json',
  'command.schema.json',
  'rpc-mcp.schema.json',
  'shot-library.schema.json',
  'quality-audit.schema.json'
] as const;

const validators = new Map<string, ReturnType<typeof ajv.compile>>();
for (const file of schemaFiles) {
  const schema = JSON.parse(readFileSync(path.join(schemasDir, file), 'utf8'));
  validators.set(file, ajv.compile(schema));
}

const readFixture = (name: string): unknown =>
  JSON.parse(readFileSync(path.join(fixturesDir, name), 'utf8'));

const validates = (schema: string, value: unknown): boolean => {
  const validate = validators.get(schema);
  assert.ok(validate, `missing validator for ${schema}`);
  return validate(value) === true;
};

const fixtureNames = new Set(readdirSync(fixturesDir).filter((name) => name.endsWith('.json')));

const NEW_V12_METHODS = [
  'perception.capabilities.get',
  'perception.runs.analyze',
  'perception.cues.suggest',
  'perception.variants.evaluate_matrix'
] as const;

const LEGACY_PERCEPTION_METHODS = [
  'perception.analyze.frame',
  'perception.anchors.list',
  'perception.variants.evaluate'
] as const;

const rpcMethodEnum = (
  JSON.parse(readFileSync(path.join(schemasDir, 'rpc-mcp.schema.json'), 'utf8')) as {
    definitions: { RpcMethod: { enum: string[] } };
  }
).definitions.RpcMethod.enum;

// Mirrors the validator's typed-rectangle walk so the boundary that draft-07 cannot
// express is exercised directly from the shared runtime checker.
const RECT_KEYS = 'height,width,x,y';

function isPlainRect(value: unknown): value is Record<string, number> {
  return (
    typeof value === 'object' &&
    value !== null &&
    !Array.isArray(value) &&
    Object.keys(value).sort().join(',') === RECT_KEYS
  );
}

function collectTypedRects(data: unknown, schemaName: string): Record<string, number>[] {
  const rects: Record<string, number>[] = [];
  const push = (rect: unknown) => {
    if (isPlainRect(rect)) rects.push(rect);
  };
  const run = (candidate: unknown) => {
    if (!candidate || typeof candidate !== 'object') return;
    const observations = (candidate as { observations?: unknown }).observations;
    if (Array.isArray(observations)) {
      for (const observation of observations) {
        push((observation as { bbox?: unknown })?.bbox);
      }
    }
  };
  const command = (candidate: unknown) => {
    if (!candidate || typeof candidate !== 'object') return;
    const body = candidate as { type?: string; run?: unknown; patch?: unknown; commands?: unknown };
    if (body.type === 'perception.runs.record') run(body.run);
    else if (body.type === 'anchors.override') {
      const operations = (body.patch as { operations?: unknown })?.operations;
      if (Array.isArray(operations)) {
        for (const operation of operations) {
          const op = operation as { path?: string; value?: unknown };
          if (op.path === '/bbox') push(op.value);
        }
      }
    } else if (body.type === 'transaction.apply' && Array.isArray(body.commands)) {
      for (const child of body.commands) command(child);
    }
  };

  const projectRects = (candidate: unknown) => {
    if (!candidate || typeof candidate !== 'object') return;
    const project = candidate as {
      semanticAnchors?: unknown;
      perceptionRuns?: unknown;
      perceptionReviewEvents?: unknown;
    };
    // Only sourced anchors carry perception measurements; legacy/manual anchors keep the
    // original NormalizedRect semantics.
    if (Array.isArray(project.semanticAnchors)) {
      for (const anchor of project.semanticAnchors) {
        const values = anchor as { source?: unknown; bbox?: unknown };
        if (values.source && values.bbox !== undefined) push(values.bbox);
      }
    }
    if (Array.isArray(project.perceptionRuns)) for (const candidate of project.perceptionRuns) run(candidate);
    if (Array.isArray(project.perceptionReviewEvents)) {
      for (const event of project.perceptionReviewEvents) {
        const values = event as { before?: { bbox?: unknown }; after?: { bbox?: unknown } };
        push(values.before?.bbox);
        push(values.after?.bbox);
      }
    }
  };

  if (schemaName === 'project.schema.json' && data && typeof data === 'object') {
    projectRects(data);
  } else if (schemaName === 'command.schema.json' && data && typeof data === 'object') {
    command((data as { body?: unknown }).body);
  } else if (schemaName === 'quality-audit.schema.json' && data && typeof data === 'object') {
    const evidence = (data as { subjectEvidence?: { mode?: string; box?: unknown } }).subjectEvidence;
    if (evidence?.mode === 'manual') push(evidence.box);
  } else if (schemaName === 'rpc-mcp.schema.json' && data && typeof data === 'object') {
    const payload = data as { run?: unknown; status?: string; project?: unknown };
    if (payload.run !== undefined) run(payload.run);
    if (payload.status === 'evaluated') projectRects(payload.project);
  }
  return rects;
}

const allTypedRectsWithinBounds = (data: unknown, schemaName: string): boolean =>
  collectTypedRects(data, schemaName).every((rect) =>
    isNormalizedRect(rect, { requirePositiveSize: true })
  );

describe('v1.2 contract fixtures', () => {
  it('keeps the frozen v1.0 and v1.1 fixtures present with their original versions', () => {
    const project = readFixture('project.valid.json') as { schemaVersion: string };
    const projectV11 = readFixture('project-v11.valid.json') as { schemaVersion: string };
    const commandV11 = readFixture('command-v11.valid.json') as { body: { type: string } };
    const catalog = readFixture('rpc-catalog.valid.json') as { schemaVersion: string; tiers: { full: string[] } };
    const catalogV11 = readFixture('rpc-catalog-v11.valid.json') as { schemaVersion: string; tiers: { full: string[] } };
    const audit = readFixture('quality-audit.valid.json') as { schemaVersion: string };

    assert.equal(project.schemaVersion, '1.0.0');
    assert.equal(projectV11.schemaVersion, '1.1.0');
    assert.equal(commandV11.body.type, 'transaction.apply');
    assert.equal(catalog.schemaVersion, '1.0.0');
    assert.equal(catalog.tiers.full.length, 16);
    assert.equal(catalogV11.schemaVersion, '1.1.0');
    assert.equal(catalogV11.tiers.full.length, 22);
    assert.equal(audit.schemaVersion, '1.0.0');

    for (const name of [
      'project-v12.valid.json',
      'project-v12-empty.valid.json',
      'command-v12.valid.json',
      'rpc-catalog-v12.valid.json',
      'rpc-capabilities-v12.valid.json',
      'rpc-run-result-v12.valid.json',
      'rpc-cue-suggestion-v12.valid.json',
      'rpc-request-v12.valid.json',
      'rpc-variant-matrix-v12.valid.json',
      'rpc-variant-matrix-conflict-v12.valid.json',
      'quality-audit-v12.valid.json',
      'quality-audit-v12-manual.valid.json'
    ]) {
      assert.ok(fixtureNames.has(name), `missing v1.2 fixture ${name}`);
    }

    // The v1.2 correction adds fixtures; it never removes a v1.0/v1.1 file.
    for (const name of [
      'project.valid.json',
      'project.invalid.json',
      'project-v11.valid.json',
      'command.valid.json',
      'command.invalid.json',
      'command-v11.valid.json',
      'rpc-catalog.valid.json',
      'rpc-catalog-v11.valid.json',
      'rpc-request.valid.json',
      'rpc-response.valid.json',
      'quality-audit.valid.json',
      'shot.valid.json',
      'shot.invalid.json'
    ]) {
      assert.ok(fixtureNames.has(name), `missing frozen legacy fixture ${name}`);
    }
  });

  it('validates the empty v1.2 upgrade without optional perception collections', () => {
    const empty = readFixture('project-v12-empty.valid.json') as Record<string, unknown>;
    assert.equal(validates('project.schema.json', empty), true);
    assert.equal('perceptionRuns' in empty, false);
    assert.equal('perceptionReviewEvents' in empty, false);
  });

  it('validates the v1.2 typed RPC payloads through real Ajv schemas', () => {
    for (const name of [
      'rpc-capabilities-v12.valid.json',
      'rpc-run-result-v12.valid.json',
      'rpc-cue-suggestion-v12.valid.json',
      'rpc-variant-matrix-v12.valid.json',
      'rpc-variant-matrix-conflict-v12.valid.json',
      'rpc-request-v12.valid.json'
    ]) {
      const payload = readFixture(name);
      assert.equal(validates('rpc-mcp.schema.json', payload), true, `${name} should validate`);
    }

    // Prove the schema is actually constraining the payload, not just accepting objects.
    const runResult = structuredClone(readFixture('rpc-run-result-v12.valid.json')) as Record<string, unknown>;
    delete runResult.runHandle;
    assert.equal(validates('rpc-mcp.schema.json', runResult), false);

    const capability = structuredClone(readFixture('rpc-capabilities-v12.valid.json')) as {
      capabilities: Record<string, unknown>[];
    };
    capability.capabilities[1].available = false;
    delete capability.capabilities[1].reason;
    assert.equal(validates('rpc-mcp.schema.json', capability), false);
  });

  it('splits the variant matrix result into a success arm and a conflict arm', () => {
    const evaluated = readFixture('rpc-variant-matrix-v12.valid.json') as {
      status: string;
      conflicts: unknown[];
      project: unknown;
      evaluationHash: string;
    };
    const project = readFixture('project-v12.valid.json');

    assert.equal(evaluated.status, 'evaluated');
    assert.deepEqual(evaluated.conflicts, []);
    // The success arm carries the complete schema-valid project, not a stub.
    assert.deepEqual(evaluated.project, project);
    assert.match(evaluated.evaluationHash, /^sha256:[0-9a-f]{64}$/);

    const conflict = readFixture('rpc-variant-matrix-conflict-v12.valid.json') as {
      status: string;
      conflicts: { reason: string; from?: string }[];
    };
    assert.equal(conflict.status, 'conflict');
    assert.ok(conflict.conflicts.length >= 1);
    assert.equal('project' in conflict, false);
    assert.equal('evaluationHash' in conflict, false);
    // Typed conflict data, not a free-form message.
    assert.deepEqual(
      conflict.conflicts.map((entry) => entry.reason),
      ['value_mismatch', 'array_index_drift']
    );
    assert.equal(conflict.conflicts[1].from, '/tracks/1/clips/0');

    // Each negative fixture is rejected by the arm's own restraint.
    for (const name of [
      'rpc-matrix-evaluated-conflicts-v12.invalid.json',
      'rpc-matrix-conflict-project-v12.invalid.json',
      'rpc-matrix-conflict-empty-v12.invalid.json',
      'rpc-matrix-dup-v12.invalid.json',
      'rpc-matrix-empty-v12.invalid.json'
    ]) {
      assert.equal(validates('rpc-mcp.schema.json', readFixture(name)), false, `${name} must be rejected`);
    }

    // Flipping only the discriminator cannot smuggle a project or a claimed hash into the
    // conflict arm, nor conflicts into the success arm.
    const relabelled = structuredClone(evaluated) as Record<string, unknown>;
    relabelled.status = 'conflict';
    assert.equal(validates('rpc-mcp.schema.json', relabelled), false);
  });

  it('binds exactly four new methods to the v1.2 catalog without rewriting older catalogs', () => {
    const catalogV11 = readFixture('rpc-catalog-v11.valid.json') as { tiers: { full: string[] } };
    const catalogV10 = readFixture('rpc-catalog.valid.json') as { tiers: Record<string, string[]> };
    const catalogV11All = readFixture('rpc-catalog-v11.valid.json') as { tiers: Record<string, string[]> };
    const catalogV12 = readFixture('rpc-catalog-v12.valid.json') as {
      schemaVersion: string;
      tiers: { full: string[] };
    };

    assert.equal(catalogV12.schemaVersion, '1.2.0');
    assert.equal(rpcMethodEnum.length, 27);
    assert.equal(catalogV12.tiers.full.length, 26);
    assert.equal(catalogV12.tiers.full.includes('motion.webscene.render'), false);
    const catalogV13 = readFixture('rpc-catalog-v13.valid.json') as {
      schemaVersion: string;
      tiers: { full: string[] };
    };
    assert.equal(catalogV13.schemaVersion, '1.3.0');
    assert.equal(catalogV13.tiers.full.length, rpcMethodEnum.length);
    assert.ok(catalogV13.tiers.full.includes('motion.webscene.render'));
    for (const method of rpcMethodEnum) {
      assert.ok(catalogV13.tiers.full.includes(method), `v1.3 full tier missing ${method}`);
    }
    for (const method of catalogV12.tiers.full) {
      assert.ok(catalogV13.tiers.full.includes(method), `v1.3 catalog dropped legacy method ${method}`);
    }
    for (const method of NEW_V12_METHODS) {
      assert.ok(rpcMethodEnum.includes(method), `enum missing ${method}`);
      assert.equal(catalogV11.tiers.full.includes(method), false, `v1.1 catalog must not advertise ${method}`);
      // Every tier of an older catalog is free of the new methods, not only `full`.
      for (const [label, catalog] of [
        ['v1.0', catalogV10],
        ['v1.1', catalogV11All]
      ] as const) {
        for (const [tierName, methods] of Object.entries(catalog.tiers)) {
          assert.equal(
            methods.includes(method),
            false,
            `${label} ${tierName} tier must not advertise ${method}`
          );
        }
      }
    }
    for (const method of LEGACY_PERCEPTION_METHODS) {
      assert.ok(rpcMethodEnum.includes(method), `enum lost legacy method ${method}`);
      assert.ok(catalogV11.tiers.full.includes(method), `v1.1 catalog lost ${method}`);
    }
  });

  it('rejects typed rectangle total-bounds overflow that JSON Schema draft-07 cannot express', () => {
    const runResult = structuredClone(readFixture('rpc-run-result-v12.valid.json')) as {
      run: { observations: { bbox?: Record<string, number> }[] };
    };
    const observation = runResult.run.observations[0];
    assert.ok(observation.bbox);
    observation.bbox = { x: 0.7, y: 0.2, width: 0.5, height: 0.4 };

    // The schema cannot express x + width <= 1, so it still accepts the payload...
    assert.equal(validates('rpc-mcp.schema.json', runResult), true);
    // ...and the shared runtime checker is what enforces the total bounds.
    assert.equal(isNormalizedRect(observation.bbox, { requirePositiveSize: true }), false);
    assert.throws(
      () => assertNormalizedRect(observation.bbox, { requirePositiveSize: true }),
      (error: unknown) =>
        error instanceof Error && error.message.includes('x + width exceeds 1')
    );

    // Legacy NormalizedRect placements keep their zero-size / unbounded-total semantics:
    // the project schema still accepts a legacy clip transform whose total exceeds 1.
    const legacy = structuredClone(readFixture('project.valid.json')) as {
      tracks: { clips: { transform?: Record<string, number> }[] }[];
    };
    legacy.tracks[0].clips[0].transform = { x: 0.9, y: 0.1, width: 0.9, height: 0.1 };
    assert.equal(validates('project.schema.json', legacy), true);
  });

  it('flags the typed bbox and subject-box negative fixtures that the schema alone accepts', () => {
    const bboxFixture = readFixture('project-v12-bbox-total.invalid.json');
    assert.equal(validates('project.schema.json', bboxFixture), true);
    assert.equal(allTypedRectsWithinBounds(bboxFixture, 'project.schema.json'), false);

    const subjectFixture = readFixture('quality-audit-evidence-box-v12.invalid.json');
    assert.equal(validates('quality-audit.schema.json', subjectFixture), true);
    assert.equal(allTypedRectsWithinBounds(subjectFixture, 'quality-audit.schema.json'), false);

    // The same total-bounds boundary is covered by fixtures inside an RPC envelope, so the
    // repository gate catches it without relying on this test's in-memory mutation.
    const runOverflow = readFixture('rpc-run-result-bbox-total-v12.invalid.json');
    assert.equal(validates('rpc-mcp.schema.json', runOverflow), true);
    assert.equal(collectTypedRects(runOverflow, 'rpc-mcp.schema.json').length, 1);
    assert.equal(allTypedRectsWithinBounds(runOverflow, 'rpc-mcp.schema.json'), false);
  });

  it('requires a positive bounded bbox on sourced subject anchors only', () => {
    const project = readFixture('project-v12.valid.json') as {
      semanticAnchors: { bbox?: Record<string, number>; source?: unknown; review?: unknown }[];
    };

    // A missing or zero-size measurement bbox is already expressible in draft-07...
    for (const name of [
      'project-v12-subject-bbox-missing.invalid.json',
      'project-v12-subject-bbox-zero.invalid.json'
    ]) {
      assert.equal(validates('project.schema.json', readFixture(name)), false, `${name} must be rejected`);
    }

    // ...while the total-bounds rule is only expressible in the runtime checker. The
    // schema must accept it, otherwise the fixture would be green for the wrong reason.
    const overflow = readFixture('project-v12-subject-bbox-total.invalid.json') as {
      semanticAnchors: { bbox?: Record<string, number> }[];
    };
    assert.equal(validates('project.schema.json', overflow), true);
    assert.deepEqual(overflow.semanticAnchors[1].bbox, { x: 0.7, y: 0.2, width: 0.5, height: 0.4 });
    const rects = collectTypedRects(overflow, 'project.schema.json');
    assert.equal(rects.length, 4, 'anchor + observation + review before/after');
    assert.equal(allTypedRectsWithinBounds(overflow, 'project.schema.json'), false);
    assert.equal(isPerceptionRect(overflow.semanticAnchors[1].bbox), false);
    assert.equal(isPerceptionRect({ x: 0.1, y: 0.2, width: 0.3, height: 0.4 }), true);
    assert.equal(isPerceptionRect({ x: 0.1, y: 0.2, width: 0, height: 0.4 }), false);
    assert.equal(isPerceptionRect(undefined), false);

    // Legacy/manual anchors keep their original NormalizedRect semantics, including a
    // zero-size bbox: the v1.2 correction does not revoke existing documents.
    const legacyAnchor = structuredClone(project) as unknown as {
      semanticAnchors: { bbox?: Record<string, number>; source?: unknown; review?: unknown }[];
    };
    delete legacyAnchor.semanticAnchors[1].source;
    delete legacyAnchor.semanticAnchors[1].review;
    legacyAnchor.semanticAnchors[1].bbox = { x: 0.1, y: 0.2, width: 0, height: 0 };
    assert.equal(validates('project.schema.json', legacyAnchor), true);
    assert.equal(allTypedRectsWithinBounds(legacyAnchor, 'project.schema.json'), true);
  });

  it('enforces v1.2 source/review, provenance and deterministic evidence conditions', () => {
    const valid = readFixture('project-v12.valid.json');
    assert.equal(validates('project.schema.json', valid), true);

    const sourceWithoutReview = structuredClone(valid) as {
      semanticAnchors: { review?: unknown }[];
    };
    delete sourceWithoutReview.semanticAnchors[1].review;
    assert.equal(validates('project.schema.json', sourceWithoutReview), false);

    const runWithoutProvenance = structuredClone(valid) as {
      perceptionRuns: { provenance?: unknown }[];
    };
    delete runWithoutProvenance.perceptionRuns[0].provenance;
    assert.equal(validates('project.schema.json', runWithoutProvenance), false);

    const tooFewTrials = structuredClone(valid) as {
      perceptionRuns: { determinism: { trials: unknown[] } }[];
    };
    tooFewTrials.perceptionRuns[0].determinism.trials = tooFewTrials.perceptionRuns[0].determinism.trials.slice(0, 2);
    assert.equal(validates('project.schema.json', tooFewTrials), false);

    const unmatchedCache = structuredClone(valid) as {
      perceptionRuns: { determinism: { cacheHit: { matched: boolean } } }[];
    };
    unmatchedCache.perceptionRuns[0].determinism.cacheHit.matched = false;
    assert.equal(validates('project.schema.json', unmatchedCache), false);

    const badStatus = structuredClone(valid) as { perceptionReviewEvents: { status: string }[] };
    badStatus.perceptionReviewEvents[0].status = 'accepted';
    assert.equal(validates('project.schema.json', badStatus), false);
  });

  it('rejects out-of-range confidence and non-canonical time in v1.2 project data', () => {
    const valid = readFixture('project-v12.valid.json');

    const badConfidence = structuredClone(valid) as {
      perceptionRuns: { observations: { confidence: number }[] }[];
    };
    badConfidence.perceptionRuns[0].observations[0].confidence = 1.5;
    assert.equal(validates('project.schema.json', badConfidence), false);

    const badTime = structuredClone(valid) as { perceptionRuns: { analysisMicros: string }[] };
    badTime.perceptionRuns[0].analysisMicros = '01';
    assert.equal(validates('project.schema.json', badTime), false);

    // Canonical microseconds reject negative zero in every language boundary; `-0` is a
    // second spelling of zero and would break hash stability.
    const negativeZero = structuredClone(valid) as { perceptionRuns: { analysisMicros: string }[] };
    negativeZero.perceptionRuns[0].analysisMicros = '-0';
    assert.equal(validates('project.schema.json', negativeZero), false);

    const negativeZeroWindow = structuredClone(valid) as {
      perceptionReviewEvents: { before: { startMicros: string } }[];
    };
    negativeZeroWindow.perceptionReviewEvents[0].before.startMicros = '-0';
    assert.equal(validates('project.schema.json', negativeZeroWindow), false);
  });

  it('rejects raw-truth override attempts on sourced anchors', () => {
    const valid = readFixture('command-v12.valid.json') as {
      body: { commands: { type: string; patch?: { operations: unknown[] } }[] };
    };
    assert.equal(validates('command.schema.json', valid), true);

    const overrideIndex = valid.body.commands.findIndex((body) => body.type === 'anchors.override');
    assert.ok(overrideIndex >= 0);

    for (const path of ['/confidence', '/source']) {
      const mutated = structuredClone(valid);
      mutated.body.commands[overrideIndex].patch = {
        operations: [{ op: 'replace', path, value: 0.5 }]
      };
      assert.equal(validates('command.schema.json', mutated), false, `override ${path} must be rejected`);
    }
  });

  it('denies JSON Patch paths into immutable perception truth by explicit prefix', () => {
    // SYNC-M3-C02 forbids every JSON Patch `path`/`from` under /perceptionRuns and
    // /perceptionReviewEvents, in generic project.patch and in variant overrides alike.
    // The rule is a prefix denial, so the document root, unrelated paths and near-miss
    // names that merely share the prefix text stay accepted.
    const envelope = (operation: Record<string, unknown>) => ({
      commandId: '99999999-9999-4999-8999-999999999999',
      expectedRevision: 4,
      body: { type: 'project.patch', patch: { operations: [operation] } }
    });

    // The two committed counterexamples are rejected by the schemas themselves.
    assert.equal(validates('command.schema.json', readFixture('command-v12-truth-patch.invalid.json')), false);
    assert.equal(validates('project.schema.json', readFixture('project-v12-truth-patch.invalid.json')), false);

    // Every protected collection, its subpaths, and both `path` and `from`.
    for (const path of [
      '/perceptionRuns',
      '/perceptionRuns/0',
      '/perceptionRuns/0/observations/1/bbox',
      '/perceptionReviewEvents',
      '/perceptionReviewEvents/0/status'
    ]) {
      assert.equal(
        validates('command.schema.json', envelope({ op: 'replace', path, value: [] })),
        false,
        `${path} must be rejected as a patch path`
      );
      assert.equal(
        validates('command.schema.json', envelope({ op: 'move', path: '/tracks/0/clips/0/name', from: path })),
        false,
        `${path} must be rejected as a patch from`
      );
    }

    const project = readFixture('project-v12.valid.json') as {
      variants: { overrides: Record<string, unknown>[] }[];
    };
    const withOverride = (operation: Record<string, unknown>) => {
      const mutated = structuredClone(project);
      mutated.variants[1].overrides = [operation];
      return mutated;
    };
    assert.equal(validates('project.schema.json', withOverride({ op: 'remove', path: '/perceptionRuns/0' })), false);
    assert.equal(
      validates('project.schema.json', withOverride({ op: 'remove', path: '/perceptionReviewEvents/0/status' })),
      false
    );
    assert.equal(
      validates(
        'project.schema.json',
        withOverride({ op: 'move', path: '/tracks/0/clips/0/name', from: '/perceptionRuns/0' })
      ),
      false
    );

    // Root replacement and unrelated generic patches keep working; the rule is not a
    // blanket ban on project.patch.
    for (const path of ['', '/canvases/0/safeArea/bottom', '/perceptionRunsX', '/perceptionReviewEventsArchive/0']) {
      assert.equal(
        validates('command.schema.json', envelope({ op: 'replace', path, value: [] })),
        true,
        `${path} must stay a legal patch path`
      );
      assert.equal(validates('project.schema.json', withOverride({ op: 'replace', path, value: [] })), true);
    }
  });

  it('treats request version versus method selection as a bridge runtime rule, not a schema rule', () => {
    // The four new methods are strongly typed, so every request below carries legal params.
    const analyzeParams = {
      expectedRevision: 4,
      analysisMicros: '1000000',
      selection: { kind: 'base' as const }
    };
    const request = (method: string, params: Record<string, unknown>, contractVersion?: string) => ({
      jsonrpc: '2.0',
      id: 1,
      method,
      params,
      ...(contractVersion === undefined ? {} : { contractVersion })
    });

    // The schema accepts any enum method with any supported version; it cannot express
    // the per-version method binding. The bridge must reject new methods under <1.2.
    assert.equal(validates('rpc-mcp.schema.json', request('perception.runs.analyze', analyzeParams, '1.1.0')), true);
    assert.equal(validates('rpc-mcp.schema.json', request('perception.runs.analyze', analyzeParams)), true);
    assert.equal(validates('rpc-mcp.schema.json', request('perception.capabilities.get', {}, '1.0.0')), true);

    // Strong v1.2 params validation stays in the schema: the version rule is the only
    // thing deferred to the bridge runtime.
    for (const badParams of [
      { analysisMicros: '1000000', selection: { kind: 'base' } },
      { expectedRevision: 4, analysisMicros: '1000000', selection: { kind: 'matrix', variantIds: [] } },
      { expectedRevision: 4, analysisMicros: '-0', selection: { kind: 'base' } },
      { expectedRevision: 4, analysisMicros: '1000000', selection: { kind: 'base' }, extra: true }
    ]) {
      assert.equal(
        validates('rpc-mcp.schema.json', request('perception.runs.analyze', badParams, '1.2.0')),
        false,
        `params ${JSON.stringify(badParams)} must be rejected`
      );
    }

    // Documented runtime-only contract: the enum is exactly the 22 legacy methods plus
    // the four v1.2 methods, so only the four require an explicit 1.2.0 binding.
    assert.equal(rpcMethodEnum.length, 22 + NEW_V12_METHODS.length + 1);
    for (const method of LEGACY_PERCEPTION_METHODS) {
      assert.equal((NEW_V12_METHODS as readonly string[]).includes(method), false, `${method} must keep legacy semantics`);
      assert.equal(validates('rpc-mcp.schema.json', request(method, {})), true);
      assert.equal(validates('rpc-mcp.schema.json', request(method, {}, '1.1.0')), true);
    }

    // The enum still gates genuinely unknown methods.
    assert.equal(validates('rpc-mcp.schema.json', request('perception.does_not_exist', {}, '1.2.0')), false);
  });

  it('carries the negotiated contract version on a v1.2 request and rejects unsupported versions', () => {
    const request = readFixture('rpc-request-v12.valid.json') as {
      contractVersion: string;
      method: string;
      params: { expectedRevision: number; analysisMicros: string; selection: { kind: string } };
    };
    assert.equal(validates('rpc-mcp.schema.json', request), true);
    assert.equal(request.contractVersion, '1.2.0');
    assert.equal(request.method, 'perception.runs.analyze');
    assert.equal(request.params.expectedRevision, 4);
    assert.equal(request.params.analysisMicros, '1000000');
    assert.equal(request.params.selection.kind, 'matrix');

    // An unsupported version never negotiates forward to a newer catalog.
    const unsupported = readFixture('rpc-request-unsupported-version-v12.invalid.json');
    assert.equal(validates('rpc-mcp.schema.json', unsupported), false);

    // Dropping the version leaves the legacy surface; it is not a schema rejection.
    const legacySurface = structuredClone(request) as Record<string, unknown>;
    delete legacySurface.contractVersion;
    assert.equal(validates('rpc-mcp.schema.json', legacySurface), true);
  });

  it('denies protected perception-truth pointers in nested RPC project variant overrides', () => {
    const evaluated = structuredClone(readFixture('rpc-variant-matrix-v12.valid.json')) as {
      project: { variants: { overrides: unknown[] }[] };
    };
    assert.equal(validates('rpc-mcp.schema.json', evaluated), true);
    for (const path of ['/perceptionRuns', '/perceptionRuns/0', '/perceptionReviewEvents', '/perceptionReviewEvents/0']) {
      const forged = structuredClone(evaluated);
      forged.project.variants[0]!.overrides = [{ op: 'replace', path, value: [] }];
      assert.equal(validates('rpc-mcp.schema.json', forged), false, `${path} must be denied in a nested RPC project`);
    }
    const allowed = structuredClone(evaluated);
    allowed.project.variants[0]!.overrides = [{ op: 'replace', path: '/name', value: 'ok' }];
    assert.equal(validates('rpc-mcp.schema.json', allowed), true);
  });
});
