/**
 * Strict double of Agent A's native Tauri commands (SYNC-20261208-A02 + M2
 * capture/audit, export profiles/limits, SYNC-20261213-C06-PROXY). Rejects what
 * serde(deny_unknown_fields) would, requires decimal-string times and the outer
 * `input` envelope, answers unknown commands the way Tauri does (a plain
 * string), and emits `nle://revision` / `nle://job-progress`. Semantics come
 * from MockBridge.
 *
 * Session identity follows the native shell: every activation (startup, open,
 * create) gets a fresh opaque `sessionId`, exposed only through the
 * `get_snapshot({ includeSessionId: true })` opt-in, and `media_proxy_prepare`
 * requires it in the outer `expectedSessionId` envelope, while `project_save`
 * accepts it optionally (C-approved) — present means "only against this
 * session", absent keeps the legacy save. Project-file content
 * hashes are derived from the bytes on the double's disk, so a stale
 * `expectedContentHash` is refused exactly like the native checksum guard.
 */
import { createHash } from 'node:crypto';
import type { EditorCommand, Project } from '@next-nle/contracts';
import { MockBridge, type MockMediaFile } from '../../src/bridge/mock-bridge';
import type { Invoke, Listen } from '../../src/bridge/tauri-bridge';

type Input = Record<string, unknown>;
type Args = { input?: Input; expectedSessionId?: unknown };

