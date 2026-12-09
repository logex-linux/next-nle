/**
 * In-memory backend that mirrors contract semantics so the UI can be built and
 * verified before Agent A's service merges:
 *  - expectedRevision optimistic locking → REVISION_CONFLICT (never last-write-wins)
 *  - transaction.apply is all-or-nothing → TRANSACTION_CONFLICT with causeCode/commandPath
 *  - exactly one revision increment per successful outer command; undo/redo are commands
 *  - structural validation: canonical i64 µs, kind matching, same-track overlap, locked
 *    tracks, asset references, project-relative POSIX paths.
 * It is a development double, not a second source of truth: the real kernel owns state.
 */
import { CONTRACT_VERSION, parseI64Micros, type CommandBody, type CommandError, type EditorCommand, type Project } from '@next-nle/contracts';
import { applyPatch, PatchError, type PatchOp } from './json-patch';
import { applyRipple, RippleConflict } from './ripple';
import type { ApplyResult, BridgeEvent, BridgeStatus, EditorBridge, ExportPreset, Job, MediaImportRequest } from './types';

class CommandFailure extends Error {
  constructor(readonly error: CommandError) {
    super(error.message);
  }
}

const fail = (code: Exclude<CommandError['code'], 'REVISION_CONFLICT'>, message: string, data?: Record<string, unknown>): never => {
  throw new CommandFailure({ code, message, ...(data ? { data } : {}) });
};

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[1-8][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;
const SAFE_PATH = /^(?!\/)(?!.*[A-Za-z]:)(?!.*\\)(?!.*(?:^|\/)\.\.(?:\/|$))(?!.*\/\/).+$/;
const KIND_FOR_CLIP: Record<string, string> = { footage: 'video', audio: 'audio', subtitle: 'subtitle', mg: 'mg', overlay: 'overlay' };

function micros(v: unknown, path: string): bigint {
  if (typeof v !== 'string') fail('VALIDATION_FAILED', 'canonical i64 microseconds required', { path });
  try {
    return parseI64Micros(v as string);
  } catch {
    return fail('VALIDATION_FAILED', 'canonical i64 microseconds required', { path });
  }
}

export function validateProject(p: Project): void {
  const ids = new Set<string>();
  const unique = (id: string, path: string) => {
    if (ids.has(id)) fail('VALIDATION_FAILED', 'duplicate object id', { path });
    ids.add(id);
  };
  unique(p.id, '/id');
  const assets = new Map(p.assets.map((a) => [a.id, a]));
  p.assets.forEach((a, i) => {
    unique(a.id, `/assets/${i}/id`);
    if (!SAFE_PATH.test(a.relativePath)) fail('VALIDATION_FAILED', 'asset path must be project-relative POSIX', { path: `/assets/${i}/relativePath` });
    if (!/^sha256:[a-f0-9]{64}$/.test(a.contentHash)) fail('VALIDATION_FAILED', 'contentHash must be sha256', { path: `/assets/${i}/contentHash` });
  });
  const variants = new Set(p.variants.map((v) => v.id));
  p.tracks.forEach((t, ti) => {
    unique(t.id, `/tracks/${ti}/id`);
    const spans: Array<[bigint, bigint, number]> = [];
    t.clips.forEach((c, ci) => {
      const path = `/tracks/${ti}/clips/${ci}`;
      unique(c.id, path);
      const start = micros(c.startMicros, `${path}/startMicros`);
      const dur = micros(c.durationMicros, `${path}/durationMicros`);
      if (start < 0n || dur <= 0n) fail('VALIDATION_FAILED', 'clip start must be non-negative and duration positive', { path });
      if (KIND_FOR_CLIP[c.type] !== t.kind) fail('VALIDATION_FAILED', 'clip and track kind mismatch', { path });
      if ('assetId' in c && !assets.has(c.assetId)) fail('VALIDATION_FAILED', 'asset reference missing', { path });
      if ('sourceInMicros' in c) micros(c.sourceInMicros, `${path}/sourceInMicros`);
      if (c.type === 'overlay' && !variants.has(c.variantId)) fail('VALIDATION_FAILED', 'variant reference missing', { path });
      if (c.type === 'mg' && (!Number.isInteger(c.seed) || c.seed < 0 || c.seed > 0xffffffff)) fail('VALIDATION_FAILED', 'seed must be u32', { path });
      spans.push([start, start + dur, ci]);
    });
    spans.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));
    for (let i = 1; i < spans.length; i += 1) {
      if (spans[i - 1]![1] > spans[i]![0]) fail('VALIDATION_FAILED', 'same-track intervals overlap', { path: `/tracks/${ti}/clips/${spans[i]![2]}`, trackId: t.id });
    }
  });
  p.semanticAnchors.forEach((a, i) => {
    unique(a.id, `/semanticAnchors/${i}/id`);
    if (micros(a.endMicros, '') < micros(a.startMicros, '')) fail('VALIDATION_FAILED', 'inverted anchor interval', { path: `/semanticAnchors/${i}` });
  });
  p.cueToSfx.forEach((c, i) => {
    unique(c.id, `/cueToSfx/${i}/id`);
    if (!assets.has(c.sfxAssetId)) fail('VALIDATION_FAILED', 'SFX asset missing', { path: `/cueToSfx/${i}` });
  });
  p.variants.forEach((v, i) => {
    unique(v.id, `/variants/${i}/id`);
    if (v.baseRevision > p.revision) fail('VALIDATION_FAILED', 'future variant base revision', { path: `/variants/${i}/baseRevision` });
  });
}

