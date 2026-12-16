/**
 * Strict double of Agent A's native Tauri commands (SYNC-20261208-A02 + M2
 * capture/audit, export profiles/limits, SYNC-20261213-C06-PROXY). Rejects what
 * serde(deny_unknown_fields) would, requires decimal-string times and the outer
 * `input` envelope, answers unknown commands the way Tauri does (a plain
 * string), and emits `nle://revision` / `nle://job-progress`. Semantics come
 * from MockBridge.
 *
 * Session identity follows the native shell: every activation (startup, open,
 * create) gets a fresh opaque `sessionId`. Activation and snapshot replies
 * expose it on opt-in. Proxy preparation requires the active ID and checks an
 * optional source hash. Save accepts an optional active ID and checks the
 * recorded file checksum against the double's disk.
 */
import { createHash } from 'node:crypto';
import type { EditorCommand, Project } from '@next-nle/contracts';
import { applyPatch } from '../../src/bridge/json-patch';
import { MockBridge, type MockMediaFile } from '../../src/bridge/mock-bridge';
import type { RenderPin } from '../../src/bridge/native-render';
import type { Invoke, Listen } from '../../src/bridge/tauri-bridge';
import { SHA256_HASH } from '../../src/bridge/types';

type Input = Record<string, unknown>;

const DTO: Record<string, { required: string[]; optional?: string[]; envelope?: string[] }> = {
  project_create: { required: ['projectRoot', 'project'], envelope: ['includeSessionId'] },
  project_open: { required: ['projectRoot', 'locator'], envelope: ['includeSessionId'] },
  project_save: { required: ['locator', 'expectedRevision'], optional: ['expectedContentHash'], envelope: ['expectedSessionId'] },
  get_snapshot: { required: [], optional: ['variantId', 'includeSessionId', 'pinRender'] },
  dispatch: { required: ['command'] },
  dispatch_v12: { required: ['command'], envelope: ['expectedSessionId', 'contractVersion'] },
  dispatch_v13: { required: ['command'], envelope: ['expectedSessionId', 'contractVersion'] },
  dispatch_batch: { required: ['commandId', 'expectedRevision', 'commands'] },
  undo: { required: ['commandId', 'expectedRevision'] },
  redo: { required: ['commandId', 'expectedRevision'] },
  media_probe: { required: ['locator'] },
  media_import_probe: { required: ['locator', 'assetId', 'kind', 'commandId', 'expectedRevision'] },
  media_proxy_prepare: { required: ['locator'], optional: ['maxWidth'], envelope: ['expectedSessionId', 'expectedSourceHash'] },
  render_frame: { required: ['timeMicros'], optional: ['variantId', 'canvasId'] },
  start_exports: { required: ['expectedRevision', 'exports'], envelope: ['snapshotToken'] },
  job_status: { required: ['jobId'] },
  capture_motion_window: { required: [], optional: ['clipId', 'startMicros', 'endMicros', 'timesMicros', 'autoMg', 'sampleCount', 'columns', 'thumbnailWidth', 'variantId', 'canvasId', 'expectedRevision'] },
  quality_audit: { required: [], optional: ['capture', 'exportLocator', 'exportProfile', 'exportStartMicros', 'exportAudioEndMicros', 'exportTimesMicros', 'subjectBox', 'maxLayoutJump', 'maxSubjectOverlap'] },
  motion_webscene_render: { required: ['clipId', 'canvasId', 'expectedRevision'], optional: ['variantId'], envelope: ['expectedSessionId'] },
  media_cache_ingest_v13: { required: ['clipId', 'key', 'locator', 'expectedRevision'], optional: ['variantId', 'video', 'admissionId'], envelope: ['expectedSessionId'] },
  motion_template_bake: { required: ['clipId', 'canvasId', 'expectedRevision', 'svgFrames'], optional: ['variantId'], envelope: ['expectedSessionId'] },
  motion_composite_compile: { required: ['commandId', 'expectedRevision', 'recipe'], envelope: ['expectedSessionId'] },
};
const EXPORT_KEYS = new Set(['locator', 'startMicros', 'endMicros', 'variantId', 'canvasId', 'voiceIntervals', 'profile']);
const DECIMAL = /^-?(0|[1-9][0-9]*)$/;

