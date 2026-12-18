import { readFile, readdir } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import Ajv from 'ajv';
import addFormats from 'ajv-formats';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const schemaDir = path.join(root, 'packages/contracts/schemas');
const fixtureDir = path.join(root, 'packages/contracts/fixtures');
const ajv = new Ajv({ allErrors: true, strict: false, allowUnionTypes: true });
addFormats(ajv);

const schemaForFixture = {
  'quality-audit': 'quality-audit.schema.json',
  'quality-audit-v12': 'quality-audit.schema.json',
  'quality-audit-v12-manual': 'quality-audit.schema.json',
  'quality-audit-evidence-mode-v12': 'quality-audit.schema.json',
  'quality-audit-evidence-box-v12': 'quality-audit.schema.json',
  'command-error': 'command.schema.json',
  'command-history': 'command.schema.json',
  'command-v11': 'command.schema.json',
  'command-v12': 'command.schema.json',
  'command-v12-override-confidence': 'command.schema.json',
  'command-v12-override-source': 'command.schema.json',
  'command-v12-review-proposed': 'command.schema.json',
  'command-v12-truth-patch': 'command.schema.json',
  'command-v13-webscene': 'command.schema.json',
  'rpc-request': 'rpc-mcp.schema.json',
  'rpc-response': 'rpc-mcp.schema.json',
  'rpc-catalog-v11': 'rpc-mcp.schema.json',
  'rpc-catalog-v12': 'rpc-mcp.schema.json',
  'rpc-catalog-v13': 'rpc-mcp.schema.json',
  'rpc-capabilities-v12': 'rpc-mcp.schema.json',
  'rpc-capabilities-no-reason-v12': 'rpc-mcp.schema.json',
  'rpc-run-result-v12': 'rpc-mcp.schema.json',
  'rpc-cue-suggestion-v12': 'rpc-mcp.schema.json',
  'rpc-cue-suggestion-gain-v12': 'rpc-mcp.schema.json',
  'rpc-cue-suggestion-ref-v12': 'rpc-mcp.schema.json',
  'rpc-variant-matrix-v12': 'rpc-mcp.schema.json',
  'rpc-variant-matrix-conflict-v12': 'rpc-mcp.schema.json',
  'rpc-matrix-evaluated-conflicts-v12': 'rpc-mcp.schema.json',
  'rpc-matrix-conflict-project-v12': 'rpc-mcp.schema.json',
  'rpc-matrix-conflict-empty-v12': 'rpc-mcp.schema.json',
  'rpc-matrix-dup-v12': 'rpc-mcp.schema.json',
  'rpc-matrix-empty-v12': 'rpc-mcp.schema.json',
  'rpc-request-v12': 'rpc-mcp.schema.json',
  'rpc-request-v13-webscene': 'rpc-mcp.schema.json',
  'rpc-request-unsupported-version-v13': 'rpc-mcp.schema.json',
  'rpc-webscene-result-v13': 'rpc-mcp.schema.json',
  'rpc-webscene-result-v13-missing-admission': 'rpc-mcp.schema.json',
  'rpc-request-unsupported-version-v12': 'rpc-mcp.schema.json',
  'rpc-run-result-bbox-total-v12': 'rpc-mcp.schema.json',
  'rpc-catalog': 'rpc-mcp.schema.json',
  'project-v11': 'project.schema.json',
  'project-v12': 'project.schema.json',
  'project-v12-empty': 'project.schema.json',
  'project-v12-confidence': 'project.schema.json',
  'project-v12-bbox-zero': 'project.schema.json',
  'project-v12-bbox-total': 'project.schema.json',
  'project-v12-subject-bbox-total': 'project.schema.json',
  'project-v12-subject-bbox-missing': 'project.schema.json',
  'project-v12-subject-bbox-zero': 'project.schema.json',
  'project-v12-anchor-source': 'project.schema.json',
  'project-v12-determinism-trials': 'project.schema.json',
  'project-v12-determinism-cache': 'project.schema.json',
  'project-v12-time': 'project.schema.json',
  'project-v12-review-status': 'project.schema.json',
  'project-v12-truth-patch': 'project.schema.json',
  'project-v13-webscene': 'project.schema.json',
  'project-v13-webscene-bad-path': 'project.schema.json',
  'project-v13-override-bad-value': 'project.schema.json',
  'project-v13-color-grade-webgl': 'project.schema.json',
  'project-v13-motion-blur-bad-samples': 'project.schema.json',
  project: 'project.schema.json',
  command: 'command.schema.json',
  shot: 'shot-library.schema.json'
};

