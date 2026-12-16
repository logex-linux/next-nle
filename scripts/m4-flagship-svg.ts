/**
 * M4 Sprint 2B — flagship film SVG frame generator (offline, deterministic).
 *
 * The Rust flagship test shells this script to get every SVG frame of every
 * template MG clip on every canvas of one project JSON, rendered through the
 * same `renderShotFrameSvg` entry, with the same `RenderRequest` determinants
 * as the desktop `mgRequest` (shot id, frame, fps, duration in frames,
 * effective props, viewport, seed, handoff). No render algorithm lives here:
 * props resolution comes from `@next-nle/motion-engine`
 * (`resolveTemplateEffectiveProps`) and rendering from `@next-nle/shot-library`
 * (`getLibraryShot` + `renderShotFrameSvg`).
 *
 * Usage:
 *   npx tsx scripts/m4-flagship-svg.ts \
 *     --project <absolute project.json> --out <absolute output dir> [--canvas-id <uuid>]
 *
 * Per (canvas, template MG clip) it writes `${out}/${canvas.id}__${clip.id}.json`:
 *   { clipId, canvasId, aspectRatio, width, height, shotId, frameCount, svgFrames }
 *
 * Stdout is exactly one JSON line:
 *   success: { ok: true, files: [absolute path...], clips: n, canvases: n }
 *   failure: { ok: false, message }   (exit code 1)
 *
 * Web Scene clips (`shotId === 'web-scene'` or a `webScene` member) are skipped:
 * they are rendered by the admitted native Web Scene path, never by templates.
 * `target: 'scene'` overrides are ignored (they address the Web Scene DOM);
 * `target: 'template'` overrides are applied and validated, so an invalid
 * override fails the run instead of silently rendering raw props. A clip with
 * no overrides keeps its raw props verbatim (no extra schema validation, so
 * legacy determinant bytes cannot move). An unknown shot is an error.
 */
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import type { MgClip, Project } from '@next-nle/contracts';
import {
  durationInFramesFromMicros,
  resolveTemplateEffectiveProps,
  type Handoff,
  type Orientation,
  type RenderRequest,
} from '@next-nle/motion-engine';
import { getLibraryShot, renderShotFrameSvg } from '@next-nle/shot-library';

const ORIENTATIONS: readonly string[] = ['16:9', '9:16', '1:1'];

interface Cli {
  projectPath: string;
  outDir: string;
  canvasId: string | null;
}

function parseArgs(argv: string[]): Cli {
  const values = new Map<string, string>();
  const known = new Set(['--project', '--out', '--canvas-id']);
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i]!;
    const eq = arg.indexOf('=');
    const flag = eq >= 0 ? arg.slice(0, eq) : arg;
    if (!known.has(flag)) throw new Error(`unknown argument: ${arg}`);
    if (values.has(flag)) throw new Error(`duplicate argument: ${flag}`);
    let value: string;
    if (eq >= 0) value = arg.slice(eq + 1);
    else {
      const next = argv[i + 1];
      if (next === undefined || next.startsWith('--')) throw new Error(`missing value for ${flag}`);
      value = next;
      i += 1;
    }
    if (value.length === 0) throw new Error(`empty value for ${flag}`);
    values.set(flag, value);
  }
  const projectPath = values.get('--project');
  const outDir = values.get('--out');
  if (!projectPath) throw new Error('missing required argument: --project');
  if (!outDir) throw new Error('missing required argument: --out');
  return { projectPath, outDir, canvasId: values.get('--canvas-id') ?? null };
}

type CanvasSpec = Project['canvases'][number];

interface ProjectShape {
  timebase: { fps: { numerator: number; denominator: number } };
  canvases: CanvasSpec[];
  tracks: Array<{ clips: Array<Record<string, unknown>> }>;
}

function assertObject(value: unknown, label: string): Record<string, unknown> {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) throw new Error(`${label} must be an object`);
  return value as Record<string, unknown>;
}

function parseProject(raw: unknown): ProjectShape {
  const project = assertObject(raw, 'project');
  const timebase = assertObject(project.timebase, 'project.timebase');
  const fps = assertObject(timebase.fps, 'project.timebase.fps');
  const numerator = fps.numerator;
  const denominator = fps.denominator;
  if (typeof numerator !== 'number' || !Number.isSafeInteger(numerator) || numerator <= 0) throw new Error('project.timebase.fps.numerator must be a positive safe integer');
  if (typeof denominator !== 'number' || !Number.isSafeInteger(denominator) || denominator <= 0) throw new Error('project.timebase.fps.denominator must be a positive safe integer');
  if (!Array.isArray(project.canvases) || project.canvases.length === 0) throw new Error('project.canvases must be a non-empty array');
  for (const [index, canvas] of project.canvases.entries()) {
    const spec = assertObject(canvas, `project.canvases[${index}]`);
    if (typeof spec.id !== 'string' || spec.id.length === 0) throw new Error(`project.canvases[${index}].id must be a non-empty string`);
    if (typeof spec.aspectRatio !== 'string' || !ORIENTATIONS.includes(spec.aspectRatio)) throw new Error(`canvas ${spec.id}: unsupported aspectRatio ${String(spec.aspectRatio)}`);
    if (typeof spec.width !== 'number' || !Number.isFinite(spec.width) || spec.width <= 0) throw new Error(`canvas ${spec.id}: width must be a positive number`);
    if (typeof spec.height !== 'number' || !Number.isFinite(spec.height) || spec.height <= 0) throw new Error(`canvas ${spec.id}: height must be a positive number`);
    const safeArea = assertObject(spec.safeArea, `canvas ${spec.id}.safeArea`);
    for (const side of ['top', 'right', 'bottom', 'left']) {
      const inset = safeArea[side];
      if (typeof inset !== 'number' || !Number.isFinite(inset) || inset < 0 || inset > 1) throw new Error(`canvas ${spec.id}: safeArea.${side} must be normalized`);
    }
  }
  if (!Array.isArray(project.tracks)) throw new Error('project.tracks must be an array');
  for (const [index, track] of project.tracks.entries()) {
    const spec = assertObject(track, `project.tracks[${index}]`);
    if (!Array.isArray(spec.clips)) throw new Error(`project.tracks[${index}].clips must be an array`);
  }
  return project as unknown as ProjectShape;
}

