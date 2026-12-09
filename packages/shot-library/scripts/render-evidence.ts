/**
 * evidence:shots — renders the QC evidence pack for the shot library in headless Chromium:
 * representative frames (entry / peak / final freeze) per shot × orientation × locale,
 * contact sheets, safe-area overlay views, chained continuity strips, browser-measured
 * text geometry, pixel-sampled contrast, preview-vs-export rasterization parity,
 * pixel determinism, and a quality-audit.schema.json report per configuration.
 *
 *   tsx scripts/render-evidence.ts [--out DIR] [--shots a,b] [--orientations 16:9,9:16] [--locales zh,en]
 */
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdir, rm, writeFile } from 'node:fs/promises';
import path from 'node:path';
import Ajv from 'ajv';
import addFormats from 'ajv-formats';
import auditSchema from '@next-nle/contracts/schemas/quality-audit.schema.json';
import {
  analyzeContinuity,
  collectQcBoxes,
  compositeHex,
  contrastRatio,
  digestJson,
  isHexColor,
  MOTION_ENGINE_VERSION,
  ORIENTATIONS,
  renderFrame,
  runShotQc,
  safeRect,
  sha256,
  unitOf,
  VISIBLE_OPACITY,
  type Orientation,
  type QcBox,
  type RenderRequest,
} from '@next-nle/motion-engine';
import { chainedSequence, DEMO_SEQUENCE, frameServer, getLibraryShot, LIBRARY_SHOTS, renderShotFrameSvg, sampleRequest, shotRegistry, type SampleLocale } from '../src/index';
import { Browser, type Page } from './lib/chrome';
import { decodePng, ringMedian, type DecodedImage } from './lib/png';
import { composeOverPlate } from './lib/plate';
import { contactSheetHtml, continuityStripHtml, overlayHtml } from './lib/sheets';
import { SHOT_LIBRARY_ROOT, startServer } from './lib/server';

const args = process.argv.slice(2);
const arg = (name: string) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 ? args[i + 1] : undefined;
};
const OUT = path.resolve(arg('out') ?? path.join(SHOT_LIBRARY_ROOT, '.tmp/qc-evidence'));
const SHOTS = (arg('shots')?.split(',') ?? LIBRARY_SHOTS.map((s) => s.definition.shotId)).filter((id) => getLibraryShot(id));
const ORIENTS = (arg('orientations')?.split(',') ?? [...ORIENTATIONS]) as Orientation[];
const LOCALES = (arg('locales')?.split(',') ?? ['zh', 'en']) as SampleLocale[];
const QC_PROJECT_ID = '00000000-0000-4000-8000-00000000a0b1';
const PLATFORM = process.platform === 'darwin' && process.arch === 'arm64' ? 'macos-arm64' : process.platform === 'win32' ? 'windows-x64' : process.platform === 'linux' ? 'linux-x64' : 'web';

function gitInfo() {
  try {
    const sha = execFileSync('git', ['rev-parse', 'HEAD'], { encoding: 'utf8' }).trim();
    const time = execFileSync('git', ['log', '-1', '--format=%cI'], { encoding: 'utf8' }).trim();
    const dirty = execFileSync('git', ['status', '--porcelain'], { encoding: 'utf8' }).trim().length > 0;
    return { sha, time, dirty };
  } catch {
    return { sha: 'unknown', time: '1970-01-01T00:00:00Z', dirty: true };
  }
}
const GIT = gitInfo();
const createdAt = new Date(GIT.time).toISOString();

const fileSha = (buf: Buffer) => `sha256:${createHash('sha256').update(buf).digest('hex')}`;
const rel = (p: string) => path.relative(OUT, p).split(path.sep).join('/');
function uuidFrom(text: string): string {
  const h = createHash('sha256').update(text).digest('hex');
  return `${h.slice(0, 8)}-${h.slice(8, 12)}-4${h.slice(13, 16)}-8${h.slice(17, 20)}-${h.slice(20, 32)}`;
}
function timecode(frame: number, fps: number): string {
  const s = Math.floor(frame / fps);
  const f = frame % fps;
  return `00:00:${String(s).padStart(2, '0')}:${String(f).padStart(2, '0')}`;
}

