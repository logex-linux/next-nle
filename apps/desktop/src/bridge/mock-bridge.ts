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
import { CONTRACT_VERSION, isPerceptionRect, parseI64Micros, type CommandBody, type CommandError, type EditorCommand, type PerceptionAnchorField, type Project, type SemanticAnchor } from '@next-nle/contracts';
import { applyPatch, PatchError, type PatchOp } from './json-patch';
import { applyRipple, RippleConflict } from './ripple';
import { SAFE_LOCATOR } from './types';
import type {
  ApplyResult,
  AssetImportReceipt,
  AssetImportRequest,
  BridgeEvent,
  BridgeStatus,
  EditorBridge,
  ExportPreset,
  ExportProfile,
  Job,
  MediaProbeReceipt,
  MotionTemplateBakeInput,
  ProxyProgress,
  ProxyReceipt,
} from './types';

type Probe = MediaProbeReceipt['probe'];

/** A file on the mock's virtual project volume. */
export interface MockMediaFile {
  contentHash: string;
  probe: Probe;
}

const hashOf = (seed: string) => {
  let h = 0x811c9dc5;
  for (let i = 0; i < seed.length; i += 1) h = Math.imul(h ^ seed.charCodeAt(i), 0x01000193);
  const word = (h >>> 0).toString(16).padStart(8, '0');
  return `sha256:${word.repeat(8)}`;
};

/** Drop-in files that exist on the mock volume but are not yet in the demo project. */
export const MOCK_INBOX: Record<string, MockMediaFile> = {
  'media/inbox/launch-keynote.mov': {
    contentHash: hashOf('launch-keynote'),
    probe: { container: 'mov,mp4,m4a,3gp,3g2,mj2', durationMicros: '64000000', streams: [{ index: 0, kind: 'video', codec: 'hevc', width: 3840, height: 2160 }, { index: 1, kind: 'audio', codec: 'aac', sampleRate: 48000, channels: 2 }] },
  },
  'media/inbox/screen-capture.mkv': {
    contentHash: hashOf('screen-capture'),
    probe: { container: 'matroska,webm', durationMicros: '42000000', streams: [{ index: 0, kind: 'video', codec: 'vp9', width: 2560, height: 1440 }] },
  },
  'media/inbox/room-tone.wav': {
    contentHash: hashOf('room-tone'),
    probe: { container: 'wav', durationMicros: '30000000', streams: [{ index: 0, kind: 'audio', codec: 'pcm_s24le', sampleRate: 48000, channels: 2 }] },
  },
  'media/inbox/cover-still.png': {
    contentHash: hashOf('cover-still'),
    probe: { container: 'png_pipe', durationMicros: '40000', streams: [{ index: 0, kind: 'video', codec: 'png', width: 2400, height: 1350 }] },
  },
} as unknown as Record<string, MockMediaFile>;

class CommandFailure extends Error {
  constructor(readonly error: CommandError) {
    super(error.message);
  }
}

/** Declared as a function so TypeScript applies never-returning control flow to its calls. */
function fail(code: Exclude<CommandError['code'], 'REVISION_CONFLICT'>, message: string, data?: Record<string, unknown>): never {
  throw new CommandFailure({ code, message, ...(data ? { data } : {}) });
}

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

/** Identity the mock needs to derive a core-shaped review journal entry. */
interface MutateContext {
  newId: () => string;
  commandId: string;
  expectedRevision: number;
}

const ANCHOR_FIELDS: readonly PerceptionAnchorField[] = ['label', 'startMicros', 'endMicros', 'bbox'];

function anchorValues(anchor: SemanticAnchor) {
  return {
    label: anchor.label,
    startMicros: anchor.startMicros,
    endMicros: anchor.endMicros,
    ...(anchor.bbox ? { bbox: structuredClone(anchor.bbox) } : {}),
  };
}

function requireActor(actor: unknown): string {
  if (typeof actor !== 'string' || actor.trim().length === 0) fail('VALIDATION_FAILED', 'a perception command needs a non-empty actor', { path: '/body/actor' });
  return actor.trim();
}

