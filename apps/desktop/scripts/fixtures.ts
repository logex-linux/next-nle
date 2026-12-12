/**
 * C06-B fixture worker: builds a confined, clean test-project fixture set under
 * /tmp using the *existing* project schema, the native MG clip mapping and the
 * shared render entry, and emits true shot-library alpha-MG provider *sequences*
 * at all three canvas sizes through the repo's real rasterizer (headless
 * Chromium SVG→img→canvas, the same path evidence:shots uses).
 *
 *   tsx apps/desktop/scripts/fixtures.ts [--out DIR]
 *
 * Unlike the old freeze-frame pass, every MG provider is a real per-frame
 * sequence: frame 0 … durationInFrames-1 are each re-rendered through the shared
 * entry using the *project clip's own* props/handoff/seed plus the project
 * timebase fps and the canvas viewport. There is no repetition padding — every
 * frame is distinct and every frame lands in the streamed provider file.
 *
 * Outputs (never inside the repo):
 *   <out>/media/*.mp4|*.wav            synthetic footage (yuv420p, known subject
 *                                      box) + audio, one clip long
 *   <out>/projects/<orientation>.json  contract-valid projects (native mg clips)
 *   <out>/prebenchmark.json            ROI + subjectBox + sync marker times,
 *                                      written BEFORE any MG frame is rasterized
 *   <out>/premanifest.json             generation plan: clip ids, locators,
 *                                      determinant digests, ingest-key template,
 *                                      written BEFORE any MG frame is rasterized
 *   <out>/mg/<shot>.<orientation>.rgba streamed straight RGBA8 provider sequence
 *                                      (frameCount × width × height × 4 bytes)
 *   <out>/manifest.json                per-file sha256, per-frame hashes, the
 *                                      exact `MediaCacheIngestInput` per clip and
 *                                      the 4:2:0 comparator handoff
 *   <out>/completion.json              terminal receipt (status + manifest sha)
 *
 * Memory: frame bytes are written to disk as they are produced (one frame in
 * flight, back-pressure aware). Only small hash/metadata records are retained,
 * so a long provider never becomes one giant in-memory array.
 *
 * The default <out> is a fresh, unique directory under os.tmpdir(). Existing
 * directories are never deleted or overwritten: if --out points at something
 * that already exists the run aborts, and ffmpeg runs with -n (no clobber).
 */
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { createReadStream, createWriteStream, existsSync, type WriteStream } from 'node:fs';
import { mkdir, open, readFile, stat, writeFile } from 'node:fs/promises';
import { once } from 'node:events';
import { finished } from 'node:stream/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import Ajv from 'ajv';
import addFormats from 'ajv-formats';
import projectSchema from '@next-nle/contracts/schemas/project.schema.json';
import {
  SAFE_AREA_PRESETS,
  durationInFramesFromMicros,
  frameToMicros,
  keyMomentsFor,
  mgKeyOf,
  renderDeterminant,
  renderFrameRgba,
  type Handoff,
  type Orientation,
  type RgbaRasterizer,
  type RenderRequest,
} from '@next-nle/motion-engine';
import {
  frameServer,
  getLibraryShot,
  sampleProps,
  sampleRequest,
  shotHandoffOut,
  shotRegistry,
  type SampleLocale,
} from '@next-nle/shot-library';
import { Browser } from '../../../packages/shot-library/scripts/lib/chrome';
import { decodePng } from '../../../packages/shot-library/scripts/lib/png';
import { startServer } from '../../../packages/shot-library/scripts/lib/server';
import type { MediaCacheIngestInput } from '../src/bridge/native-render';

const args = process.argv.slice(2);
const arg = (name: string) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 ? args[i + 1] : undefined;
};
const DEFAULT_OUT = path.join(tmpdir(), `next-nle-c06b-fixtures-${Date.now()}-${process.pid}`);
const OUT = path.resolve(arg('out') ?? DEFAULT_OUT);

const LOCALE: SampleLocale = 'zh';

/**
 * The native side validates `MgKey.viewport` with the project schema's
 * `CanvasSpec` definition (`deny_unknown_fields` on the Rust side, plus
 * `additionalProperties: false` in the schema). Compile that exact definition so
 * the emitted ingest keys are checked against the same contract, not a lookalike.
 */
const validateCanvasSpec = (() => {
  const ajv = new Ajv({ allErrors: true, strict: false });
  addFormats(ajv);
  // Compile the definition through its own document so `#/definitions/Uuid`
  // resolves exactly as it does when the whole project is validated.
  ajv.addSchema(projectSchema);
  return ajv.compile({ $ref: `${(projectSchema as unknown as { $id: string }).$id}#/definitions/CanvasSpec` });
})();
/**
 * Short provider timebase. At 2 fps a 4.5 s / 4.0 s clip is only 9 / 8 frames,
 * so a *complete* every-frame provider sequence stays small and streamable while
 * still exercising real per-frame motion rather than one padded freeze frame.
 */
const FPS = { numerator: 2, denominator: 1 } as const;
const ALPHA_SHOTS = ['aroll-smart-callout', 'speaker-lower-third'] as const;

/**
 * Authored sync audio. A pure periodic tone is ambiguous in the comparator's
 * 20 ms marker probes (440 Hz aliases at 48000/440 ≈ 109 samples), so the bed
 * is a smooth nonperiodic incommensurate mix and each predeclared probe time
 * carries a finite Hann-windowed linear chirp on both channels. The chirp is
 * broadband and nonperiodic inside the probe, giving a unique zero-lag minimum.
 */
const AUDIO_SAMPLE_RATE = 48000;
const AUDIO_CHANNELS = 2;
const AUDIO_MARKER_FRACTIONS = [0.1, 0.5, 0.9] as const;
const AUDIO_MARKER_WINDOW_SECONDS = 0.02;
const AUDIO_MARKER_CHIRP_SECONDS = 0.016;
const AUDIO_MARKER_AMPLITUDE = 0.45;
const AUDIO_BASE_COMPONENTS = [
  { hz: 173.37, amplitude: 0.055, phase: 0.13 },
  { hz: 287.11, amplitude: 0.045, phase: 1.17 },
  { hz: 431.93, amplitude: 0.035, phase: 2.31 },
  { hz: 613.47, amplitude: 0.025, phase: 0.71 },
] as const;

