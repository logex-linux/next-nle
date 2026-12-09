/**
 * validate:shots — the shot-library gate.
 *  1. shot-library.json is fresh and validates against the shared contract schema.
 *  2. Every index entry has an implementation (and vice versa); defaults validate.
 *  3. Library policy: continuous reset, base handoff fields, all launch orientations,
 *     inspector-ready props (titles), narrative-role coverage.
 *  4. Scene-level QC for every shot × orientation × locale (zh / en / long-copy stress):
 *     safe area, text overflow, glyph coverage, contrast, subject occlusion,
 *     layout jumps, final-freeze stability, determinism.
 *  5. Continuity across a chained demo sequence (handoffOut → next handoffIn).
 *  6. Static scan for banned render APIs in shot and engine sources.
 * Exit code 1 on any error-severity finding.
 */
import { readdir, readFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import Ajv from 'ajv';
import addFormats from 'ajv-formats';
import contractSchema from '@next-nle/contracts/schemas/shot-library.schema.json';
import { analyzeBoundary, analyzeContinuity, collectQcBoxes, ORIENTATIONS, renderFrame, runShotQc, type Orientation, type QcFinding } from '@next-nle/motion-engine';
import { buildShotLibrary, chainedSequence, DEMO_SEQUENCE, LIBRARY_SHOTS, SAMPLE_LOCALES, sampleRequest, shotRegistry } from '../src/index';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const errors: string[] = [];
const warnings: string[] = [];
const fail = (msg: string) => errors.push(msg);
const warn = (msg: string) => warnings.push(msg);
const json = process.argv.includes('--json');
const quick = process.argv.includes('--quick');

// 1. Index freshness + contract schema.
const committed = await readFile(path.join(root, 'shot-library.json'), 'utf8');
const built = `${JSON.stringify(buildShotLibrary(), null, 2)}\n`;
if (committed !== built) fail('shot-library.json is stale; run `npm run build:index --workspace @next-nle/shot-library`.');
const library = JSON.parse(committed);
const ajv = new Ajv({ allErrors: true, strict: false });
addFormats(ajv);
const validateLibrary = ajv.compile(contractSchema);
if (!validateLibrary(library)) fail(`shot-library.json violates shot-library.schema.json: ${ajv.errorsText(validateLibrary.errors)}`);

// 2. Index ↔ implementation, defaults.
const indexIds: string[] = library.shots.map((s: { shotId: string }) => s.shotId);
if (new Set(indexIds).size !== indexIds.length) fail('Duplicate shotId in index.');
for (const id of indexIds) if (!shotRegistry.get(id)) fail(`${id}: index entry has no implementation.`);
for (const s of LIBRARY_SHOTS) if (!indexIds.includes(s.definition.shotId)) fail(`${s.definition.shotId}: implementation missing from index.`);
for (const shot of library.shots) {
  for (const key of ['propsSchema', 'handoffSchema'] as const) {
    if (!ajv.validateSchema(shot[key])) fail(`${shot.shotId}.${key} is not a valid JSON Schema: ${ajv.errorsText(ajv.errors)}`);
  }
  const vp = ajv.compile(shot.propsSchema);
  const vh = ajv.compile(shot.handoffSchema);
  if (!vp(shot.defaultProps)) fail(`${shot.shotId}: defaultProps invalid: ${ajv.errorsText(vp.errors)}`);
  if (!vh(shot.defaultHandoff)) fail(`${shot.shotId}: defaultHandoff invalid: ${ajv.errorsText(vh.errors)}`);
  const impl = LIBRARY_SHOTS.find((s) => s.definition.shotId === shot.shotId);
  for (const locale of SAMPLE_LOCALES) {
    const props = { ...shot.defaultProps, ...(impl?.samples[locale] ?? {}) };
    if (!vp(props)) fail(`${shot.shotId}: ${locale} sample props invalid: ${ajv.errorsText(vp.errors)}`);
  }
}

// 3. Library policy.
const REQUIRED_ROLES = ['hook', 'input', 'action', 'response', 'result', 'callout', 'handoff'];
for (const shot of library.shots) {
  if (shot.continuity.resetPolicy !== 'continuous') fail(`${shot.shotId}: resetPolicy must be continuous.`);
  if (!shot.continuity.acceptsHandoff || !shot.continuity.producesHandoff) warn(`${shot.shotId}: does not both accept and produce handoff.`);
  for (const f of ['focusX', 'focusY', 'momentum']) if (!shot.handoffSchema.required?.includes(f)) fail(`${shot.shotId}: handoffSchema must require ${f}.`);
  for (const o of ORIENTATIONS) if (!shot.supportedOrientations.includes(o)) fail(`${shot.shotId}: missing orientation ${o}.`);
  for (const [k, v] of Object.entries(shot.propsSchema.properties ?? {})) {
    if (!(v as { title?: string }).title) warn(`${shot.shotId}.props.${k}: no title for the inspector.`);
  }
  if (!shot.renderHints.palette?.length) warn(`${shot.shotId}: renderHints.palette empty.`);
}
for (const role of REQUIRED_ROLES) if (!library.shots.some((s: { narrativeRole: string }) => s.narrativeRole === role)) fail(`No shot covers narrative role ${role}.`);
if (!library.shots.some((s: { semanticTags: string[] }) => s.semanticTags.includes('lower-third'))) fail('No shot covers the lower-third role (tag lower-third).');

// 4. Scene-level QC matrix.
interface Row {
  shotId: string;
  orientation: Orientation;
  locale: string;
  errors: number;
  warnings: number;
  layoutJump: number;
  determinism: boolean;
  findings: Array<QcFinding & { occurrences: number }>;
}
const rows: Row[] = [];
const locales = quick ? (['zh'] as const) : SAMPLE_LOCALES;
for (const shot of LIBRARY_SHOTS) {
  for (const orientation of ORIENTATIONS) {
    for (const locale of locales) {
      const req = sampleRequest(shot.definition.shotId, orientation, locale);
      let qc: ReturnType<typeof runShotQc>;
      try {
        qc = runShotQc(shotRegistry, req);
      } catch (error) {
        fail(`${shot.definition.shotId} ${orientation} ${locale}: render failed: ${(error as Error).message}`);
        continue;
      }
      const errs = qc.findings.filter((f) => f.severity === 'error');
      const warns = qc.findings.filter((f) => f.severity === 'warning');
      rows.push({ shotId: shot.definition.shotId, orientation, locale, errors: errs.length, warnings: warns.length, layoutJump: qc.metrics.layoutJumpScore, determinism: qc.determinism.pass, findings: qc.findings });
      for (const f of errs) fail(`${shot.definition.shotId} ${orientation} ${locale}: [${f.checkId}] ${f.elementId ?? ''} frame ${f.frame ?? '-'} ×${f.occurrences}: ${f.message}`);
      for (const f of warns) warn(`${shot.definition.shotId} ${orientation} ${locale}: [${f.checkId}] ${f.elementId ?? ''} ×${f.occurrences}: ${f.message}`);
      // The handoff a shot produces must validate against its own schema.
      const vh = ajv.compile(shot.definition.handoffSchema);
      if (!vh(qc.handoffOut)) fail(`${shot.definition.shotId} ${orientation} ${locale}: handoffOut invalid: ${ajv.errorsText(vh.errors)}`);
    }
  }
}

// 5. Continuity across the chained demo sequence (and every shot after the bridge).
let continuityPairs = 0;
for (const orientation of ORIENTATIONS) {
  const seq = chainedSequence(DEMO_SEQUENCE, orientation, 'zh');
  for (let i = 1; i < seq.length; i += 1) {
    const prev = renderFrame(shotRegistry, { ...seq[i - 1]!, frame: seq[i - 1]!.durationInFrames - 1 });
    const next = renderFrame(shotRegistry, { ...seq[i]!, frame: 0 });
    continuityPairs += 1;
    for (const f of analyzeContinuity(prev.heroRect, next.heroRect)) fail(`continuity ${orientation} ${seq[i - 1]!.shotId} → ${seq[i]!.shotId}: ${f.message}`);
    for (const f of analyzeBoundary(collectQcBoxes(prev.scene), collectQcBoxes(next.scene))) fail(`boundary ${orientation} ${seq[i - 1]!.shotId} → ${seq[i]!.shotId}: ${f.message}`);
    if (prev.scene.background && next.scene.background && prev.scene.background !== next.scene.background) {
      // Background may change palette, but only through the stage crossfade (frame 0 must match the previous end color).
      fail(`continuity ${orientation} ${seq[i - 1]!.shotId} → ${seq[i]!.shotId}: stage background jumps ${prev.scene.background} → ${next.scene.background}.`);
    }
  }
}
// Full per-frame QC of the chained sequence (exercises the outgoing layer in motion).
for (const orientation of ORIENTATIONS) {
  for (const locale of ['zh', 'en'] as const) {
    for (const req of chainedSequence(DEMO_SEQUENCE, orientation, locale)) {
      const qc = runShotQc(shotRegistry, req);
      for (const f of qc.findings.filter((x) => x.severity === 'error')) fail(`chain ${orientation} ${locale} ${req.shotId}: [${f.checkId}] ${f.elementId ?? ''} ×${f.occurrences}: ${f.message}`);
      rows.push({ shotId: `${req.shotId}@chain`, orientation, locale, errors: qc.findings.filter((x) => x.severity === 'error').length, warnings: qc.findings.filter((x) => x.severity === 'warning').length, layoutJump: qc.metrics.layoutJumpScore, determinism: qc.determinism.pass, findings: qc.findings });
    }
  }
}

// Every shot must accept any other shot's handoff without a reset.
for (const a of LIBRARY_SHOTS) {
  const out = renderFrame(shotRegistry, { ...sampleRequest(a.definition.shotId, '16:9', 'zh'), frame: sampleRequest(a.definition.shotId, '16:9', 'zh').durationInFrames - 1 });
  for (const b of LIBRARY_SHOTS) {
    const next = renderFrame(shotRegistry, { ...sampleRequest(b.definition.shotId, '16:9', 'zh', { handoff: out.handoffOut }), frame: 0 });
    continuityPairs += 1;
    for (const f of analyzeContinuity(out.heroRect, next.heroRect)) fail(`continuity ${a.definition.shotId} → ${b.definition.shotId}: ${f.message}`);
    for (const f of analyzeBoundary(collectQcBoxes(out.scene), collectQcBoxes(next.scene))) fail(`boundary ${a.definition.shotId} → ${b.definition.shotId}: ${f.message}`);
  }
}

// 6. Banned render APIs.
const banned: Array<[string, RegExp]> = [
  ['Math.random', /\bMath\s*\.\s*random\s*\(/],
  ['Date.now', /\bDate\s*\.\s*now\s*\(/],
  ['new Date', /\bnew\s+Date\s*\(/],
  ['performance.now', /\bperformance\s*\.\s*now\s*\(/],
  ['setTimeout/setInterval in render', /\bset(?:Timeout|Interval)\s*\(/],
  ['CSS animation', /@keyframes|animation\s*:/],
];
let scanned = 0;
async function scan(dir: string) {
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const p = path.join(dir, entry.name);
    if (entry.isDirectory()) await scan(p);
    else if (/\.(ts|tsx)$/.test(entry.name)) {
      scanned += 1;
      const src = await readFile(p, 'utf8');
      for (const [label, re] of banned) if (re.test(src)) fail(`Banned API ${label} in ${path.relative(root, p)}`);
    }
  }
}
await scan(path.join(root, 'src'));
await scan(path.join(root, '../motion-engine/src'));

const summary = {
  shots: library.shots.length,
  configurations: rows.length,
  continuityPairs,
  scannedFiles: scanned,
  errors: errors.length,
  warnings: warnings.length,
  maxLayoutJump: Math.max(...rows.map((r) => r.layoutJump)),
  determinism: rows.every((r) => r.determinism),
};
if (json) {
  console.log(JSON.stringify({ summary, rows: rows.map(({ findings, ...r }) => ({ ...r, checks: findings.map((f) => f.checkId) })), errors, warnings }, null, 2));
} else {
  for (const w of warnings) console.warn(`WARN  ${w}`);
  for (const e of errors) console.error(`ERROR ${e}`);
  console.log(
    `validate:shots — ${summary.shots} shots, ${summary.configurations} shot×orientation×locale configurations, ${summary.continuityPairs} handoff pairs, ` +
      `${summary.scannedFiles} source files scanned; max layout jump ${(summary.maxLayoutJump * 100).toFixed(2)}% short side; ` +
      `determinism ${summary.determinism ? 'PASS' : 'FAIL'}; ${summary.errors} errors, ${summary.warnings} warnings.`,
  );
}
process.exit(errors.length ? 1 : 0);