interface BrowserCheck {
  checkId: string;
  severity: 'error' | 'warning';
  status: 'pass' | 'fail';
  message: string;
  evidence: string[];
}

async function show(page: Page, html: string) {
  await page.evaluate(`window.__show(${JSON.stringify(html)})`);
}

async function shoot(page: Page, file: string, width: number, height: number): Promise<{ buf: Buffer; sha: string }> {
  await page.resize(width, height);
  const buf = await page.screenshot({ x: 0, y: 0, width, height });
  await mkdir(path.dirname(file), { recursive: true });
  await writeFile(file, buf);
  return { buf, sha: fileSha(buf) };
}

interface Measured {
  id: string;
  x: number;
  y: number;
  width: number;
  height: number;
}

/** Browser geometry + pixel checks for one rendered key frame. */
function frameBrowserChecks(o: { boxes: QcBox[]; measured: Measured[]; img: DecodedImage; safe: ReturnType<typeof safeRect>; u: number; tag: string; png: string }) {
  const findings: BrowserCheck[] = [];
  const byId = new Map(o.measured.map((m) => [m.id, m]));
  let maxDev = 0;
  let minContrast = Infinity;
  for (const box of o.boxes) {
    if (box.role !== 'text' || box.opacity < VISIBLE_OPACITY || !box.visible) continue;
    const m = byId.get(box.id);
    if (!m || m.width <= 0) continue;
    // Real-font geometry vs deterministic metrics: horizontal extent must agree.
    const dev = Math.max(Math.abs(m.x - box.rect.x), Math.abs(m.x + m.width - (box.rect.x + box.rect.width)));
    maxDev = Math.max(maxDev, dev);
    const tolerance = 2 + 0.02 * box.rect.width + (box.slack ?? 0);
    if (dev > tolerance) {
      findings.push({ checkId: 'metrics-fidelity', severity: 'error', status: 'fail', message: `${o.tag} ${box.id}: browser width differs from layout metrics by ${dev.toFixed(1)}px (font fallback?)`, evidence: [o.png] });
    }
    const right = m.x + m.width - (box.slack ?? 0);
    if (box.critical && (m.x < o.safe.x - 1.5 || right > o.safe.x + o.safe.width + 1.5) && box.visible.width >= box.rect.width - 1) {
      findings.push({ checkId: 'browser-safe-area', severity: 'error', status: 'fail', message: `${o.tag} ${box.id}: rendered text [${m.x.toFixed(1)}–${right.toFixed(1)}] leaves the safe area.`, evidence: [o.png] });
    }
    if (box.container && (m.x < box.container.x - 1.5 || right > box.container.x + box.container.width + 1.5)) {
      findings.push({ checkId: 'browser-container', severity: 'error', status: 'fail', message: `${o.tag} ${box.id}: rendered text overflows its container.`, evidence: [o.png] });
    }
    if (box.fill && isHexColor(box.fill) && box.fontSize) {
      const ringBox = { x: m.x, y: box.rect.y, width: m.width, height: box.rect.height };
      const bg = ringMedian(o.img, ringBox, Math.max(3, box.fontSize * 0.1));
      const fg = compositeHex(box.fill, bg, Math.min(1, box.opacity));
      const ratio = contrastRatio(fg, bg);
      minContrast = Math.min(minContrast, ratio);
      const min = box.fontSize >= 36 * o.u ? 3 : 4.5;
      if (ratio < min) {
        findings.push({ checkId: 'pixel-contrast', severity: 'error', status: 'fail', message: `${o.tag} ${box.id}: sampled contrast ${ratio.toFixed(2)}:1 < ${min}:1 ("${box.text}", fg ${box.fill} on ${bg}).`, evidence: [o.png] });
      }
    }
  }
  return { findings, maxDev, minContrast };
}