const validators = new Map();
for (const file of await readdir(schemaDir)) {
  if (!file.endsWith('.json')) continue;
  const schema = JSON.parse(await readFile(path.join(schemaDir, file), 'utf8'));
  validators.set(file, ajv.compile(schema));
}
if (validators.size !== 5) {
  throw new Error(`Expected 5 compiled schemas, found ${validators.size}`);
}

function assertI64Ranges(value, location = '$') {
  if (Array.isArray(value)) {
    value.forEach((item, index) => assertI64Ranges(item, `${location}[${index}]`));
    return;
  }
  if (value && typeof value === 'object') {
    for (const [key, child] of Object.entries(value)) {
      if (key.endsWith('Micros') && typeof child === 'string') {
        const parsed = BigInt(child);
        if (parsed < -(1n << 63n) || parsed > (1n << 63n) - 1n) {
          throw new Error(`${location}.${key} is outside signed i64 range`);
        }
      }
      assertI64Ranges(child, `${location}.${key}`);
    }
  }
}

function validateNestedSchemas(value, location = '$') {
  if (Array.isArray(value)) {
    value.forEach((item, index) => validateNestedSchemas(item, `${location}[${index}]`));
    return;
  }
  if (!value || typeof value !== 'object') return;
  for (const [key, child] of Object.entries(value)) {
    if (['propsSchema', 'handoffSchema', 'inputSchema', 'outputSchema'].includes(key)) {
      if (!ajv.validateSchema(child)) {
        throw new Error(`${location}.${key} is not a valid JSON Schema: ${ajv.errorsText(ajv.errors)}`);
      }
    }
    validateNestedSchemas(child, `${location}.${key}`);
  }
}

// ---------------------------------------------------------------------------
// Typed rectangle bounds. JSON Schema draft-07 can express per-coordinate ranges
// but not `x + width <= 1` / `y + height <= 1`. These checks apply ONLY to typed
// perception/subject rectangles. Legacy `NormalizedRect` placements (clip
// transforms, semantic anchor bboxes, safe areas) and free-form motion props keep
// their original zero-size / unbounded-total semantics and are never touched.
// ---------------------------------------------------------------------------
const RECT_KEYS = 'height,width,x,y';

function checkTypedRect(rect, location) {
  if (!rect || typeof rect !== 'object' || Array.isArray(rect)) return;
  if (Object.keys(rect).sort().join(',') !== RECT_KEYS) return;
  for (const key of ['x', 'y', 'width', 'height']) {
    if (typeof rect[key] !== 'number' || !Number.isFinite(rect[key])) {
      throw new Error(`${location}.${key} must be a finite number`);
    }
  }
  if (rect.width <= 0 || rect.height <= 0) {
    throw new Error(`${location} must have a positive width and height`);
  }
  if (rect.x + rect.width > 1) {
    throw new Error(`${location}.x + width exceeds 1`);
  }
  if (rect.y + rect.height > 1) {
    throw new Error(`${location}.y + height exceeds 1`);
  }
}

function checkRunTypedRects(run, location) {
  if (!run || typeof run !== 'object') return;
  const observations = Array.isArray(run.observations) ? run.observations : [];
  observations.forEach((observation, index) => {
    if (observation && observation.bbox !== undefined) {
      checkTypedRect(observation.bbox, `${location}.observations[${index}].bbox`);
    }
  });
}

function checkProjectTypedRects(data, location) {
  if (!data || typeof data !== 'object') return;
  if (Array.isArray(data.semanticAnchors)) {
    data.semanticAnchors.forEach((anchor, index) => {
      // Only sourced anchors carry perception measurements. Legacy/manual anchors keep
      // their original NormalizedRect semantics (zero size, free-form totals).
      if (anchor && anchor.source && anchor.bbox !== undefined) {
        checkTypedRect(anchor.bbox, `${location}.semanticAnchors[${index}].bbox`);
      }
    });
  }
  if (Array.isArray(data.perceptionRuns)) {
    data.perceptionRuns.forEach((run, index) =>
      checkRunTypedRects(run, `${location}.perceptionRuns[${index}]`)
    );
  }
  if (Array.isArray(data.perceptionReviewEvents)) {
    data.perceptionReviewEvents.forEach((event, index) => {
      if (event && event.before && event.before.bbox !== undefined) {
        checkTypedRect(event.before.bbox, `${location}.perceptionReviewEvents[${index}].before.bbox`);
      }
      if (event && event.after && event.after.bbox !== undefined) {
        checkTypedRect(event.after.bbox, `${location}.perceptionReviewEvents[${index}].after.bbox`);
      }
    });
  }
}

