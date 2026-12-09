/**
 * Minimal, dependency-free JSON Schema (draft-07 subset) validator used at the
 * render trust boundary: props and handoff must validate before rendering.
 * Supported keywords: type, enum, const, properties, required,
 * additionalProperties, items, minItems, maxItems, uniqueItems, minLength,
 * maxLength, pattern, minimum, maximum, exclusiveMinimum, exclusiveMaximum,
 * multipleOf, anyOf, oneOf, default (for applyDefaults).
 * Unsupported keywords are ignored, matching Ajv `strict: false`.
 */

export interface SchemaNode {
  type?: string | string[];
  enum?: unknown[];
  const?: unknown;
  properties?: Record<string, SchemaNode>;
  required?: string[];
  additionalProperties?: boolean | SchemaNode;
  items?: SchemaNode;
  minItems?: number;
  maxItems?: number;
  uniqueItems?: boolean;
  minLength?: number;
  maxLength?: number;
  pattern?: string;
  minimum?: number;
  maximum?: number;
  exclusiveMinimum?: number;
  exclusiveMaximum?: number;
  multipleOf?: number;
  anyOf?: SchemaNode[];
  oneOf?: SchemaNode[];
  default?: unknown;
  title?: string;
  description?: string;
  [keyword: string]: unknown;
}

export interface SchemaError {
  path: string;
  message: string;
}

function typeOf(value: unknown): string {
  if (value === null) return 'null';
  if (Array.isArray(value)) return 'array';
  if (typeof value === 'number') return Number.isInteger(value) ? 'integer' : 'number';
  return typeof value;
}

function matchesType(value: unknown, type: string): boolean {
  const actual = typeOf(value);
  if (type === 'number') return actual === 'number' || actual === 'integer';
  return actual === type;
}

function deepEqual(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a !== typeof b || a === null || b === null || typeof a !== 'object') return false;
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  if (Array.isArray(a)) {
    const bb = b as unknown[];
    return a.length === bb.length && a.every((v, i) => deepEqual(v, bb[i]));
  }
  const ka = Object.keys(a as object);
  const kb = Object.keys(b as object);
  return ka.length === kb.length && ka.every((k) => deepEqual((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k]));
}

/** Count UTF-16 code points the same way Ajv does (unicode-aware length). */
function ucs2length(value: string): number {
  let n = 0;
  for (const _ of value) n += 1;
  return n;
}

const patternCache = new Map<string, RegExp>();
function regex(pattern: string): RegExp {
  let re = patternCache.get(pattern);
  if (!re) {
    re = new RegExp(pattern, 'u');
    patternCache.set(pattern, re);
  }
  return re;
}

export function validateSchema(schema: SchemaNode, value: unknown, path = ''): SchemaError[] {
  const errors: SchemaError[] = [];
  const at = path || '/';
  if (schema.type !== undefined) {
    const types = Array.isArray(schema.type) ? schema.type : [schema.type];
    if (!types.some((t) => matchesType(value, t))) {
      errors.push({ path: at, message: `must be ${types.join(' or ')}` });
      return errors;
    }
  }
  if (schema.enum && !schema.enum.some((option) => deepEqual(option, value))) {
    errors.push({ path: at, message: `must be one of ${schema.enum.map((v) => JSON.stringify(v)).join(', ')}` });
  }
  if ('const' in schema && !deepEqual(schema.const, value)) errors.push({ path: at, message: 'must equal const' });

  if (typeof value === 'string') {
    const len = ucs2length(value);
    if (schema.minLength !== undefined && len < schema.minLength) errors.push({ path: at, message: `must have at least ${schema.minLength} characters` });
    if (schema.maxLength !== undefined && len > schema.maxLength) errors.push({ path: at, message: `must have at most ${schema.maxLength} characters` });
    if (schema.pattern !== undefined && !regex(schema.pattern).test(value)) errors.push({ path: at, message: `must match ${schema.pattern}` });
  }
  if (typeof value === 'number') {
    if (schema.minimum !== undefined && value < schema.minimum) errors.push({ path: at, message: `must be >= ${schema.minimum}` });
    if (schema.maximum !== undefined && value > schema.maximum) errors.push({ path: at, message: `must be <= ${schema.maximum}` });
    if (schema.exclusiveMinimum !== undefined && value <= schema.exclusiveMinimum) errors.push({ path: at, message: `must be > ${schema.exclusiveMinimum}` });
    if (schema.exclusiveMaximum !== undefined && value >= schema.exclusiveMaximum) errors.push({ path: at, message: `must be < ${schema.exclusiveMaximum}` });
    if (schema.multipleOf !== undefined && Math.abs(value / schema.multipleOf - Math.round(value / schema.multipleOf)) > 1e-9) {
      errors.push({ path: at, message: `must be a multiple of ${schema.multipleOf}` });
    }
  }
  if (Array.isArray(value)) {
    if (schema.minItems !== undefined && value.length < schema.minItems) errors.push({ path: at, message: `must have at least ${schema.minItems} items` });
    if (schema.maxItems !== undefined && value.length > schema.maxItems) errors.push({ path: at, message: `must have at most ${schema.maxItems} items` });
    if (schema.uniqueItems && value.some((v, i) => value.findIndex((w) => deepEqual(v, w)) !== i)) errors.push({ path: at, message: 'must have unique items' });
    if (schema.items) value.forEach((item, i) => errors.push(...validateSchema(schema.items!, item, `${path}/${i}`)));
  }
  if (typeOf(value) === 'object') {
    const obj = value as Record<string, unknown>;
    for (const key of schema.required ?? []) {
      if (!(key in obj)) errors.push({ path: `${path}/${key}`, message: 'is required' });
    }
    const props = schema.properties ?? {};
    for (const [key, child] of Object.entries(obj)) {
      if (key in props) errors.push(...validateSchema(props[key]!, child, `${path}/${key}`));
      else if (schema.additionalProperties === false) errors.push({ path: `${path}/${key}`, message: 'is not allowed' });
      else if (schema.additionalProperties && typeof schema.additionalProperties === 'object') {
        errors.push(...validateSchema(schema.additionalProperties, child, `${path}/${key}`));
      }
    }
  }
  if (schema.anyOf && !schema.anyOf.some((s) => validateSchema(s, value, path).length === 0)) {
    errors.push({ path: at, message: 'must match a schema in anyOf' });
  }
  if (schema.oneOf && schema.oneOf.filter((s) => validateSchema(s, value, path).length === 0).length !== 1) {
    errors.push({ path: at, message: 'must match exactly one schema in oneOf' });
  }
  return errors;
}

function clone<T>(value: T): T {
  return value === undefined ? value : (JSON.parse(JSON.stringify(value)) as T);
}

/**
 * Fill missing object properties from `default` keywords (recursively for
 * nested objects). Never overwrites provided values. Returns a new object.
 */
export function applyDefaults<T>(schema: SchemaNode, value: T): T {
  if (typeOf(value) !== 'object' || !schema.properties) return value;
  const out = { ...(value as Record<string, unknown>) };
  for (const [key, child] of Object.entries(schema.properties)) {
    if (!(key in out) && child.default !== undefined) out[key] = clone(child.default);
    if (key in out) out[key] = applyDefaults(child, out[key]);
  }
  return out as T;
}

export function formatSchemaErrors(errors: SchemaError[]): string {
  return errors.map((e) => `${e.path} ${e.message}`).join('; ');
}