/** A Web Scene clip is rendered by the admitted native path, never as a template. */
function isWebSceneClip(clip: Record<string, unknown>): boolean {
  return clip.shotId === 'web-scene' || clip.webScene !== undefined;
}

interface TemplateClip {
  clip: MgClip;
  /** Effective props: raw props with the clip's `target: 'template'` overrides applied. */
  props: Record<string, unknown>;
  durationInFrames: number;
}

function collectTemplateClips(project: ProjectShape): TemplateClip[] {
  const fps = project.timebase.fps;
  const out: TemplateClip[] = [];
  for (const track of project.tracks) {
    for (const raw of track.clips) {
      const clip = assertObject(raw, 'clip');
      if (clip.type !== 'mg') continue;
      if (typeof clip.id !== 'string' || clip.id.length === 0) throw new Error('mg clip is missing id');
      if (typeof clip.shotId !== 'string' || clip.shotId.length === 0) throw new Error(`mg clip ${clip.id} is missing shotId`);
      if (isWebSceneClip(clip)) continue;
      const shot = getLibraryShot(clip.shotId);
      if (!shot) throw new Error(`unknown shot: ${clip.shotId} (clip ${clip.id})`);
      const baseProps = { ...assertObject(clip.props, `mg clip ${clip.id}.props`) };
      const overrides: unknown = clip.overrides;
      // No overrides keeps the raw props verbatim (no extra validation, so the
      // legacy determinant bytes stay pinned). Invalid overrides throw here.
      const props = !Array.isArray(overrides) || overrides.length === 0 ? baseProps : resolveTemplateEffectiveProps(baseProps, overrides, shot.definition.propsSchema);
      const micros = clip.durationMicros;
      if (typeof micros !== 'string' && typeof micros !== 'number') throw new Error(`mg clip ${clip.id}: durationMicros must be canonical microseconds`);
      const durationInFrames = durationInFramesFromMicros(String(micros), fps.numerator, fps.denominator);
      out.push({ clip: clip as unknown as MgClip, props, durationInFrames });
    }
  }
  return out;
}

function framesForClip(project: ProjectShape, entry: TemplateClip, canvas: CanvasSpec): string[] {
  const fps = project.timebase.fps;
  const { clip, props, durationInFrames } = entry;
  const viewport = { width: canvas.width, height: canvas.height, orientation: canvas.aspectRatio as Orientation, safeArea: canvas.safeArea };
  const frames: string[] = [];
  for (let frame = 0; frame < durationInFrames; frame += 1) {
    const request: RenderRequest = {
      shotId: clip.shotId,
      frame,
      fpsNumerator: fps.numerator,
      fpsDenominator: fps.denominator,
      durationInFrames,
      props: { ...props },
      viewport,
      seed: clip.seed,
      handoff: clip.handoff as Handoff,
    };
    frames.push(renderShotFrameSvg(request).svg);
  }
  return frames;
}

async function main(): Promise<void> {
  const cli = parseArgs(process.argv.slice(2));
  const raw: unknown = JSON.parse(await readFile(cli.projectPath, 'utf8'));
  const project = parseProject(raw);
  const canvases = cli.canvasId === null ? project.canvases : project.canvases.filter((c) => c.id === cli.canvasId);
  if (canvases.length === 0) throw new Error(`canvas not found: ${String(cli.canvasId)}`);
  const clips = collectTemplateClips(project);
  await mkdir(cli.outDir, { recursive: true });
  const files: string[] = [];
  for (const canvas of canvases) {
    for (const entry of clips) {
      const svgFrames = framesForClip(project, entry, canvas);
      const payload = {
        clipId: entry.clip.id,
        canvasId: canvas.id,
        aspectRatio: canvas.aspectRatio,
        width: canvas.width,
        height: canvas.height,
        shotId: entry.clip.shotId,
        frameCount: entry.durationInFrames,
        svgFrames,
      };
      const file = path.join(cli.outDir, `${canvas.id}__${entry.clip.id}.json`);
      await writeFile(file, JSON.stringify(payload), 'utf8');
      files.push(file);
    }
  }
  console.log(JSON.stringify({ ok: true, files, clips: clips.length, canvases: canvases.length }));
}

// The repo root package is CommonJS (no `type: module`), so tsx transpiles this
// script to CJS: no top-level await. `main()` is async and reports one JSON line.
main().catch((error: unknown) => {
  const message = error instanceof Error ? error.message : String(error);
  console.log(JSON.stringify({ ok: false, message }));
  process.exit(1);
});