function checkCommandTypedRects(body, location) {
  if (!body || typeof body !== 'object') return;
  if (body.type === 'perception.runs.record') {
    checkRunTypedRects(body.run, `${location}.run`);
  } else if (body.type === 'anchors.override') {
    const operations = body.patch && Array.isArray(body.patch.operations) ? body.patch.operations : [];
    operations.forEach((operation, index) => {
      if (operation && operation.path === '/bbox' && operation.value !== undefined) {
        checkTypedRect(operation.value, `${location}.patch.operations[${index}].value`);
      }
    });
  } else if (body.type === 'transaction.apply') {
    const commands = Array.isArray(body.commands) ? body.commands : [];
    commands.forEach((command, index) =>
      checkCommandTypedRects(command, `${location}.commands[${index}]`)
    );
  }
}

function checkQualityAuditTypedRects(data, location) {
  if (!data || typeof data !== 'object') return;
  const evidence = data.subjectEvidence;
  if (evidence && evidence.mode === 'manual' && evidence.box !== undefined) {
    checkTypedRect(evidence.box, `${location}.subjectEvidence.box`);
  }
}

function checkRpcTypedRects(data, location) {
  if (!data || typeof data !== 'object') return;
  // A run result nests the immutable run; a successful matrix result nests the complete
  // evaluated project. Both carry typed rectangles inside an RPC envelope, so the same
  // total-bounds rules apply there as in project persistence.
  if (data.run && typeof data.run === 'object') checkRunTypedRects(data.run, `${location}.run`);
  if (data.status === 'evaluated' && data.project) {
    checkProjectTypedRects(data.project, `${location}.project`);
  }
}

function checkTypedBoundaries(data, schemaName, location) {
  if (schemaName === 'project.schema.json') checkProjectTypedRects(data, location);
  else if (schemaName === 'command.schema.json') checkCommandTypedRects(data.body, location);
  else if (schemaName === 'quality-audit.schema.json') checkQualityAuditTypedRects(data, location);
  else if (schemaName === 'rpc-mcp.schema.json') checkRpcTypedRects(data, location);
}

let validCount = 0;
let invalidCount = 0;
const fixtureNames = new Set();
for (const file of (await readdir(fixtureDir)).sort()) {
  if (!file.endsWith('.json')) continue;
  fixtureNames.add(file);
  const [prefix, expectation] = file.replace(/\.json$/, '').split('.');
  const schemaName = schemaForFixture[prefix];
  if (!schemaName) throw new Error(`No schema mapping for fixture ${file}`);
  const validate = validators.get(schemaName);
  const data = JSON.parse(await readFile(path.join(fixtureDir, file), 'utf8'));
  const schemaValid = validate(data);
  let typedError = null;
  try {
    checkTypedBoundaries(data, schemaName, file);
  } catch (error) {
    typedError = error;
  }
  const rejected = !schemaValid || typedError !== null;
  if (expectation === 'valid' && !schemaValid) {
    throw new Error(`${file} should be valid:\n${ajv.errorsText(validate.errors, { separator: '\n' })}`);
  }
  if (expectation === 'valid' && typedError !== null) {
    throw new Error(`${file} should be valid but typed boundary check failed: ${typedError.message}`);
  }
  if (expectation === 'invalid' && !rejected) {
    throw new Error(`${file} should be invalid but passed ${schemaName}`);
  }
  if (expectation !== 'valid' && expectation !== 'invalid') {
    throw new Error(`Fixture ${file} must end with .valid.json or .invalid.json`);
  }
  assertI64Ranges(data, file);
  validateNestedSchemas(data, file);
  if (expectation === 'valid') validCount += 1;
  else invalidCount += 1;
  const note = expectation === 'invalid' && !schemaValid ? '' : typedError ? ' (typed bounds)' : '';
  console.log(`${expectation === 'valid' ? 'PASS' : 'REJECT'} ${file} -> ${schemaName}${note}`);
}

