/**
 * Strict double of the M3 Sprint 1 perception native surface
 * (C01 §"macOS capability, analysis and trusted ingest", §"RPC/UI thinness").
 *
 * It stands in for the native shell the way `helpers/native-double.ts` does for
 * the M2 commands, and it enforces exactly what the frozen contract says the
 * shell must enforce, so the frontend lane can prove its own obligations:
 *
 *  - every perception call is `invoke(name, { input, expectedSessionId,
 *    contractVersion })` with exactly those three keys and an explicit `1.2.0`
 *    surface (the legacy commands keep their historical envelope);
 *  - a call from a non-active session is `SESSION_CONFLICT`, never a retarget;
 *  - `perception.runs.analyze` answers `{run, runHandle}` and registers a
 *    bounded server-side receipt bound to session, project, revision, canvas,
 *    selection and the exact run bytes;
 *  - `perception.runs.record` is the only lane that materializes a run: it
 *    wraps exactly one `EditorCommand` under `input.command`, checks the
 *    session-confined `1.2.0` envelope, must carry the admitted handle, is
 *    consumed on success and rejects a tampered payload, a stale source or a
 *    second consume. The legacy `dispatch` route never records a run;
 *  - the record answer is the authoritative snapshot itself, so `get_snapshot`
 *    and the record receipt are one source, never two copies.
 *
 * Command names are the documented expectations, not taken from the client, so
 * a renamed command fails loudly in `m3-perception-native.test.ts`.
 */
import { createHash } from 'node:crypto';
import type {
  CueSfxSuggestion,
  EditorCommand,
  PerceptionCapabilities,
  PerceptionRun,
  PerceptionRunResult,
  Project,
  VariantMatrixResult,
  VariantSelection,
} from '@next-nle/contracts';

export const PERCEPTION_COMMAND_NAMES = {
  capabilities: 'perception_capabilities_get',
  analyzeRun: 'perception_runs_analyze',
  suggestCues: 'perception_cues_suggest',
  evaluateMatrix: 'perception_variants_evaluate_matrix',
} as const;

/**
 * The dedicated v1.2 admitted-run lane. Its `input` is `{command: EditorCommand}`
 * (or the flat params the native wrapper also normalizes) and its answer is the
 * authoritative snapshot — never a self-echo of the command.
 */
export const PERCEPTION_RECORD_COMMAND = 'perception_runs_record';

const PERCEPTION = new Set<string>([...Object.values(PERCEPTION_COMMAND_NAMES), PERCEPTION_RECORD_COMMAND, 'dispatch_v12']);
/** `perception_envelope`: `{ input, expectedSessionId, contractVersion }` and nothing else. */
const PERCEPTION_ENVELOPE_KEYS = new Set(['expectedSessionId', 'contractVersion']);
/** The legacy commands keep their historical envelope keys (no v1.2 surface gate). */
const LEGACY_ENVELOPE_KEYS = new Set(['expectedSessionId', 'contractVersion', 'includeSessionId', 'snapshotToken']);
const DECIMAL = /^-?(0|[1-9][0-9]*)$/;
const BACKENDS = new Set(['rgba-edge-saliency-v1', 'apple-vision', 'coreml']);

type Input = Record<string, unknown>;

/** Canonical JSON (sorted keys) so the receipt binds the exact bytes it admitted. */
function canonical(value: unknown): string {
  if (value === null || typeof value !== 'object') return JSON.stringify(value);
  if (Array.isArray(value)) return `[${value.map(canonical).join(',')}]`;
  const entries = Object.entries(value as Record<string, unknown>).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
  return `{${entries.map(([k, v]) => `${JSON.stringify(k)}:${canonical(v)}`).join(',')}}`;
}

const digest = (value: unknown) => `sha256:${createHash('sha256').update(canonical(value), 'utf8').digest('hex')}`;

export interface PerceptionDoubleOptions {
  project: Project;
  sessionId?: string;
  projectRoot?: string;
  capabilities?: PerceptionCapabilities;
  run?: PerceptionRunResult;
  suggestions?: CueSfxSuggestion[];
  /** Matrix answer, or a structured rejection the shell would emit. */
  matrix?: VariantMatrixResult | { reject: { code: string; message: string; data?: Record<string, unknown> } };
  /** Commands the shell does not register (a build without the perception lane). */
  unregistered?: string[];
}

interface HandleReceipt {
  sessionId: string;
  projectId: string;
  revision: number;
  runHash: string;
  consumed: boolean;
}

export interface PerceptionCall {
  command: string;
  input: Input;
  envelope: Record<string, unknown>;
}