interface AudioMarkerPlan {
  fraction: number;
  timeMicros: string;
  sampleIndex: number;
  window: { lo: number; hi: number; samples: number; seconds: number };
  chirp: { samples: number; seconds: number; hzStart: number[]; hzEnd: number[]; amplitude: number };
}

interface SyncAudio {
  interleaved: Int16Array;
  markerPlan: AudioMarkerPlan[];
  guard: {
    finite: true;
    sampleRate: number;
    channels: number;
    frameCount: number;
    durationMicros: string;
    peak: number;
    dc: number[];
    dcResidual: number[];
    rms: number[];
    quantizedPeak: number;
    range: string;
  };
}

interface OrientationFixture {
  orientation: Orientation;
  width: number;
  height: number;
  /** Credible, pre-declared normalized subject ROI (derived from the drawn plate box). */
  subject: { x: number; y: number; width: number; height: number };
}

const ORIENTATION_FIXTURES: readonly OrientationFixture[] = [
  { orientation: '16:9', width: 1920, height: 1080, subject: { x: 0.36, y: 0.14, width: 0.28, height: 0.68 } },
  { orientation: '9:16', width: 1080, height: 1920, subject: { x: 0.22, y: 0.1, width: 0.56, height: 0.46 } },
  { orientation: '1:1', width: 1080, height: 1080, subject: { x: 0.3, y: 0.12, width: 0.4, height: 0.62 } },
];

interface SubjectGeometry {
  /** Even-aligned pixel box actually drawn into the plate. */
  pixels: { x: number; y: number; width: number; height: number };
  /** Normalized box derived from `pixels`, so the declared ROI is the real subject. */
  box: { x: number; y: number; width: number; height: number };
}

interface MgClip {
  type: 'mg';
  id: string;
  name: string;
  startMicros: string;
  durationMicros: string;
  shotId: string;
  seed: number;
  props: Record<string, unknown>;
  handoff: Handoff;
}

interface ProviderPlan {
  shotId: string;
  orientation: Orientation;
  orientationKey: string;
  clipId: string;
  locator: string;
  file: string;
  width: number;
  height: number;
  frameBytes: number;
  frameCount: number;
  startMicros: string;
  durationMicros: string;
  request: Omit<RenderRequest, 'frame'>;
  determinant: ReturnType<typeof renderDeterminant>;
  syncMarkers: Array<{ label: string; frame: number; timeMicros: string }>;
}

const sha256File = (buf: Buffer | Uint8Array) => `sha256:${createHash('sha256').update(buf).digest('hex')}`;

async function sha256Path(file: string): Promise<string> {
  const hasher = createHash('sha256');
  for await (const chunk of createReadStream(file)) hasher.update(chunk as Buffer);
  return `sha256:${hasher.digest('hex')}`;
}

async function readSlice(file: string, offset: number, length: number): Promise<Buffer> {
  const handle = await open(file, 'r');
  try {
    const buf = Buffer.alloc(length);
    const { bytesRead } = await handle.read(buf, 0, length, offset);
    if (bytesRead !== length) throw new Error(`short read ${file} @${offset}: ${bytesRead}/${length}`);
    return buf;
  } finally {
    await handle.close();
  }
}

async function writeChunk(stream: WriteStream, buf: Buffer): Promise<void> {
  // Back-pressure aware: never buffer more than one frame beyond the stream's
  // high-water mark, so provider bytes never accumulate in a giant array.
  if (!stream.write(buf)) await once(stream, 'drain');
}

function assertConfined(dir: string) {
  const realTmp = path.resolve(tmpdir());
  const real = path.resolve(dir);
  if (real !== realTmp && !real.startsWith(realTmp + path.sep)) throw new Error(`fixture dir must live under ${realTmp}, got ${real}`);
  if (real.startsWith(path.resolve(import.meta.dirname, '../../..'))) throw new Error('fixture dir must not be inside the repository');
}

let counter = 0;
const uid = (prefix: number) => {
  counter += 1;
  return `${prefix.toString(16).padStart(8, '0')}-0000-4000-8000-${counter.toString(16).padStart(12, '0')}`;
};
const micros = (seconds: number) => String(Math.round(seconds * 1_000_000));
const projectTime = (startMicros: string, frame: number) =>
  (BigInt(startMicros) + BigInt(frameToMicros(frame, FPS.numerator, FPS.denominator))).toString();

function even(value: number): number {
  return Math.max(2, Math.round(value / 2) * 2);
}

/** Even-aligned drawn subject box + the normalized ROI derived from it. */
function subjectGeometry(fx: OrientationFixture): SubjectGeometry {
  const x = even(fx.subject.x * fx.width);
  const y = even(fx.subject.y * fx.height);
  const width = even(fx.subject.width * fx.width);
  const height = even(fx.subject.height * fx.height);
  if (x + width > fx.width || y + height > fx.height) throw new Error(`subject box overflows ${fx.orientation} plate`);
  return {
    pixels: { x, y, width, height },
    box: { x: x / fx.width, y: y / fx.height, width: width / fx.width, height: height / fx.height },
  };
}

function ffmpeg(input: string[], output: string[], file: string) {
  // Input options before -i, output determinism flags before the output path.
  // -n makes an accidental collision a hard error instead of overwriting evidence.
  execFileSync('ffmpeg', ['-hide_banner', '-loglevel', 'error', '-n', ...input, ...output, '-fflags', '+bitexact', '-flags:v', '+bitexact', '-flags:a', '+bitexact', '-map_metadata', '-1', file], { stdio: 'pipe' });
}

function ffprobe(file: string) {
  const json = execFileSync('ffprobe', ['-v', 'error', '-print_format', 'json', '-show_streams', '-show_format', file], { encoding: 'utf8' });
  return JSON.parse(json) as {
    streams: Array<{ index: number; codec_type: string; codec_name: string; width?: number; height?: number; pix_fmt?: string; sample_rate?: string; channels?: number }>;
    format: { format_name: string; duration: string };
  };
}