// SYNC-M3-C02 fixture minima: 22 positive / 21 negative after the v1.2 correction, or
// higher. The frozen v1.0/v1.1 fixtures must all still be present; no v1.2 correction is
// allowed to buy its count by deleting or reshaping an older fixture.
const LEGACY_FIXTURES = [
  'project.valid.json',
  'project.invalid.json',
  'project-v11.valid.json',
  'command.valid.json',
  'command.invalid.json',
  'command-v11.valid.json',
  'command-error.valid.json',
  'command-history.valid.json',
  'rpc-catalog.valid.json',
  'rpc-catalog-v11.valid.json',
  'rpc-request.valid.json',
  'rpc-response.valid.json',
  'quality-audit.valid.json',
  'shot.valid.json',
  'shot.invalid.json'
];
for (const name of LEGACY_FIXTURES) {
  if (!fixtureNames.has(name)) {
    throw new Error(`Frozen legacy fixture ${name} is missing`);
  }
}
if (validCount < 22 || invalidCount < 21) {
  throw new Error(
    `Fixture minima not met: ${validCount} valid / ${invalidCount} invalid, need >= 22 / >= 21`
  );
}
console.log(
  `PASS fixture minima (${validCount} valid >= 22, ${invalidCount} invalid >= 21) and frozen legacy fixtures present`
);

const projectValidator = validators.get('project.schema.json');
const projectData = JSON.parse(await readFile(path.join(fixtureDir, 'project.valid.json'), 'utf8'));
for (const badPath of ['/absolute/media.mp4', 'C:\\media\\clip.mp4', '..\\secret.mp4', 'media/../secret.mp4', 'media\\\\clip.mp4']) {
  const mutated = structuredClone(projectData);
  mutated.assets[0].relativePath = badPath;
  if (projectValidator(mutated)) {
    throw new Error(`Project schema accepted forbidden relativePath: ${badPath}`);
  }
}
console.log('PASS project path traversal and absolute-path negative cases');

const libraryPath = path.join(root, 'packages/shot-library/shot-library.json');
const library = JSON.parse(await readFile(libraryPath, 'utf8'));
const libraryValidator = validators.get('shot-library.schema.json');
if (!libraryValidator(library)) {
  throw new Error(`shot-library.json is invalid:\n${ajv.errorsText(libraryValidator.errors, { separator: '\n' })}`);
}
assertI64Ranges(library, 'shot-library.json');
validateNestedSchemas(library, 'shot-library.json');
const shotIds = library.shots.map((shot) => shot.shotId);
if (new Set(shotIds).size !== shotIds.length) throw new Error('shot-library.json contains duplicate shotId values');
for (const shot of library.shots) {
  const propsValidate = ajv.compile(shot.propsSchema);
  const handoffValidate = ajv.compile(shot.handoffSchema);
  if (!propsValidate(shot.defaultProps)) {
    throw new Error(`${shot.shotId} defaultProps do not validate: ${ajv.errorsText(propsValidate.errors)}`);
  }
  if (!handoffValidate(shot.defaultHandoff)) {
    throw new Error(`${shot.shotId} defaultHandoff do not validate: ${ajv.errorsText(handoffValidate.errors)}`);
  }
}
console.log(`PASS shot-library.json -> shot-library.schema.json (${shotIds.length} shots)`);

// Versioned RPC method sets. Older catalogs keep their frozen method sets; only the
// v1.2 catalog is required to expose every current enum method. The current enum is
// never used as a completeness requirement for v1.0/v1.1.
const V1_METHODS = [
  'core.health',
  'core.project.open',
  'core.project.get',
  'core.command.apply',
  'core.command.undo',
  'core.command.redo',
  'core.timeline.inspect',
  'motion.preview.frame',
  'motion.preview.window',
  'motion.shots.list',
  'motion.shots.get',
  'motion.audit.run',
  'perception.analyze.frame',
  'perception.anchors.list',
  'perception.variants.evaluate',
  'full.session.capabilities'
];
const V11_METHODS = [
  ...V1_METHODS,
  'motion.composite.compile',
  'media.probe',
  'media.proxy.prepare',
  'media.cache.ingest',
  'media.export.start',
  'media.export.status'
];
const NEW_V12_METHODS = [
  'perception.capabilities.get',
  'perception.runs.analyze',
  'perception.cues.suggest',
  'perception.variants.evaluate_matrix'
];
const V12_METHODS = [...V11_METHODS, ...NEW_V12_METHODS];
const NEW_V13_METHODS = ['motion.webscene.render'];
const V13_METHODS = [...V12_METHODS, ...NEW_V13_METHODS];