function pixelDiff(a: DecodedImage, b: DecodedImage) {
  if (a.width !== b.width || a.height !== b.height) return { mean: Infinity, over16: 1 };
  let sum = 0;
  let over = 0;
  const n = a.width * a.height;
  for (let i = 0; i < n; i += 1) {
    const o = i * 4;
    const d = Math.max(Math.abs(a.data[o]! - b.data[o]!), Math.abs(a.data[o + 1]! - b.data[o + 1]!), Math.abs(a.data[o + 2]! - b.data[o + 2]!));
    sum += d;
    if (d > 16) over += 1;
  }
  return { mean: sum / n, over16: over / n };
}

const ajv = new Ajv({ allErrors: true, strict: false });
addFormats(ajv);
const validateAudit = ajv.compile(auditSchema);

interface ConfigSummary {
  shotId: string;
  orientation: Orientation;
  locale: SampleLocale;
  status: 'pass' | 'fail';
  errors: number;
  warnings: number;
  frames: Record<string, { frame: number; path: string; sha256: string }>;
  contactSheet: string;
  overlay: string;
  audit: string;
  metrics: Record<string, number>;
}

async function main() {
  await rm(OUT, { recursive: true, force: true });
  await mkdir(OUT, { recursive: true });
  const server = await startServer();
  const browser = await Browser.launch();
  const page = await browser.newPage(1920, 1080);
  await page.goto(`${server.origin}/stage.html`);
  await page.evaluate('window.__preload');
  const fontStatus = await page.evaluate<string[]>('window.__fontStatus()');
  if (!fontStatus.every((s) => s.endsWith('loaded'))) throw new Error(`Bundled fonts failed to load: ${fontStatus.join(', ')}`);
  const summaries: ConfigSummary[] = [];
  const t0 = process.hrtime.bigint();
  try {
    for (const shotId of SHOTS) {
      const shot = getLibraryShot(shotId)!;
      for (const orientation of ORIENTS) {
        for (const locale of LOCALES) {
          summaries.push(await evidenceFor(page, shotId, orientation, locale, shot.definition.narrativeRole, shot.definition.semanticTags));
          const s = summaries[summaries.length - 1]!;
          console.log(`${s.status === 'pass' ? 'PASS' : 'FAIL'} ${shotId} ${orientation} ${locale} (${s.errors} errors, ${s.warnings} warnings)`);
        }
        // Long-copy stress: freeze frame evidence + scene QC.
        const stressReq = sampleRequest(shotId, orientation, 'stress');
        const stressFrame = renderShotFrameSvg({ ...stressReq, frame: stressReq.durationInFrames - 1 });
        const { width, height } = stressReq.viewport;
        await show(page, stressFrame.scene.background === null ? composeOverPlate(stressFrame.svg, width, height, stressReq.props) : stressFrame.svg);
        await shoot(page, path.join(OUT, shotId, orientation.replace(':', 'x'), 'stress-freeze.png'), width, height);
      }
    }
    const continuity = await continuityEvidence(page);
    const seconds = Number(process.hrtime.bigint() - t0) / 1e9;
    await writeReports(summaries, continuity, seconds);
  } finally {
    await browser.close();
    await server.close();
  }
  const failed = summaries.filter((s) => s.status !== 'pass');
  console.log(`Evidence written to ${OUT}`);
  console.log(`${summaries.length - failed.length}/${summaries.length} configurations PASS.`);
  process.exit(failed.length ? 1 : 0);
}