/** Deterministic smooth nonperiodic bed + finite chirp markers at 0.1/0.5/0.9. */
function buildSyncAudio(totalSeconds: number): SyncAudio {
  const frameCount = Math.round(totalSeconds * AUDIO_SAMPLE_RATE);
  const samples = Array.from({ length: AUDIO_CHANNELS }, () => new Float64Array(frameCount));
  for (let ch = 0; ch < AUDIO_CHANNELS; ch += 1) {
    const out = samples[ch]!;
    for (let n = 0; n < frameCount; n += 1) {
      const t = n / AUDIO_SAMPLE_RATE;
      let value = 0;
      for (const component of AUDIO_BASE_COMPONENTS) {
        value += component.amplitude * Math.sin(2 * Math.PI * component.hz * t + component.phase + ch * 0.37);
      }
      // Slow, incommensurate amplitude motion keeps the bed nonperiodic.
      value *= 0.75 + 0.25 * Math.sin(2 * Math.PI * 0.173 * t + 0.41 + ch * 0.23);
      out[n] = value;
    }
  }

  const chirpSamples = Math.max(8, Math.round(AUDIO_MARKER_CHIRP_SECONDS * AUDIO_SAMPLE_RATE));
  const chirpSeconds = (chirpSamples - 1) / AUDIO_SAMPLE_RATE;
  const windowSamples = Math.max(8, Math.round(AUDIO_MARKER_WINDOW_SECONDS * AUDIO_SAMPLE_RATE));
  const markerPlan: AudioMarkerPlan[] = [];
  for (const fraction of AUDIO_MARKER_FRACTIONS) {
    const center = Math.round(fraction * frameCount);
    const start = center - Math.floor(chirpSamples / 2);
    const hzStart = [1200, 1850];
    const hzEnd = [9000, 7500];
    for (let ch = 0; ch < AUDIO_CHANNELS; ch += 1) {
      const f0 = hzStart[ch]!;
      const f1 = hzEnd[ch]!;
      const out = samples[ch]!;
      for (let k = 0; k < chirpSamples; k += 1) {
        const index = start + k;
        if (index < 0 || index >= frameCount) continue;
        const t = k / AUDIO_SAMPLE_RATE;
        const hann = 0.5 - 0.5 * Math.cos((2 * Math.PI * k) / (chirpSamples - 1));
        const phase = 2 * Math.PI * (f0 * t + (0.5 * (f1 - f0) * t * t) / chirpSeconds);
        out[index]! += AUDIO_MARKER_AMPLITUDE * hann * Math.sin(phase + ch * 0.5);
      }
    }
    const lo = Math.max(0, center - Math.floor(windowSamples / 2));
    const hi = Math.min(frameCount, center + Math.floor(windowSamples / 2));
    markerPlan.push({
      fraction,
      timeMicros: micros(fraction * totalSeconds),
      sampleIndex: center,
      window: { lo, hi, samples: hi - lo, seconds: (hi - lo) / AUDIO_SAMPLE_RATE },
      chirp: { samples: chirpSamples, seconds: chirpSeconds, hzStart, hzEnd, amplitude: AUDIO_MARKER_AMPLITUDE },
    });
  }

  // DC/range guard before quantization: finite, zero-mean, non-silent, headroom.
  const dc: number[] = [];
  const dcResidual: number[] = [];
  const rms: number[] = [];
  let peak = 0;
  for (const out of samples) {
    let sum = 0;
    for (const value of out) {
      if (!Number.isFinite(value)) throw new Error('sync audio produced a non-finite sample');
      sum += value;
    }
    const mean = sum / frameCount;
    dc.push(mean);
    let sumSquares = 0;
    let residualSum = 0;
    for (let n = 0; n < frameCount; n += 1) {
      out[n]! -= mean;
      const value = out[n]!;
      if (!Number.isFinite(value)) throw new Error('sync audio DC removal produced a non-finite sample');
      residualSum += value;
      peak = Math.max(peak, Math.abs(value));
      sumSquares += value * value;
    }
    dcResidual.push(residualSum / frameCount);
    rms.push(Math.sqrt(sumSquares / frameCount));
  }
  const dcMax = Math.max(...dc.map(Math.abs));
  const residualMax = Math.max(...dcResidual.map(Math.abs));
  if (!(peak > 0.01 && peak <= 0.95)) throw new Error(`sync audio peak ${peak} outside (0.01, 0.95]`);
  if (!(dcMax <= 1e-4)) throw new Error(`sync audio pre-removal DC ${dcMax} exceeds guard`);
  if (!(residualMax <= 1e-12)) throw new Error(`sync audio residual DC ${residualMax} exceeds guard`);
  if (!rms.every((value) => value > 0.01)) throw new Error(`sync audio is silent: ${rms.join(', ')}`);

  const interleaved = new Int16Array(frameCount * AUDIO_CHANNELS);
  let quantizedPeak = 0;
  for (let n = 0; n < frameCount; n += 1) {
    for (let ch = 0; ch < AUDIO_CHANNELS; ch += 1) {
      const quantized = Math.max(-32768, Math.min(32767, Math.round(samples[ch]![n]! * 32767)));
      interleaved[n * AUDIO_CHANNELS + ch] = quantized;
      quantizedPeak = Math.max(quantizedPeak, Math.abs(quantized));
    }
  }
  if (quantizedPeak >= 32768) throw new Error(`sync audio quantized peak ${quantizedPeak} overflowed s16`);

  return {
    interleaved,
    markerPlan,
    guard: {
      finite: true,
      sampleRate: AUDIO_SAMPLE_RATE,
      channels: AUDIO_CHANNELS,
      frameCount,
      durationMicros: micros(totalSeconds),
      peak,
      dc,
      dcResidual,
      rms,
      quantizedPeak,
      range: 'float PCM [-0.95,0.95] -> s16 [-32768,32767]',
    },
  };
}