const rpcSchema = JSON.parse(await readFile(path.join(schemaDir, 'rpc-mcp.schema.json'), 'utf8'));
const allMethods = rpcSchema.definitions.RpcMethod.enum;
const v1Catalog = JSON.parse(await readFile(path.join(fixtureDir, 'rpc-catalog.valid.json'), 'utf8'));
const v11Catalog = JSON.parse(await readFile(path.join(fixtureDir, 'rpc-catalog-v11.valid.json'), 'utf8'));
const v12Catalog = JSON.parse(await readFile(path.join(fixtureDir, 'rpc-catalog-v12.valid.json'), 'utf8'));
const v13Catalog = JSON.parse(await readFile(path.join(fixtureDir, 'rpc-catalog-v13.valid.json'), 'utf8'));

const sameSet = (left, right) =>
  left.length === right.length && left.every((method) => right.includes(method));

for (const catalog of [v1Catalog, v11Catalog, v12Catalog, v13Catalog]) {
  for (const tool of catalog.tools) {
    if (!catalog.tiers[tool.tier].includes(tool.method)) {
      throw new Error(`MCP tool ${tool.name} method ${tool.method} is missing from tier ${tool.tier}`);
    }
  }
}
if (!sameSet(v1Catalog.tiers.full, V1_METHODS)) {
  throw new Error('MCP v1.0 full tier must preserve the frozen v1.0 method set');
}
if (!sameSet(v11Catalog.tiers.full, V11_METHODS)) {
  throw new Error('MCP v1.1 full tier must preserve the frozen v1.1 method set');
}
if (v11Catalog.schemaVersion !== '1.1.0') {
  throw new Error(`MCP v1.1 catalog schemaVersion must be 1.1.0, found ${v11Catalog.schemaVersion}`);
}
if (v12Catalog.schemaVersion !== '1.2.0') {
  throw new Error(`MCP v1.2 catalog schemaVersion must be 1.2.0, found ${v12Catalog.schemaVersion}`);
}
if (!sameSet(v12Catalog.tiers.full, V12_METHODS)) {
  throw new Error('MCP v1.2 full tier must preserve the frozen v1.2 method set');
}
if (v13Catalog.schemaVersion !== '1.3.0') {
  throw new Error(`MCP v1.3 catalog schemaVersion must be 1.3.0, found ${v13Catalog.schemaVersion}`);
}
if (!sameSet(allMethods, V13_METHODS)) {
  throw new Error('RpcMethod enum no longer matches the v1.3 method set');
}
if (!sameSet(v13Catalog.tiers.full, allMethods)) {
  throw new Error('MCP v1.3 full tier must expose every RPC method exactly once');
}
if (!V11_METHODS.every((method) => v12Catalog.tiers.full.includes(method))) {
  throw new Error('MCP v1.2 full tier must preserve every v1.1 method');
}
for (const [label, catalog] of [
  ['v1.0', v1Catalog],
  ['v1.1', v11Catalog]
]) {
  // Every tier of an older catalog is checked, not only the full tier: a newer method
  // leaked into core/motion is just as wrong as one leaked into full.
  for (const [tierName, methods] of Object.entries(catalog.tiers)) {
    for (const method of NEW_V12_METHODS) {
      if (methods.includes(method)) {
        throw new Error(`MCP ${label} ${tierName} tier must not advertise v1.2 method ${method}`);
      }
    }
  }
}
for (const [label, catalog] of [
  ['v1.0', v1Catalog],
  ['v1.1', v11Catalog],
  ['v1.2', v12Catalog]
]) {
  for (const [tierName, methods] of Object.entries(catalog.tiers)) {
    for (const method of NEW_V13_METHODS) {
      if (methods.includes(method)) {
        throw new Error(`MCP ${label} ${tierName} tier must not advertise v1.3 method ${method}`);
      }
    }
  }
}
for (const method of NEW_V12_METHODS) {
  if (!v12Catalog.tiers.full.includes(method)) {
    throw new Error(`MCP v1.2 full tier must advertise ${method}`);
  }
}
console.log('PASS MCP v1.0/v1.1 frozen sets, every old tier free of v1.2 methods, v1.2 full-method coverage');

const audit = JSON.parse(await readFile(path.join(fixtureDir, 'quality-audit.valid.json'), 'utf8'));
for (const window of audit.motionWindows) {
  if (window.endFrame < window.startFrame || BigInt(window.endTimeMicros) < BigInt(window.startTimeMicros)) {
    throw new Error(`Quality audit motion window has inverted bounds: ${window.windowId}`);
  }
}
console.log('PASS quality audit motion-window bounds');

console.log(`Contract validation complete: ${validCount} valid fixtures, ${invalidCount} invalid fixtures rejected, ${validators.size} schemas compiled.`);