export interface NativeDoubleOptions {
  /** Project already activated by the shell at startup (default: none). */
  open?: Project;
  /** Root of the startup activation (default: `/Users/test/Movies/launch`). */
  root?: string;
  /** Locator the shell activated at startup; the session starts in sync with that file on disk. */
  openLocator?: string;
  /** Files present under the project root, keyed by locator. */
  files?: Record<string, MockMediaFile>;
  /** Project files on disk, keyed by locator. */
  projectFiles?: Record<string, Project>;
  /** Backend export duration limit in seconds (default 3600, as in A's M2 ExportLimits). */
  maxExportSeconds?: number;
  /** Lets a second activation replace a session that has not been saved yet (ordered-concurrency doubles only). */
  replaceUnsaved?: boolean;
  /** Commands the shell does not register. */
  unregistered?: string[];
  /** `media_proxy_prepare` behaviour (default: one successful h264_videotoolbox proxy). */
  proxy?: { fail?: { code: string; message: string; data?: Record<string, unknown> }; receipt?: unknown };
  /**
   * `motion_template_bake` behaviour: answers are consumed from `queue` first
   * (each entry may reject with `fail` or return `receipt`), then `fail`,
   * then `receipt`, and otherwise the default `MgCache` receipt is produced.
   */
  templateBake?: NativeBakeAnswer & { queue?: NativeBakeAnswer[] };
}

/** One scripted `motion_template_bake` answer. */
export interface NativeBakeAnswer {
  fail?: { code: string; message: string; data?: Record<string, unknown> };
  receipt?: unknown;
}