/** Deterministic 16-bit PCM WAV writer (no external process, no timestamps). */
function pcm16Wav(interleaved: Int16Array, sampleRate: number, channels: number): Buffer {
  const dataBytes = interleaved.length * 2;
  const buffer = Buffer.alloc(44 + dataBytes);
  buffer.write('RIFF', 0, 'ascii');
  buffer.writeUInt32LE(36 + dataBytes, 4);
  buffer.write('WAVE', 8, 'ascii');
  buffer.write('fmt ', 12, 'ascii');
  buffer.writeUInt32LE(16, 16);
  buffer.writeUInt16LE(1, 20);
  buffer.writeUInt16LE(channels, 22);
  buffer.writeUInt32LE(sampleRate, 24);
  buffer.writeUInt32LE(sampleRate * channels * 2, 28);
  buffer.writeUInt16LE(channels * 2, 32);
  buffer.writeUInt16LE(16, 34);
  buffer.write('data', 36, 'ascii');
  buffer.writeUInt32LE(dataBytes, 40);
  for (let i = 0; i < interleaved.length; i += 1) buffer.writeInt16LE(interleaved[i]!, 44 + i * 2);
  return buffer;
}

function buildProject(fx: OrientationFixture, geometry: SubjectGeometry, totalSeconds: number, footage: { relativePath: string; probe: ReturnType<typeof ffprobe> }, audio: { relativePath: string; probe: ReturnType<typeof ffprobe> }) {
  counter = 0;
  const canvas = {
    id: uid(0x22222222),
    aspectRatio: fx.orientation,
    width: fx.width,
    height: fx.height,
    safeArea: SAFE_AREA_PRESETS[fx.orientation],
  };
  const footageAsset = {
    id: uid(0x33333333),
    kind: 'footage' as const,
    relativePath: footage.relativePath,
    contentHash: '',
    probe: {
      container: footage.probe.format.format_name.split(',')[0]!,
      durationMicros: micros(Number(footage.probe.format.duration)),
      streams: footage.probe.streams.map((s) => ({
        index: s.index,
        kind: s.codec_type === 'video' ? ('video' as const) : ('audio' as const),
        codec: s.codec_name,
        ...(s.width ? { width: s.width } : {}),
        ...(s.height ? { height: s.height } : {}),
        ...(s.sample_rate ? { sampleRate: Number(s.sample_rate) } : {}),
        ...(s.channels ? { channels: s.channels } : {}),
      })),
    },
  };
  const audioAsset = {
    id: uid(0x33333333),
    kind: 'audio' as const,
    relativePath: audio.relativePath,
    contentHash: '',
    probe: {
      container: audio.probe.format.format_name.split(',')[0]!,
      durationMicros: micros(Number(audio.probe.format.duration)),
      streams: audio.probe.streams.map((s) => ({
        index: s.index,
        kind: 'audio' as const,
        codec: s.codec_name,
        ...(s.sample_rate ? { sampleRate: Number(s.sample_rate) } : {}),
        ...(s.channels ? { channels: s.channels } : {}),
      })),
    },
  };
  const videoTrack = { id: uid(0x44444444), kind: 'video' as const, name: 'V1 plate', muted: false, locked: false, clips: [] as unknown[] };
  const audioTrack = { id: uid(0x44444444), kind: 'audio' as const, name: 'A1 tone', muted: false, locked: false, clips: [] as unknown[] };
  const mgTrack = { id: uid(0x44444444), kind: 'mg' as const, name: 'MG alpha providers', muted: false, locked: false, clips: [] as unknown[] };

  videoTrack.clips.push({ type: 'footage', id: uid(0x55555555), name: 'clean plate', startMicros: '0', durationMicros: micros(totalSeconds), sourceInMicros: '0', assetId: footageAsset.id, playbackRate: { numerator: 1, denominator: 1 } });
  audioTrack.clips.push({ type: 'audio', id: uid(0x55555555), name: 'tone', startMicros: '0', durationMicros: micros(totalSeconds), sourceInMicros: '0', assetId: audioAsset.id, gainDb: 0 });

  // Native MG mapping: shotId + library sample props + chained handoff, exactly
  // as the demo project and the desktop insert path build mg clips.
  let start = 0;
  let handoff = undefined as Handoff | undefined;
  for (const shotId of ALPHA_SHOTS) {
    const def = getLibraryShot(shotId)!.definition;
    const seconds = Number(def.renderHints.defaultDurationMicros) / 1e6;
    const request = sampleRequest(shotId, fx.orientation, LOCALE, { fps: FPS, seed: 700, handoff });
    const props = sampleProps(shotId, LOCALE);
    // The authored callout annotates this fixture's real pre-declared subject box
    // — `subjectGeometry(fx).box`, the exact normalized box drawn into the plate
    // and declared as prebenchmark `subjectBox` — instead of the library sample
    // box. The ROI itself is untouched; only the shot's `target` prop changes.
    if (shotId === 'aroll-smart-callout') props.target = geometry.box;
    // One props object for both the stored native clip and the request that
    // produces the handoff chain, so the provider renderer (which rebuilds its
    // request from the stored clip) renders exactly the authored params.
    request.props = props;
    mgTrack.clips.push({
      type: 'mg',
      id: uid(0x55555555),
      name: def.title.split(' / ')[0]!,
      startMicros: micros(start),
      durationMicros: micros(seconds),
      shotId,
      seed: request.seed,
      props,
      handoff: request.handoff,
    } satisfies MgClip);
    handoff = shotHandoffOut(request);
    start += seconds;
  }

  const project = {
    schemaVersion: '1.1.0' as const,
    id: uid(0x11111111),
    name: `C06-B fixture ${fx.orientation}`,
    revision: 0,
    createdAt: '2026-01-01T00:00:00.000Z',
    updatedAt: '2026-01-01T00:00:00.000Z',
    timebase: { unit: 'microsecond' as const, fps: FPS },
    canvases: [canvas],
    assets: [footageAsset, audioAsset],
    tracks: [videoTrack, audioTrack, mgTrack],
    semanticAnchors: [
      {
        id: uid(0x66666666),
        kind: 'subject' as const,
        label: 'declared subject ROI',
        startMicros: '0',
        endMicros: micros(totalSeconds),
        bbox: geometry.box,
        confidence: 0.9,
      },
    ],
    cueToSfx: [],
    variants: [],
  };
  return { project, footageAsset, audioAsset };
}

/** Viewport taken from the project canvas, not a fresh default. */
function viewportOf(canvas: { width: number; height: number; aspectRatio: string; safeArea: { top: number; right: number; bottom: number; left: number } }): RenderRequest['viewport'] {
  return { width: canvas.width, height: canvas.height, orientation: canvas.aspectRatio as Orientation, safeArea: canvas.safeArea };
}

