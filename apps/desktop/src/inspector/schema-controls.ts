/** Pure mapping from a shot's propsSchema to inspector controls. */
import type { SchemaNode } from '@next-nle/motion-engine';

export type Control =
  | { kind: 'text'; multiline: boolean; maxLength?: number; mono: boolean }
  | { kind: 'color' }
  | { kind: 'number'; min: number; max: number; step: number; integer: boolean; slider: boolean }
  | { kind: 'enum'; options: string[]; segmented: boolean; palette: boolean }
  | { kind: 'boolean' }
  | { kind: 'rect' }
  | { kind: 'list'; item: Control; itemDefault: unknown; minItems: number; maxItems: number }
  | { kind: 'object'; fields: FieldSpec[] }
  | { kind: 'json' };

export interface FieldSpec {
  key: string;
  title: string;
  description?: string;
  required: boolean;
  schema: SchemaNode;
  control: Control;
}

const COLOR = '^#[a-fA-F0-9]{6}$';

function isRect(s: SchemaNode): boolean {
  const p = s.properties;
  return !!p && ['x', 'y', 'width', 'height'].every((k) => p[k]?.type === 'number') && Object.keys(p).length === 4;
}

function niceStep(min: number, max: number, integer: boolean): number {
  if (integer) return 1;
  const range = max - min;
  if (range <= 1) return 0.01;
  if (range <= 10) return 0.1;
  return Math.pow(10, Math.floor(Math.log10(range / 100)));
}

export function controlFor(schema: SchemaNode, key = ''): Control {
  const type = Array.isArray(schema.type) ? schema.type[0] : schema.type;
  if (schema.enum && schema.enum.every((v) => typeof v === 'string')) {
    const options = schema.enum as string[];
    return { kind: 'enum', options, segmented: options.length <= 3 && options.every((o) => o.length <= 8), palette: key === 'palette' };
  }
  switch (type) {
    case 'string': {
      if (schema.pattern === COLOR) return { kind: 'color' };
      const hint = schema['x-control'];
      const multiline = hint === 'textarea' || hint === 'code' || (schema.maxLength ?? 0) > 60;
      return { kind: 'text', multiline, maxLength: schema.maxLength, mono: hint === 'code' };
    }
    case 'number':
    case 'integer': {
      const integer = type === 'integer';
      const min = schema.minimum ?? (integer ? 0 : 0);
      const max = schema.maximum ?? (integer ? 100 : 1);
      const bounded = schema.minimum !== undefined && schema.maximum !== undefined && Math.abs(schema.maximum - schema.minimum) <= 10_000;
      return { kind: 'number', min, max, step: niceStep(min, max, integer), integer, slider: bounded };
    }
    case 'boolean':
      return { kind: 'boolean' };
    case 'object':
      if (isRect(schema)) return { kind: 'rect' };
      if (schema.properties) return { kind: 'object', fields: fieldsFor(schema) };
      return { kind: 'json' };
    case 'array': {
      if (!schema.items) return { kind: 'json' };
      const item = controlFor(schema.items);
      if (item.kind === 'json') return { kind: 'json' };
      return { kind: 'list', item, itemDefault: defaultFor(schema.items), minItems: schema.minItems ?? 0, maxItems: schema.maxItems ?? 32 };
    }
    default:
      return { kind: 'json' };
  }
}

export function defaultFor(schema: SchemaNode): unknown {
  if (schema.default !== undefined) return JSON.parse(JSON.stringify(schema.default));
  const type = Array.isArray(schema.type) ? schema.type[0] : schema.type;
  if (schema.enum?.length) return schema.enum[0];
  switch (type) {
    case 'string':
      return schema.pattern === COLOR ? '#5B8CFF' : (schema.minLength ?? 0) > 0 ? '新项目' : '';
    case 'number':
    case 'integer':
      return schema.minimum ?? 0;
    case 'boolean':
      return false;
    case 'array':
      return [];
    case 'object': {
      const out: Record<string, unknown> = {};
      for (const [k, v] of Object.entries(schema.properties ?? {})) if ((schema.required ?? []).includes(k)) out[k] = defaultFor(v);
      return out;
    }
    default:
      return null;
  }
}

export function fieldsFor(schema: SchemaNode): FieldSpec[] {
  const required = new Set(schema.required ?? []);
  return Object.entries(schema.properties ?? {}).map(([key, s]) => ({
    key,
    title: (s.title as string | undefined) ?? key,
    description: s.description as string | undefined,
    required: required.has(key),
    schema: s,
    control: controlFor(s, key),
  }));
}
