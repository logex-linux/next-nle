/**
 * Strict double of Agent A's native Tauri commands (SYNC-20261208-A02 + M2
 * capture/audit, export profiles/limits). Rejects what serde(deny_unknown_fields)
 * would, requires decimal-string times and the outer `input` envelope, answers
 * unknown commands the way Tauri does (a plain string), and emits
 * `nle://revision` / `nle://job-progress`. Semantics come from MockBridge.
 */
import type { EditorCommand, Project } from '@next-nle/contracts';
import { MockBridge, type MockMediaFile } from '../../src/bridge/mock-bridge';
import type { Invoke, Listen } from '../../src/bridge/tauri-bridge';

type Input = Record<string, unknown>;

const DTO: Record<string, { required: string[]; optional?: string[] }> = {
  project_create: { required: ['projectRoot', 'project'] },
  project_open: { required: ['projectRoot', 'locator'] },
  project_save: { required: ['locator', 'expectedRevision'], optional: ['expectedContentHash'] },
  get_snapshot: { required: [], optional: ['variantId'] },
  dispatch: { required: ['command'] },
  dispatch_batch: { required: ['commandId', 'expectedRevision', 'commands'] },
  undo: { required: ['commandId', 'expectedRevision'] },
  redo: { required: ['commandId', 'expectedRevision'] },
  media_probe: { required: ['locator'] },
  media_import_probe: { required: ['locator', 'assetId', 'kind', 'commandId', 'expectedRevision'] },
  render_frame: { required: ['timeMicros'], optional: ['variantId', 'canvasId'] },
  start_exports: { required: ['expectedRevision', 'exports'] },
  job_status: { required: ['jobId'] },
  capture_motion_window: { required: [], optional: ['clipId', 'startMicros', 'endMicros', 'timesMicros', 'autoMg', 'sampleCount', 'columns', 'thumbnailWidth', 'variantId', 'canvasId', 'expectedRevision'] },
  quality_audit: { required: [], optional: ['capture', 'exportLocator', 'exportProfile', 'exportStartMicros', 'exportAudioEndMicros', 'exportTimesMicros', 'subjectBox', 'maxLayoutJump', 'maxSubjectOverlap'] },
};
const EXPORT_KEYS = new Set(['locator', 'startMicros', 'endMicros', 'variantId', 'canvasId', 'voiceIntervals', 'profile']);
const DECIMAL = /^-?(0|[1-9][0-9]*)$/;

export interface NativeDoubleOptions {
  /** Project already activated by the shell at startup (default: none). */
  open?: Project;
  /** Files present under the project root, keyed by locator. */
  files?: Record<string, MockMediaFile>;
  /** Project files on disk, keyed by locator. */
  projectFiles?: Record<string, Project>;
  /** Backend export duration limit in seconds (default 3600, as in A's M2 ExportLimits). */
  maxExportSeconds?: number;
  /** Commands the shell does not register. */
  unregistered?: string[];
}

export function nativeDouble(options: NativeDoubleOptions = {}) {
  const volumeFor = (p: Project) => ({
    ...Object.fromEntries(p.assets.filter((a) => a.probe).map((a) => [a.relativePath, { contentHash: a.contentHash, probe: a.probe! }])),
    ...(options.files ?? {}),
  });
  let kernel: MockBridge | null = options.open ? new MockBridge(options.open, { volume: volumeFor(options.open) }) : null;
  let root = '/Users/test/Movies/launch';
  let saved: { revision: number; locator: string; contentHash: string } | null = null;
  const disk: Record<string, Project> = { ...(options.projectFiles ?? {}) };
  const calls: Array<{ command: string; input: Input }> = [];
  const handlers = new Map<string, Set<(e: { payload: unknown }) => void>>();
  const jobs = new Map<string, Record<string, unknown>>();
  let jobSeq = 0;
  let saveSeq = 0;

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

  const invoke: Invoke = async (command, args) => {
    if (!args || typeof args !== 'object' || !('input' in args)) return Promise.reject('invalid args `input` for command `' + command + '`: command missing required key input');
    if (!DTO[command] || options.unregistered?.includes(command)) return Promise.reject(`command ${command} not found`);
    const input = args.input;
    calls.push({ command, input: structuredClone(input) });
    const invalid = check(command, input);
    if (invalid) return reject('VALIDATION_FAILED', invalid, { path: '/input' });
    const needSession = command !== 'project_create' && command !== 'project_open';
    if (needSession && !kernel) return reject('NOT_FOUND', 'no project open', { path: '/project' });

    switch (command) {
      case 'project_create':
      case 'project_open': {
        if (kernel && (!saved || saved.revision !== project().revision)) return reject('TRANSACTION_CONFLICT', 'save current project before replacing the active session', { path: '/project' });
        const source = command === 'project_create' ? (input.project as Project) : disk[input.locator as string];
        if (!source) return reject('IO_ERROR', 'No such file or directory (os error 2)', { path: '/file' });
        root = input.projectRoot as string;
        kernel = new MockBridge(structuredClone(source), { volume: volumeFor(source) });
        saved = command === 'project_open' ? { revision: project().revision, locator: input.locator as string, contentHash: `sha256:${'a'.repeat(64)}` } : null;
        revisionEvent(project().revision, null, command === 'project_create' ? 'create' : 'open');
        return { projectId: project().id, projectRoot: root, project: structuredClone(project()), revision: project().revision, saved: saved ? { locator: saved.locator, contentHash: saved.contentHash } : null, revisionEventEmitted: true };
      }
      case 'project_save': {
        if (input.expectedRevision !== project().revision) return reject('REVISION_CONFLICT', 'stale save', { expectedRevision: input.expectedRevision, actualRevision: project().revision });
        const locator = input.locator as string;
        if (saved && saved.locator === locator && input.expectedContentHash !== undefined && input.expectedContentHash !== saved.contentHash) return reject('SOURCE_CHANGED', 'project file changed on disk', { path: '/file' });
        disk[locator] = structuredClone(project());
        saved = { revision: project().revision, locator, contentHash: `sha256:${(++saveSeq).toString(16).padStart(64, '0')}` };
        return { relativePath: locator, contentHash: saved.contentHash, revision: saved.revision };
      }
      case 'get_snapshot':
        return snapshot();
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
    revisionEvent(project().revision, commandId);
    return result.revision;
  };

  return {
    invoke,
    listen,
    calls,
    progress,
    external,
    emit,
    disk,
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