/** Render request rebuilt from the *stored* clip: exact props, handoff, seed, fps, viewport. */
function requestForClip(clip: MgClip, canvas: Parameters<typeof viewportOf>[0]): Omit<RenderRequest, 'frame'> {
  return {
    shotId: clip.shotId,
    fpsNumerator: FPS.numerator,
    fpsDenominator: FPS.denominator,
    durationInFrames: durationInFramesFromMicros(clip.durationMicros, FPS.numerator, FPS.denominator),
    props: clip.props,
    viewport: viewportOf(canvas),
    seed: clip.seed,
    handoff: clip.handoff,
  };
}

/** The complete project canvas (`project.canvases[0]`), i.e. the contract `CanvasSpec`. */
type ProjectCanvas = {
  id: string;
  aspectRatio: Orientation;
  width: number;
  height: number;
  safeArea: { top: number; right: number; bottom: number; left: number };
};

/**
 * `media.cache.ingest` key for one provider.
 *
 * Every render-identity field (props, seed, handoffs, fps, durationMicros) is
 * forwarded from the render determinant unchanged: the determinant keeps the
 * *motion* viewport (`orientation` + safeArea) the browser renders with, and
 * that shape is what the browser's own cache-key hash covers. The key's
 * `viewport` alone is the exact project `CanvasSpec` from `project.canvases[0]`
 * (`id` + `aspectRatio`), because native `MgKey::hash` validates it against the
 * project schema's `CanvasSpec` (`additionalProperties: false`, so the
 * motion-only `orientation` would be rejected while a missing `id`/
 * `aspectRatio` is invalid). Dimensions/aspect must agree with the determinant,
 * so a mismatched canvas can never be published as an ingest key.
 */
function ingestKeyOf(determinant: ProviderPlan['determinant'], sourceHash: string, canvas: ProjectCanvas) {
  if (
    determinant.viewport.width !== canvas.width ||
    determinant.viewport.height !== canvas.height ||
    determinant.viewport.orientation !== canvas.aspectRatio
  ) {
    throw new Error(
      `canvas ${canvas.id} ${canvas.aspectRatio} ${canvas.width}x${canvas.height} does not match determinant viewport ${determinant.viewport.orientation} ${determinant.viewport.width}x${determinant.viewport.height}`,
    );
  }
  const viewport = {
    id: canvas.id,
    aspectRatio: canvas.aspectRatio,
    width: canvas.width,
    height: canvas.height,
    safeArea: { top: canvas.safeArea.top, right: canvas.safeArea.right, bottom: canvas.safeArea.bottom, left: canvas.safeArea.left },
  };
  if (!validateCanvasSpec(viewport)) {
    throw new Error(`ingest key viewport is not a contract CanvasSpec (${canvas.aspectRatio}): ${JSON.stringify(validateCanvasSpec.errors)}`);
  }
  return { ...mgKeyOf({ determinant, sourceHash, codec: 'ffv1' }), viewport };
}

function keyWithoutSource(determinant: ProviderPlan['determinant'], canvas: ProjectCanvas) {
  const { sourceHash: _pending, ...rest } = ingestKeyOf(determinant, 'sha256:pending', canvas);
  void _pending;
  return rest;
}