async function evidenceFor(page: Page, shotId: string, orientation: Orientation, locale: SampleLocale, role: string, tags: string[]): Promise<ConfigSummary> {
  const dir = path.join(OUT, shotId, orientation.replace(':', 'x'));
  const req = sampleRequest(shotId, orientation, locale);
  const { width, height } = req.viewport;
  const fps = req.fpsNumerator / req.fpsDenominator;
  const qc = runShotQc(shotRegistry, req);
  const safe = safeRect(req.viewport);
  const u = unitOf(req.viewport);
  const browserFindings: BrowserCheck[] = [];
  const frames: ConfigSummary['frames'] = {};
  const metrics: Record<string, number> = { maxMetricDeviationPx: 0, minPixelContrast: Infinity };
  const keys: Array<['entry' | 'peak' | 'freeze', number]> = [
    ['entry', qc.keyMoments.entry],
    ['peak', qc.keyMoments.peak],
    ['freeze', qc.keyMoments.freeze],
  ];
  let freezePng: DecodedImage | null = null;
  let freezeSvg = '';
  let freezeTransparent = false;
  for (const [label, frame] of keys) {
    const r = renderShotFrameSvg({ ...req, frame });
    const transparent = r.scene.background === null;
    const html = transparent ? composeOverPlate(r.svg, width, height, req.props) : r.svg;
    await show(page, html);
    const file = path.join(dir, `${locale}-${label}.png`);
    const shot = await shoot(page, file, width, height);
    frames[label] = { frame, path: rel(file), sha256: shot.sha };
    const measured = await page.evaluate<Measured[]>('window.__measure()');
    const img = decodePng(shot.buf);
    const checks = frameBrowserChecks({ boxes: collectQcBoxes(r.scene), measured, img, safe, u, tag: `${label}@${frame}`, png: rel(file) });
    browserFindings.push(...checks.findings);
    metrics.maxMetricDeviationPx = Math.max(metrics.maxMetricDeviationPx!, checks.maxDev);
    metrics.minPixelContrast = Math.min(metrics.minPixelContrast!, checks.minContrast);
    if (label === 'freeze') {
      freezePng = img;
      freezeSvg = r.svg;
      freezeTransparent = transparent;
      // Pixel determinism: render + rasterize the same frame again.
      const again = renderShotFrameSvg(JSON.parse(JSON.stringify({ ...req, frame })) as RenderRequest);
      await show(page, transparent ? composeOverPlate(again.svg, width, height, req.props) : again.svg);
      const repeat = await page.screenshot({ x: 0, y: 0, width, height });
      const same = fileSha(repeat) === shot.sha;
      metrics.pixelDeterminism = same ? 1 : 0;
      if (!same) browserFindings.push({ checkId: 'pixel-determinism', severity: 'error', status: 'fail', message: 'Repeated rasterization of the freeze frame produced different PNG bytes.', evidence: [rel(file)] });
    }
  }

  // Export parity: frame-server bytes == preview bytes; export rasterizer (SVG→img→canvas) vs DOM preview pixels.
  const freezeReq = { ...req, frame: qc.keyMoments.freeze };
  const previewSvg = renderShotFrameSvg(freezeReq).svg;
  const exportSvg = frameServer.renderFrame(freezeReq).svg;
  const bytesEqual = previewSvg === exportSvg && previewSvg === freezeSvg;
  if (!bytesEqual) browserFindings.push({ checkId: 'export-bytes', severity: 'error', status: 'fail', message: 'Frame-server SVG differs from preview SVG.', evidence: [] });
  let parity = { mean: 0, over16: 0 };
  if (!freezeTransparent && freezePng) {
    const b64 = await page.evaluate<string>(`window.__rasterize(${JSON.stringify(exportSvg)}, ${width}, ${height}, null)`);
    const exported = Buffer.from(b64, 'base64');
    const exportFile = path.join(dir, `${locale}-freeze-export-raster.png`);
    await writeFile(exportFile, exported);
    parity = pixelDiff(freezePng, decodePng(exported));
    if (parity.over16 > 0.005) {
      browserFindings.push({ checkId: 'export-raster-parity', severity: 'error', status: 'fail', message: `Export rasterizer differs from preview on ${(parity.over16 * 100).toFixed(2)}% of pixels.`, evidence: [rel(exportFile), frames.freeze!.path] });
    }
  }
  metrics.exportParityMeanDiff = parity.mean;
  metrics.exportParityPixelsOver16 = parity.over16;

  // Contact sheet.
  const cellWidth = orientation === '16:9' ? 440 : orientation === '9:16' ? 230 : 300;
  const columns = orientation === '16:9' ? 4 : orientation === '9:16' ? 6 : 4;
  const cells = qc.contactFrames.map((cf) => {
    const r = renderShotFrameSvg({ ...req, frame: cf.frame }, { outputWidth: cellWidth, outputHeight: Math.round((cellWidth * height) / width) });
    return { svg: r.svg, frame: cf.frame, timecode: timecode(cf.frame, fps), label: cf.label, transparent: r.scene.background === null };
  });
  const sheet = contactSheetHtml({
    title: `${shotId} · ${orientation} · ${locale}`,
    meta: [`seed ${req.seed} · ${req.fpsNumerator}/${req.fpsDenominator} fps · ${req.durationInFrames} frames`, `engine ${MOTION_ENGINE_VERSION} · handoff ${digestJson(req.handoff).slice(7, 19)}`],
    cells,
    viewport: req.viewport,
    props: req.props,
    cellWidth,
    columns,
  });
  await show(page, sheet.html);
  const sheetHeight = await page.evaluate<number>('window.__sheetHeight()');
  const sheetFile = path.join(dir, `${locale}-contact-sheet.png`);
  const sheetShot = await shoot(page, sheetFile, sheet.width, sheetHeight);

  // Safe-area overlay view of the freeze frame.
  const freezeRender = renderFrame(shotRegistry, freezeReq);
  await show(page, overlayHtml({ svg: freezeSvg, viewport: req.viewport, transparent: freezeTransparent, props: req.props, boxes: collectQcBoxes(freezeRender.scene) }));
  const overlayFile = path.join(dir, `${locale}-freeze-safe-overlay.png`);
  await shoot(page, overlayFile, width, height);

  // Continuity for this shot: receive the hook's handoff; frame-0 hero must equal the incoming focus rect.
  const prevReq = sampleRequest('hero-kinetic-title', orientation, locale);
  const prevLast = renderFrame(shotRegistry, { ...prevReq, frame: prevReq.durationInFrames - 1 });
  const nextFirst = renderFrame(shotRegistry, { ...sampleRequest(shotId, orientation, locale, { handoff: prevLast.handoffOut }), frame: 0 });
  const continuityFindings = analyzeContinuity(prevLast.heroRect, nextFirst.heroRect);
  const handoffValid = ajv.compile(getLibraryShot(shotId)!.definition.handoffSchema)(qc.handoffOut);

  // Assemble the quality audit (contract categories) + extended report.
  const sceneErrors = qc.findings.filter((f) => f.severity === 'error');
  const has = (cats: string[]) => sceneErrors.filter((f) => cats.includes(f.category));
  const browserErr = (ids: string[]) => browserFindings.filter((f) => ids.includes(f.checkId));
  const auditChecks = [
    { checkId: 'safe-area', category: 'safe_area', fails: [...has(['safe_area']).map((f) => f.message), ...browserErr(['browser-safe-area']).map((f) => f.message)], message: 'Safety-critical elements stay inside the declared safe area (scene geometry + browser-measured glyph boxes).', evidence: [rel(overlayFile), frames.freeze!.path] },
    { checkId: 'subject-occlusion', category: 'subject_occlusion', fails: has(['subject_occlusion']).map((f) => f.message), message: tags.includes('a-roll') ? 'No critical MG element covers the declared subject box.' : 'No subject declared for this shot; no MG element can occlude one.', evidence: [rel(overlayFile)] },
    { checkId: 'layout-jump', category: 'layout_jump', fails: has(['layout_jump']).map((f) => f.message), message: `Max per-frame displacement ${(qc.metrics.layoutJumpScore * 100).toFixed(2)}% of the short side across all ${req.durationInFrames} frames.`, evidence: [rel(sheetFile)] },
    { checkId: 'continuity', category: 'continuity', fails: [...continuityFindings.map((f) => f.message), ...(handoffValid ? [] : ['handoffOut fails handoffSchema'])], message: 'Incoming handoff renders as the frame-0 focal object; produced handoffOut validates against handoffSchema.', evidence: [rel(sheetFile)] },
    { checkId: 'determinism', category: 'determinism', fails: [...has(['determinism']).map((f) => f.message), ...browserErr(['pixel-determinism']).map((f) => f.message)], message: `Repeated renders produced identical SVG digests (frames ${qc.determinism.checkedFrames.join(', ')}) and identical freeze PNG bytes.`, evidence: [frames.freeze!.path] },
    { checkId: 'export-parity', category: 'export_parity', fails: [...browserErr(['export-bytes', 'export-raster-parity']).map((f) => f.message)], message: freezeTransparent ? 'Preview, frame-server and contact-sheet renders share one entry; SVG bytes identical (alpha frame: raster parity measured by the backend bake).' : `Preview and frame-server SVG bytes identical; export rasterizer vs preview: ${(parity.over16 * 100).toFixed(3)}% pixels differ > 16 levels.`, evidence: [frames.freeze!.path] },
  ];
  const extended = [
    { checkId: 'text-overflow', fails: has(['text_overflow']).map((f) => f.message) },
    { checkId: 'contrast', fails: [...has(['contrast']).map((f) => f.message), ...browserErr(['pixel-contrast']).map((f) => f.message)] },
    { checkId: 'glyph-coverage', fails: [...has(['glyph_coverage']).map((f) => f.message), ...browserErr(['metrics-fidelity']).map((f) => f.message)] },
    { checkId: 'freeze-stability', fails: has(['freeze_stability']).map((f) => f.message) },
    { checkId: 'browser-container', fails: browserErr(['browser-container']).map((f) => f.message) },
  ];
  const failedCount = auditChecks.filter((c) => c.fails.length).length + extended.filter((c) => c.fails.length).length;
  const warnings = qc.findings.filter((f) => f.severity === 'warning').length;
  const purposeFor = (label: string) => (label === 'entry' ? 'opening' : label === 'peak' ? (role === 'callout' ? 'callout' : role === 'response' ? 'response' : 'action') : role === 'handoff' ? 'handoff' : role === 'callout' ? 'callout' : 'result');
  const audit = {
    schemaVersion: '1.0.0',
    auditId: uuidFrom(`${shotId}|${orientation}|${locale}|${GIT.sha}`),
    projectId: QC_PROJECT_ID,
    revision: 0,
    createdAt,
    renderer: {
      version: MOTION_ENGINE_VERSION,
      platform: PLATFORM,
      fpsNumerator: req.fpsNumerator,
      fpsDenominator: req.fpsDenominator,
      seed: req.seed,
      handoffDigest: digestJson(req.handoff),
      pipeline: 'preview-frame-export-shared',
    },
    status: failedCount ? 'fail' : 'pass',
    summary: { passed: auditChecks.length + extended.length - failedCount, failed: failedCount, warnings, score: Math.round((100 * (auditChecks.length + extended.length - failedCount)) / (auditChecks.length + extended.length)) },
    representativeFrames: keys.map(([label, frame]) => ({
      frameId: label,
      purpose: purposeFor(label),
      frame,
      timeMicros: String(Math.floor((frame * 1_000_000 * req.fpsDenominator) / req.fpsNumerator)),
      path: frames[label]!.path,
      sha256: frames[label]!.sha256,
      orientation,
    })),
    motionWindows: [
      {
        windowId: 'full-clip',
        startFrame: 0,
        endFrame: req.durationInFrames - 1,
        startTimeMicros: '0',
        endTimeMicros: String(Math.floor(((req.durationInFrames - 1) * 1_000_000 * req.fpsDenominator) / req.fpsNumerator)),
        contactSheetPath: rel(sheetFile),
        metrics: qc.metrics,
      },
    ],
    contactSheets: [{ sheetId: `${locale}-sheet`, windowId: 'full-clip', path: rel(sheetFile), sha256: sheetShot.sha, frameCount: cells.length }],
    finalFreezeFrame: { frame: qc.keyMoments.freeze, timeMicros: String(Math.floor((qc.keyMoments.freeze * 1_000_000 * req.fpsDenominator) / req.fpsNumerator)), path: frames.freeze!.path, sha256: frames.freeze!.sha256, orientation },
    checks: auditChecks.map((c) => ({
      checkId: c.checkId,
      category: c.category,
      severity: 'error',
      status: c.fails.length ? 'fail' : 'pass',
      message: c.fails.length ? c.fails.slice(0, 3).join(' | ') : c.message,
      evidencePaths: c.evidence,
      ...(c.category === 'layout_jump' ? { windowId: 'full-clip' } : {}),
    })),
  };
  if (!validateAudit(audit)) throw new Error(`Generated audit violates quality-audit.schema.json: ${ajv.errorsText(validateAudit.errors)}`);
  const auditFile = path.join(dir, `quality-audit.${locale}.json`);
  await writeFile(auditFile, `${JSON.stringify(audit, null, 2)}\n`);
  await writeFile(
    path.join(dir, `qc-extended.${locale}.json`),
    `${JSON.stringify({ shotId, orientation, locale, extended: extended.map((e) => ({ checkId: e.checkId, severity: 'error', status: e.fails.length ? 'fail' : 'pass', failures: e.fails })), sceneFindings: qc.findings, browserFindings, metrics, keyFrameSvgDigests: qc.keyFrameDigests }, null, 2)}\n`,
  );
  return {
    shotId,
    orientation,
    locale,
    status: failedCount ? 'fail' : 'pass',
    errors: failedCount,
    warnings,
    frames,
    contactSheet: rel(sheetFile),
    overlay: rel(overlayFile),
    audit: rel(auditFile),
    metrics: { ...metrics, layoutJumpScore: qc.metrics.layoutJumpScore, temporalStability: qc.metrics.temporalStabilityScore },
  };
}