export function perceptionDouble(options: PerceptionDoubleOptions) {
  const root = options.projectRoot ?? '/Users/test/Movies/m3';
  const session = options.sessionId ?? 'session-m3-1';
  let project = structuredClone(options.project);
  let revision = project.revision;
  const calls: PerceptionCall[] = [];
  /** Exact `quality_audit`-style inputs are not used here; dispatched record bodies are. */
  const dispatched: EditorCommand[] = [];
  const handles = new Map<string, HandleReceipt>();
  let handleSeq = 0;

  const reject = (code: string, message: string, data: Record<string, unknown> = {}) =>
    Promise.reject({ code, message, data, retryable: false });

  const currentRun = (): PerceptionRunResult => structuredClone(options.run ?? ({ run: undefined, runHandle: '' } as unknown as PerceptionRunResult));

  function selectionOf(raw: unknown): VariantSelection | null {
    if (!raw || typeof raw !== 'object') return null;
    const s = raw as { kind?: unknown; variantId?: unknown; variantIds?: unknown };
    if (s.kind === 'base') return { kind: 'base' };
    if (s.kind === 'single' && typeof s.variantId === 'string' && s.variantId) return { kind: 'single', variantId: s.variantId };
    if (s.kind === 'matrix' && Array.isArray(s.variantIds) && s.variantIds.length > 0) {
      const ids = s.variantIds.filter((id): id is string => typeof id === 'string' && id.length > 0);
      if (ids.length !== s.variantIds.length || new Set(ids).size !== ids.length) return null;
      return { kind: 'matrix', variantIds: ids as [string, ...string[]] };
    }
    return null;
  }

  const snapshot = (includeSessionId: boolean) => ({
    project: structuredClone(project),
    revision,
    projectId: project.id,
    projectRoot: root,
    ...(includeSessionId ? { sessionId: session } : {}),
  });

  function recordRun(command: EditorCommand): unknown {
    if (command.expectedRevision !== revision) {
      return reject('REVISION_CONFLICT', 'stale record', { expectedRevision: command.expectedRevision, actualRevision: revision });
    }
    const body = command.body as { type: string; run?: PerceptionRun; runHandle?: string };
    const receipt = typeof body.runHandle === 'string' ? handles.get(body.runHandle) : undefined;
    if (!receipt) return reject('RUN_HANDLE_UNKNOWN', 'no such admitted run handle');
    if (receipt.consumed) return reject('RUN_HANDLE_CONSUMED', 'admitted run handle was already recorded');
    if (receipt.sessionId !== session || receipt.projectId !== project.id) return reject('SESSION_CONFLICT', 'admitted run belongs to another activation');
    if (receipt.revision !== revision) return reject('RUN_STALE_SOURCE', 'admitted run belongs to another source revision; rerun analysis');
    if (!body.run || digest(body.run) !== receipt.runHash) return reject('RUN_PAYLOAD_MISMATCH', 'run bytes differ from the admitted payload');
    if (project.perceptionRuns?.some((run) => run.id === body.run!.id)) return reject('VALIDATION_FAILED', 'run id already recorded');
    // One commit, one history entry: the receipt is consumed only after the single
    // materialization, and the run is cloned so the caller's bytes cannot alias the project.
    receipt.consumed = true;
    project = { ...project, revision: revision + 1, perceptionRuns: [...(project.perceptionRuns ?? []), structuredClone(body.run)] };
    revision = project.revision;
    dispatched.push(structuredClone(command));
    return {
      commandResult: { event: { commandId: command.commandId, revision, commandType: body.type }, revision },
      revisionEventEmitted: true,
      // The authoritative snapshot: the same project `get_snapshot` reads, never a second copy.
      // `perception_runs_record` never carries a session opt-in; the envelope already confined it.
      ...snapshot(false),
    };
  }

  /** `runs_record_command`: normalize the wrapper input into one `EditorCommand`, or fail closed. */
  function runsRecordCommand(input: Input): EditorCommand | { code: string; message: string; data: Record<string, unknown> } {
    const fail = (message: string, path: string) => ({ code: 'VALIDATION_FAILED', message, data: { path } });
    let raw: unknown;
    if (input.command !== undefined) {
      raw = input.command;
    } else {
      const missing = (name: string) => (input[name] === undefined ? fail(`${name} is required`, `/${name}`) : undefined);
      for (const name of ['commandId', 'expectedRevision', 'run', 'runHandle']) {
        const error = missing(name);
        if (error) return error;
      }
      raw = {
        commandId: input.commandId,
        expectedRevision: input.expectedRevision,
        body: { type: 'perception.runs.record', run: input.run, runHandle: input.runHandle },
      };
    }
    if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return fail('command must be an object', '/command');
    const command = raw as { commandId?: unknown; expectedRevision?: unknown; body?: { type?: unknown; run?: unknown; runHandle?: unknown } };
    if (!command.body || typeof command.body !== 'object') return fail('command body is required', '/command/body');
    // The admitted-run lane accepts nothing but this one body: no other command can ride it.
    if (command.body.type !== 'perception.runs.record') return fail('perception_runs_record only accepts perception.runs.record', '/command/body/type');
    if (typeof command.body.runHandle !== 'string' || command.body.runHandle.length === 0) return fail('runHandle is required', '/command/body/runHandle');
    if (!command.body.run || typeof command.body.run !== 'object') return fail('run is required', '/command/body/run');
    if (!Number.isInteger(command.expectedRevision)) return fail('expectedRevision is required', '/command/expectedRevision');
    if (typeof command.commandId !== 'string' || command.commandId.length === 0) return fail('commandId is required', '/command/commandId');
    return command as EditorCommand;
  }

  const invoke = async (command: string, args: Record<string, unknown>): Promise<unknown> => {
    if (!args || typeof args !== 'object' || !('input' in args)) return Promise.reject('invalid args `input` for command `' + command + '`: command missing required key input');
    if (options.unregistered?.includes(command)) return Promise.reject(`command ${command} not found`);
    const { input, ...envelope } = args as { input: Input } & Record<string, unknown>;
    calls.push({ command, input: structuredClone(input), envelope: structuredClone(envelope) });
    const perception = PERCEPTION.has(command);
    const allowedEnvelope = perception ? PERCEPTION_ENVELOPE_KEYS : LEGACY_ENVELOPE_KEYS;
    for (const key of Object.keys(envelope)) {
      if (!allowedEnvelope.has(key)) return reject('VALIDATION_FAILED', `unknown envelope field \`${key}\``, { path: `/${key}` });
    }
    if (perception) {
      if (typeof envelope.expectedSessionId !== 'string' || !envelope.expectedSessionId) return reject('VALIDATION_FAILED', 'expectedSessionId is required', { path: '/expectedSessionId' });
      if (envelope.contractVersion !== '1.2.0') return reject('VALIDATION_FAILED', 'perception commands require contractVersion 1.2.0', { path: '/contractVersion' });
      if (envelope.expectedSessionId !== session) return reject('SESSION_CONFLICT', 'expected session id is not the active session', { expectedSessionId: envelope.expectedSessionId });
    }
    switch (command) {
      case PERCEPTION_COMMAND_NAMES.capabilities: {
        if (Object.keys(input).length > 0) return reject('VALIDATION_FAILED', 'capabilities takes no arguments');
        if (!options.capabilities) return reject('UNSUPPORTED', 'perception capabilities unavailable');
        return structuredClone(options.capabilities);
      }
      case PERCEPTION_COMMAND_NAMES.analyzeRun: {
        const allowed = new Set(['expectedRevision', 'analysisMicros', 'windowTimesMicros', 'canvasId', 'backend', 'selection']);
        for (const key of Object.keys(input)) if (!allowed.has(key)) return reject('VALIDATION_FAILED', `unknown field \`${key}\``);
        if (!Number.isInteger(input.expectedRevision)) return reject('VALIDATION_FAILED', 'expectedRevision must be an integer');
        if (input.expectedRevision !== revision) return reject('REVISION_CONFLICT', 'stale analysis', { expectedRevision: input.expectedRevision, actualRevision: revision });
        if (typeof input.analysisMicros !== 'string' || !DECIMAL.test(input.analysisMicros)) return reject('VALIDATION_FAILED', 'analysisMicros must be a decimal string');
        if (input.windowTimesMicros !== undefined) {
          if (!Array.isArray(input.windowTimesMicros) || input.windowTimesMicros.length < 2 || input.windowTimesMicros.some((value) => typeof value !== 'string' || !DECIMAL.test(value))) return reject('VALIDATION_FAILED', 'windowTimesMicros must be canonical decimal strings');
        }
        const selection = selectionOf(input.selection);
        if (!selection) return reject('VALIDATION_FAILED', 'selection must be base | single | matrix (ordered, unique, non-empty)');
        if (input.canvasId !== undefined && !project.canvases.some((c) => c.id === input.canvasId)) return reject('NOT_FOUND', 'canvas missing');
        if (input.backend !== undefined && !BACKENDS.has(String(input.backend))) return reject('VALIDATION_FAILED', 'unknown backend');
        const result = currentRun();
        if (!result.run) return reject('UNSUPPORTED', 'perception analysis backend unavailable');
        const run: PerceptionRun = { ...result.run, sourceRevision: revision, canvasId: String(input.canvasId ?? project.canvases[0]!.id), selection, analysisMicros: String(input.analysisMicros) };
        const runHandle = `handle-m3-${(handleSeq += 1)}`;
        handles.set(runHandle, { sessionId: session, projectId: project.id, revision, runHash: digest(run), consumed: false });
        return { run: structuredClone(run), runHandle };
      }
      case PERCEPTION_COMMAND_NAMES.suggestCues: {
        const allowed = new Set(['expectedRevision', 'runId', 'canvasId', 'selection', 'sfxAssetIds']);
        for (const key of Object.keys(input)) if (!allowed.has(key)) return reject('VALIDATION_FAILED', `unknown field \`${key}\``);
        if (input.expectedRevision !== revision) return reject('REVISION_CONFLICT', 'stale suggestion request', { expectedRevision: input.expectedRevision, actualRevision: revision });
        if (!project.perceptionRuns?.some((run) => run.id === input.runId)) return reject('NOT_FOUND', 'run missing');
        if (!selectionOf(input.selection)) return reject('VALIDATION_FAILED', 'selection must be base | single | matrix');
        if (!project.canvases.some((c) => c.id === input.canvasId)) return reject('NOT_FOUND', 'canvas missing');
        return { suggestions: structuredClone(options.suggestions ?? []) };
      }
      case PERCEPTION_COMMAND_NAMES.evaluateMatrix: {
        const allowed = new Set(['expectedRevision', 'selection']);
        for (const key of Object.keys(input)) if (!allowed.has(key)) return reject('VALIDATION_FAILED', `unknown field \`${key}\``);
        if (!Number.isInteger(input.expectedRevision)) return reject('VALIDATION_FAILED', 'expectedRevision must be an integer');
        const selection = selectionOf(input.selection);
        if (!selection) return reject('VALIDATION_FAILED', 'selection must be base | single | matrix');
        const answer = options.matrix;
        if (answer && 'reject' in answer) return reject(answer.reject.code, answer.reject.message, answer.reject.data ?? {});
        if (!answer) return reject('UNSUPPORTED', 'perception variants evaluate_matrix unavailable');
        if (input.expectedRevision !== revision) return reject('REVISION_CONFLICT', 'stale matrix evaluation', { expectedRevision: input.expectedRevision, actualRevision: revision });
        return structuredClone(answer);
      }
      case PERCEPTION_RECORD_COMMAND: {
        const wrapped = runsRecordCommand(input);
        if ('code' in wrapped) return reject(wrapped.code, wrapped.message, wrapped.data);
        return recordRun(wrapped);
      }
      case 'dispatch_v12': {
        const command2 = input.command as EditorCommand;
        if (!command2 || typeof command2 !== 'object') return reject('VALIDATION_FAILED', 'command required');
        if (command2.expectedRevision !== revision) return reject('REVISION_CONFLICT', 'stale command', { expectedRevision: command2.expectedRevision, actualRevision: revision });
        dispatched.push(structuredClone(command2));
        return {
          commandResult: { event: { commandId: command2.commandId, revision: revision + 1, commandType: command2.body.type }, revision: revision + 1 },
          revisionEventEmitted: true,
        };
      }
      case 'dispatch': {
        const command2 = input.command as EditorCommand;
        if (!command2 || typeof command2 !== 'object') return reject('VALIDATION_FAILED', 'command required');
        // The legacy `core.command.apply` surface is not v1.2: an admitted run can only be
        // recorded through `perception_runs_record`, never through this route.
        if (command2.body?.type === 'perception.runs.record') {
          return reject('UNSUPPORTED', 'perception.runs.record requires contractVersion 1.2.0', { path: '/body/type' });
        }
        return reject('UNSUPPORTED', `unknown command body ${String(command2.body?.type)}`);
      }
      case 'get_snapshot':
        // The session opt-in belongs to `input`, exactly as `SnapshotInput` reads it.
        return snapshot(input.includeSessionId === true);
      case 'undo':
      case 'redo':
        return reject('UNSUPPORTED', 'history is not part of this double');
      default:
        return Promise.reject(`command ${command} not found`);
    }
  };

  const listen = async () => () => {};

  return {
    invoke,
    listen,
    calls,
    dispatched,
    sessionId: () => session,
    project: () => structuredClone(project),
    revision: () => revision,
    /** Another writer commits: the revision moves and the admitted run becomes stale. */
    advanceRevision: (to = revision + 1) => {
      revision = to;
      project = { ...project, revision: to };
    },
    handles,
  };
}
