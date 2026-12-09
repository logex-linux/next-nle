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
  'command-error': 'command.schema.json',
  'command-history': 'command.schema.json',
  'command-v11': 'command.schema.json',
  'rpc-request': 'rpc-mcp.schema.json',
  'rpc-response': 'rpc-mcp.schema.json',
  'rpc-catalog-v11': 'rpc-mcp.schema.json',
  'rpc-catalog': 'rpc-mcp.schema.json',
  'project-v11': 'project.schema.json',
  project: 'project.schema.json',
  command: 'command.schema.json',
  shot: 'shot-library.schema.json',
};

const validators = new Map();
for (const file of await readdir(schemaDir)) {
  if (!file.endsWith('.json')) continue;
  const schema = JSON.parse(await readFile(path.join(schemaDir, file), 'utf8'));
  validators.set(file, ajv.compile(schema));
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

let validCount = 0;
let invalidCount = 0;
for (const file of (await readdir(fixtureDir)).sort()) {
  if (!file.endsWith('.json')) continue;
  const [prefix, expectation] = file.replace(/\.json$/, '').split('.');
  const schemaName = schemaForFixture[prefix];
  if (!schemaName) throw new Error(`No schema mapping for fixture ${file}`);
  const validate = validators.get(schemaName);
  const data = JSON.parse(await readFile(path.join(fixtureDir, file), 'utf8'));
  const valid = validate(data);
  if (expectation === 'valid' && !valid) {
    throw new Error(`${file} should be valid:\n${ajv.errorsText(validate.errors, { separator: '\n' })}`);
  }
  if (expectation === 'invalid' && valid) {
    throw new Error(`${file} should be invalid but passed ${schemaName}`);
  }
  if (expectation !== 'valid' && expectation !== 'invalid') {
    throw new Error(`Fixture ${file} must end with .valid.json or .invalid.json`);
  }
  assertI64Ranges(data, file);
  validateNestedSchemas(data, file);
  if (expectation === 'valid') validCount += 1;
  else invalidCount += 1;
  console.log(`${expectation === 'valid' ? 'PASS' : 'REJECT'} ${file} -> ${schemaName}`);
}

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

const rpcSchema = JSON.parse(await readFile(path.join(schemaDir, 'rpc-mcp.schema.json'), 'utf8'));
const allMethods = rpcSchema.definitions.RpcMethod.enum;
const v1Catalog = JSON.parse(await readFile(path.join(fixtureDir, 'rpc-catalog.valid.json'), 'utf8'));
const v11Catalog = JSON.parse(await readFile(path.join(fixtureDir, 'rpc-catalog-v11.valid.json'), 'utf8'));
const v1Methods = v1Catalog.tiers.full;
for (const catalog of [v1Catalog, v11Catalog]) {
  for (const tool of catalog.tools) {
    if (!catalog.tiers[tool.tier].includes(tool.method)) {
      throw new Error(`MCP tool ${tool.name} method ${tool.method} is missing from tier ${tool.tier}`);
    }
  }
}
if (v1Catalog.tiers.full.length !== v1Methods.length || !v1Methods.every((method) => v1Catalog.tiers.full.includes(method))) {
  throw new Error('MCP v1.0 full tier must preserve the complete v1 method set');
}
if (v11Catalog.tiers.full.length !== allMethods.length || !allMethods.every((method) => v11Catalog.tiers.full.includes(method))) {
  throw new Error('MCP v1.1 full tier must expose every RPC method exactly once');
}
console.log('PASS MCP v1.0 compatibility and v1.1 full-method coverage');

const audit = JSON.parse(await readFile(path.join(fixtureDir, 'quality-audit.valid.json'), 'utf8'));
for (const window of audit.motionWindows) {
  if (window.endFrame < window.startFrame || BigInt(window.endTimeMicros) < BigInt(window.startTimeMicros)) {
    throw new Error(`Quality audit motion window has inverted bounds: ${window.windowId}`);
  }
}
console.log('PASS quality audit motion-window bounds');

console.log(`Contract validation complete: ${validCount} valid fixtures, ${invalidCount} invalid fixtures rejected, 5 schemas compiled.`);
