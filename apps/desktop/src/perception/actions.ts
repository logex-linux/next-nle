/**
 * M3 perception actions (C01 §"Immutable perception truth versus review
 * state", §"macOS capability, analysis and trusted ingest").
 *
 * One function per explicit user click. Nothing here renders, nothing here
 * writes a project field: every mutation is exactly one `EditorCommand` body
 * built by `./commands` and applied through `session.dispatch`, which stamps
 * the live revision and never retries a conflict silently.
 *
 * Failures are never swallowed or re-labelled: a builder rejection
 * (`PerceptionCommandError`), a lane rejection (`PerceptionRpcError`), a
 * missing bridge (`getBridge`) and a backend `ApplyResult` failure all reach the
 * caller verbatim so the caller can show them. There is no local fallback.
 */
import type { AnchorOverridePatch, CueSfxSuggestion, PerceptionCapabilities, PerceptionRunResult, VariantMatrixResult, VariantSelection } from '@next-nle/contracts';
import type { ApplyResult } from '../bridge/types';
import { currentProject, dispatch, getBridge } from '../state/session';
import {
  acceptCueSuggestionBody,
  assertVariantSelection,
  overrideAnchorBody,
  proposeAnchorBody,
  rebaseVariantsBody,
  recordRunBody,
  reviewAnchorBody,
} from './commands';
import { PerceptionRpcError, type PerceptionClient } from './native-perception';

/** The read-only v1.2 lane, or an explicit `UNSUPPORTED` — never a substitute. */
function lane(): PerceptionClient {
  const client = getBridge().perception?.();
  if (!client) throw new PerceptionRpcError('UNSUPPORTED', 'the perception lane is not registered on this bridge; there is no local fallback');
  return client;
}

/** The revision the click is answered against, read fresh for every action. */
const liveRevision = (): number => currentProject().revision;

/** Read-only capability matrix; unshipped backends stay unverified/unavailable as reported. */
export async function perceptionCapabilities(): Promise<PerceptionCapabilities> {
  return lane().capabilities();
}

/**
 * Analyse the current frame and record the admitted run in one click.
 *
 * The native answer is used raw: `recordRunBody` re-validates the admitted
 * handle and the run payload, and the production bridge routes the body through
 * its session-confined admitted-run lane. No run is re-serialised by hand, no
 * observation is re-classified and no anchor is approved here — a `saliency`
 * (non-semantic) backend result stays exactly what the backend said, and no
 * determinism is promised on the UI side. The `ApplyResult` is returned as-is:
 * the caller renders a rejection, this function never retries or reports
 * success on its own.
 */
export async function analyseAndRecord(input: { atMicros: string; canvasId: string; selection: VariantSelection; backend?: string; windowTimesMicros?: string[]; evidenceDomain?: 'picture' | 'plate' }): Promise<ApplyResult> {
  const result: PerceptionRunResult = await lane().analyzeRun({
    expectedRevision: liveRevision(),
    analysisMicros: input.atMicros,
    canvasId: input.canvasId,
    selection: assertVariantSelection(input.selection),
    ...(input.backend ? { backend: input.backend } : {}),
    ...(input.windowTimesMicros ? { windowTimesMicros: input.windowTimesMicros } : {}),
    ...(input.evidenceDomain ? { evidenceDomain: input.evidenceDomain } : {}),
  });
  return dispatch(recordRunBody(result));
}

/** `anchors.propose` — copy one identified observation; core logs the proposal. */
export async function proposeObservation(input: { runId: string; observationId: string; actor: string }): Promise<ApplyResult> {
  return dispatch(proposeAnchorBody(input));
}

/** `anchors.review` — an explicit approve / reject with its own actor; never raw truth. */
export async function reviewAnchor(input: { anchorId: string; status: 'approved' | 'rejected'; actor: string; rationale?: string }): Promise<ApplyResult> {
  return dispatch(reviewAnchorBody(input));
}

/**
 * `anchors.override` — forwards only the reviewable `label`, `startMicros`,
 * `endMicros` and `bbox` operations; `overrideAnchorBody` re-validates the patch
 * and rejects confidence, source identity, observation kind and run data.
 */
export async function overrideAnchor(input: { anchorId: string; actor: string; patch: AnchorOverridePatch; rationale?: string }): Promise<ApplyResult> {
  return dispatch(overrideAnchorBody(input));
}

/** Read-only cue suggestions for one recorded run; nothing is written here. */
export async function suggestCues(input: { runId: string; canvasId: string; selection: VariantSelection }): Promise<CueSfxSuggestion[]> {
  return lane().suggestCues({
    expectedRevision: liveRevision(),
    runId: input.runId,
    canvasId: input.canvasId,
    selection: assertVariantSelection(input.selection),
  });
}

/** `cue.accept_suggestion` — a separate, explicit click that commits one suggestion. */
export async function acceptCue(input: { suggestion: CueSfxSuggestion; actor: string }): Promise<ApplyResult> {
  return dispatch(acceptCueSuggestionBody(input));
}

/**
 * Read-only ordered matrix evaluation. The discriminated `evaluated` /
 * `conflict` answer is returned untouched; the UI project is never written.
 */
export async function evaluateVariants(selection: VariantSelection): Promise<VariantMatrixResult> {
  return lane().evaluateMatrix({ expectedRevision: liveRevision(), selection: assertVariantSelection(selection) });
}

/** `variants.rebase` — one atomic, ordered, unique, non-empty id list. */
export async function rebaseVariants(variantIds: readonly string[]): Promise<ApplyResult> {
  return dispatch(rebaseVariantsBody(variantIds));
}