async function continuityEvidence(page: Page) {
  const results: Array<{ orientation: Orientation; path: string; sha256: string; pairs: number; failures: string[] }> = [];
  for (const orientation of ORIENTS) {
    const seq = chainedSequence(DEMO_SEQUENCE, orientation, 'zh');
    const failures: string[] = [];
    const cw = orientation === '16:9' ? 420 : orientation === '9:16' ? 200 : 300;
    const scale = { outputWidth: cw, outputHeight: Math.round((cw * seq[0]!.viewport.height) / seq[0]!.viewport.width) };
    const pairs = [];
    for (let i = 1; i < seq.length; i += 1) {
      const a = seq[i - 1]!;
      const b = seq[i]!;
      const last = renderShotFrameSvg({ ...a, frame: a.durationInFrames - 1 }, scale);
      const first = renderShotFrameSvg({ ...b, frame: 0 }, scale);
      const settle = renderShotFrameSvg({ ...b, frame: Math.min(b.durationInFrames - 1, Math.round(b.durationInFrames * 0.3)) }, scale);
      failures.push(...analyzeContinuity(last.heroRect, first.heroRect).map((f) => `${a.shotId} → ${b.shotId}: ${f.message}`));
      pairs.push({ from: a.shotId, to: b.shotId, last: last.svg, first: first.svg, settle: settle.svg, transparentA: last.scene.background === null, transparentB: first.scene.background === null });
    }
    const strip = continuityStripHtml({ title: `Continuous handoff chain · ${orientation}`, pairs, viewport: seq[0]!.viewport, cellWidth: cw });
    await show(page, strip.html);
    const h = await page.evaluate<number>('window.__sheetHeight()');
    const file = path.join(OUT, 'continuity', `${orientation.replace(':', 'x')}-chain.png`);
    const shot = await shoot(page, file, strip.width, h);
    results.push({ orientation, path: rel(file), sha256: shot.sha, pairs: pairs.length, failures });
    console.log(`${failures.length ? 'FAIL' : 'PASS'} continuity chain ${orientation} (${pairs.length} boundaries)`);
  }
  return results;
}