function locate(p: Project, clipId: string): [number, number] {
  for (let ti = 0; ti < p.tracks.length; ti += 1) {
    const ci = p.tracks[ti]!.clips.findIndex((c) => c.id === clipId);
    if (ci >= 0) return [ti, ci];
  }
  return fail('NOT_FOUND', 'clip missing', { clipId });
}

function assertUnlocked(p: Project, ti: number) {
  if (p.tracks[ti]!.locked) fail('TRANSACTION_CONFLICT', 'track is locked', { path: `/tracks/${ti}` });
}

function patchOrFail<T>(doc: T, ops: PatchOp[]): T {
  try {
    return applyPatch(doc, ops);
  } catch (e) {
    if (e instanceof PatchError) return fail('VALIDATION_FAILED', e.message, { path: e.path });
    throw e;
  }
}

function mutate(p: Project, body: CommandBody, coords: number[], depth: number): Project {
  if (depth > 32) fail('VALIDATION_FAILED', 'transaction nesting limit');
  switch (body.type) {
    case 'transaction.apply': {
      let cur = p;
      body.commands.forEach((sub, i) => {
        try {
          cur = mutate(cur, sub, [...coords, i], depth + 1);
        } catch (e) {
          if (e instanceof CommandFailure && e.error.code !== 'TRANSACTION_CONFLICT' && e.error.code !== 'REVISION_CONFLICT') {
            throw new CommandFailure({ code: 'TRANSACTION_CONFLICT', message: e.error.message, data: { ...(e.error.data ?? {}), causeCode: e.error.code, commandPath: [...coords, i] } });
          }
          throw e;
        }
      });
      return cur;
    }
    case 'project.patch': {
      const before = p;
      const next = patchOrFail(structuredClone(p), body.patch.operations as PatchOp[]);
      for (const t of before.tracks.filter((x) => x.locked)) {
        const after = next.tracks.find((x) => x.id === t.id);
        if (JSON.stringify({ ...t, locked: 0 }) !== JSON.stringify(after ? { ...after, locked: 0 } : null)) fail('TRANSACTION_CONFLICT', 'patch changes locked track', { trackId: t.id });
      }
      return next;
    }
    case 'timeline.insert_clip': {
      const ti = p.tracks.findIndex((t) => t.id === body.trackId);
      if (ti < 0) fail('NOT_FOUND', 'track missing', { trackId: body.trackId });
      assertUnlocked(p, ti);
      const next = structuredClone(p);
      next.tracks[ti]!.clips.push(structuredClone(body.clip) as never);
      return next;
    }
    case 'timeline.update_clip':
    case 'timeline.remove_clip': {
      const [ti, ci] = locate(p, body.clipId);
      assertUnlocked(p, ti);
      const next = structuredClone(p);
      if (body.type === 'timeline.remove_clip') next.tracks[ti]!.clips.splice(ci, 1);
      else next.tracks[ti]!.clips[ci] = patchOrFail(next.tracks[ti]!.clips[ci]!, [body.patch as PatchOp]);
      return next;
    }
    case 'anchors.upsert':
    case 'cue.link_sfx':
    case 'variants.upsert': {
      const next = structuredClone(p);
      const [key, item] =
        body.type === 'anchors.upsert' ? (['semanticAnchors', body.anchor] as const) : body.type === 'cue.link_sfx' ? (['cueToSfx', body.cue] as const) : (['variants', body.variant] as const);
      const list = next[key] as Array<{ id: string }>;
      const i = list.findIndex((x) => x.id === item.id);
      if (i >= 0) list[i] = structuredClone(item);
      else list.push(structuredClone(item));
      return next;
    }
    case 'timeline.ripple_insert':
    case 'timeline.ripple_remove':
    case 'timeline.ripple_trim': {
      const next = structuredClone(p);
      try {
        applyRipple(next, body);
      } catch (e) {
        if (e instanceof RippleConflict) return fail('TRANSACTION_CONFLICT', e.message, { path: e.path });
        throw e;
      }
      return next;
    }
    case 'checkpoints.upsert': {
      const next = structuredClone(p);
      const list = (next.checkpoints ??= []);
      const i = list.findIndex((x) => x.id === body.checkpoint.id);
      if (i >= 0) list[i] = structuredClone(body.checkpoint);
      else list.push(structuredClone(body.checkpoint));
      return next;
    }
    case 'checkpoints.remove': {
      if (!p.checkpoints) return fail('NOT_FOUND', 'collection missing', { path: 'checkpoints' });
      const next = structuredClone(p);
      const list = next.checkpoints!;
      const i = list.findIndex((x) => x.id === body.checkpointId);
      if (i < 0) fail('NOT_FOUND', 'object missing', { id: body.checkpointId });
      list.splice(i, 1);
      return next;
    }
    case 'anchors.remove':
    case 'variants.remove': {
      const next = structuredClone(p);
      const [key, id] = body.type === 'anchors.remove' ? (['semanticAnchors', body.anchorId] as const) : (['variants', body.variantId] as const);
      const list = next[key] as Array<{ id: string }>;
      const i = list.findIndex((x) => x.id === id);
      if (i < 0) fail('NOT_FOUND', 'object missing', { id });
      list.splice(i, 1);
      return next;
    }
    case 'history.undo':
    case 'history.redo':
      return fail('UNSUPPORTED', 'history commands may not appear inside a transaction', { path: '/body/type' });
    default: {
      const unknown: never = body;
      return fail('UNSUPPORTED', 'unknown command body', { type: (unknown as { type?: unknown }).type });
    }
  }
}