function selectionKey(value: unknown): string {
  return JSON.stringify(value ?? null);
}

/**
 * What a command body is allowed to change in the protected perception truth.
 * Everything not listed here must stay byte-identical across the mutation.
 */
interface PerceptionAllowance {
  runs?: 'append';
  journal?: 'append';
  anchorReview?: string;
  anchorFields?: string;
  newSourcedAnchor?: boolean;
  newSourcedCue?: boolean;
}

function allowanceFor(body: CommandBody): PerceptionAllowance {
  switch (body.type) {
    case 'perception.runs.record':
      return { runs: 'append' };
    case 'anchors.propose':
      return { journal: 'append', newSourcedAnchor: true };
    case 'anchors.review':
      return { journal: 'append', anchorReview: body.anchorId };
    case 'anchors.override':
      return { journal: 'append', anchorReview: body.anchorId, anchorFields: body.anchorId };
    case 'cue.accept_suggestion':
      return { newSourcedCue: true };
    default:
      return {};
  }
}

/**
 * Post-mutation guard for the immutable perception truth (C01 §"Immutable
 * perception truth versus review state"). Runs and the review journal are
 * append-only through their one authorized command; a sourced anchor's source
 * identity and confidence never change; a generic patch, upsert, removal or
 * timeline command can never reach any of it.
 */
function assertPerceptionTruth(before: Project, after: Project, body: CommandBody): void {
  const allow = allowanceFor(body);
  const runsBefore = before.perceptionRuns ?? [];
  const runsAfter = after.perceptionRuns ?? [];
  if (allow.runs === 'append') {
    if (runsAfter.length !== runsBefore.length + 1 || JSON.stringify(runsAfter.slice(0, runsBefore.length)) !== JSON.stringify(runsBefore)) {
      fail('VALIDATION_FAILED', 'perception.runs.record may only append one immutable run', { path: '/perceptionRuns' });
    }
  } else if (JSON.stringify(runsBefore) !== JSON.stringify(runsAfter)) {
    fail('VALIDATION_FAILED', 'perceptionRuns is immutable except through perception.runs.record', { path: '/perceptionRuns' });
  }

  const eventsBefore = before.perceptionReviewEvents ?? [];
  const eventsAfter = after.perceptionReviewEvents ?? [];
  if (allow.journal === 'append') {
    if (eventsAfter.length !== eventsBefore.length + 1 || JSON.stringify(eventsAfter.slice(0, eventsBefore.length)) !== JSON.stringify(eventsBefore)) {
      fail('VALIDATION_FAILED', 'the review journal is append-only at this revision', { path: '/perceptionReviewEvents' });
    }
  } else if (JSON.stringify(eventsBefore) !== JSON.stringify(eventsAfter)) {
    fail('VALIDATION_FAILED', 'the review journal is core-derived and may not be written by this command', { path: '/perceptionReviewEvents' });
  }

  const afterAnchors = new Map(after.semanticAnchors.map((anchor) => [anchor.id, anchor]));
  const beforeIds = new Set(before.semanticAnchors.map((anchor) => anchor.id));
  for (const anchor of before.semanticAnchors) {
    const next = afterAnchors.get(anchor.id);
    if (!anchor.source) {
      // Legacy / manual anchors keep legacy rules; they may never become sourced.
      if (next && (next.source || next.review)) fail('VALIDATION_FAILED', 'a manual anchor may not acquire perception provenance or review state', { path: '/semanticAnchors' });
      continue;
    }
    if (!next) fail('VALIDATION_FAILED', 'a sourced anchor may not be removed', { path: '/semanticAnchors', anchorId: anchor.id });
    if (JSON.stringify(next.source) !== JSON.stringify(anchor.source)) fail('VALIDATION_FAILED', 'a sourced anchor keeps its source identity', { path: '/semanticAnchors', anchorId: anchor.id });
    if (next.confidence !== anchor.confidence) fail('VALIDATION_FAILED', 'a sourced anchor keeps its committed confidence', { path: '/semanticAnchors', anchorId: anchor.id });
    if (next.kind !== anchor.kind) fail('VALIDATION_FAILED', 'a sourced anchor keeps its observation kind', { path: '/semanticAnchors', anchorId: anchor.id });
    if (allow.anchorReview !== anchor.id && JSON.stringify(next.review) !== JSON.stringify(anchor.review)) {
      fail('VALIDATION_FAILED', 'review state changes only through anchors.review / anchors.override', { path: '/semanticAnchors', anchorId: anchor.id });
    }
    if (allow.anchorFields !== anchor.id) {
      for (const field of ANCHOR_FIELDS) {
        if (JSON.stringify(next[field]) !== JSON.stringify(anchor[field])) {
          fail('VALIDATION_FAILED', `${field} changes only through anchors.override`, { path: '/semanticAnchors', anchorId: anchor.id });
        }
      }
    }
  }
  if (!allow.newSourcedAnchor) {
    for (const anchor of after.semanticAnchors) {
      if (!beforeIds.has(anchor.id) && anchor.source) fail('VALIDATION_FAILED', 'a sourced anchor is created only by anchors.propose', { path: '/semanticAnchors', anchorId: anchor.id });
    }
  }

  const afterCues = new Map(after.cueToSfx.map((cue) => [cue.id, cue]));
  const beforeCueIds = new Set(before.cueToSfx.map((cue) => cue.id));
  for (const cue of before.cueToSfx) {
    const next = afterCues.get(cue.id);
    if (!cue.source) {
      if (next && next.source) fail('VALIDATION_FAILED', 'a manual cue may not acquire suggestion provenance', { path: '/cueToSfx' });
      continue;
    }
    if (!next) fail('VALIDATION_FAILED', 'a sourced cue may not be removed', { path: '/cueToSfx', cueId: cue.id });
    if (JSON.stringify(next.source) !== JSON.stringify(cue.source) || JSON.stringify(next.approval) !== JSON.stringify(cue.approval)) {
      fail('VALIDATION_FAILED', 'a sourced cue keeps its approved source chain', { path: '/cueToSfx', cueId: cue.id });
    }
  }
  if (!allow.newSourcedCue) {
    for (const cue of after.cueToSfx) {
      if (!beforeCueIds.has(cue.id) && cue.source) fail('VALIDATION_FAILED', 'a sourced cue is created only by cue.accept_suggestion', { path: '/cueToSfx', cueId: cue.id });
    }
  }
}

