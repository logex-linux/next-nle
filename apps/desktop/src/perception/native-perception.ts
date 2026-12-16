/**
 * Native perception surface (C01 §"macOS capability, analysis and trusted
 * ingest", §"RPC/UI thinness").
 *
 * Four read-only v1.2 commands, every one a session-confined, `1.2.0`-typed
 * request envelope `{ input, expectedSessionId, contractVersion }`. Nothing here
 * writes a project: recording an admitted run is an `EditorCommand` built by
 * `commands.ts` and applied through the bridge.
 *
 * A shell that does not register a command, or a renderer without an active
 * session, produces an explicit `UNSUPPORTED`. There is no local fallback and no
 * silent mock success.
 */
import { parseI64Micros, type CueSfxSuggestion, type PerceptionCapabilities, type PerceptionRunResult, type VariantMatrixResult, type VariantSelection } from '@next-nle/contracts';
import type { Invoke } from '../bridge/tauri-bridge';
import { assertVariantSelection } from './commands';
import { assertMatrixResult } from './variant-matrix';

/** The four documented v1.2 read-only command names. */
export const PERCEPTION_COMMANDS = {
  capabilities: 'perception_capabilities_get',
  analyzeRun: 'perception_runs_analyze',
  suggestCues: 'perception_cues_suggest',
  evaluateMatrix: 'perception_variants_evaluate_matrix',
} as const;