export interface MockBridgeOptions {
  /** Called for ids of simulated jobs/assets; defaults to crypto.randomUUID. */
  newId?: () => string;
  historyLimit?: number;
}

export class MockBridge implements EditorBridge {
  readonly kind = 'mock' as const;
  private project: Project;
  private undoStack: Project[] = [];
  private redoStack: Project[] = [];
  private committed = new Set<string>();
  private listeners = new Set<(e: BridgeEvent) => void>();
  private jobList: Job[] = [];
  private applied = 0;
  private readonly newId: () => string;
  private readonly historyLimit: number;

  constructor(initial: Project, options: MockBridgeOptions = {}) {
    validateProject(initial);
    this.project = structuredClone(initial);
    this.newId = options.newId ?? (() => crypto.randomUUID());
    this.historyLimit = options.historyLimit ?? 200;
  }

  status(): BridgeStatus {
    return {
      kind: 'mock',
      state: 'connected',
      contractVersion: CONTRACT_VERSION,
      serverVersion: 'mock-0.2.0',
      revision: this.project.revision,
      message: 'In-process mock backend (contract semantics, no media I/O)',
      capabilities: { mediaImport: true, jobs: true, motionPreview: false },
      applied: this.applied,
    };
  }

  async connect(): Promise<BridgeStatus> {
    const s = this.status();
    this.emit({ type: 'status', status: s });
    return s;
  }

