/**
 * Authoritative single-variant project for native Program / QC / export
 * (SYNC-M3-C01: UI-side `previewVariant` output is never authoritative; a native
 * preview, pin, export or audit consumes only the native evaluated snapshot).
 *
 * `variantId === null` is the base Program: the caller's project already is
 * authoritative, so nothing is asked of the backend. Any other variant exists
 * only as the native `perception.variants.evaluate_matrix` answer for a
 * `single` selection — never as a local JSON Patch, never as a matrix
 * collapsed into one member, never as a mock project. A conflict, an answer
 * whose identity no longer matches the request, or an aborted call is a typed
 * rejection; nothing is substituted and nothing is written.
 */
import type { Project } from '@next-nle/contracts';
import { getBridge, hasBridge } from '../state/session';
import { PerceptionRpcError, type PerceptionClient } from './native-perception';
import { assertMatrixResult, singleSelection } from './variant-matrix';

/** The injected client, else the native lane. No bridge, no tauri bridge, no lane: fail closed. */
function nativeClient(injected?: PerceptionClient): PerceptionClient {
  if (injected) return injected;
  const bridge = hasBridge() ? getBridge() : null;
  const client = bridge?.kind === 'tauri' ? bridge.perception?.() : undefined;
  if (!client) throw new PerceptionRpcError('UNSUPPORTED', 'the native perception lane is unavailable; no authoritative variant project exists');
  return client;
}

/** Checked before the request leaves and again before the answer is used. */
function assertLive(signal: AbortSignal | undefined): void {
  if (signal?.aborted) throw new PerceptionRpcError('ABORTED', 'the authoritative variant evaluation was aborted');
}

export async function loadAuthoritativeVariantProject(
  input: { project: Project; variantId: string | null; client?: PerceptionClient; signal?: AbortSignal },
): Promise<Project> {
  const { project, variantId, signal } = input;
  if (variantId === null) return project;
  assertLive(signal);
  const selection = singleSelection(variantId);
  const result = assertMatrixResult(await nativeClient(input.client).evaluateMatrix({ expectedRevision: project.revision, selection }));
  assertLive(signal);
  if (result.status !== 'evaluated') {
    const typed = result.conflicts.map((c) => `${c.reason} ${c.op} ${c.path}`).join('; ');
    throw new PerceptionRpcError('VARIANT_MATRIX_CONFLICT', `variant ${variantId} could not be evaluated: ${typed}`, {
      projectId: result.projectId,
      inputRevision: result.inputRevision,
      selection: result.selection,
      conflicts: result.conflicts,
    });
  }
  const evaluated = result.project;
  if (
    result.projectId !== project.id
    || result.inputRevision !== project.revision
    || JSON.stringify(result.selection) !== JSON.stringify(selection)
    || evaluated.id !== project.id
    || evaluated.revision !== project.revision
  ) {
    throw new PerceptionRpcError('RUN_IDENTITY_MISMATCH', `the answer is ${result.projectId}@r${result.inputRevision} ${JSON.stringify(result.selection)} with project ${evaluated.id}@r${evaluated.revision}, not ${project.id}@r${project.revision} ${JSON.stringify(selection)}`, {
      expected: { projectId: project.id, revision: project.revision, selection },
      actual: { projectId: result.projectId, inputRevision: result.inputRevision, selection: result.selection, projectId2: evaluated.id, revision: evaluated.revision },
    });
  }
  return evaluated;
}