function mutate(p: Project, body: CommandBody, coords: number[], depth: number, ctx: MutateContext): Project {
  if (depth > 32) fail('VALIDATION_FAILED', 'transaction nesting limit');
  const next = mutateUnguarded(p, body, coords, depth, ctx);
  assertPerceptionTruth(p, next, body);
  return next;
}

function mutateUnguarded(p: Project, body: CommandBody, coords: number[], depth: number, ctx: MutateContext): Project {
  switch (body.type) {
    case 'transaction.apply': {
      let cur = p;
      body.commands.forEach((sub, i) => {
        try {
          cur = mutate(cur, sub, [...coords, i], depth + 1, ctx);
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
    case 'timeline.set_color_grade': {
      const next = structuredClone(p);
      if (body.colorGrade === null) delete next.colorGrade;
      else next.colorGrade = structuredClone(body.colorGrade);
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
    case 'perception.runs.record':
      // The in-process mock has no server-side admitted-run receipt, so it cannot
      // admit a run. Admission belongs to the bridge, never to a self-asserted payload.
      return fail('UNSUPPORTED', 'the in-process mock kernel has no admitted-run receipt; record an admitted run through the native bridge', { path: '/body/runHandle' });
    case 'variants.rebase':
      // Atomic rebase needs the base snapshot the kernel owns; the mock has none.
      return fail('UNSUPPORTED', 'atomic variant rebase is owned by the kernel; the in-process mock cannot compute it', { path: '/body/variantIds' });
    case 'anchors.propose': {
      const run = (p.perceptionRuns ?? []).find((candidate) => candidate.id === body.runId);
      if (!run) fail('NOT_FOUND', 'perception run missing', { runId: body.runId });
      const observation = run.observations.find((candidate) => candidate.observationId === body.observationId);
      if (!observation) fail('NOT_FOUND', 'observation missing', { observationId: body.observationId });
      const actor = requireActor(body.actor);
      const anchorId = body.anchorId ?? ctx.newId();
      if (p.semanticAnchors.some((anchor) => anchor.id === anchorId)) fail('VALIDATION_FAILED', 'anchor id already exists', { anchorId });
      if (observation.kind === 'subject' && !isPerceptionRect(observation.bbox)) {
        fail('VALIDATION_FAILED', 'a sourced subject anchor needs a bounded positive bbox', { observationId: observation.observationId });
      }
      const next = structuredClone(p);
      const values = {
        label: observation.label,
        startMicros: observation.startMicros,
        endMicros: observation.endMicros,
        ...(observation.bbox ? { bbox: structuredClone(observation.bbox) } : {}),
      };
      next.semanticAnchors.push({
        id: anchorId,
        kind: observation.kind,
        label: observation.label,
        startMicros: observation.startMicros,
        endMicros: observation.endMicros,
        ...(observation.bbox ? { bbox: structuredClone(observation.bbox) } : {}),
        confidence: observation.confidence,
        source: { runId: body.runId, observationId: body.observationId },
        review: { status: 'proposed', actor },
      });
      (next.perceptionReviewEvents ??= []).push({
        eventId: ctx.commandId,
        anchorId,
        runId: body.runId,
        observationId: body.observationId,
        actor,
        expectedRevision: ctx.expectedRevision,
        appliedRevision: ctx.expectedRevision + 1,
        status: 'proposed',
        fields: [],
        before: values,
        after: structuredClone(values),
      });
      return next;
    }
    case 'anchors.review': {
      const index = p.semanticAnchors.findIndex((anchor) => anchor.id === body.anchorId);
      if (index < 0) fail('NOT_FOUND', 'anchor missing', { anchorId: body.anchorId });
      const anchor = p.semanticAnchors[index]!;
      if (!anchor.source) fail('VALIDATION_FAILED', 'only a sourced anchor can be reviewed', { anchorId: body.anchorId });
      const actor = requireActor(body.actor);
      const next = structuredClone(p);
      const before = anchorValues(anchor);
      next.semanticAnchors[index]!.review = { status: body.status, actor };
      (next.perceptionReviewEvents ??= []).push({
        eventId: ctx.commandId,
        anchorId: body.anchorId,
        runId: anchor.source.runId,
        observationId: anchor.source.observationId,
        actor,
        expectedRevision: ctx.expectedRevision,
        appliedRevision: ctx.expectedRevision + 1,
        status: body.status,
        fields: [],
        before,
        after: anchorValues(next.semanticAnchors[index]!),
        ...(body.rationale ? { rationale: body.rationale } : {}),
      });
      return next;
    }
    case 'anchors.override': {
      const index = p.semanticAnchors.findIndex((anchor) => anchor.id === body.anchorId);
      if (index < 0) fail('NOT_FOUND', 'anchor missing', { anchorId: body.anchorId });
      const anchor = p.semanticAnchors[index]!;
      if (!anchor.source || !anchor.review) fail('VALIDATION_FAILED', 'only a sourced, reviewed anchor can be overridden', { anchorId: body.anchorId });
      const actor = requireActor(body.actor);
      const next = structuredClone(p);
      const target = next.semanticAnchors[index]!;
      const before = anchorValues(target);
      const changed = new Set<PerceptionAnchorField>();
      for (const op of body.patch.operations) {
        const path: string = op.path;
        if (op.path === '/label') {
          if (op.op !== 'replace') fail('VALIDATION_FAILED', '/label only supports replace', { path });
          target.label = op.value;
          changed.add('label');
        } else if (op.path === '/startMicros' || op.path === '/endMicros') {
          if (op.op !== 'replace') fail('VALIDATION_FAILED', `${path} only supports replace`, { path });
          if (op.path === '/startMicros') {
            target.startMicros = op.value;
            changed.add('startMicros');
          } else {
            target.endMicros = op.value;
            changed.add('endMicros');
          }
        } else if (op.path === '/bbox') {
          if (op.op === 'remove') delete target.bbox;
          else target.bbox = structuredClone(op.value);
          changed.add('bbox');
        } else {
          fail('VALIDATION_FAILED', 'an override may only touch label, startMicros, endMicros or bbox', { path });
        }
      }
      if (micros(target.endMicros, '/endMicros') < micros(target.startMicros, '/startMicros')) {
        fail('VALIDATION_FAILED', 'inverted anchor interval', { anchorId: body.anchorId });
      }
      if (target.kind === 'subject' && !isPerceptionRect(target.bbox)) {
        fail('VALIDATION_FAILED', 'a sourced subject anchor keeps a bounded positive bbox', { anchorId: body.anchorId });
      }
      const previous = target.review?.overriddenFields ?? [];
      target.review = {
        status: target.review!.status,
        actor: target.review!.actor,
        ...(previous.length + changed.size > 0 ? { overriddenFields: [...new Set([...previous, ...changed])] } : {}),
      };
      (next.perceptionReviewEvents ??= []).push({
        eventId: ctx.commandId,
        anchorId: body.anchorId,
        runId: anchor.source.runId,
        observationId: anchor.source.observationId,
        actor,
        expectedRevision: ctx.expectedRevision,
        appliedRevision: ctx.expectedRevision + 1,
        status: target.review.status,
        fields: [...changed],
        before,
        after: anchorValues(target),
        ...(body.rationale ? { rationale: body.rationale } : {}),
      });
      return next;
    }
    case 'cue.accept_suggestion': {
      const suggestion = body.suggestion;
      const actor = requireActor(body.actor);
      if (suggestion.projectId !== p.id) fail('VALIDATION_FAILED', 'the suggestion belongs to another project', { path: '/body/suggestion/projectId' });
      if (suggestion.sourceRevision !== ctx.expectedRevision) {
        fail('TRANSACTION_CONFLICT', 'the suggestion was computed against another source revision', { expectedRevision: suggestion.sourceRevision, actualRevision: ctx.expectedRevision });
      }
      const anchor = p.semanticAnchors.find((candidate) => candidate.id === suggestion.anchorId);
      if (!anchor || !anchor.source || anchor.review?.status !== 'approved') {
        fail('VALIDATION_FAILED', 'the suggestion is not bound to an approved sourced anchor', { anchorId: suggestion.anchorId });
      }
      if (anchor.source.runId !== suggestion.runId || anchor.source.observationId !== suggestion.observationId) {
        fail('VALIDATION_FAILED', 'the suggestion does not match the anchor source chain', { anchorId: suggestion.anchorId });
      }
      if (suggestion.cueId !== anchor.id) fail('VALIDATION_FAILED', 'a sourced cue follows the approved anchor id', { cueId: suggestion.cueId });
      const run = (p.perceptionRuns ?? []).find((candidate) => candidate.id === suggestion.runId);
      if (!run || run.canvasId !== suggestion.canvasId || selectionKey(run.selection) !== selectionKey(suggestion.selection)) {
        fail('VALIDATION_FAILED', 'the suggestion was computed on another canvas or selection', { runId: suggestion.runId });
      }
      const at = micros(suggestion.atMicros, '/body/suggestion/atMicros');
      if (at < micros(anchor.startMicros, '/startMicros') || at >= micros(anchor.endMicros, '/endMicros')) {
        fail('VALIDATION_FAILED', 'the suggestion time is outside the approved anchor interval', { anchorId: anchor.id });
      }
      if (!p.assets.some((asset) => asset.id === suggestion.sfxAssetId && asset.kind === 'audio')) {
        fail('NOT_FOUND', 'SFX asset missing', { sfxAssetId: suggestion.sfxAssetId });
      }
      const next = structuredClone(p);
      next.cueToSfx.push({
        id: ctx.newId(),
        cueId: suggestion.cueId,
        atMicros: suggestion.atMicros,
        sfxAssetId: suggestion.sfxAssetId,
        gainDb: suggestion.gainDb,
        reason: suggestion.reason,
        source: {
          runId: suggestion.runId,
          observationId: suggestion.observationId,
          anchorId: suggestion.anchorId,
          suggestionId: suggestion.suggestionId,
          canvasId: suggestion.canvasId,
          selection: structuredClone(suggestion.selection),
          suggestionHash: suggestion.suggestionHash,
          confidence: suggestion.confidence,
        },
        approval: { actor, approvedRevision: ctx.expectedRevision + 1 },
      });
      return next;
    }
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
  /** Virtual project volume (locator → file). Defaults to the project's own assets plus `MOCK_INBOX`. */
  volume?: Record<string, MockMediaFile>;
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
    this.volume = options.volume ?? {
      ...Object.fromEntries(initial.assets.filter((a) => a.probe).map((a) => [a.relativePath, { contentHash: a.contentHash, probe: a.probe! }])),
      ...MOCK_INBOX,
    };
  }

  private volume: Record<string, MockMediaFile>;

  /** Test hook: remove or replace a file on the virtual volume. */
  setVolumeFile(locator: string, file: MockMediaFile | null) {
    if (file) this.volume[locator] = file;
    else delete this.volume[locator];
  }

  volumeLocators(): string[] {
    return Object.keys(this.volume).sort();
  }

  async probeMedia(locator: string): Promise<MediaProbeReceipt> {
    if (!SAFE_LOCATOR.test(locator)) throw { code: 'VALIDATION_FAILED', message: 'locator must be project-relative POSIX', data: { path: '/locator' } };
    const file = this.volume[locator];
    if (!file) throw { code: 'IO_ERROR', message: 'No such file or directory (os error 2)', data: { path: '/file' } };
    return { relativePath: locator, contentHash: file.contentHash, probe: structuredClone(file.probe), probeBackend: 'mock' };
  }

  /** Mirrors native `media_import_probe`: probe + one atomic asset append through an EditorCommand. */
  async importAsset(request: AssetImportRequest): Promise<AssetImportReceipt> {
    const receipt = await this.probeMedia(request.locator);
    if (this.project.assets.some((a) => a.relativePath === receipt.relativePath)) {
      throw { code: 'VALIDATION_FAILED', message: 'asset path already imported', data: { path: '/assets' } };
    }
    const asset = { id: request.assetId, kind: request.kind, relativePath: receipt.relativePath, contentHash: receipt.contentHash, probe: receipt.probe };
    const result = this.applySync({
      commandId: request.commandId,
      expectedRevision: request.expectedRevision,
      body: { type: 'project.patch', patch: { operations: [{ op: 'add', path: '/assets/-', value: asset }] } },
    });
    if (!result.ok) throw { code: result.error.code, message: result.error.message, data: result.error.data ?? {} };
    return { asset: structuredClone(asset) as AssetImportReceipt['asset'], probeBackend: receipt.probeBackend, revision: result.revision, project: result.project };
  }

  /** Simulated two-phase proxy (transcode → proxy) advanced by `tick`. */
  prepareProxy(locator: string, onProgress: (p: ProxyProgress) => void): Promise<ProxyReceipt> {
    if (!this.volume[locator]) return Promise.reject({ code: 'IO_ERROR', message: 'No such file or directory (os error 2)', data: {} });
    return new Promise((resolve) => {
      this.proxies.push({ locator, step: 0, onProgress, resolve });
    });
  }

  private proxies: Array<{ locator: string; step: number; onProgress: (p: ProxyProgress) => void; resolve: (v: ProxyReceipt) => void }> = [];

  status(): BridgeStatus {
    return {
      kind: 'mock',
      state: 'connected',
      contractVersion: CONTRACT_VERSION,
      serverVersion: 'mock-0.2.0',
      revision: this.project.revision,
      message: 'In-process mock backend (contract semantics, no media I/O)',
      capabilities: { mediaImport: true, proxyPrepare: true, jobs: true, renderFrame: false, motionCapture: false, qualityAudit: false, projectFiles: false },
      applied: this.applied,
      // The mock has no native event stream; the receipt is a native-only concept.
      lastRevision: null,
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
        candidate = mutate(this.project, command.body, [], 0, { newId: this.newId, commandId: command.commandId, expectedRevision: command.expectedRevision });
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

  /**
   * The v1.3 mutation lane in mock mode: the in-process kernel owns no native
   * surface, so it delegates to the same local commit (revision + project event)
   * instead of pretending to be a versioned native apply.
   */
  async dispatchV13(command: EditorCommand): Promise<ApplyResult> {
    return this.apply(command);
  }

  /** No native Web Scene renderer exists in mock mode: fail explicitly, never fake admission. */
  async motionWebsceneRender(): Promise<never> {
    throw { code: 'UNSUPPORTED', message: 'mock 模式不渲染 Web Scene（需原生准入 motion.webscene.render）', data: {} };
  }

  /** No native admission receipt exists in mock mode. */
  async mediaCacheIngestV13(): Promise<never> {
    throw { code: 'UNSUPPORTED', message: 'mock 模式不绑定 Web Scene 准入回执（需原生 media_cache_ingest_v13）', data: {} };
  }

  /** No native composite compiler exists in mock mode. */
  async motionCompositeCompile(): Promise<never> {
    throw { code: 'UNSUPPORTED', message: 'mock 模式不编译原生编排', data: {} };
  }

  /** No native template rasterizer exists in mock mode: fail explicitly, never fake a bake. */
  async motionTemplateBake(_input: MotionTemplateBakeInput): Promise<never> {
    throw { code: 'UNSUPPORTED', message: 'mock 模式不执行原生模板烘焙（需原生 motion_template_bake）', data: {} };
  }

  canUndo(): boolean {
    return this.undoStack.length > 0;
  }

  canRedo(): boolean {
    return this.redoStack.length > 0;
  }

  jobs(): Job[] {
    return this.jobList.map((j) => ({ ...j }));
  }

  startExport(preset: ExportPreset, options: { profile?: ExportProfile } = {}): Job {
    const frames = Math.max(1, Math.round(this.durationMicros() / 33366));
    const profile = options.profile ?? 'ffv1';
    const label = profile === 'ffv1' ? 'FFV1 母版 · 无损 RGBA' : profile === 'h264' ? 'H.264 交付' : 'HEVC 交付';
    const job: Job = { id: this.newId(), kind: 'export', label: `${this.project.name} · ${preset.label}`, detail: `${label} · ${preset.width}×${preset.height} · 模拟`, state: 'queued', progress: 0, done: 0, total: frames, message: '排队' };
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
    const proxy = this.proxies[0];
    if (proxy) {
      proxy.step += frames;
      const STEPS = 24;
      const phase = proxy.step < STEPS / 2 ? 'transcoding' : 'proxying';
      proxy.onProgress({ phase, progress: Math.min(1, proxy.step / STEPS) });
      if (proxy.step >= STEPS) {
        this.proxies.shift();
        const relativePath = `.proxies/${proxy.locator.replace(/\.[^.]+$/, '')}.proxy.mov`;
        proxy.resolve({ relativePath, contentHash: hashOf(relativePath), encoder: 'mock-simulated', fallbacks: [] });
      }
    }
    const active = this.jobList.find((j) => j.state === 'running') ?? this.jobList.find((j) => j.state === 'queued');
    if (!active) return;
    active.message = active.kind === 'export' ? (active.done < active.total * 0.85 ? '渲染帧' : '编码') : '代理构建';
    active.state = 'running';
    const rate = active.kind === 'export' ? 6 : Math.max(1, Math.round(active.total / 90));
    active.done = Math.min(active.total, active.done + rate * frames);
    active.progress = active.done / active.total;
    if (active.done >= active.total) {
      active.state = 'done';
      active.message = '完成';
      if (active.kind === 'export') active.result = { relativePath: `exports/${active.id.slice(0, 8)}.mkv`, frameCount: active.total };
    }
    this.emit({ type: 'jobs', jobs: this.jobs() });
  }

  private durationMicros(): number {
    let end = 0;
    for (const t of this.project.tracks) for (const c of t.clips) end = Math.max(end, Number(c.startMicros) + Number(c.durationMicros));
    return end;
  }
}
