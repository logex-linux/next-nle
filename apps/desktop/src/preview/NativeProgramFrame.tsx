/**
 * Program frame drawn from the native pinned render (docs/SYNC.md
 * SYNC-20261211-C05, Decision 3 — canvas/variant-safe pinned render snapshot).
 *
 * The canvas shows exactly the RGBA bytes the native `render_frame` returned
 * for the current pin: no SVG proxy, no re-encode, no padding, no scaling of
 * the bitmap. The pin is re-acquired whenever the workbench identity changes
 * (project / revision / canvas / variant), and a response is committed only
 * while it still belongs to the current pin and to the latest requested time —
 * results for an older identity are ignored.
 *
 * The opaque `snapshotToken` never leaves memory: the DOM exposes only the
 * pin's public identifiers (project, revision, canvas, variant, snapshot hash)
 * so acceptance can check that preview, inspection and export used one pin.
 *
 * A native MG re-bind (`next-nle:native-mg-bound`, emitted by the provider
 * form) invalidates the pin even when project and revision stay the same: the
 * Program drops its painted frame and registry entry, then pins again from the
 * active session. Nothing is reused across a bind or a reopen of the same
 * project/revision.
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import { formatI64Micros } from '@next-nle/contracts';
import type { DecodedPinnedFrame, RenderPin } from '../bridge/native-render';

type NativeRenderModule = typeof import('../bridge/native-render');

let nativeModule: Promise<NativeRenderModule> | null = null;
/** Lazy, so a standalone browser session never pulls the Tauri IPC module. */
function loadNativeRender(): Promise<NativeRenderModule> {
  nativeModule ??= import('../bridge/native-render');
  return nativeModule;
}

export type NativeProgramPhase = 'pinning' | 'ready' | 'error';

/** Window event the provider form emits after it (re)bound the native MG session. */
export const NATIVE_MG_BOUND_EVENT = 'next-nle:native-mg-bound';

/**
 * Detail of `next-nle:native-mg-bound`. Every identity field is optional: a
 * form that knows the workbench identity sends it (all carried fields are then
 * validated against the frame that is on screen), a bare notification carries
 * none and the active native session is checked again while pinning.
 */
export interface NativeMgBoundDetail {
  projectId?: string;
  revision?: number;
  canvasId?: string;
  /** `null` = base variant. */
  variantId?: string | null;
  [extra: string]: unknown;
}

declare global {
  interface WindowEventMap {
    'next-nle:native-mg-bound': CustomEvent<NativeMgBoundDetail | null | undefined>;
  }
}

/** Pin state for the viewer head. Deliberately carries no `snapshotToken`. */
export interface NativeProgramStatus {
  phase: NativeProgramPhase;
  /** Native code (`SESSION_CONFLICT`, `SNAPSHOT_EXPIRED`, `SNAPSHOT_MISMATCH`, `REVISION_CONFLICT`, …). */
  code: string | null;
  message: string | null;
  revision: number | null;
  snapshotHash: string | null;
  canvasId: string | null;
  variantId: string | null;
}

export interface NativeProgramFrameProps {
  /** Store project id; the native session must be serving exactly this project. */
  projectId: string;
  /** Store project revision (external writers arrive through `nle://revision`). */
  revision: number;
  /** Canvas resolved from the workbench aspect. */
  canvasId: string;
  /** Store variant overlay; null = base. */
  variantId: string | null;
  /** Frame-snapped timeline position, UI microseconds. */
  timeMicros: number;
  onStatus?: (status: NativeProgramStatus) => void;
}

/** Identity of the frame last committed to the canvas (echoes of the receipt). */
interface FrameIdentity {
  timeMicros: string;
  revision: number;
  width: number;
  height: number;
  rgbaHash: string;
  snapshotHash: string;
  pipeline: string;
  /** SHA-256 of the canvas backing bytes read back for this paint; null when unproven. */
  canvasDigest: string | null;
  canvasMatchesNative: boolean | null;
}

/** Bare lower-case hex body of a `sha256:`-prefixed or bare digest; `''` when unusable. */
function digestBody(v: string): string {
  const body = v.toLowerCase().replace(/^sha-?256:/, '');
  return /^[0-9a-f]{64}$/.test(body) ? body : '';
}

