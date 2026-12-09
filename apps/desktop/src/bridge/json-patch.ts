/** RFC 6901 pointers + RFC 6902 patch (add/remove/replace/move/copy/test) on plain JSON. Mutates `doc`. */

export interface PatchOp {
  op: 'add' | 'remove' | 'replace' | 'move' | 'copy' | 'test';
  path: string;
  from?: string;
  value?: unknown;
}

export class PatchError extends Error {
  constructor(
    message: string,
    readonly path: string,
  ) {
    super(message);
    this.name = 'PatchError';
  }
}

export function escapePointer(segment: string): string {
  return segment.replace(/~/g, '~0').replace(/\//g, '~1');
}

export function parsePointer(pointer: string): string[] {
  if (pointer === '') return [];
  if (!pointer.startsWith('/')) throw new PatchError('JSON pointer must start with "/"', pointer);
  return pointer
    .slice(1)
    .split('/')
    .map((s) => s.replace(/~1/g, '/').replace(/~0/g, '~'));
}

type Container = Record<string, unknown> | unknown[];

function isContainer(v: unknown): v is Container {
  return typeof v === 'object' && v !== null;
}

function arrayIndex(arr: unknown[], token: string, allowEnd: boolean, path: string): number {
  if (allowEnd && token === '-') return arr.length;
  if (!/^(0|[1-9][0-9]*)$/.test(token)) throw new PatchError(`Invalid array index "${token}"`, path);
  const i = Number(token);
  if (i > arr.length || (!allowEnd && i >= arr.length)) throw new PatchError(`Array index ${i} out of bounds`, path);
  return i;
}

function parentOf(doc: unknown, tokens: string[], path: string): { parent: Container; key: string } {
  let cur: unknown = doc;
  for (let i = 0; i < tokens.length - 1; i += 1) {
    const t = tokens[i]!;
    if (Array.isArray(cur)) cur = cur[arrayIndex(cur, t, false, path)];
    else if (isContainer(cur) && Object.prototype.hasOwnProperty.call(cur, t)) cur = (cur as Record<string, unknown>)[t];
    else throw new PatchError(`Path not found: ${path}`, path);
  }
  if (!isContainer(cur)) throw new PatchError(`Parent is not a container: ${path}`, path);
  return { parent: cur, key: tokens[tokens.length - 1]! };
}

export function getAt(doc: unknown, pointer: string): unknown {
  let cur: unknown = doc;
  for (const t of parsePointer(pointer)) {
    if (Array.isArray(cur)) cur = cur[arrayIndex(cur, t, false, pointer)];
    else if (isContainer(cur) && Object.prototype.hasOwnProperty.call(cur, t)) cur = (cur as Record<string, unknown>)[t];
    else throw new PatchError(`Path not found: ${pointer}`, pointer);
  }
  return cur;
}

function clone<T>(v: T): T {
  return v === undefined ? v : (JSON.parse(JSON.stringify(v)) as T);
}

function deepEqual(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

/** Applies one operation; returns the (possibly replaced) document root. */
export function applyOp(doc: unknown, op: PatchOp): unknown {
  const tokens = parsePointer(op.path);
  switch (op.op) {
    case 'test':
      if (!deepEqual(getAt(doc, op.path), op.value)) throw new PatchError('test operation failed', op.path);
      return doc;
    case 'add':
    case 'replace': {
      if (!('value' in op)) throw new PatchError(`${op.op} requires a value`, op.path);
      if (tokens.length === 0) return clone(op.value);
      const { parent, key } = parentOf(doc, tokens, op.path);
      if (Array.isArray(parent)) {
        if (op.op === 'add') parent.splice(arrayIndex(parent, key, true, op.path), 0, clone(op.value));
        else parent[arrayIndex(parent, key, false, op.path)] = clone(op.value);
      } else {
        if (op.op === 'replace' && !Object.prototype.hasOwnProperty.call(parent, key)) throw new PatchError(`Path not found: ${op.path}`, op.path);
        (parent as Record<string, unknown>)[key] = clone(op.value);
      }
      return doc;
    }
    case 'remove': {
      if (tokens.length === 0) throw new PatchError('Cannot remove the document root', op.path);
      const { parent, key } = parentOf(doc, tokens, op.path);
      if (Array.isArray(parent)) parent.splice(arrayIndex(parent, key, false, op.path), 1);
      else {
        if (!Object.prototype.hasOwnProperty.call(parent, key)) throw new PatchError(`Path not found: ${op.path}`, op.path);
        delete (parent as Record<string, unknown>)[key];
      }
      return doc;
    }
    case 'move':
    case 'copy': {
      if (op.from === undefined) throw new PatchError(`${op.op} requires "from"`, op.path);
      if (op.op === 'move' && (op.path + '/').startsWith(op.from + '/')) throw new PatchError('Cannot move into own child', op.path);
      const value = clone(getAt(doc, op.from));
      let next = doc;
      if (op.op === 'move') next = applyOp(next, { op: 'remove', path: op.from });
      return applyOp(next, { op: 'add', path: op.path, value });
    }
  }
}

export function applyPatch<T>(doc: T, ops: readonly PatchOp[]): T {
  let cur: unknown = doc;
  for (const op of ops) cur = applyOp(cur, op);
  return cur as T;
}