const DTO: Record<string, { required: string[]; optional?: string[] }> = {
  project_create: { required: ['projectRoot', 'project'] },
  project_open: { required: ['projectRoot', 'locator'] },
  project_save: { required: ['locator', 'expectedRevision'], optional: ['expectedContentHash'] },
  get_snapshot: { required: [], optional: ['variantId', 'includeSessionId'] },
  dispatch: { required: ['command'] },
  dispatch_batch: { required: ['commandId', 'expectedRevision', 'commands'] },
  undo: { required: ['commandId', 'expectedRevision'] },
  redo: { required: ['commandId', 'expectedRevision'] },
  media_probe: { required: ['locator'] },
  media_import_probe: { required: ['locator', 'assetId', 'kind', 'commandId', 'expectedRevision'] },
  media_proxy_prepare: { required: ['locator'], optional: ['maxWidth'] },
  render_frame: { required: ['timeMicros'], optional: ['variantId', 'canvasId'] },
  start_exports: { required: ['expectedRevision', 'exports'] },
  job_status: { required: ['jobId'] },
  capture_motion_window: { required: [], optional: ['clipId', 'startMicros', 'endMicros', 'timesMicros', 'autoMg', 'sampleCount', 'columns', 'thumbnailWidth', 'variantId', 'canvasId', 'expectedRevision'] },
  quality_audit: { required: [], optional: ['capture', 'exportLocator', 'exportProfile', 'exportStartMicros', 'exportAudioEndMicros', 'exportTimesMicros', 'subjectBox', 'maxLayoutJump', 'maxSubjectOverlap'] },
};
/** Native commands that require the outer activation envelope. */
const ENVELOPE_COMMANDS = new Set(['media_proxy_prepare']);
/** Native commands that accept the outer activation envelope optionally. */
const OPTIONAL_ENVELOPE_COMMANDS = new Set(['project_save']);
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
  const proxies: Array<{ locator: string; relativePath: string; maxWidth: number | null; sessionId: string; revision: number }> = [];
  let jobSeq = 0;

  const reject = (code: string, message: string, data: Record<string, unknown> = {}) => Promise.reject({ code, message, data, retryable: false });
  const project = () => (kernel as unknown as { project: Project }).project;
  const emit = (event: string, payload: unknown) => handlers.get(event)?.forEach((h) => h({ payload }));
  const revisionEvent = (revision: number, commandId: string | null, reason = 'dispatch') => emit('nle://revision', { projectId: project().id, revision, commandId, reason, event: commandId ? { commandId, revision, commandType: 'x' } : null });
  const snapshot = () => ({ project: structuredClone(project()), revision: project().revision, projectId: project().id, projectRoot: root });
  const fromKernel = (result: ReturnType<MockBridge['applySync']>) => (result.ok ? null : { ...result.error, data: result.error.data ?? {}, retryable: false });

  function check(command: string, input: Input): string | null {
    const spec = DTO[command]!;
    for (const key of Object.keys(input)) if (![...spec.required, ...(spec.optional ?? [])].includes(key)) return `unknown field \`${key}\``;
    for (const key of spec.required) if (!(key in input)) return `missing field \`${key}\``;
    for (const key of ['timeMicros', 'startMicros', 'endMicros', 'exportStartMicros', 'exportAudioEndMicros']) {
      if (key in input && (typeof input[key] !== 'string' || !DECIMAL.test(input[key] as string))) return `${key} must be a decimal string`;
    }
    for (const key of ['expectedRevision']) if (key in input && !Number.isInteger(input[key])) return `${key} must be an integer`;
    return null;
  }

  const invoke = (async (command: string, rawArgs: { input: Input }) => {
    const args = rawArgs as Args;
    if (!args || typeof args !== 'object' || !('input' in args)) return Promise.reject('invalid args `input` for command `' + command + '`: command missing required key input');
    if (!DTO[command] || options.unregistered?.includes(command)) return Promise.reject(`command ${command} not found`);
    const input = args.input as Input;
    const envelope: Record<string, unknown> = {};
    for (const key of Object.keys(args)) if (key !== 'input') envelope[key] = (args as Record<string, unknown>)[key];
    calls.push({ command, input: structuredClone(input), envelope: structuredClone(envelope) });
    const invalid = check(command, input);
    if (invalid) return reject('VALIDATION_FAILED', invalid, { path: '/input' });
    for (const key of Object.keys(envelope)) {
      if (key !== 'expectedSessionId' || (!ENVELOPE_COMMANDS.has(command) && !OPTIONAL_ENVELOPE_COMMANDS.has(command))) return reject('VALIDATION_FAILED', `unknown envelope field \`${key}\``, { path: `/${key}` });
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
        revisionEvent(project().revision, null, command === 'project_create' ? 'create' : 'open');
        return { projectId: project().id, projectRoot: root, project: structuredClone(project()), revision: project().revision, saved: saved ? { locator: saved.locator, contentHash: saved.contentHash } : null, revisionEventEmitted: true };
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
      case 'get_snapshot':
        return input.includeSessionId === true ? { ...snapshot(), sessionId } : snapshot();
      case 'dispatch': {
        const cmd = input.command as EditorCommand;
        const result = kernel!.applySync(cmd);
        const error = fromKernel(result);
        if (error) return Promise.reject(error);
        revisionEvent(project().revision, cmd.commandId);
        return { commandResult: { event: { commandId: cmd.commandId, revision: project().revision, commandType: cmd.body.type }, revision: project().revision }, revisionEventEmitted: true };
      }
      case 'undo':
      case 'redo': {
        const result = kernel!.applySync({ commandId: input.commandId as string, expectedRevision: input.expectedRevision as number, body: { type: command === 'undo' ? 'history.undo' : 'history.redo' } });
        const error = fromKernel(result);
        if (error) return Promise.reject(error);
        revisionEvent(project().revision, input.commandId as string);
        return { commandResult: { event: null, revision: project().revision }, revisionEventEmitted: true };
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
          revisionEvent(r.revision, input.commandId as string, 'import');
          return { asset: r.asset, probeBackend: 'ffprobe', commandResult: { event: { commandId: input.commandId, revision: r.revision }, revision: r.revision }, revisionEventEmitted: true };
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
        // Confined admission: the source must exist in the active session's project root.
        const source = await kernel!.probeMedia(locator);
        if (options.proxy?.receipt !== undefined) return options.proxy.receipt;
        const key = createHash('sha256').update(`${source.contentHash}:${maxWidth ?? 'full'}`).digest('hex').slice(0, 16);
        const relativePath = `.proxies/${key}.mp4`;
        const receipt = { relativePath, contentHash: `sha256:${createHash('sha256').update(relativePath).digest('hex')}`, encoder: 'h264_videotoolbox', fallbacks: [] as unknown[] };
        kernel!.setVolumeFile(relativePath, { contentHash: receipt.contentHash, probe: { ...source.probe, streams: source.probe.streams.map((s) => (s.kind === 'video' ? { ...s, codec: 'h264', width: Math.min(s.width ?? 0, maxWidth ?? s.width ?? 0) } : s)) } });
        // A proxy is a derived artifact: no revision event, no project or asset change.
        proxies.push({ locator, relativePath, maxWidth: maxWidth ?? null, sessionId, revision: project().revision });
        return receipt;
      }
      case 'render_frame': {
        const width = 4;
        const height = 2;
        const rgba = Buffer.alloc(width * height * 4, 0x7f).toString('base64');
        return { revision: project().revision, timeMicros: input.timeMicros, width, height, rgbaHash: `sha256:${'b'.repeat(64)}`, rgbaLocator: '.analysis/frame.rgba', rgbaBase64: rgba, colorSpace: 'sRGB', alphaMode: 'straight', pipeline: 'preview-frame-export-shared' };
      }
      case 'start_exports': {
        if (input.expectedRevision !== project().revision) return reject('REVISION_CONFLICT', 'stale export', { expectedRevision: input.expectedRevision, actualRevision: project().revision });
        const specs = input.exports as Array<Record<string, unknown>>;
        for (const spec of specs) {
          for (const key of Object.keys(spec)) if (!EXPORT_KEYS.has(key)) return reject('VALIDATION_FAILED', `unknown field \`${key}\``);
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
        return { jobIds: ids, revision: project().revision };
      }
      case 'job_status': {
        const job = jobs.get(input.jobId as string);
        if (!job) return reject('NOT_FOUND', 'unknown or expired job');
        return structuredClone(job);
      }
      default:
        return reject('UNSUPPORTED', command);
    }
  }) as Invoke;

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
    revisionEvent(project().revision, commandId);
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

export const ids = () => {
  let n = 0;
  return () => `aaaaaaaa-0000-4000-8000-${(++n).toString(16).padStart(12, '0')}`;
};

export const settle = async (rounds = 3) => {
  for (let i = 0; i < rounds; i += 1) await new Promise((r) => setTimeout(r, 0));
};