async function writeReports(summaries: ConfigSummary[], continuity: Awaited<ReturnType<typeof continuityEvidence>>, seconds: number) {
  const summary = {
    generatedFrom: { commit: GIT.sha, dirtyWorktree: GIT.dirty, createdAt, platform: PLATFORM, engine: MOTION_ENGINE_VERSION, contentDigest: sha256(JSON.stringify(summaries.map((s) => s.frames))) },
    totals: {
      configurations: summaries.length,
      pass: summaries.filter((s) => s.status === 'pass').length,
      fail: summaries.filter((s) => s.status !== 'pass').length,
      continuityChains: continuity.length,
      continuityFailures: continuity.reduce((n, c) => n + c.failures.length, 0),
      seconds: Math.round(seconds),
    },
    configurations: summaries,
    continuity,
  };
  await writeFile(path.join(OUT, 'summary.json'), `${JSON.stringify(summary, null, 2)}\n`);
  const rows = summaries
    .map((s) => `| ${s.shotId} | ${s.orientation} | ${s.locale} | ${s.status.toUpperCase()} | ${(s.metrics.layoutJumpScore! * 100).toFixed(2)}% | ${s.metrics.minPixelContrast!.toFixed(2)} | ${s.metrics.maxMetricDeviationPx!.toFixed(1)} | ${((s.metrics.exportParityPixelsOver16 ?? 0) * 100).toFixed(3)}% | ${s.metrics.pixelDeterminism ? 'identical' : 'DIFF'} |`)
    .join('\n');
  const md = `# Shot library QC evidence\n\nCommit \`${GIT.sha}\`${GIT.dirty ? ' (+ uncommitted changes)' : ''} · platform ${PLATFORM} · engine ${MOTION_ENGINE_VERSION} · ${summary.totals.pass}/${summary.totals.configurations} configurations PASS · continuity failures ${summary.totals.continuityFailures}\n\n| Shot | Orientation | Locale | Status | Max layout jump | Min pixel contrast | Max metric deviation (px) | Export raster diff | Pixel determinism |\n|---|---|---|---|---|---|---|---|---|\n${rows}\n\nContinuity chains: ${continuity.map((c) => `\`${c.path}\` (${c.pairs} boundaries, ${c.failures.length} failures)`).join(', ')}\n`;
  await writeFile(path.join(OUT, 'REPORT.md'), md);
  const gallery = summaries
    .map((s) => `<section><h2>${s.shotId} · ${s.orientation} · ${s.locale} — <b class="${s.status}">${s.status.toUpperCase()}</b></h2><div class="row">${['entry', 'peak', 'freeze'].map((k) => `<figure><img src="${s.frames[k]!.path}"><figcaption>${k} · f${s.frames[k]!.frame}</figcaption></figure>`).join('')}<figure><img src="${s.overlay}"><figcaption>safe-area overlay</figcaption></figure></div><img class="sheet" src="${s.contactSheet}"></section>`)
    .join('\n');
  await writeFile(
    path.join(OUT, 'index.html'),
    `<!doctype html><meta charset="utf-8"><title>next-nle shot QC</title><style>body{background:#0b0c10;color:#e7e9ee;font:14px/1.5 -apple-system,"PingFang SC","Microsoft YaHei",sans-serif;margin:24px}section{margin:0 0 48px}h2{font-size:16px}.row{display:flex;gap:12px;flex-wrap:wrap}figure{margin:0}figure img{height:240px;border:1px solid #23262e;border-radius:6px}.sheet{max-width:100%;margin-top:12px;border-radius:6px}.pass{color:#43d69b}.fail{color:#ff6464}figcaption{color:#9aa3b5;font-size:12px}</style><h1>Shot library QC — ${summary.totals.pass}/${summary.totals.configurations} PASS</h1>${continuity.map((c) => `<h2>Continuity ${c.orientation}</h2><img class="sheet" src="${c.path}">`).join('')}${gallery}`,
  );
}

await main();