export function nativeDouble(options: NativeDoubleOptions = {}) {
  const volumeFor = (p: Project) => ({
    ...Object.fromEntries(p.assets.filter((a) => a.probe).map((a) => [a.relativePath, { contentHash: a.contentHash, probe: a.probe! }])),
    ...(options.files ?? {}),
  });
  let kernel: MockBridge | null = options.open ? new MockBridge(options.open, { volume: volumeFor(options.open) }) : null;
  let root = options.root ?? '/Users/test/Movies/launch';
  let sessionSeq = 0;
  let sessionId = `session-${++sessionSeq}`;
  const disk: Record<string, Project> = { ...(options.projectFiles ?? {}) };
  /** Content hash of the bytes on the double's disk (what the native checksum guard reads). */
  const contentHash = (locator: string, project: Project) => `sha256:${createHash('sha256').update(locator).update('\u0000').update(JSON.stringify(project)).digest('hex')}`;
  const diskHash = (locator: string) => (disk[locator] ? contentHash(locator, disk[locator]!) : null);
  let saved: { revision: number; locator: string; contentHash: string } | null =
    options.open && options.openLocator ? { revision: options.open.revision, locator: options.openLocator, contentHash: contentHash(options.openLocator, options.open) } : null;
  if (options.open && options.openLocator) disk[options.openLocator] = structuredClone(options.open);
  const calls: Array<{ command: string; input: Input; envelope: Record<string, unknown> }> = [];
  const handlers = new Map<string, Set<(e: { payload: unknown }) => void>>();
  const jobs = new Map<string, Record<string, unknown>>();
  const pins = new Map<string, { pin: RenderPin; sessionId: string }>();
  const admissions = new Map<
    string,
    { clipId: string; canvasId: string; revision: number; consumed: boolean; frameCount: number; frameHashes: string[]; sourceHash: string; scene: Record<string, unknown>; key: Record<string, unknown> }
  >();
  const bakeQueue = [...(options.templateBake?.queue ?? [])];
  let admissionSeq = 0;
  const sha = (seed: string) => `sha256:${createHash('sha256').update(seed).digest('hex')}`;
  const proxies: Array<{ locator: string; relativePath: string; maxWidth: number | null; sessionId: string; revision: number }> = [];
  let jobSeq = 0;

  const reject = (code: string, message: string, data: Record<string, unknown> = {}) => Promise.reject({ code, message, data, retryable: false });
  const project = () => (kernel as unknown as { project: Project }).project;
  const emit = (event: string, payload: unknown) => handlers.get(event)?.forEach((h) => h({ payload }));
  const revisionEvent = (revision: number, reason: string, event: { commandId: string; revision: number; commandType: string } | null = null) => {
    emit('nle://revision', { projectId: project().id, revision, commandId: event?.commandId ?? null, reason, event });
  };
  const commandResult = (revision: number, commandId: string, commandType: string, reason = 'dispatch') => {
    const event = { commandId, revision, commandType };
    revisionEvent(revision, reason, event);
    return { event, revision };
  };
  const snapshot = (view = structuredClone(project())) => ({ project: view, revision: view.revision, projectId: view.id, projectRoot: root });
  const fromKernel = (result: ReturnType<MockBridge['applySync']>) => (result.ok ? null : { ...result.error, data: result.error.data ?? {}, retryable: false });

  function check(command: string, input: Input): string | null {
    const spec = DTO[command]!;
    for (const key of Object.keys(input)) if (![...spec.required, ...(spec.optional ?? [])].includes(key)) return `unknown field \`${key}\``;
    for (const key of spec.required) if (!(key in input)) return `missing field \`${key}\``;
    for (const key of ['timeMicros', 'startMicros', 'endMicros', 'exportStartMicros', 'exportAudioEndMicros']) {
      if (key in input && (typeof input[key] !== 'string' || !DECIMAL.test(input[key] as string))) return `${key} must be a decimal string`;
    }
    if ('expectedRevision' in input && !Number.isInteger(input.expectedRevision)) return 'expectedRevision must be an integer';
    if ('includeSessionId' in input && typeof input.includeSessionId !== 'boolean') return 'includeSessionId must be a boolean';
    return null;
  }

  const invoke: Invoke = async (command, args) => {
    if (!args || typeof args !== 'object' || !('input' in args)) return Promise.reject('invalid args `input` for command `' + command + '`: command missing required key input');
    if (!DTO[command] || options.unregistered?.includes(command)) return Promise.reject(`command ${command} not found`);
    const { input, ...envelope } = args;
    calls.push({ command, input: structuredClone(input), envelope: structuredClone(envelope) });
    const invalid = check(command, input);
    if (invalid) return reject('VALIDATION_FAILED', invalid, { path: '/input' });
    for (const key of Object.keys(envelope)) {
      if (!DTO[command]!.envelope?.includes(key)) return reject('VALIDATION_FAILED', `unknown envelope field \`${key}\``, { path: `/${key}` });
    }
    if ('includeSessionId' in envelope && typeof envelope.includeSessionId !== 'boolean') {
      return reject('VALIDATION_FAILED', 'includeSessionId must be a boolean', { path: '/includeSessionId' });
    }
    const needSession = command !== 'project_create' && command !== 'project_open';
    if (needSession && !kernel) return reject('NOT_FOUND', 'no project open', { path: '/project' });

    switch (command) {
      case 'project_create':
      case 'project_open': {
        if (kernel && !options.replaceUnsaved && (!saved || saved.revision !== project().revision)) return reject('TRANSACTION_CONFLICT', 'save current project before replacing the active session', { path: '/project' });
        const source = command === 'project_create' ? (input.project as Project) : disk[input.locator as string];
        if (!source) return reject('IO_ERROR', 'No such file or directory (os error 2)', { path: '/file' });
        root = input.projectRoot as string;
        kernel = new MockBridge(structuredClone(source), { volume: volumeFor(source) });
        sessionId = `session-${++sessionSeq}`;
        const locator = command === 'project_open' ? (input.locator as string) : null;
        saved = locator ? { revision: project().revision, locator, contentHash: diskHash(locator)! } : null;
        revisionEvent(project().revision, command === 'project_create' ? 'create' : 'open');
        return { ...snapshot(), saved: saved ? { locator: saved.locator, contentHash: saved.contentHash } : null, revisionEventEmitted: true, ...(envelope.includeSessionId === true ? { sessionId } : {}) };
      }
      case 'project_save': {
        // Optional envelope: a save that names a session must name the active one; absent stays legacy.
        const expected = envelope.expectedSessionId;
        if (expected !== undefined) {
          if (typeof expected !== 'string' || !expected) return reject('VALIDATION_FAILED', 'expectedSessionId must be a non-empty string', { path: '/expectedSessionId' });
          if (expected !== sessionId) return reject('SESSION_CONFLICT', 'expected session id is not the active session', { expectedSessionId: expected });
        }
        if (input.expectedRevision !== project().revision) return reject('REVISION_CONFLICT', 'stale save', { expectedRevision: input.expectedRevision, actualRevision: project().revision });
        const locator = input.locator as string;
        const onDisk = diskHash(locator);
        if (input.expectedContentHash !== undefined && onDisk !== null && input.expectedContentHash !== onDisk) {
          return reject('SOURCE_CHANGED', 'project file changed on disk', { path: '/file' });
        }
        disk[locator] = structuredClone(project());
        saved = { revision: project().revision, locator, contentHash: diskHash(locator)! };
        return { relativePath: locator, contentHash: saved.contentHash, revision: saved.revision };
      }
      case 'get_snapshot': {
        let view = structuredClone(project());
        const variantId = input.variantId as string | undefined;
        if (variantId !== undefined) {
          const variant = view.variants.find((v) => v.id === variantId);
          if (!variant) return reject('NOT_FOUND', 'variant missing');
          if (variant.baseRevision !== view.revision) return reject('TRANSACTION_CONFLICT', 'variant requires explicit rebase', { path: '/baseRevision' });
          if (variant.enabled !== false) view = applyPatch(view, variant.overrides);
        }
        const response = { ...snapshot(view), ...(input.includeSessionId === true ? { sessionId } : {}) };
        if (!('pinRender' in input)) return response;
        const selector = input.pinRender as Input;
        if (selector.expectedSessionId !== sessionId) return reject('SESSION_CONFLICT', 'pin belongs to another session');
        if (selector.expectedRevision !== view.revision) return reject('REVISION_CONFLICT', 'stale render pin');
        const canvas = selector.canvasId === undefined ? view.canvases[0] : view.canvases.find((c) => c.id === selector.canvasId);
        if (!canvas) return reject('NOT_FOUND', 'canvas missing');
        const pin: RenderPin = { projectId: view.id, revision: view.revision, canvasId: canvas.id, variantId: variantId ?? null, snapshotToken: `pin-${pins.size + 1}`, snapshotHash: contentHash(`${canvas.id}:${variantId ?? ''}`, view) };
        pins.set(pin.snapshotToken, { pin, sessionId });
        return { ...response, renderPin: pin };
      }
      case 'dispatch':
      case 'dispatch_v12': {
        if (command === 'dispatch_v12') {
          const expected = envelope.expectedSessionId;
          if (typeof expected !== 'string' || !expected) return reject('VALIDATION_FAILED', 'expectedSessionId is required', { path: '/expectedSessionId' });
          if (expected !== sessionId) return reject('SESSION_CONFLICT', 'expected session id is not the active session', { expectedSessionId: expected });
          if (envelope.contractVersion !== '1.2.0') return reject('VALIDATION_FAILED', 'contractVersion must be 1.2.0', { path: '/contractVersion' });
        }
        const cmd = input.command as EditorCommand;
        const result = kernel!.applySync(cmd);
        const error = fromKernel(result);
        if (error) return Promise.reject(error);
        return { commandResult: commandResult(project().revision, cmd.commandId, cmd.body.type), revisionEventEmitted: true };
      }
      case 'dispatch_v13': {
        const expected = envelope.expectedSessionId;
        if (typeof expected !== 'string' || !expected) return reject('VALIDATION_FAILED', 'expectedSessionId is required', { path: '/expectedSessionId' });
        if (expected !== sessionId) return reject('SESSION_CONFLICT', 'expected session id is not the active session', { expectedSessionId: expected });
        if (envelope.contractVersion !== '1.3.0') return reject('VALIDATION_FAILED', 'contractVersion must be 1.3.0', { path: '/contractVersion' });
        const cmd = input.command as EditorCommand;
        const result = kernel!.applySync(cmd);
        const error = fromKernel(result);
        if (error) return Promise.reject(error);
        return { commandResult: commandResult(project().revision, cmd.commandId, cmd.body.type), revisionEventEmitted: true };
      }
      case 'motion_webscene_render': {
        const expected = envelope.expectedSessionId;
        if (typeof expected !== 'string' || !expected) return reject('VALIDATION_FAILED', 'expectedSessionId is required', { path: '/expectedSessionId' });
        if (expected !== sessionId) return reject('SESSION_CONFLICT', 'expected session id is not the active session', { expectedSessionId: expected });
        const view = project();
        if (input.expectedRevision !== view.revision) return reject('REVISION_CONFLICT', 'stale webscene render', { expectedRevision: input.expectedRevision, actualRevision: view.revision });
        const clip = view.tracks.flatMap((t) => t.clips).find((c) => c.id === input.clipId && c.type === 'mg');
        if (!clip || clip.type !== 'mg' || !clip.webScene) return reject('NOT_FOUND', 'web scene clip missing', { clipId: input.clipId });
        const canvas = view.canvases.find((c) => c.id === input.canvasId);
        if (!canvas) return reject('NOT_FOUND', 'canvas missing', { canvasId: input.canvasId });
        const admissionId = `admission-${++admissionSeq}`;
        const scene = { path: clip.webScene.path, sha256: sha(clip.webScene.path) };
        const contextHash = sha(`${clip.id}:${canvas.id}:${view.revision}`);
        const overridesHash = sha(JSON.stringify(clip.overrides ?? []));
        const sourceHash = sha(`${clip.id}:${clip.webScene.path}`);
        const fps = view.timebase.fps;
        const span = BigInt(clip.durationMicros);
        const denomMicros = 1_000_000n * BigInt(fps.denominator);
        const frameCount = Math.max(1, Number((span * BigInt(fps.numerator) + denomMicros - 1n) / denomMicros));
        const frameHashes = Array.from({ length: frameCount }, (_, index) => sha(`${admissionId}:${index}`));
        const frameStartAt = (index: number) => String((BigInt(index) * denomMicros + BigInt(fps.numerator) - 1n) / BigInt(fps.numerator));
        const sampledTimesMicros = frameCount > 1 ? [frameStartAt(0), frameStartAt(frameCount - 1)] : [frameStartAt(0)];
        const sampledIndexes = frameCount > 1 ? [0, frameCount - 1] : [0];
        const samples = sampledIndexes.map((frameIndex, index) => ({
          timeMicros: sampledTimesMicros[index]!,
          frameIndex,
          sha256A: frameHashes[frameIndex]!,
          sha256B: frameHashes[frameIndex]!,
          equal: true,
        }));
        const key = {
          shotId: 'web-scene',
          sourceHash,
          props: clip.props,
          viewport: canvas,
          seed: clip.seed,
          handoffIn: clip.handoff,
          handoffOut: clip.handoff,
          codec: 'preferred',
          fps,
          durationMicros: clip.durationMicros,
          ...(clip.overrides ? { overrides: clip.overrides } : {}),
          webScene: { path: scene.path, sha256: scene.sha256, contextHash, overridesHash },
        };
        admissions.set(admissionId, { clipId: clip.id, canvasId: canvas.id, revision: view.revision, consumed: false, frameCount, frameHashes, sourceHash, scene, key });
        const locator = `.motion/webscene/${clip.id}-${canvas.id}.rgba`;
        return {
          clipId: clip.id,
          canvasId: canvas.id,
          revision: view.revision,
          scene,
          contextHash,
          overridesHash,
          admissionId,
          locator,
          sourceHash,
          frameCount,
          frameHashes,
          key,
          admission: {
            status: 'pass',
            algorithm: 'web-scene-admission-v1',
            sampledTimesMicros,
            orderA: sampledTimesMicros.map((_, index) => index),
            orderB: sampledTimesMicros.map((_, index) => sampledTimesMicros.length - 1 - index),
            samples,
            forbiddenApis: [],
            blockedRequests: [],
            consoleErrors: [],
            fontErrors: [],
            textOverflows: [],
          },
        };
      }
      case 'media_cache_ingest_v13': {
        const expected = envelope.expectedSessionId;
        if (typeof expected !== 'string' || !expected) return reject('VALIDATION_FAILED', 'expectedSessionId is required', { path: '/expectedSessionId' });
        if (expected !== sessionId) return reject('SESSION_CONFLICT', 'expected session id is not the active session', { expectedSessionId: expected });
        const view = project();
        if (input.expectedRevision !== view.revision) return reject('REVISION_CONFLICT', 'stale ingest', { expectedRevision: input.expectedRevision, actualRevision: view.revision });
        const admissionId = input.admissionId;
        if (typeof admissionId !== 'string' || !admissionId) return reject('WEB_SCENE_ADMISSION_REQUIRED', 'Web Scene ingest requires an admissionId', { path: '/admissionId' });
        const admission = admissions.get(admissionId);
        if (!admission || admission.consumed || admission.clipId !== input.clipId || admission.revision !== view.revision) {
          return reject('WEB_SCENE_ADMISSION_STALE', 'admission receipt does not match this clip/canvas/revision');
        }
        admission.consumed = true;
        const locator = String(input.locator);
        const cache = sha(`${locator}:${admissionId}`);
        // The native lane answers with the bound `MgCache` receipt (key + determinants
        // + frame budget + frame hashes), never with a bare acknowledgement.
        return {
          key: cache,
          determinants: { ...admission.key, sourceHash: admission.sourceHash },
          frameCount: admission.frameCount,
          relativePath: locator,
          encodedRelativePath: `.mg-cache/${cache.slice(7, 23)}/frames.mkv`,
          encodedCodec: 'ffv1',
          rawBytes: admission.frameCount * 64,
          encodedBytes: admission.frameCount * 64,
          frameHashes: admission.frameHashes,
          fallbacks: [],
          codecValidation: {},
        };
      }
      case 'motion_template_bake': {
        const expected = envelope.expectedSessionId;
        if (typeof expected !== 'string' || !expected) return reject('VALIDATION_FAILED', 'expectedSessionId is required', { path: '/expectedSessionId' });
        if (expected !== sessionId) return reject('SESSION_CONFLICT', 'expected session id is not the active session', { expectedSessionId: expected });
        const view = project();
        if (input.expectedRevision !== view.revision) return reject('REVISION_CONFLICT', 'stale template bake', { expectedRevision: input.expectedRevision, actualRevision: view.revision });
        const svgFrames = input.svgFrames;
        if (!Array.isArray(svgFrames) || !svgFrames.every((frame) => typeof frame === 'string')) {
          return reject('VALIDATION_FAILED', 'svgFrames must be an array of SVG strings', { path: '/svgFrames' });
        }
        const clip = view.tracks.flatMap((t) => t.clips).find((c) => c.id === input.clipId && c.type === 'mg');
        if (!clip || clip.type !== 'mg') return reject('NOT_FOUND', 'MG clip missing', { clipId: input.clipId });
        if (clip.shotId === 'web-scene' || clip.webScene) return reject('WEB_SCENE_REQUIRES_RENDER', 'Web Scene clips render through motion.webscene.render, not template bake', { path: '/clipId' });
        const canvas = view.canvases.find((c) => c.id === input.canvasId);
        if (!canvas) return reject('NOT_FOUND', 'canvas missing', { canvasId: input.canvasId });
        const fps = view.timebase.fps;
        const span = BigInt(clip.durationMicros);
        const denomMicros = 1_000_000n * BigInt(fps.denominator);
        const frameCount = Math.max(1, Number((span * BigInt(fps.numerator) + denomMicros - 1n) / denomMicros));
        if (frameCount < 1 || frameCount > 600) return reject('VALIDATION_FAILED', `template clip requires ${frameCount} frames; the bake budget is 1..=600`, { path: '/svgFrames' });
        if (svgFrames.length !== frameCount) return reject('VALIDATION_FAILED', `svgFrames has ${svgFrames.length} frames but the clip duration requires ${frameCount}`, { path: '/svgFrames' });
        const scripted = bakeQueue.shift() ?? options.templateBake;
        if (scripted?.fail) return reject(scripted.fail.code, scripted.fail.message, scripted.fail.data ?? {});
        if (scripted?.receipt !== undefined) return scripted.receipt;
        const cacheSeed = `${clip.id}:${canvas.id}:${view.revision}:${svgFrames.length}`;
        const cache = sha(cacheSeed);
        return {
          key: cache,
          determinants: {
            shotId: clip.shotId,
            sourceHash: sha(`${cacheSeed}:svgs`),
            props: clip.props,
            viewport: canvas,
            seed: clip.seed,
            handoffIn: clip.handoff,
            handoffOut: clip.handoff,
            codec: 'ffv1',
            fps,
            durationMicros: clip.durationMicros,
            ...(clip.overrides ? { overrides: clip.overrides } : {}),
          },
          frameCount,
          relativePath: `.analysis/providers/${cache.slice(7)}.rgba`,
          encodedRelativePath: `.mg-cache/${cache.slice(7, 23)}/frames.mkv`,
          encodedCodec: 'ffv1',
          rawBytes: frameCount * 64,
          encodedBytes: frameCount * 64,
          frameHashes: svgFrames.map((svg, index) => sha(`${cacheSeed}:${index}:${svg.length}`)),
          fallbacks: [],
          codecValidation: {},
        };
      }
      case 'motion_composite_compile': {
        const expected = envelope.expectedSessionId;
        if (typeof expected !== 'string' || !expected) return reject('VALIDATION_FAILED', 'expectedSessionId is required', { path: '/expectedSessionId' });
        if (expected !== sessionId) return reject('SESSION_CONFLICT', 'expected session id is not the active session', { expectedSessionId: expected });
        const view = project();
        if (input.expectedRevision !== view.revision) return reject('REVISION_CONFLICT', 'stale composite compile', { expectedRevision: input.expectedRevision, actualRevision: view.revision });
        const firstClip = view.tracks.flatMap((t) => t.clips)[0];
        const commands = firstClip
          ? [{ type: 'timeline.update_clip', clipId: firstClip.id, patch: { op: 'replace', path: '/name', value: firstClip.name } }]
          : [{ type: 'project.patch', patch: { operations: [{ op: 'replace', path: '/name', value: view.name }] } }];
        return {
          command: { commandId: input.commandId, expectedRevision: input.expectedRevision, body: { type: 'transaction.apply', mode: 'all_or_nothing', commands } },
          revision: view.revision,
          executed: false,
        };
      }
      case 'undo':
      case 'redo': {
        const type = command === 'undo' ? 'history.undo' : 'history.redo';
        const result = kernel!.applySync({ commandId: input.commandId as string, expectedRevision: input.expectedRevision as number, body: { type } });
        const error = fromKernel(result);
        if (error) return Promise.reject(error);
        return { commandResult: commandResult(project().revision, input.commandId as string, type), revisionEventEmitted: true };
      }
      case 'media_probe':
        try {
          const r = await kernel!.probeMedia(input.locator as string);
          return { ...r, probeBackend: 'ffprobe' };
        } catch (e) {
          return Promise.reject(e);
        }
      case 'media_import_probe': {
        if (!['footage', 'audio', 'image'].includes(input.kind as string)) return reject('VALIDATION_FAILED', 'kind must be footage|audio|image');
        try {
          const r = await kernel!.importAsset(input as never);
          return { asset: r.asset, probeBackend: 'ffprobe', commandResult: commandResult(r.revision, input.commandId as string, 'project.patch', 'import'), revisionEventEmitted: true };
        } catch (e) {
          return Promise.reject(e);
        }
      }
      case 'media_proxy_prepare': {
        const expected = envelope.expectedSessionId;
        if (typeof expected !== 'string' || !expected) return reject('VALIDATION_FAILED', 'expectedSessionId is required', { path: '/expectedSessionId' });
        if (expected !== sessionId) return reject('SESSION_CONFLICT', 'expected session id is not the active session', { expectedSessionId: expected });
        if (options.proxy?.fail) return reject(options.proxy.fail.code, options.proxy.fail.message, options.proxy.fail.data ?? {});
        const locator = input.locator as string;
        const maxWidth = input.maxWidth as number | undefined;
        if (maxWidth !== undefined && (!Number.isInteger(maxWidth) || maxWidth < 2 || maxWidth > 8192)) return reject('VALIDATION_FAILED', 'maxWidth must be an integer in 2..=8192', { path: '/maxWidth' });
        const expectedHash = envelope.expectedSourceHash;
        if ('expectedSourceHash' in envelope && typeof expectedHash !== 'string') return reject('VALIDATION_FAILED', 'expectedSourceHash must be a string', { path: '/expectedSourceHash' });
        if (expectedHash !== undefined && !SHA256_HASH.test(expectedHash)) return reject('INVALID_HASH', 'expectedSourceHash must be a canonical sha256 hash');
        // Admit the source through the same session that passed the envelope check.
        const owner = kernel!;
        const sourceRevision = project().revision;
        const source = await owner.probeMedia(locator);
        if (expectedHash !== undefined && source.contentHash !== expectedHash) return reject('SOURCE_CHANGED', 'admitted source bytes differ from the imported checksum');
        if (options.proxy?.receipt !== undefined) return options.proxy.receipt;
        const key = createHash('sha256').update(`${source.contentHash}:${maxWidth ?? 'full'}`).digest('hex').slice(0, 16);
        const relativePath = `.proxies/${key}.mp4`;
        const receipt = { relativePath, contentHash: `sha256:${createHash('sha256').update(relativePath).digest('hex')}`, encoder: 'h264_videotoolbox', fallbacks: [] as unknown[] };
        owner.setVolumeFile(relativePath, { contentHash: receipt.contentHash, probe: { ...source.probe, streams: source.probe.streams.map((s) => (s.kind === 'video' ? { ...s, codec: 'h264', width: Math.min(s.width ?? 0, maxWidth ?? s.width ?? 0) } : s)) } });
        proxies.push({ locator, relativePath, maxWidth: maxWidth ?? null, sessionId: expected, revision: sourceRevision });
        return receipt;
      }
      case 'render_frame': {
        const width = 4;
        const height = 2;
        const rgba = Buffer.alloc(width * height * 4, 0x7f).toString('base64');
        return { revision: project().revision, timeMicros: input.timeMicros, width, height, rgbaHash: `sha256:${'b'.repeat(64)}`, rgbaLocator: '.analysis/frame.rgba', rgbaBase64: rgba, colorSpace: 'sRGB', alphaMode: 'straight', pipeline: 'preview-frame-export-shared' };
      }
      case 'start_exports': {
        const token = envelope.snapshotToken;
        const pinned = token === undefined ? undefined : pins.get(token);
        if (token !== undefined && !pinned) return reject('SNAPSHOT_EXPIRED', 'unknown render pin');
        if (pinned && pinned.sessionId !== sessionId) return reject('SESSION_CONFLICT', 'pin belongs to another session');
        const revision = project().revision;
        if (input.expectedRevision !== revision || (pinned && pinned.pin.revision !== revision)) return reject('REVISION_CONFLICT', 'stale export', { expectedRevision: input.expectedRevision, actualRevision: revision });
        const specs = input.exports as Array<Record<string, unknown>>;
        for (const spec of specs) {
          for (const key of Object.keys(spec)) if (!EXPORT_KEYS.has(key)) return reject('VALIDATION_FAILED', `unknown field \`${key}\``);
          if (pinned && ((spec.canvasId !== undefined && spec.canvasId !== pinned.pin.canvasId) || (spec.variantId !== undefined && spec.variantId !== pinned.pin.variantId))) return reject('SNAPSHOT_MISMATCH', 'export selector differs from the pin');
          if (typeof spec.startMicros !== 'string' || typeof spec.endMicros !== 'string') return reject('VALIDATION_FAILED', 'times must be decimal strings');
          const ext = String(spec.locator).split('.').pop();
          const profile = (spec.profile as string | undefined) ?? 'ffv1';
          if (profile === 'ffv1' ? ext !== 'mkv' : !['mkv', 'mp4', 'mov'].includes(ext ?? '')) return reject('INVALID_EXPORT', 'invalid, existing or colliding matrix output/range');
          const span = Number(spec.endMicros) - Number(spec.startMicros);
          if (span <= 0) return reject('INVALID_EXPORT', 'export requires a nonnegative positive range');
          const limit = options.maxExportSeconds ?? 3600;
          if (span > limit * 1_000_000) return reject('RESOURCE_LIMIT', `export exceeds configured${limit}s duration limit`);
        }
        const ids = specs.map((spec) => {
          const jobId = `job-${++jobSeq}`;
          const state = { jobId, projectId: project().id, revision: project().revision, locator: spec.locator, state: 'QUEUED', phase: 'queued', completedFrames: 0, totalFrames: 0, renderProgress: 0 };
          jobs.set(jobId, state);
          emit('nle://job-progress', state);
          return jobId;
        });
        return { jobIds: ids, revision, ...(pinned ? { snapshotToken: token, snapshotHash: pinned.pin.snapshotHash } : {}) };
      }
      case 'job_status': {
        const job = jobs.get(input.jobId as string);
        if (!job) return reject('NOT_FOUND', 'unknown or expired job');
        return structuredClone(job);
      }
      default:
        return reject('UNSUPPORTED', command);
    }
  };

  const listen: Listen = async (event, handler) => {
    const set = handlers.get(event) ?? new Set();
    set.add(handler);
    handlers.set(event, set);
    return () => set.delete(handler);
  };

  /** Advance a job as the export worker would, emitting `nle://job-progress`. */
  const progress = (jobId: string, patch: Record<string, unknown>, silent = false) => {
    const job = { ...jobs.get(jobId)!, ...patch };
    jobs.set(jobId, job);
    if (!silent) emit('nle://job-progress', job);
  };

  /** Another writer (agent / CLI) commits through the same session. */
  const external = (body: EditorCommand['body']) => {
    const commandId = `eeeeeeee-0000-4000-8000-${(++jobSeq).toString(16).padStart(12, '0')}`;
    const result = kernel!.applySync({ commandId, expectedRevision: project().revision, body });
    if (!result.ok) throw new Error(result.error.message);
    commandResult(result.revision, commandId, body.type);
    return result.revision;
  };

  /** Another program rewrites a project file on disk (content and hash change); the session's own save record stays stale. */
  const externalWrite = (locator: string, project?: Project) => {
    if (project) disk[locator] = structuredClone(project);
    else if (disk[locator]) disk[locator] = { ...structuredClone(disk[locator]!), name: `${disk[locator]!.name}（外部改写）` };
    return diskHash(locator);
  };

  return {
    invoke,
    listen,
    calls,
    progress,
    external,
    externalWrite,
    emit,
    disk,
    diskHash,
    proxies,
    sessionId: () => sessionId,
    project: () => (kernel ? project() : null),
    setFile: (locator: string, file: MockMediaFile | null) => kernel!.setVolumeFile(locator, file),
    listenerCount: (event: string) => handlers.get(event)?.size ?? 0,
  };
}

export async function admitRenderPin(native: ReturnType<typeof nativeDouble>, canvasId = native.project()!.canvases[0].id, variantId?: string): Promise<RenderPin> {
  const raw = await native.invoke('get_snapshot', { input: {
    includeSessionId: true,
    pinRender: { expectedSessionId: native.sessionId(), expectedRevision: native.project()!.revision, canvasId },
    ...(variantId === undefined ? {} : { variantId }),
  } });
  return (raw as { renderPin: RenderPin }).renderPin;
}

export const ids = () => {
  let n = 0;
  return () => `aaaaaaaa-0000-4000-8000-${(++n).toString(16).padStart(12, '0')}`;
};

export const settle = async (rounds = 3) => {
  for (let i = 0; i < rounds; i += 1) await new Promise((r) => setTimeout(r, 0));
};