/** The contract surface every perception command is typed against. */
export const PERCEPTION_CONTRACT_VERSION = '1.2.0' as const;
/** The additive v1.3 surface, selected only by an explicit `evidenceDomain`. */
export const PERCEPTION_CONTRACT_VERSION_V13 = '1.3.0' as const;

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[1-8][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;
const BACKENDS = new Set(['rgba-edge-saliency-v1', 'apple-vision', 'coreml']);

export class PerceptionRpcError extends Error {
  readonly code: string;
  readonly data: Record<string, unknown>;

  constructor(code: string, message: string, data: Record<string, unknown> = {}) {
    super(message);
    this.name = 'PerceptionRpcError';
    this.code = code;
    this.data = data;
  }
}

export interface PerceptionClientOptions {
  invoke: Invoke;
  /** Activation-scoped session id; `null` means no active session. */
  sessionId: () => string | null;
  projectId: () => string;
}

export interface AnalyzeRunParams {
  expectedRevision: number;
  analysisMicros: string;
  windowTimesMicros?: string[];
  canvasId?: string;
  backend?: string;
  selection: VariantSelection;
  /**
   * v1.3 evidence domain: `plate` binds the run fingerprint to the live-action
   * base plate (non-MG layers) so approved anchors stay verifiable after MG
   * clips are composed. When present the request uses the `1.3.0` surface;
   * when absent the frozen `1.2.0` envelope is unchanged.
   */
  evidenceDomain?: 'picture' | 'plate';
}

export interface SuggestCuesParams {
  expectedRevision: number;
  runId: string;
  canvasId: string;
  selection: VariantSelection;
  sfxAssetIds?: readonly string[];
}

export interface EvaluateMatrixParams {
  expectedRevision: number;
  selection: VariantSelection;
}

export interface PerceptionClient {
  capabilities(): Promise<PerceptionCapabilities>;
  analyzeRun(params: AnalyzeRunParams): Promise<PerceptionRunResult>;
  suggestCues(params: SuggestCuesParams): Promise<CueSfxSuggestion[]>;
  evaluateMatrix(params: EvaluateMatrixParams): Promise<VariantMatrixResult>;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function invalid(message: string): never {
  throw new PerceptionRpcError('VALIDATION_FAILED', message);
}

function requireRevision(value: unknown, field = 'expectedRevision'): number {
  if (!Number.isInteger(value) || (value as number) < 0) invalid(`${field} must be a non-negative integer`);
  return value as number;
}

function requireUuid(value: unknown, field: string): string {
  if (typeof value !== 'string' || !UUID.test(value)) invalid(`${field} must be a UUID`);
  return value;
}

function requireCanonicalMicros(value: unknown, field: string): string {
  if (typeof value !== 'string') invalid(`${field} must be a canonical i64 microsecond string`);
  let parsed: bigint;
  try {
    parsed = parseI64Micros(value);
  } catch {
    return invalid(`${field} must be a canonical i64 microsecond string`);
  }
  if (parsed < 0n) invalid(`${field} must not be negative`);
  return value;
}

/** Maps a native rejection onto a typed `{code, message, data}` failure. */
function toRpcError(e: unknown): PerceptionRpcError {
  if (e instanceof PerceptionRpcError) return e;
  if (typeof e === 'string') {
    return /command .+ not found/i.test(e)
      ? new PerceptionRpcError('UNSUPPORTED', e, { nativeCode: 'COMMAND_NOT_FOUND' })
      : new PerceptionRpcError('INTERNAL', e, { nativeCode: 'PROTOCOL' });
  }
  if (isRecord(e) && typeof e.code === 'string') {
    return new PerceptionRpcError(e.code, typeof e.message === 'string' ? e.message : e.code, isRecord(e.data) ? { ...e.data } : {});
  }
  return new PerceptionRpcError('INTERNAL', e instanceof Error ? e.message : String(e));
}

export function createPerceptionClient(options: PerceptionClientOptions): PerceptionClient {
  const requireSession = (): string => {
    const session = options.sessionId();
    if (typeof session !== 'string' || session.length === 0) {
      throw new PerceptionRpcError('UNSUPPORTED', 'no active native session for the perception lane');
    }
    return session;
  };

  const send = async <T>(command: string, input: Record<string, unknown>, contractVersion: string = PERCEPTION_CONTRACT_VERSION): Promise<T> => {
    const expectedSessionId = requireSession();
    try {
      return (await options.invoke(command, { input, expectedSessionId, contractVersion })) as T;
    } catch (e) {
      throw toRpcError(e);
    }
  };

  /**
   * A stale comparison must not be answered from the error payload: the
   * authoritative revision comes from a fresh snapshot read.
   */
  const refreshRevision = async (): Promise<number | null> => {
    try {
      const raw = await options.invoke('get_snapshot', { input: {} });
      return isRecord(raw) && Number.isInteger(raw.revision) ? (raw.revision as number) : null;
    } catch {
      return null;
    }
  };

  return {
    async capabilities(): Promise<PerceptionCapabilities> {
      const raw = await send<unknown>(PERCEPTION_COMMANDS.capabilities, {});
      if (!isRecord(raw) || raw.contractVersion !== PERCEPTION_CONTRACT_VERSION || !Array.isArray(raw.capabilities)) {
        throw new PerceptionRpcError('VALIDATION_FAILED', 'the capability answer is not a 1.2.0 capability matrix');
      }
      return raw as unknown as PerceptionCapabilities;
    },

    async analyzeRun(params: AnalyzeRunParams): Promise<PerceptionRunResult> {
      const input: Record<string, unknown> = {
        expectedRevision: requireRevision(params?.expectedRevision),
        analysisMicros: requireCanonicalMicros(params?.analysisMicros, 'analysisMicros'),
      };
      if (params.windowTimesMicros !== undefined) {
        if (!Array.isArray(params.windowTimesMicros) || params.windowTimesMicros.length < 2 || params.windowTimesMicros.length > 64) {
          invalid('windowTimesMicros must contain between 2 and 64 frame times');
        }
        input.windowTimesMicros = params.windowTimesMicros.map((value, index) => requireCanonicalMicros(value, `windowTimesMicros[${index}]`));
      }
      if (params.canvasId !== undefined) input.canvasId = requireUuid(params.canvasId, 'canvasId');
      if (params.backend !== undefined) {
        if (typeof params.backend !== 'string' || !BACKENDS.has(params.backend)) invalid('backend is not a known perception backend');
        input.backend = params.backend;
      }
      input.selection = assertVariantSelection(params?.selection);
      if (params.evidenceDomain !== undefined) {
        if (params.evidenceDomain !== 'picture' && params.evidenceDomain !== 'plate') invalid('evidenceDomain must be picture | plate');
        input.evidenceDomain = params.evidenceDomain;
      }

      // An explicit evidenceDomain is a v1.3 parameter: it selects the 1.3.0 surface.
      const contractVersion = params.evidenceDomain !== undefined ? PERCEPTION_CONTRACT_VERSION_V13 : PERCEPTION_CONTRACT_VERSION;
      const raw = await send<unknown>(PERCEPTION_COMMANDS.analyzeRun, input, contractVersion);
      if (!isRecord(raw) || !isRecord(raw.run) || typeof raw.runHandle !== 'string' || raw.runHandle.length === 0) {
        throw new PerceptionRpcError('VALIDATION_FAILED', 'the analysis answer is not an admitted {run, runHandle} envelope');
      }
      const run = raw.run;
      const identity =
        run.projectId !== options.projectId()
        || run.sourceRevision !== input.expectedRevision
        || run.analysisMicros !== input.analysisMicros
        || (input.canvasId !== undefined && run.canvasId !== input.canvasId)
        || JSON.stringify(run.selection) !== JSON.stringify(input.selection);
      if (identity) throw new PerceptionRpcError('RUN_IDENTITY_MISMATCH', 'the admitted run does not match the request identity');
      if (JSON.stringify(run).includes(raw.runHandle)) {
        throw new PerceptionRpcError('VALIDATION_FAILED', 'the admitted handle must never leak into the run payload');
      }
      return { run: run as unknown as PerceptionRunResult['run'], runHandle: raw.runHandle };
    },

    async suggestCues(params: SuggestCuesParams): Promise<CueSfxSuggestion[]> {
      const input: Record<string, unknown> = {
        expectedRevision: requireRevision(params?.expectedRevision),
        runId: requireUuid(params?.runId, 'runId'),
        canvasId: requireUuid(params?.canvasId, 'canvasId'),
        selection: assertVariantSelection(params?.selection),
      };
      if (params.sfxAssetIds !== undefined) {
        if (!Array.isArray(params.sfxAssetIds) || params.sfxAssetIds.length === 0) invalid('sfxAssetIds must be a non-empty ordered list');
        const ids = params.sfxAssetIds.map((id, i) => requireUuid(id, `sfxAssetIds[${i}]`));
        if (new Set(ids).size !== ids.length) invalid('sfxAssetIds must be unique');
        input.sfxAssetIds = ids;
      }
      const raw = await send<unknown>(PERCEPTION_COMMANDS.suggestCues, input);
      if (!isRecord(raw) || !Array.isArray(raw.suggestions)) {
        throw new PerceptionRpcError('VALIDATION_FAILED', 'the cue suggestion answer is not a {suggestions} envelope');
      }
      return raw.suggestions as CueSfxSuggestion[];
    },

    async evaluateMatrix(params: EvaluateMatrixParams): Promise<VariantMatrixResult> {
      const input: Record<string, unknown> = {
        expectedRevision: requireRevision(params?.expectedRevision),
        selection: assertVariantSelection(params?.selection),
      };
      let raw: unknown;
      try {
        raw = await send<unknown>(PERCEPTION_COMMANDS.evaluateMatrix, input);
      } catch (e) {
        const error = toRpcError(e);
        if (error.code !== 'REVISION_CONFLICT') throw error;
        const actualRevision = await refreshRevision();
        throw new PerceptionRpcError(error.code, error.message, actualRevision === null ? error.data : { ...error.data, actualRevision });
      }
      // The native answer is authoritative: validate its shape, never rebuild it.
      return assertMatrixResult(raw);
    },
  };
}