/** Frame failures that mean the pin itself can no longer be used. */
const PIN_FATAL = new Set(['SESSION_CONFLICT', 'SNAPSHOT_EXPIRED', 'SNAPSHOT_MISMATCH', 'REVISION_CONFLICT', 'VALIDATION_FAILED']);

function describeError(e: unknown): { code: string; message: string } {
  if (typeof e === 'object' && e !== null) {
    const { code, message } = e as { code?: unknown; message?: unknown };
    return { code: typeof code === 'string' ? code : 'INTERNAL', message: typeof message === 'string' ? message : String(e) };
  }
  return { code: 'INTERNAL', message: String(e) };
}

const identityOf = (p: { projectId: string; revision: number; canvasId: string; variantId: string | null }) => `${p.projectId}|${p.revision}|${p.canvasId}|${p.variantId ?? ''}`;

function isRecordLike(v: unknown): v is Record<string, unknown> {
  return typeof v === 'object' && v !== null;
}

/**
 * Whether a bind notification belongs to the workbench identity that is on
 * screen. A field counts as carried when it is present and not `undefined`;
 * every carried field must equal the current one exactly (`null` variant
 * matches only the base). A detail without identity fields applies: the pin
 * flow then validates project/revision against the active native session.
 */
function bindAppliesTo(detail: unknown, current: { projectId: string; revision: number; canvasId: string; variantId: string | null }): boolean {
  if (!isRecordLike(detail)) return true;
  const { projectId: dProject, revision: dRevision, canvasId: dCanvas, variantId: dVariant } = detail;
  if (dProject !== undefined && dProject !== current.projectId) return false;
  if (dCanvas !== undefined && dCanvas !== current.canvasId) return false;
  if (dRevision !== undefined && (typeof dRevision !== 'number' || !Number.isInteger(dRevision) || dRevision !== current.revision)) return false;
  if (dVariant !== undefined) {
    if (dVariant !== null && typeof dVariant !== 'string') return false;
    if (dVariant !== current.variantId) return false;
  }
  return true;
}

export function NativeProgramFrame({ projectId, revision, canvasId, variantId, timeMicros, onStatus }: NativeProgramFrameProps) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [pin, setPin] = useState<RenderPin | null>(null);
  const [frame, setFrame] = useState<FrameIdentity | null>(null);
  const [attempt, setAttempt] = useState(0);
  /** Bumped by every accepted bind notification: forces a fresh pin for an unchanged identity. */
  const [bindEpoch, setBindEpoch] = useState(0);
  const [status, setStatus] = useState<NativeProgramStatus>({ phase: 'pinning', code: null, message: null, revision: null, snapshotHash: null, canvasId: null, variantId: null });
  /** The only pin a response may commit to; replaced synchronously when the identity changes. */
  const pinRef = useRef<RenderPin | null>(null);
  /** Newest frame the workbench asked for; older requests are superseded, never queued. */
  const wantedRef = useRef<{ pin: RenderPin; timeMicros: string } | null>(null);
  /** Bumped on every request so a response that arrives late knows it is stale. */
  const generationRef = useRef(0);
  const runningRef = useRef(false);
  const mountedRef = useRef(true);
  /** One automatic re-pin per identity, so a dead pin recovers without looping. */
  const repinRef = useRef<{ identity: string; used: boolean } | null>(null);

  /** Bumped by every paint and every clear, so a proof knows its paint is still the newest one. */
  const paintSeqRef = useRef(0);

  const clearCanvas = useCallback(() => {
    const canvas = canvasRef.current;
    const ctx = canvas?.getContext('2d');
    if (canvas && ctx) ctx.clearRect(0, 0, canvas.width, canvas.height);
    paintSeqRef.current += 1;
  }, []);

  /** Puts the receipt's own bytes on the canvas; the bitmap size follows the pinned canvas. */
  const commit = useCallback((decoded: DecodedPinnedFrame): { canvas: HTMLCanvasElement; ctx: CanvasRenderingContext2D; seq: number } | null => {
    const canvas = canvasRef.current;
    const ctx = canvas?.getContext('2d');
    if (!canvas || !ctx) return null;
    // Resizing resets the bitmap, so it only happens when the pinned canvas really changed.
    if (canvas.width !== decoded.width) canvas.width = decoded.width;
    if (canvas.height !== decoded.height) canvas.height = decoded.height;
    // Straight sRGB RGBA8 in, straight alpha out: putImageData does not premultiply.
    const pixels = new Uint8ClampedArray(decoded.rgba.buffer as ArrayBuffer, decoded.rgba.byteOffset, decoded.rgba.length);
    ctx.putImageData(new ImageData(pixels, decoded.width, decoded.height), 0, 0);
    paintSeqRef.current += 1;
    return { canvas, ctx, seq: paintSeqRef.current };
  }, []);

  /** True when every alpha byte is 255, i.e. no premultiplied roundtrip can lose information. */