async function main() {
  const startedAt = Date.now();
  assertConfined(OUT);
  if (existsSync(OUT)) throw new Error(`refusing to write into existing fixture dir (never overwrite evidence): ${OUT}`);
  await mkdir(OUT, { recursive: true });
  await mkdir(path.join(OUT, 'media'), { recursive: true });
  await mkdir(path.join(OUT, 'projects'), { recursive: true });
  await mkdir(path.join(OUT, 'mg'), { recursive: true });

  for (const bin of ['ffmpeg', 'ffprobe']) if (!which(bin)) throw new Error(`${bin} not found on PATH`);

  const geometries = new Map<Orientation, SubjectGeometry>();
  for (const fx of ORIENTATION_FIXTURES) geometries.set(fx.orientation, subjectGeometry(fx));

  const totalSeconds = ALPHA_SHOTS.reduce((sum, id) => sum + Number(getLibraryShot(id)!.definition.renderHints.defaultDurationMicros) / 1e6, 0);

  // 1. Real, clean media: a solid plate with a known subject box at the declared
  //    ROI, one clip long. The subject box is the ROI — not fudged to pass QC.
  const media: Array<Record<string, unknown>> = [];
  const mediaByOrientation = new Map<Orientation, { relativePath: string; probe: ReturnType<typeof ffprobe> }>();
  for (const fx of ORIENTATION_FIXTURES) {
    const geometry = geometries.get(fx.orientation)!;
    const relativePath = `media/plate-${fx.orientation.replace(':', 'x')}.mp4`;
    const file = path.join(OUT, relativePath);
    const p = geometry.pixels;
    ffmpeg(
      ['-f', 'lavfi', '-i', `color=c=0x0E1117:size=${fx.width}x${fx.height}:rate=${FPS.numerator}`],
      ['-t', `${totalSeconds}`, '-vf', `drawbox=x=${p.x}:y=${p.y}:w=${p.width}:h=${p.height}:color=0x5B8CFF@1.0:t=fill`, '-c:v', 'libx264', '-preset', 'ultrafast', '-threads', '1', '-pix_fmt', 'yuv420p', '-movflags', '+faststart'],
      file,
    );
    const probe = ffprobe(file);
    const bytes = await readFile(file);
    media.push({
      kind: 'footage',
      relativePath,
      bytes: bytes.length,
      sha256: sha256File(bytes),
      pixFmt: probe.streams.find((s) => s.codec_type === 'video')?.pix_fmt,
      width: fx.width,
      height: fx.height,
      durationMicros: micros(Number(probe.format.duration)),
      subjectBox: geometry.box,
      subjectPixels: geometry.pixels,
    });
    mediaByOrientation.set(fx.orientation, { relativePath, probe });
  }
  const audioRel = 'media/tone-48k.wav';
  const audioFile = path.join(OUT, audioRel);
  const syncAudio = buildSyncAudio(totalSeconds);
  await writeFile(audioFile, pcm16Wav(syncAudio.interleaved, AUDIO_SAMPLE_RATE, AUDIO_CHANNELS));
  const audioProbe = ffprobe(audioFile);
  const audioBytes = await readFile(audioFile);
  const audio = { relativePath: audioRel, probe: audioProbe };
  const audioPlan = {
    relativePath: audioRel,
    generator: 'deterministic in-process PCM: incommensurate smooth bed + Hann-windowed linear chirp markers',
    sampleRate: AUDIO_SAMPLE_RATE,
    channels: AUDIO_CHANNELS,
    durationMicros: micros(totalSeconds),
    markerFractions: [...AUDIO_MARKER_FRACTIONS],
    markers: syncAudio.markerPlan,
    guard: syncAudio.guard,
  };
  media.push({ kind: 'audio', relativePath: audioRel, bytes: audioBytes.length, sha256: sha256File(audioBytes), sampleRate: Number(audioProbe.streams[0]!.sample_rate), channels: audioProbe.streams[0]!.channels, markerPlan: syncAudio.markerPlan, guard: syncAudio.guard });

  // 2. Projects + the pre-benchmark declaration (ROI/subjectBox/sync markers).
  const ajv = new Ajv({ allErrors: true, strict: false });
  addFormats(ajv);
  const validateProject = ajv.compile(projectSchema);
  const projects: Array<Record<string, unknown>> = [];
  const built = new Map<Orientation, { project: any; canvas: any; mgClips: MgClip[] }>();
  const prebenchmark: Record<string, unknown> = { declaredAt: new Date().toISOString(), locale: LOCALE, fps: FPS, audio: audioPlan, orientations: {} };
  for (const fx of ORIENTATION_FIXTURES) {
    const mediaEntry = mediaByOrientation.get(fx.orientation)!;
    const geometry = geometries.get(fx.orientation)!;
    const { project, footageAsset, audioAsset } = buildProject(fx, geometry, totalSeconds, mediaEntry, audio);
    const footageBytes = await readFile(path.join(OUT, mediaEntry.relativePath));
    const audioAssetBytes = await readFile(path.join(OUT, audio.relativePath));
    footageAsset.contentHash = sha256File(footageBytes);
    audioAsset.contentHash = sha256File(audioAssetBytes);
    if (!validateProject(project)) throw new Error(`fixture project invalid for ${fx.orientation}: ${ajv.errorsText(validateProject.errors)}`);
    const projectFile = path.join(OUT, 'projects', `${fx.orientation.replace(':', 'x')}.json`);
    const text = `${JSON.stringify(project, null, 2)}\n`;
    await writeFile(projectFile, text);
    const projectBytes = Buffer.from(text);
    projects.push({ orientation: fx.orientation, path: path.relative(OUT, projectFile), bytes: projectBytes.length, sha256: sha256File(projectBytes), schemaValid: true });

    const canvas = project.canvases[0]!;
    const mgClips = project.tracks[2]!.clips as unknown as MgClip[];
    built.set(fx.orientation, { project, canvas, mgClips });

    const mgPlan = mgClips.map((clip) => {
      const request = requestForClip(clip, canvas);
      const moments = keyMomentsFor(shotRegistry, request);
      const frameCount = request.durationInFrames;
      const markers = [
        { label: 'clip-start', frame: 0, timeMicros: clip.startMicros },
        { label: 'entry', frame: moments.entry, timeMicros: projectTime(clip.startMicros, moments.entry) },
        { label: 'peak', frame: moments.peak, timeMicros: projectTime(clip.startMicros, moments.peak) },
        { label: 'freeze', frame: moments.freeze, timeMicros: projectTime(clip.startMicros, moments.freeze) },
        { label: 'clip-end', frame: frameCount, timeMicros: (BigInt(clip.startMicros) + BigInt(clip.durationMicros)).toString() },
      ];
      return { shotId: clip.shotId, clipId: clip.id, seed: clip.seed, startMicros: clip.startMicros, durationMicros: clip.durationMicros, frameCount, syncMarkers: markers };
    });
    (prebenchmark.orientations as Record<string, unknown>)[fx.orientation] = {
      canvas: { width: fx.width, height: fx.height, safeArea: canvas.safeArea },
      roi: geometry.box,
      subjectBox: geometry.box,
      syncMarkers: mgPlan,
      mgClips: mgPlan.map(({ syncMarkers: _s, ...rest }) => { void _s; return rest; }),
    };
  }
  await writeFile(path.join(OUT, 'prebenchmark.json'), `${JSON.stringify(prebenchmark, null, 2)}\n`);

  // 3. Build the full provider plan (one determinant pass per clip, no raster):
  //    exact clip props/handoff/seed + project fps + canvas viewport.
  const plans: ProviderPlan[] = [];
  for (const fx of ORIENTATION_FIXTURES) {
    const { canvas, mgClips } = built.get(fx.orientation)!;
    const orientationKey = fx.orientation.replace(':', 'x');
    for (const clip of mgClips) {
      const request = requestForClip(clip, canvas);
      const frameCount = request.durationInFrames;
      const width = request.viewport.width;
      const height = request.viewport.height;
      const locator = `mg/${clip.shotId}.${orientationKey}.rgba`;
      const moments = keyMomentsFor(shotRegistry, request);
      const syncMarkers = [
        { label: 'clip-start', frame: 0, timeMicros: clip.startMicros },
        { label: 'entry', frame: moments.entry, timeMicros: projectTime(clip.startMicros, moments.entry) },
        { label: 'peak', frame: moments.peak, timeMicros: projectTime(clip.startMicros, moments.peak) },
        { label: 'freeze', frame: moments.freeze, timeMicros: projectTime(clip.startMicros, moments.freeze) },
        { label: 'clip-end', frame: frameCount, timeMicros: (BigInt(clip.startMicros) + BigInt(clip.durationMicros)).toString() },
      ];
      plans.push({
        shotId: clip.shotId,
        orientation: fx.orientation,
        orientationKey,
        clipId: clip.id,
        locator,
        file: path.join(OUT, locator),
        width,
        height,
        frameBytes: width * height * 4,
        frameCount,
        startMicros: clip.startMicros,
        durationMicros: clip.durationMicros,
        request,
        determinant: renderDeterminant(shotRegistry, request),
        syncMarkers,
      });
    }
  }

  // 4. Premanifest: written BEFORE any MG frame is rasterized. Declares every
  //    provider, its clip id, locator, frame range, determinant digest and the
  //    ingest-key template (sourceHash resolved in manifest.json after baking).
  const premanifest = {
    fixture: 'c06-b-three-orientation',
    phase: 'pre-render',
    declaredAt: new Date().toISOString(),
    locale: LOCALE,
    fps: FPS,
    totalFrames: plans.reduce((n, p) => n + p.frameCount, 0),
    providers: plans.map((p) => ({
      shotId: p.shotId,
      orientation: p.orientation,
      clipId: p.clipId,
      locator: p.locator,
      width: p.width,
      height: p.height,
      frameBytes: p.frameBytes,
      frameCount: p.frameCount,
      startMicros: p.startMicros,
      durationMicros: p.durationMicros,
      determinantDigest: p.determinant.digest,
      determinantDurationMicros: p.determinant.durationMicros,
      syncMarkers: p.syncMarkers,
      mediaCacheIngestTemplate: {
        clipId: p.clipId,
        locator: p.locator,
        expectedRevision: built.get(p.orientation)!.project.revision,
        video: false,
        keyWithoutSource: keyWithoutSource(p.determinant, built.get(p.orientation)!.canvas),
        sourceHash: 'pending-bake',
      },
    })),
  };
  await writeFile(path.join(OUT, 'premanifest.json'), `${JSON.stringify(premanifest, null, 2)}\n`);

  // 5. True alpha MG provider sequences via the shared render entry + real
  //    rasterizer. Bytes are streamed straight to the provider file; only small
  //    hash records are retained.
  const server = await startServer();
  const browser = await Browser.launch();
  const page = await browser.newPage(1920, 1080);
  await page.goto(`${server.origin}/stage.html`);
  await page.evaluate('window.__preload');
  const fontStatus = await page.evaluate<string[]>('window.__fontStatus()');
  if (!fontStatus.every((s) => s.endsWith('loaded'))) throw new Error(`bundled fonts failed to load: ${fontStatus.join(', ')}`);

  let capturePreview = false;
  let previewPng: Buffer | undefined;
  const rasterize: RgbaRasterizer = async (svg, { width, height, background }) => {
    const b64 = await page.evaluate<string>(`window.__rasterize(${JSON.stringify(svg)}, ${width}, ${height}, ${JSON.stringify(background)})`);
    // Keep the freeze frame's PNG bytes so the preview artifact survives the
    // switch from one still per shot to a full provider sequence.
    if (capturePreview) previewPng = Buffer.from(b64, 'base64');
    const img = decodePng(Buffer.from(b64, 'base64'));
    if (img.width !== width || img.height !== height) throw new Error(`rasterizer returned ${img.width}×${img.height}, expected ${width}×${height}`);
    return img.data;
  };

  interface ProviderResult {
    shotId: string;
    orientation: Orientation;
    clipId: string;
    locator: string;
    width: number;
    height: number;
    frameBytes: number;
    frameCount: number;
    startMicros: string;
    durationMicros: string;
    fileBytes: number;
    fileSha256: string;
    preview: { locator: string; sha256: string };
    frameHashes: string[];
    sampleFrames: Array<{ frame: number; sha256: string; coverage: number }>;
    deterministic: boolean;
    exportParity: boolean;
    mediaCacheIngest: MediaCacheIngestInput;
  }

  const providers: ProviderResult[] = [];
  try {
    for (const plan of plans) {
      const stream = createWriteStream(plan.file);
      const fileHasher = createHash('sha256');
      const frameHashes: string[] = [];
      const freezeFrame = plan.syncMarkers.find((m) => m.label === 'freeze')!.frame;
      previewPng = undefined;
      let parity = true;
      try {
        for (let frame = 0; frame < plan.frameCount; frame += 1) {
          const request: RenderRequest = { ...plan.request, frame };
          capturePreview = frame === freezeFrame;
          const rendered = await renderFrameRgba(shotRegistry, request, rasterize);
          capturePreview = false;
          if (rendered.rgba.length !== plan.frameBytes) throw new Error(`${plan.shotId} ${plan.orientation} frame ${frame}: RGBA length ${rendered.rgba.length}, expected ${plan.frameBytes}`);
          if (rendered.transparent !== true) throw new Error(`${plan.shotId} ${plan.orientation} frame ${frame}: expected a transparent alpha MG provider`);
          const buf = Buffer.from(rendered.rgba.buffer, rendered.rgba.byteOffset, rendered.rgba.byteLength);
          await writeChunk(stream, buf);
          fileHasher.update(buf);
          frameHashes.push(rendered.rgbaHash);
          // Export parity on sampled frames: the frame server must hash the same SVG.
          if (frame === 0 || frame === Math.floor(plan.frameCount / 2) || frame === plan.frameCount - 1) {
            const exportFrame = frameServer.renderFrame(request);
            if (exportFrame.sha256 !== rendered.svgHash) throw new Error(`${plan.shotId} ${plan.orientation} frame ${frame}: frame-server SVG hash differs from the shared render entry`);
            if (exportFrame.transparent !== rendered.transparent) throw new Error(`${plan.shotId} ${plan.orientation} frame ${frame}: frame-server transparency differs`);
            parity = parity && true;
          }
        }
      } finally {
        stream.end();
        await finished(stream);
      }

      const fileSha256 = `sha256:${fileHasher.digest('hex')}`;
      const fileStat = await stat(plan.file);
      if (fileStat.size !== plan.frameCount * plan.frameBytes) throw new Error(`${plan.shotId} ${plan.orientation}: provider size ${fileStat.size}, expected ${plan.frameCount * plan.frameBytes}`);

      // Freeze preview PNG (unchanged artifact from the still-frame pass).
      if (!previewPng) throw new Error(`${plan.shotId} ${plan.orientation}: freeze frame ${freezeFrame} was not rasterized`);
      const previewLocator = `mg/${plan.shotId}.${plan.orientationKey}.png`;
      await writeFile(path.join(OUT, previewLocator), previewPng);
      const preview = { locator: previewLocator, sha256: sha256File(previewPng) };

      // Validate actual written bytes: re-read sampled frames, re-hash the whole
      // file, and re-render one sample frame to prove byte-level determinism.
      const sampleIndices = [...new Set([0, Math.floor(plan.frameCount / 2), plan.frameCount - 1])];
      const sampleFrames: ProviderResult['sampleFrames'] = [];
      for (const frame of sampleIndices) {
        const bytes = await readSlice(plan.file, frame * plan.frameBytes, plan.frameBytes);
        const digest = sha256File(bytes);
        if (digest !== frameHashes[frame]) throw new Error(`${plan.shotId} ${plan.orientation} frame ${frame}: written bytes ${digest} != rendered ${frameHashes[frame]}`);
        sampleFrames.push({ frame, sha256: digest, coverage: countOpaque(bytes) / (plan.width * plan.height) });
      }
      if ((await sha256Path(plan.file)) !== fileSha256) throw new Error(`${plan.shotId} ${plan.orientation}: re-read file hash differs from streamed hash`);
      const determinismFrame = sampleIndices[Math.floor(sampleIndices.length / 2)]!;
      const again = await renderFrameRgba(shotRegistry, { ...plan.request, frame: determinismFrame }, rasterize);
      if (again.rgbaHash !== frameHashes[determinismFrame]) throw new Error(`${plan.shotId} ${plan.orientation} frame ${determinismFrame}: re-render is nondeterministic`);

      const mediaCacheIngest: MediaCacheIngestInput = {
        clipId: plan.clipId,
        locator: plan.locator,
        expectedRevision: built.get(plan.orientation)!.project.revision,
        video: false,
        key: ingestKeyOf(plan.determinant, fileSha256, built.get(plan.orientation)!.canvas),
      };

      providers.push({
        shotId: plan.shotId,
        orientation: plan.orientation,
        clipId: plan.clipId,
        locator: plan.locator,
        width: plan.width,
        height: plan.height,
        frameBytes: plan.frameBytes,
        frameCount: plan.frameCount,
        startMicros: plan.startMicros,
        durationMicros: plan.durationMicros,
        fileBytes: fileStat.size,
        fileSha256,
        preview,
        frameHashes,
        sampleFrames,
        deterministic: true,
        exportParity: parity,
        mediaCacheIngest,
      });
      console.log(`MG ${plan.shotId} ${plan.orientation} ${plan.width}x${plan.height} frames=${plan.frameCount} bytes=${fileStat.size}B ${fileSha256.slice(0, 19)} coverage=${sampleFrames[0]!.coverage.toFixed(4)}`);
    }
  } finally {
    await browser.close();
    await server.close();
  }

  // 6. Manifest: per-file sha256 + per-frame hashes + the exact C05 ingest input
  //    for every clip, plus the 4:2:0 comparator handoff.
  const manifest = {
    fixture: 'c06-b-three-orientation',
    generatedAt: new Date().toISOString(),
    root: OUT,
    locale: LOCALE,
    fps: FPS,
    timeline: {
      fps: FPS,
      totalMicros: micros(totalSeconds),
      footage: media.filter((m) => m.kind === 'footage').map((m) => ({ relativePath: m.relativePath, durationMicros: m.durationMicros, sha256: m.sha256 })),
      audio: { relativePath: audioRel, durationMicros: micros(Number(audioProbe.format.duration)), sha256: media.find((m) => m.kind === 'audio')!.sha256 },
      clips: plans.map((p) => ({ shotId: p.shotId, clipId: p.clipId, orientation: p.orientation, startMicros: p.startMicros, durationMicros: p.durationMicros, frameCount: p.frameCount, locator: p.locator })),
    },
    media,
    projects,
    prebenchmark: path.join(OUT, 'prebenchmark.json'),
    premanifest: path.join(OUT, 'premanifest.json'),
    providers,
    comparator420: {
      note: 'Footage plates are yuv420p (chroma-subsampled); MG alpha providers are straight RGBA8. The comparator must decode the plate to yuv420p, composite the RGBA overlay and compare in the same 4:2:0 space.',
      footage: media.filter((m) => m.kind === 'footage').map((m) => ({ relativePath: m.relativePath, sha256: m.sha256, pixFmt: m.pixFmt, width: m.width, height: m.height, durationMicros: m.durationMicros, subjectBox: m.subjectBox })),
      mgAlpha: providers.map((p) => ({ shotId: p.shotId, orientation: p.orientation, width: p.width, height: p.height, locator: p.locator, fileSha256: p.fileSha256, frameCount: p.frameCount, frameBytes: p.frameBytes, startMicros: p.startMicros, durationMicros: p.durationMicros, preview: p.preview })),
      subjectBox: Object.fromEntries(ORIENTATION_FIXTURES.map((fx) => [fx.orientation, geometries.get(fx.orientation)!.box])),
    },
  };
  const manifestText = `${JSON.stringify(manifest, null, 2)}\n`;
  await writeFile(path.join(OUT, 'manifest.json'), manifestText);

  // 7. Completion receipt, so a detached run can be detected as finished.
  const completion = {
    status: 'complete',
    fixture: manifest.fixture,
    generatedAt: new Date().toISOString(),
    durationMs: Date.now() - startedAt,
    providerCount: providers.length,
    totalFrames: providers.reduce((n, p) => n + p.frameCount, 0),
    totalProviderBytes: providers.reduce((n, p) => n + p.fileBytes, 0),
    manifestSha256: sha256File(Buffer.from(manifestText)),
    premanifestSha256: sha256File(await readFile(path.join(OUT, 'premanifest.json'))),
  };
  await writeFile(path.join(OUT, 'completion.json'), `${JSON.stringify(completion, null, 2)}\n`);

  console.log(`fixtures written to ${OUT}`);
  console.log(`providers=${completion.providerCount} frames=${completion.totalFrames} bytes=${completion.totalProviderBytes}`);
  console.log(`manifest sha256:${completion.manifestSha256}`);
}

function which(bin: string) {
  return existsSync(`/opt/homebrew/bin/${bin}`) || existsSync(`/usr/local/bin/${bin}`) || existsSync(`/usr/bin/${bin}`);
}

function countOpaque(rgba: Uint8Array) {
  let n = 0;
  for (let i = 3; i < rgba.length; i += 4) if (rgba[i]! > 0) n += 1;
  return n;
}

await main();