  subscribe(listener: (e: BridgeEvent) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  private emit(e: BridgeEvent) {
    for (const l of this.listeners) l(e);
  }

  async getProject(): Promise<Project> {
    return structuredClone(this.project);
  }

  /** Synchronous core used by apply(); exposed for tests. */
  applySync(command: EditorCommand): ApplyResult {
    if (!command || typeof command.commandId !== 'string' || !UUID.test(command.commandId)) {
      return { ok: false, error: { code: 'VALIDATION_FAILED', message: 'commandId must be a UUID' } };
    }
    if (!Number.isInteger(command.expectedRevision) || command.expectedRevision < 0) {
      return { ok: false, error: { code: 'VALIDATION_FAILED', message: 'expectedRevision is required' } };
    }
    if (command.expectedRevision !== this.project.revision) {
      return {
        ok: false,
        error: {
          code: 'REVISION_CONFLICT',
          message: 'The project revision changed before the command was applied.',
          data: { expectedRevision: command.expectedRevision, actualRevision: this.project.revision, commandId: command.commandId },
          retryable: false,
        },
      };
    }
    if (this.committed.has(command.commandId)) return { ok: false, error: { code: 'VALIDATION_FAILED', message: 'command id already committed' } };
    let candidate: Project;
    try {
      if (command.body.type === 'history.undo') {
        const prev = this.undoStack[this.undoStack.length - 1];
        if (!prev) return { ok: false, error: { code: 'NOT_FOUND', message: 'nothing to undo' } };
        candidate = structuredClone(prev);
      } else if (command.body.type === 'history.redo') {
        const next = this.redoStack[this.redoStack.length - 1];
        if (!next) return { ok: false, error: { code: 'NOT_FOUND', message: 'nothing to redo' } };
        candidate = structuredClone(next);
      } else {
        candidate = mutate(this.project, command.body, [], 0);
        for (const field of ['id', 'schemaVersion', 'createdAt', 'revision'] as const) {
          if (candidate[field] !== this.project[field]) fail('VALIDATION_FAILED', 'immutable project metadata', { path: `/${field}` });
        }
      }
      candidate.revision = this.project.revision + 1;
      validateProject(candidate);
    } catch (e) {
      if (e instanceof CommandFailure) {
        const error = e.error;
        if (command.body.type === 'transaction.apply' && error.code === 'VALIDATION_FAILED') {
          return { ok: false, error: { code: 'TRANSACTION_CONFLICT', message: error.message, data: { ...(error.data ?? {}), causeCode: 'VALIDATION_FAILED', phase: 'constraintSolve' } } };
        }
        return { ok: false, error };
      }
      return { ok: false, error: { code: 'INTERNAL', message: (e as Error).message } };
    }
    if (command.body.type === 'history.undo') {
      this.undoStack.pop();
      this.redoStack.push(this.project);
    } else if (command.body.type === 'history.redo') {
      this.redoStack.pop();
      this.undoStack.push(this.project);
    } else {
      this.undoStack.push(this.project);
      this.redoStack = [];
    }
    if (this.undoStack.length > this.historyLimit) this.undoStack.shift();
    this.committed.add(command.commandId);
    this.project = candidate;
    this.applied += 1;
    this.emit({ type: 'project', project: structuredClone(candidate) });
    this.emit({ type: 'status', status: this.status() });
    return { ok: true, revision: candidate.revision, project: structuredClone(candidate) };
  }

  async apply(command: EditorCommand): Promise<ApplyResult> {
    return this.applySync(structuredClone(command));
  }

  canUndo(): boolean {
    return this.undoStack.length > 0;
  }

  canRedo(): boolean {
    return this.redoStack.length > 0;
  }

  /** Mock probe: registers assets through a project.patch EditorCommand (never a side table). */
  async importMedia(files: MediaImportRequest[], expectedRevision: number): Promise<ApplyResult> {
    const ops = files.map((f) => {
      const kind = f.mime.startsWith('audio/') ? 'audio' : f.mime.startsWith('image/') ? 'image' : 'footage';
      const safeName = f.name.normalize('NFC').replace(/[\\/:*?"<>|]+/g, '_').replace(/^\.+/, '_');
      return { op: 'add' as const, path: '/assets/-', value: { id: this.newId(), kind, relativePath: `media/${safeName}`, contentHash: `sha256:${'0'.repeat(64 - 8)}${(f.sizeBytes >>> 0).toString(16).padStart(8, '0')}` } };
    });
    if (!ops.length) return { ok: false, error: { code: 'VALIDATION_FAILED', message: 'no files' } };
    const result = this.applySync({ commandId: this.newId(), expectedRevision, body: { type: 'project.patch', patch: { operations: ops as [PatchOp, ...PatchOp[]] } } });
    if (result.ok) {
      for (const f of files) {
        this.jobList.push({ id: this.newId(), kind: 'transcode', label: f.name, detail: 'Proxy · ProRes 422 Proxy 1/2', state: 'queued', progress: 0, done: 0, total: Math.max(1, Math.round(f.sizeBytes / 65536)) });
      }
      this.emit({ type: 'jobs', jobs: this.jobs() });
    }
    return result;
  }

  jobs(): Job[] {
    return this.jobList.map((j) => ({ ...j }));
  }

  startExport(preset: ExportPreset): Job {
    const frames = Math.max(1, Math.round(this.durationMicros() / 33366));
    const job: Job = { id: this.newId(), kind: 'export', label: `${this.project.name} · ${preset.label}`, detail: `${preset.codec} · ${preset.width}×${preset.height}`, state: 'queued', progress: 0, done: 0, total: frames };
    this.jobList.unshift(job);
    this.emit({ type: 'jobs', jobs: this.jobs() });
    return { ...job };
  }

  cancelJob(id: string) {
    const j = this.jobList.find((x) => x.id === id);
    if (j && (j.state === 'queued' || j.state === 'running')) {
      j.state = 'canceled';
      this.emit({ type: 'jobs', jobs: this.jobs() });
    }
  }

  /** Deterministic simulated progress: one running job at a time, advanced per display frame. */
  tick(frames: number) {
    const active = this.jobList.find((j) => j.state === 'running') ?? this.jobList.find((j) => j.state === 'queued');
    if (!active) return;
    active.state = 'running';
    const rate = active.kind === 'export' ? 6 : Math.max(1, Math.round(active.total / 90));
    active.done = Math.min(active.total, active.done + rate * frames);
    active.progress = active.done / active.total;
    if (active.done >= active.total) {
      active.state = 'done';
      active.message = active.kind === 'export' ? 'Rendered through the shared preview/export entry' : 'Proxy ready';
    }
    this.emit({ type: 'jobs', jobs: this.jobs() });
  }

  private durationMicros(): number {
    let end = 0;
    for (const t of this.project.tracks) for (const c of t.clips) end = Math.max(end, Number(c.startMicros) + Number(c.durationMicros));
    return end;
  }
}