function isOpaque(rgba: Uint8Array): boolean {
  for (let i = 3; i < rgba.length; i += 4) if (rgba[i] !== 255) return false;
  return true;
}

/**
   * Evidence for the paint that just happened: SHA-256 of the canvas backing
   * bytes read back with exactly one `getImageData`, hashed exactly once.
   * Freshness is not re-read from the canvas — it is the paint sequence plus the
   * current pin / generation / canvas identity, re-checked when the hash returns,
   * so a repaint, a clear or a newer pin can never be recorded as this frame.
   * Returns `'stale'` when the paint no longer belongs to the current pin, and
   * `null` when the backing bytes cannot be read at all (nothing is then
   * claimed). A non-opaque native frame whose read-back bytes differ is
   * reported as `canvasMatchesNative: false` with `nativeOpaque: false`: the
   * premultiplied roundtrip makes that mismatch unprovable, not contradictory.
   */
  const provePaint = useCallback(
    async (
      native: NativeRenderModule,
      painted: { canvas: HTMLCanvasElement; ctx: CanvasRenderingContext2D; seq: number },
      decoded: DecodedPinnedFrame,
      pin: RenderPin,
      generation: number,
    ): Promise<{ canvasDigest: string; canvasMatchesNative: boolean; nativeOpaque: boolean } | 'stale' | null> => {
      let bytes: Uint8Array;
      try {
        const image = painted.ctx.getImageData(0, 0, painted.canvas.width, painted.canvas.height);
        if (image.data.length !== decoded.width * decoded.height * 4) return null;
        bytes = new Uint8Array(image.data.buffer, image.data.byteOffset, image.data.byteLength);
      } catch {
        return null;
      }
      const digest = await native.sha256Hex(bytes);
      const stillOurs =
        mountedRef.current && generation === generationRef.current && pinRef.current === pin && paintSeqRef.current === painted.seq && canvasRef.current === painted.canvas && painted.canvas.width === decoded.width && painted.canvas.height === decoded.height;
      if (!stillOurs) return 'stale';
      const nativeBody = digestBody(decoded.rgbaHash);
      return { canvasDigest: digest, canvasMatchesNative: nativeBody !== '' && nativeBody === digest, nativeOpaque: isOpaque(decoded.rgba) };
    },
    [],
  );

  /** Drains `wantedRef` one frame at a time, so playback never piles up IPC calls. */
  const pump = useCallback(async () => {
    if (runningRef.current) return;
    runningRef.current = true;
    try {
      while (mountedRef.current && wantedRef.current) {
        const job = wantedRef.current;
        wantedRef.current = null;
        const generation = generationRef.current;
        try {
          const native = await loadNativeRender();
          const decoded = await native.renderPinnedFrame(job.pin, job.timeMicros);
          // Stale guard: a newer frame was requested, or the pin was replaced/cleared, while this call was in flight.
          if (!mountedRef.current || generation !== generationRef.current || pinRef.current !== job.pin) continue;
          // Exact echo: the receipt must repeat the requested time and the pin's identity.
          if (decoded.timeMicros !== job.timeMicros || !native.matchesPinnedIdentity(job.pin, { revision: decoded.revision, snapshotHash: decoded.snapshotHash })) {
            throw new native.NativeRenderError('SNAPSHOT_MISMATCH', '帧回执与当前 pin 不一致', { expected: job.timeMicros, actual: decoded.timeMicros });
          }
          // The registry only learns about a frame whose bytes really reached the canvas
          // and whose backing bytes were hashed for that exact paint.
          // The registry must not keep the previous paint while this paint is still
          // being proven: clear it synchronously, before the bytes reach the canvas.
          native.clearProgramFrame(job.pin);
          const painted = commit(decoded);
          if (!painted) {
            native.clearProgramFrame(job.pin);
            continue;
          }
          const proof = await provePaint(native, painted, decoded, job.pin, generation);
          if (proof === 'stale') continue;
          if (proof === null) {
            native.clearProgramFrame(job.pin);
            setFrame({ timeMicros: decoded.timeMicros, revision: decoded.revision, width: decoded.width, height: decoded.height, rgbaHash: decoded.rgbaHash, snapshotHash: decoded.snapshotHash, pipeline: decoded.pipeline, canvasDigest: null, canvasMatchesNative: null });
            continue;
          }
          native.recordProgramFrame(job.pin, decoded.timeMicros, decoded.rgbaHash, { canvasDigest: proof.canvasDigest, canvasMatchesNative: proof.canvasMatchesNative, nativeOpaque: proof.nativeOpaque, width: decoded.width, height: decoded.height });
          setFrame({ timeMicros: decoded.timeMicros, revision: decoded.revision, width: decoded.width, height: decoded.height, rgbaHash: decoded.rgbaHash, snapshotHash: decoded.snapshotHash, pipeline: decoded.pipeline, canvasDigest: proof.canvasDigest, canvasMatchesNative: proof.canvasMatchesNative });
        } catch (e) {
          if (!mountedRef.current || generation !== generationRef.current || pinRef.current !== job.pin) continue;
          const { code, message } = describeError(e);
          pinRef.current = null;
          setPin(null);
          setFrame(null);
          clearCanvas();
          void loadNativeRender().then((m) => m.clearProgramFrame(job.pin));
          setStatus({ phase: 'error', code, message, revision: job.pin.revision, snapshotHash: job.pin.snapshotHash, canvasId: job.pin.canvasId, variantId: job.pin.variantId });
          if (PIN_FATAL.has(code) && repinRef.current && !repinRef.current.used) {
            repinRef.current.used = true;
            setAttempt((n) => n + 1);
          }
        }
      }
    } finally {
      runningRef.current = false;
    }
  }, [clearCanvas, commit, provePaint]);

  const request = useCallback(
    (next: RenderPin, micros: string) => {
      wantedRef.current = { pin: next, timeMicros: micros };
      generationRef.current += 1;
      void pump();
    },
    [pump],
  );

  // Pin lifecycle: one pin per (project, revision, canvas, variant), re-pinned from scratch on every bind.
  useEffect(() => {
    let cancelled = false;
    const identity = identityOf({ projectId, revision, canvasId, variantId });
    if (repinRef.current?.identity !== identity) repinRef.current = { identity, used: false };
    const previousPin = pinRef.current;
    pinRef.current = null;
    wantedRef.current = null;
    generationRef.current += 1;
    setPin(null);
    setFrame(null);
    clearCanvas();
    setStatus({ phase: 'pinning', code: null, message: null, revision: null, snapshotHash: null, canvasId, variantId });
    void (async () => {
      try {
        const native = await loadNativeRender();
        if (cancelled) return;
        // The previous pin is no longer on screen, so nothing may reuse it — not even
        // for the same project/revision after a bind or a reopen.
        native.clearProgramFrame(previousPin ?? undefined);
        const context = await native.getRenderContext(variantId ?? undefined);
        if (cancelled) return;
        // The UI must not pin a revision it is not showing; `nle://revision` brings the next one.
        if (context.projectId !== projectId || context.revision !== revision) {
          throw new native.NativeRenderError('REVISION_CONFLICT', `原生会话 r${context.revision} 与界面 r${revision} 不一致，等待 nle://revision 同步`, {
            sessionRevision: context.revision,
            uiRevision: revision,
          });
        }
        const pinned = await native.pinNativeRender(context, canvasId, variantId ?? undefined);
        if (cancelled) return;
        if (pinned.projectId !== projectId || pinned.revision !== revision || pinned.canvasId !== canvasId || (variantId !== null && pinned.variantId !== variantId)) {
          throw new native.NativeRenderError('SNAPSHOT_MISMATCH', 'renderPin 与请求的工程/修订/画布/变体不一致', {
            expected: { projectId, revision, canvasId, variantId },
            actual: { projectId: pinned.projectId, revision: pinned.revision, canvasId: pinned.canvasId, variantId: pinned.variantId },
          });
        }
        pinRef.current = pinned;
        setPin(pinned);
        setStatus({ phase: 'ready', code: null, message: null, revision: pinned.revision, snapshotHash: pinned.snapshotHash, canvasId: pinned.canvasId, variantId: pinned.variantId });
      } catch (e) {
        if (cancelled) return;
        const { code, message } = describeError(e);
        pinRef.current = null;
        setPin(null);
        setStatus({ phase: 'error', code, message, revision: null, snapshotHash: null, canvasId, variantId });
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [projectId, revision, canvasId, variantId, attempt, bindEpoch, clearCanvas]);

  // Frame lifecycle: every playhead frame asks for the newest time; older ones are dropped.
  useEffect(() => {
    if (!pin || !Number.isFinite(timeMicros)) return;
    request(pin, formatI64Micros(BigInt(Math.max(0, Math.round(timeMicros)))));
  }, [pin, timeMicros, request]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      const last = pinRef.current;
      wantedRef.current = null;
      pinRef.current = null;
      generationRef.current += 1;
      void loadNativeRender().then((m) => m.clearProgramFrame(last ?? undefined));
    };
  }, []);

  // Bind notifications: a new native MG binding invalidates the current pin even when
  // project/revision/canvas/variant are unchanged, so the Program never keeps painting
  // from the previous snapshot and never hands that pin to QC or export.
  useEffect(() => {
    if (typeof window === 'undefined') return;
    const onBound = (event: WindowEventMap[typeof NATIVE_MG_BOUND_EVENT]) => {
      if (!mountedRef.current) return;
      const current = { projectId, revision, canvasId, variantId };
      // A notification for another identity is not ours: the pin on screen stays untouched.
      if (!bindAppliesTo(event.detail, current)) return;
      repinRef.current = { identity: identityOf(current), used: false };
      // Invalidate synchronously: an in-flight frame of the old pin must not reach the
      // canvas or the registry after the bind was announced.
      const stale = pinRef.current;
      pinRef.current = null;
      wantedRef.current = null;
      generationRef.current += 1;
      setPin(null);
      void loadNativeRender().then((m) => m.clearProgramFrame(stale ?? undefined));
      setBindEpoch((n) => n + 1);
    };
    window.addEventListener(NATIVE_MG_BOUND_EVENT, onBound);
    return () => {
      window.removeEventListener(NATIVE_MG_BOUND_EVENT, onBound);
    };
  }, [projectId, revision, canvasId, variantId]);

  useEffect(() => {
    onStatus?.(status);
  }, [status, onStatus]);

  return (
    <div
      className="native-program"
      data-native-program="pinned"
      data-state={status.phase}
      data-error-code={status.code ?? ''}
      data-pin-project-id={pin?.projectId ?? ''}
      data-pin-revision={pin ? String(pin.revision) : ''}
      data-pin-canvas-id={pin?.canvasId ?? ''}
      data-pin-variant-id={pin?.variantId ?? ''}
      data-pin-snapshot-hash={pin?.snapshotHash ?? ''}
      data-frame-time-micros={frame?.timeMicros ?? ''}
      data-frame-revision={frame ? String(frame.revision) : ''}
      data-frame-snapshot-hash={frame?.snapshotHash ?? ''}
      data-frame-rgba-hash={frame?.rgbaHash ?? ''}
      data-frame-width={frame ? String(frame.width) : ''}
      data-frame-height={frame ? String(frame.height) : ''}
      data-frame-pipeline={frame?.pipeline ?? ''}
      data-frame-canvas-digest={frame?.canvasDigest ?? ''}
      data-frame-canvas-matches-native={frame?.canvasMatchesNative === null || frame?.canvasMatchesNative === undefined ? '' : String(frame.canvasMatchesNative)}
      style={{ position: 'absolute', inset: 0 }}
    >
      <canvas
        ref={canvasRef}
        role="img"
        aria-label={frame ? `原生节目画面 ${frame.width}×${frame.height} · r${frame.revision} · ${frame.timeMicros}µs` : '原生节目画面（渲染中）'}
        style={{ position: 'absolute', inset: 0, display: 'block', width: '100%', height: '100%' }}
      />
    </div>
  );
}
