/**
 * M4 Sprint 2B · Phase 2 · UI QA audit harness (perf + accessibility + release
 * error/recovery states) against the real Chromium renderer running the Vite
 * dev app with the mock bridge.
 *
 *   npx tsx apps/desktop/scripts/m4-ui-audit.ts [--out DIR] [--url URL] [--port 1421] [--no-serve]
 *
 * What it measures (all in one auditable run, no new dependencies):
 *  - cold_start_ms: new page → `.app` present + `document.fonts.status === 'loaded'`
 *    + two rAF (i.e. the frame after the ready frame has been committed).
 *  - timeline_zoom_ms: synthetic ⌘= / ⌘- keydown on the 236-clip stress project
 *    (`?project=stress220`) → the frame in which the timeline canvas repainted
 *    (rAF + post-paint MessageChannel task).
 *  - timeline_drag_ms / FPS: CDP-dispatched pointer drag over a clip (trusted
 *    events, real pointer capture); latency = paint time − the event's own
 *    `timeStamp` (browser-side clock, so no CDP round-trip is counted).
 *  - aspect_switch_ms / clip_select_ms: ⌘1/⌘2 and a clip click on the canvas.
 *  - a11y: landmarks, accessible names, labelled inputs, Tab focus ring in the
 *    real renderer, Tab order, plus WCAG contrast from computed styles and from
 *    the design tokens (both themes).
 *  - release error/recovery states in the running app: real mock import failure
 *    (IO_ERROR), injected job failure (ENCODER_UNAVAILABLE) and an injected
 *    REVISION_CONFLICT banner that is then recovered through the real
 *    "re-apply on latest revision" button.
 *
 * Everything here is the mock bridge in a plain browser (labelled as such in the
 * receipts) — it is not `.app` / WKWebView acceptance.
 */
import { execFileSync, spawn, type ChildProcess } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { Browser, type Page } from '../../../packages/shot-library/scripts/lib/chrome';
import { auditTokenContrast, contrastRatio } from '../src/design-system/contrast';

const here = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(here, '../../..');
const args = process.argv.slice(2);
const arg = (name: string) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 ? args[i + 1] : undefined;
};
const hasFlag = (name: string) => args.includes(`--${name}`);

const port = Number(arg('port') ?? 1421);
const base = arg('url') ?? `http://127.0.0.1:${port}`;
const outDir = path.resolve(arg('out') ?? path.join(repoRoot, 'target/m4-sprint2b/ui'));
const serve = !hasFlag('no-serve');
const W = 1600;
const H = 1000;

const COLD_SAMPLES = 12;
const ZOOM_ROUNDS = 3;
const DRAG_GESTURES = 3;
const DRAG_MOVES = 12;

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

let chromeVersion = 'unknown';
let browser: Browser | null = null;
let viteProc: ChildProcess | null = null;

// ── stats ───────────────────────────────────────────────────────────────────

function sorted(values: number[]): number[] {
  return [...values].sort((a, b) => a - b);
}
function percentile(values: number[], p: number): number {
  if (!values.length) return 0;
  const s = sorted(values);
  return s[Math.min(s.length - 1, Math.floor((p / 100) * s.length))]!;
}
function stats(values: number[]) {
  const s = sorted(values);
  return {
    n: values.length,
    min: round(s[0] ?? 0),
    p50: round(percentile(values, 50)),
    p95: round(percentile(values, 95)),
    max: round(s[s.length - 1] ?? 0),
    mean: round(values.reduce((a, b) => a + b, 0) / Math.max(1, values.length)),
  };
}
const round = (v: number) => Math.round(v * 100) / 100;

// ── contrast helpers (shared with the a11y test) ────────────────────────────

// ── dev server ──────────────────────────────────────────────────────────────

async function waitForServer(url: string, timeoutMs = 60_000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const res = await fetch(url);
      if (res.ok) return;
    } catch {
      /* not up yet */
    }
    await sleep(250);
  }
  throw new Error(`dev server at ${url} did not become ready within ${timeoutMs} ms`);
}

async function startVite(): Promise<void> {
  if (!serve || (await fetch(base).then((r) => r.ok).catch(() => false))) return;
  viteProc = spawn('npx', ['vite', '--port', String(port), '--strictPort', '--host', '127.0.0.1'], {
    cwd: path.join(here, '..'),
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  viteProc.stderr?.on('data', (chunk: Buffer) => {
    const text = chunk.toString('utf8');
    if (/error|EADDRINUSE/i.test(text)) console.error(`[vite] ${text.trim()}`);
  });
  await waitForServer(base);
}

function stopVite() {
  if (!viteProc) return;
  viteProc.kill('SIGTERM');
  viteProc = null;
}

// ── page helpers ────────────────────────────────────────────────────────────

/** Same payload as startup::initialization_script, plus the cold-start probe. */
const INIT_SCRIPT = `
Object.defineProperty(window, '__NLE_TITLEBAR__', { value: 'overlay' });
(() => {
  window.__M4_COLD__ = null;
  const ready = () => !!document.querySelector('.app') && document.fonts.status === 'loaded';
  const tick = () => {
    if (!ready()) { setTimeout(tick, 16); return; }
    requestAnimationFrame(() => requestAnimationFrame(() => {
      window.__M4_COLD__ = {
        ms: performance.now(),
        fonts: document.fonts.status,
        clips: (window.__NLE_TIMELINE__ && window.__NLE_TIMELINE__.clipCount && window.__NLE_TIMELINE__.clipCount()) ?? -1,
        domNodes: document.querySelectorAll('*').length,
      };
    }));
  };
  tick();
})();
`;

async function newPage(url: string): Promise<{ page: Page; cold: { ms: number; fonts: string; clips: number; domNodes: number } }> {
  if (!browser) throw new Error('browser not launched');
  const page = await browser.newPage(W, H);
  await page.session.send('Page.addScriptToEvaluateOnNewDocument', { source: INIT_SCRIPT });
  await page.goto(url);
  const cold = await Promise.race([
    page.evaluate<string>(`new Promise((resolve, reject) => {
      const started = performance.now();
      const tick = () => (window.__M4_COLD__ ? resolve(JSON.stringify(window.__M4_COLD__)) : performance.now() - started > 30000 ? reject(new Error('cold probe timeout')) : setTimeout(tick, 20));
      tick();
    })`),
    sleep(35_000).then(() => {
      throw new Error('cold probe timed out');
    }),
  ]);
  await sleep(250);
  return { page, cold: JSON.parse(cold as unknown as string) as { ms: number; fonts: string; clips: number; domNodes: number } };
}

async function shot(page: Page, name: string) {
  writeFileSync(path.join(outDir, `${name}.png`), await page.screenshot({ x: 0, y: 0, width: W, height: H }));
}

/** Installs the in-page measurement helpers (idempotent). */
const HELPERS = `(() => {
  if (window.__m4) return true;
  const m4 = { drag: [], select: [] };
  window.__m4 = m4;
  const postPaint = (ts, push) => {
    requestAnimationFrame(() => {
      const ch = new MessageChannel();
      ch.port1.onmessage = () => push(performance.now() - ts);
      ch.port2.postMessage(0);
    });
  };
  document.addEventListener('pointermove', (e) => {
    const el = e.target;
    if (el && el.classList && el.classList.contains('tl-canvas')) postPaint(e.timeStamp, (v) => m4.drag.push(v));
  }, true);
  document.addEventListener('pointerdown', (e) => {
    const el = e.target;
    if (el && el.classList && el.classList.contains('tl-canvas')) postPaint(e.timeStamp, (v) => m4.select.push(v));
  }, true);
  /** key chord → frame in which the resulting DOM/canvas change was painted */
  window.__m4Key = (key, code, vk, meta) => new Promise((resolve) => {
    const t0 = performance.now();
    window.dispatchEvent(new KeyboardEvent('keydown', { key, code, windowsVirtualKeyCode: vk, metaKey: !!meta, bubbles: true, cancelable: true }));
    requestAnimationFrame(() => {
      const ch = new MessageChannel();
      ch.port1.onmessage = () => resolve(performance.now() - t0);
      ch.port2.postMessage(0);
    });
  });
  /** clip geometry of a visible, unlocked row, in client px; idx cycles through visible clips */
  window.__m4ClipPoint = async (idx = 0) => {
    const geo = await import('/src/timeline/geometry.ts');
    const store = await import('/src/state/store.ts');
    const tl = window.__NLE_TIMELINE__;
    if (!tl) return null;
    const project = store.app.get().project;
    if (!project) return null;
    const model = geo.buildModel(project);
    const view = tl.view();
    // Only rows that are actually on screen can receive CDP pointer input.
    const visible = model.rows.filter((r) => !r.locked && r.clips.length > 0 && r.y - view.scrollY >= 0 && r.y - view.scrollY + r.height <= view.height - 8);
    const candidates = visible.flatMap((row) => row.clips.slice().sort((a, b) => a.start - b.start).map((clip) => ({ row, clip })));
    if (!candidates.length) return null;
    const { row, clip } = candidates[idx % candidates.length];
    const x = geo.timeToX((clip.start + clip.end) / 2, view);
    const y = geo.RULER_H + geo.MARKER_H + (row.y - view.scrollY) + row.height / 2;
    const rect = document.querySelector('.tl-canvas').getBoundingClientRect();
    return { x: rect.left + x, y: rect.top + y, clipId: clip.id, clipStart: clip.start, rowIndex: row.index, rowName: row.name, visibleRows: visible.length, candidateClips: candidates.length, pps: view.pps, revision: project.revision, clipCount: model.rows.reduce((n, r) => n + r.clips.length, 0) };
  };
  return true;
})()`;

async function mouse(page: Page, type: 'mousePressed' | 'mouseMoved' | 'mouseReleased', x: number, y: number) {
  await page.session.send('Input.dispatchMouseEvent', {
    type,
    x,
    y,
    button: type === 'mouseMoved' ? 'none' : 'left',
    buttons: type === 'mouseReleased' ? 0 : 1,
    clickCount: 1,
    pointerType: 'mouse',
  });
}

// ── phase 1: perf ───────────────────────────────────────────────────────────

interface PerfReceipt {
  [key: string]: unknown;
}

async function perfPhase(): Promise<PerfReceipt> {
  const stressUrl = `${base}/?bridge=mock&project=stress220`;

  // Warm-up load (Vite module graph + Chrome code cache), excluded from the samples.
  const warm = await newPage(stressUrl);
  const warmupCold = warm.cold;
  await warm.page.close();

  const coldSamples: number[] = [];
  const coldDetail: Array<{ ms: number; fonts: string; clips: number; domNodes: number }> = [];
  for (let i = 0; i < COLD_SAMPLES; i += 1) {
    const { page, cold } = await newPage(stressUrl);
    coldSamples.push(cold.ms);
    coldDetail.push({ ms: round(cold.ms), fonts: cold.fonts, clips: cold.clips, domNodes: cold.domNodes });
    await page.close();
  }

  const { page } = await newPage(stressUrl);
  await page.evaluate(HELPERS);

  const clipCount = await page.evaluate<number>(`window.__NLE_TIMELINE__ ? window.__NLE_TIMELINE__.clipCount() : -1`);
  if (clipCount < 200) throw new Error(`stress220 project has ${clipCount} clips, expected ≥ 200`);

  // Zoom: 5 zoom-in then 5 zoom-out per round, driven by the real ⌘= / ⌘- shortcuts.
  const zoomSamples: number[] = [];
  for (let round_ = 0; round_ < ZOOM_ROUNDS; round_ += 1) {
    for (let i = 0; i < 5; i += 1) zoomSamples.push(Number(await page.evaluate<number>(`window.__m4Key('=', 'Equal', 187, true)`)));
    for (let i = 0; i < 5; i += 1) zoomSamples.push(Number(await page.evaluate<number>(`window.__m4Key('-', 'Minus', 189, true)`)));
  }
  const zoomFitSample = Number(await page.evaluate<number>(`window.__m4Key('0', 'Digit0', 48, true)`));

  // Aspect switch (⌘2 / ⌘1) and a clip selection click.
  const aspectSamples: number[] = [];
  for (let i = 0; i < 4; i += 1) {
    aspectSamples.push(Number(await page.evaluate<number>(`window.__m4Key('2', 'Digit2', 50, true)`)));
    aspectSamples.push(Number(await page.evaluate<number>(`window.__m4Key('1', 'Digit1', 49, true)`)));
  }

  await page.evaluate(`(() => { window.__m4.select.length = 0; window.__m4.drag.length = 0; window.__NLE_TIMELINE__.resetStats(); })()`);
  const point = await page.evaluate<{ x: number; y: number; clipId: string; revision: number; clipCount: number; pps: number; rowIndex: number; rowName: string; visibleRows: number; candidateClips: number }>(`window.__m4ClipPoint(0)`);
  const selectSamples: number[] = [];
  let selectedAfterClick = false;
  let seenSelect = 0;
  for (let i = 0; i < 6; i += 1) {
    const p = await page.evaluate<{ x: number; y: number; clipId: string }>(`window.__m4ClipPoint(${i})`);
    await mouse(page, 'mousePressed', p.x, p.y);
    await sleep(120);
    await mouse(page, 'mouseReleased', p.x, p.y);
    await sleep(160);
    const all = await page.evaluate<number[]>(`[...window.__m4.select]`);
    for (const sample of all.slice(seenSelect)) selectSamples.push(round(sample));
    seenSelect = all.length;
    if (i === 0) selectedAfterClick = (await page.evaluate<string | null>(`(async () => (await import('/src/state/store.ts')).app.get().selection)()`)) !== null;
  }

  // Drag: DRAG_GESTURES gestures × DRAG_MOVES pointer moves over a clip body.
  const revisionBefore = await page.evaluate<number>(`(async () => (await import('/src/state/store.ts')).app.get().project.revision)()`);
  await page.evaluate(`(() => { window.__m4.drag.length = 0; window.__NLE_TIMELINE__.resetStats(); })()`);
  for (let g = 0; g < DRAG_GESTURES; g += 1) {
    await mouse(page, 'mousePressed', point.x, point.y);
    for (let i = 1; i <= DRAG_MOVES; i += 1) {
      await mouse(page, 'mouseMoved', point.x + i * 3, point.y + (i % 2 === 0 ? 1 : -1));
      await sleep(18);
    }
    await mouse(page, 'mouseReleased', point.x + DRAG_MOVES * 3, point.y);
    await sleep(180);
  }
  const dragSamples = await page.evaluate<number[]>(`[...window.__m4.drag]`);
  const timelineStats = await page.evaluate<{ samples: number; p50: number; p95: number; max: number }>(`window.__NLE_TIMELINE__.stats()`);
  const revisionAfterDrag = await page.evaluate<number>(`(async () => (await import('/src/state/store.ts')).app.get().project.revision)()`);
  let revisionAfterUndo: number | null = null;
  if (revisionAfterDrag !== revisionBefore) {
    // A drag that committed one command is rolled back with the real ⌘Z command.
    await page.evaluate<number>(`window.__m4Key('z', 'KeyZ', 90, true)`);
    await sleep(250);
    revisionAfterUndo = await page.evaluate<number>(`(async () => (await import('/src/state/store.ts')).app.get().project.revision)()`);
  }
  const fps = timelineStats.p50 > 0 ? round(1000 / timelineStats.p50) : 0;

  // Release-state screenshots of the 236-clip workbench.
  await page.evaluate(`(() => { window.__m4Key('1', 'Digit1', 49, true); })()`);
  await sleep(300);
  await shot(page, 'workbench-stress-220');
  await page.evaluate(`document.querySelector('button[aria-label="切换到浅色"]')?.click()`);
  await sleep(350);
  await shot(page, 'workbench-stress-220-light');
  await page.evaluate(`document.querySelector('button[aria-label="切换到深色"]')?.click()`);
  await sleep(250);
  await page.evaluate<number>(`window.__m4Key('2', 'Digit2', 50, true)`);
  await sleep(350);
  await shot(page, 'workbench-stress-220-9x16');
  await page.evaluate<number>(`window.__m4Key('1', 'Digit1', 49, true)`);
  await sleep(250);

  // Inspector latency: selecting a clip renders the whole Inspector (measured by the click probe above).
  await page.close();

  return {
    url: stressUrl,
    clipCount,
    coldStart: { definition: 'new page load → .app present + document.fonts.status=loaded + 2×rAF; warm-up load excluded', warmupMs: round(warmupCold.ms), samples: coldDetail, ...stats(coldSamples) },
    zoom: { definition: 'synthetic ⌘= / ⌘- keydown → post-paint task of the frame that repainted the canvas', samples: zoomSamples.map(round), ...stats(zoomSamples), fitMs: round(zoomFitSample) },
    drag: {
      definition: 'pointermove over the timeline canvas (CDP trusted input) → post-paint task; latency = paint − event.timeStamp',
      target: { clipId: point.clipId, rowIndex: point.rowIndex, rowName: point.rowName, visibleRows: point.visibleRows },
      samples: dragSamples.map(round),
      ...stats(dragSamples),
      timelineRafIntervals: { samples: timelineStats.samples, p50: round(timelineStats.p50), p95: round(timelineStats.p95), max: round(timelineStats.max) },
      fpsDuringDrag: fps,
      commandsCommitted: revisionAfterDrag - revisionBefore,
      revisionBefore,
      revisionAfterDrag,
      revisionAfterUndo,
    },
    aspectSwitch: { definition: 'synthetic ⌘2/⌘1 keydown → post-paint task', samples: aspectSamples.map(round), ...stats(aspectSamples) },
    clipSelect: { definition: 'CDP mousePressed on a clip → post-paint task (selection applied + Inspector repopulated)', samples: selectSamples, ...stats(selectSamples), selectionApplied: selectedAfterClick },
  };
}

// ── phase 2: accessibility in the running renderer ──────────────────────────

const A11Y_PROBE = `(() => {
  const accName = (el) => {
    const aria = el.getAttribute('aria-label');
    if (aria && aria.trim()) return aria.trim();
    const labelledby = el.getAttribute('aria-labelledby');
    if (labelledby) {
      const text = labelledby.split(/\\s+/).map((id) => document.getElementById(id)?.textContent ?? '').join(' ').trim();
      if (text) return text;
    }
    const text = (el.innerText ?? el.textContent ?? '').trim();
    if (text) return text;
    const title = el.getAttribute('title');
    if (title && title.trim()) return title.trim();
    const img = el.querySelector('img[alt], svg title');
    if (img) return (img.getAttribute('alt') || img.textContent || '').trim();
    return '';
  };
  const landmarks = [...document.querySelectorAll('header, nav, main, aside, footer, section, [role]')]
    .filter((el) => /^(HEADER|NAV|MAIN|ASIDE|FOOTER|SECTION)$/.test(el.tagName) || el.hasAttribute('role'))
    .map((el) => ({ tag: el.tagName.toLowerCase(), role: el.getAttribute('role') || (el.tagName === 'SECTION' ? 'region(section)' : el.tagName.toLowerCase()), name: accName(el).slice(0, 60), cls: el.className && String(el.className).slice(0, 40) }));
  const buttons = [...document.querySelectorAll('button, [role="button"]')];
  const unnamedButtons = buttons.filter((b) => !accName(b)).map((b) => ({ cls: String(b.className), html: b.outerHTML.slice(0, 120) }));
  const fields = [...document.querySelectorAll('input, select, textarea')];
  const unlabelled = fields.map((f) => {
    const byFor = f.id ? document.querySelector('label[for="' + f.id + '"]') : null;
    const wrapped = f.closest('label');
    const labelled = !!(f.getAttribute('aria-label') || f.getAttribute('aria-labelledby') || byFor || wrapped || f.getAttribute('title'));
    return { labelled, tag: f.tagName.toLowerCase(), type: f.getAttribute('type') || '', label: accName(f).slice(0, 60), cls: String(f.className).slice(0, 40) };
  });
  const tabbable = [...document.querySelectorAll('a[href], button, input, select, textarea, [tabindex]')]
    .filter((el) => !el.disabled && el.getAttribute('tabindex') !== '-1' && el.offsetParent !== null)
    .map((el) => ({ tag: el.tagName.toLowerCase(), name: accName(el).slice(0, 48), role: el.getAttribute('role') || '' }));
  const liveRegions = [...document.querySelectorAll('[aria-live], [role="log"], [role="status"], [role="alert"]')].map((el) => ({ role: el.getAttribute('role') || '', live: el.getAttribute('aria-live') || '' }));
  const canvas = document.querySelector('.tl-canvas');
  const canvasInfo = canvas ? { role: canvas.getAttribute('role'), name: canvas.getAttribute('aria-label') } : null;
  return { landmarks, buttonCount: buttons.length, unnamedButtons, fieldCount: fields.length, unlabelled: unlabelled.filter((f) => !f.labelled), fields: unlabelled, tabbableCount: tabbable.length, tabbable: tabbable.slice(0, 40), liveRegions, canvas: canvasInfo };
})()`;

async function a11yPhase(): Promise<Record<string, unknown>> {
  const url = `${base}/?bridge=mock&project=stress220`;
  const { page } = await newPage(url);
  await page.evaluate(HELPERS);
  const probe = await page.evaluate<Record<string, unknown>>(A11Y_PROBE);

  // Tab order + focus ring in the real renderer: press Tab and read the focused element's computed outline.
  const focusSteps: Array<{ index: number; tag: string; name: string; outlineStyle: string; outlineWidth: string; outlineColor: string; accent: string }> = [];
  for (let i = 0; i < 12; i += 1) {
    await page.session.send('Input.dispatchKeyEvent', { type: 'rawKeyDown', key: 'Tab', code: 'Tab', windowsVirtualKeyCode: 9 });
    await page.session.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Tab', code: 'Tab', windowsVirtualKeyCode: 9 });
    await sleep(60);
    const step = await page.evaluate<string>(`(() => {
      const el = document.activeElement;
      if (!el || el === document.body) return JSON.stringify(null);
      const s = getComputedStyle(el);
      const name = el.getAttribute('aria-label') || (el.innerText ?? el.textContent ?? '').trim().slice(0, 40) || el.getAttribute('title') || '';
      return JSON.stringify({ tag: el.tagName.toLowerCase(), name, outlineStyle: s.outlineStyle, outlineWidth: s.outlineWidth, outlineColor: s.outlineColor, accent: getComputedStyle(document.documentElement).getPropertyValue('--accent').trim() });
    })()`);
    const parsed = JSON.parse(step) as Record<string, string> | null;
    if (parsed) focusSteps.push({ index: i + 1, ...parsed } as { index: number; tag: string; name: string; outlineStyle: string; outlineWidth: string; outlineColor: string; accent: string });
  }
  await page.evaluate(`document.activeElement instanceof HTMLElement && document.activeElement.blur()`);

  // Computed-style contrast on the rendered workbench (both themes).
  const CONTRAST_PROBE = `(() => {
    const parse = (value) => {
      const m = /rgba?\\(([^)]+)\\)/.exec(value || '');
      if (!m) return null;
      const p = m[1].split(/[,/\\s]+/).filter(Boolean).map(Number);
      return { r: p[0], g: p[1], b: p[2], a: p.length > 3 ? p[3] : 1 };
    };
    const bgOf = (el) => {
      let node = el;
      while (node) {
        const c = parse(getComputedStyle(node).backgroundColor);
        if (c && c.a >= 0.99) return c;
        node = node.parentElement;
      }
      const body = parse(getComputedStyle(document.body).backgroundColor);
      return body || { r: 13, g: 14, b: 17, a: 1 };
    };
    const hex = (c) => '#' + [c.r, c.g, c.b].map((n) => Math.max(0, Math.min(255, Math.round(n))).toString(16).padStart(2, '0')).join('');
    const selectors = ['.topbar .brand', '.topbar .rev-chip', '.statusbar', '.panel-foot .text-3', '.insp-note', '.tl-zoom-label', '.btn-primary', '.btn-ghost', '.list-head', '.asset-sub', '.field-label', '.job-state'];
    const out = [];
    for (const sel of selectors) {
      const el = document.querySelector(sel);
      if (!el) continue;
      const s = getComputedStyle(el);
      const fg = parse(s.color);
      if (!fg) continue;
      const bg = bgOf(el);
      out.push({ selector: sel, fg: hex(fg), bg: hex(bg), fontPx: parseFloat(s.fontSize), weight: Number(s.fontWeight) || 400 });
    }
    return out;
  })()`;

  const contrastDark = await page.evaluate<Array<{ selector: string; fg: string; bg: string; fontPx: number; weight: number }>>(CONTRAST_PROBE);
  await page.evaluate(`document.querySelector('button[aria-label="切换到浅色"]')?.click()`);
  await sleep(350);
  const contrastLight = await page.evaluate<Array<{ selector: string; fg: string; bg: string; fontPx: number; weight: number }>>(CONTRAST_PROBE);
  await page.evaluate(`document.querySelector('button[aria-label="切换到深色"]')?.click()`);
  await sleep(200);
  await page.close();

  const classify = (rows: Array<{ selector: string; fg: string; bg: string; fontPx: number; weight: number }>) =>
    rows.map((r) => {
      const large = r.fontPx >= 24 || (r.fontPx >= 18.66 && r.weight >= 700);
      const min = large ? 3 : 4.5;
      const ratio = contrastRatio(r.fg, r.bg);
      return { ...r, large, min, ratio, pass: ratio >= min };
    });

  const tokenRows = auditTokenContrast();
  return {
    url,
    probe,
    focusRing: {
      definition: 'CDP Tab (trusted key) → document.activeElement computed outline; :focus-visible = 2px solid var(--accent)',
      steps: focusSteps,
      allVisible: focusSteps.length > 0 && focusSteps.every((s) => s.outlineStyle !== 'none' && parseFloat(s.outlineWidth) >= 2),
    },
    computedContrast: { dark: classify(contrastDark), light: classify(contrastLight) },
    tokenContrast: tokenRows,
  };
}

// ── phase 3: release error states + recovery in the running app ─────────────

async function errorPhase(): Promise<Record<string, unknown>> {
  const url = `${base}/?bridge=mock`;
  const { page } = await newPage(url);
  await page.evaluate(HELPERS);
  const state = () => page.evaluate<string>(`(async () => {
    const store = await import('/src/state/store.ts');
    const session = await import('/src/state/session.ts');
    const s = store.app.get();
    const alerts = [...document.querySelectorAll('[role="alert"]')].map((el) => (el.textContent || '').replace(/\\s+/g, ' ').trim().slice(0, 200));
    const log = [...document.querySelectorAll('[role="log"]')].map((el) => (el.textContent || '').replace(/\\s+/g, ' ').trim().slice(0, 200));
    return JSON.stringify({
      revision: s.project ? s.project.revision : -1,
      conflict: s.conflict ? { expected: s.conflict.expected, actual: s.conflict.actual, label: s.conflict.label } : null,
      notices: s.notices.map((n) => ({ tone: n.tone, text: n.text })),
      assetTasks: s.assetTasks.slice(0, 3).map((t) => ({ locator: t.locator, stage: t.stage, code: t.error && t.error.code })),
      jobs: s.jobs.slice(0, 2).map((j) => ({ state: j.state, code: j.error ? j.error.code : null })),
      alerts, log,
      clips: s.project ? s.project.tracks.reduce((n, t) => n + t.clips.length, 0) : -1,
      session: !!session,
    });
  })()`).then((v) => JSON.parse(v as unknown as string) as Record<string, any>);

  const results: Record<string, unknown> = {};

  // 3a. Real mock import failure (IO_ERROR) through the Media panel form, then a successful retry.
  await page.evaluate(`(() => { [...document.querySelectorAll('.tabs button')].find((b) => b.textContent.includes('媒体'))?.click(); })()`);
  await sleep(250);
  await page.evaluate(`(() => {
    const i = document.querySelector('input[aria-label="工程内相对路径"]');
    const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
    set.call(i, 'media/inbox/missing-take.mov');
    i.dispatchEvent(new Event('input', { bubbles: true }));
  })()`);
  await sleep(120);
  await page.evaluate(`document.querySelector('.import-form button[type="submit"]').click()`);
  await sleep(600);
  const missingImport = await state();
  await shot(page, 'error-import-missing-asset');
  // recovery: import a locator that does exist on the mock volume
  await page.evaluate(`(() => {
    const i = document.querySelector('input[aria-label="工程内相对路径"]');
    const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
    set.call(i, 'media/inbox/room-tone.wav');
    i.dispatchEvent(new Event('input', { bubbles: true }));
  })()`);
  await sleep(120);
  await page.evaluate(`document.querySelector('.import-form button[type="submit"]').click()`);
  await sleep(900);
  const retryImport = await state();
  results.missingAsset = {
    trigger: 'mock bridge probeMedia → IO_ERROR through the real Media panel import form',
    failed: missingImport,
    afterRetry: retryImport,
    pass: missingImport.assetTasks.some((t: { code?: string }) => t.code === 'IO_ERROR') && retryImport.revision > missingImport.revision,
  };

  // 3b. Export job failure (ENCODER_UNAVAILABLE) surfaced by the Jobs panel, 3c. REVISION_CONFLICT banner + recovery.
  await page.evaluate(`(() => { [...document.querySelectorAll('.tabs button')].find((b) => b.textContent.includes('任务'))?.click(); })()`);
  await sleep(200);
  const captionClip = await page.evaluate<string>(`(async () => {
    const store = await import('/src/state/store.ts');
    const project = store.app.get().project;
    const clip = project.tracks.find((t) => t.kind === 'subtitle').clips[0];
    store.app.set((s) => ({
      ...s,
      jobs: [
        { id: 'm4-job-failed', kind: 'export', label: '导出失败态（Mock 注入）', detail: 'FFV1 母版 · 1920×1080 · 注入', state: 'failed', progress: 0.42, done: 12, total: 29, message: '失败', error: { code: 'ENCODER_UNAVAILABLE', message: '未找到可用的 FFmpeg 编码器', retryable: true } },
        ...s.jobs,
      ],
      conflict: { expected: project.revision - 1, actual: project.revision, body: { type: 'timeline.update_clip', clipId: clip.id, patch: { op: 'replace', path: '/text', value: '恢复流：重放修改' } }, label: '修改片段' },
    }));
    return clip.id;
  })()`);
  await sleep(350);
  const withError = await state();
  await shot(page, 'error-job-failed-and-conflict-banner');
  // recovery: press the banner's explicit "re-apply on latest revision" button (real command path).
  const clicked = await page.evaluate<string>(`(() => {
    const btn = [...document.querySelectorAll('.sync-banner button')][0];
    const label = btn ? btn.textContent.trim() : null;
    btn?.click();
    return label ?? 'none';
  })()`);
  await sleep(700);
  const afterRetry = await state();
  const replayedText = await page.evaluate<string>(`(async () => {
    const store = await import('/src/state/store.ts');
    const project = store.app.get().project;
    const clip = project.tracks.find((t) => t.kind === 'subtitle').clips[0];
    return clip.text;
  })()`);
  await shot(page, 'recovery-conflict-resolved');
  results.exportFailureAndConflict = {
    trigger: 'store-injected job (ENCODER_UNAVAILABLE) + REVISION_CONFLICT; recovery through the real SyncBanner button',
    captionClip,
    withError,
    retryButtonLabel: clicked,
    afterRetry,
    replayedText,
    pass:
      withError.alerts.some((a: string) => a.includes('ENCODER_UNAVAILABLE')) &&
      withError.alerts.some((a: string) => a.includes('未生效')) &&
      afterRetry.conflict === null &&
      afterRetry.revision === withError.revision + 1 &&
      replayedText === '恢复流：重放修改',
  };

  // 3d. A rejected command must not move the revision and must be announced (not silently "ok").
  const rejected = await page.evaluate<string>(`(async () => {
    const store = await import('/src/state/store.ts');
    const session = await import('/src/state/session.ts');
    const before = store.app.get().project.revision;
    const project = store.app.get().project;
    const locked = project.tracks.find((t) => t.locked);
    const clip = locked && locked.clips[0];
    const result = await session.dispatch({ type: 'timeline.update_clip', clipId: clip ? clip.id : '00000000-0000-4000-8000-000000000000', patch: { op: 'replace', path: '/gainDb', value: -3 } });
    await new Promise((r) => setTimeout(r, 120));
    const after = store.app.get().project.revision;
    const s = store.app.get();
    return JSON.stringify({ before, after, ok: result.ok, code: result.ok ? null : result.error.code, notices: s.notices.slice(-2).map((n) => n.text) });
  })()`);
  await sleep(200);
  await shot(page, 'error-command-rejected-notice');
  const rejectedParsed = JSON.parse(rejected as unknown as string);
  results.rejectedCommand = {
    trigger: 'timeline.update_clip on a clip of the locked music track through the real mock bridge',
    ...rejectedParsed,
    pass: rejectedParsed.ok === false && rejectedParsed.after === rejectedParsed.before && rejectedParsed.notices.length > 0,
  };

  await page.close();
  return results;
}

// ── main ────────────────────────────────────────────────────────────────────

async function main() {
  const started = Date.now();
  mkdirSync(outDir, { recursive: true });
  await startVite();
  browser = await Browser.launch();
  const version = await browser.send<{ product: string }>('Browser.getVersion');
  chromeVersion = version.product;

  const commit = (() => {
    try {
      return execFileSync('git', ['rev-parse', 'HEAD'], { cwd: repoRoot, encoding: 'utf8' }).trim();
    } catch {
      return 'unknown';
    }
  })();
  const gitStatus = (() => {
    try {
      return execFileSync('git', ['status', '--porcelain'], { cwd: repoRoot, encoding: 'utf8' }).trim().split('\n').filter(Boolean);
    } catch {
      return [];
    }
  })();

  const hardware = {
    os: `${os.platform()} ${os.release()}`,
    arch: os.arch(),
    cpu: os.cpus()[0]?.model ?? 'unknown',
    cores: os.cpus().length,
    totalMemBytes: os.totalmem(),
    chrome: chromeVersion,
    viewport: `${W}x${H} @1x`,
    renderer: 'headless Chromium (CDP), Vite dev server, mock bridge',
  };

  let perf: PerfReceipt | null = null;
  let a11y: Record<string, unknown> | null = null;
  let errors: Record<string, unknown> | null = null;
  let failure: string | null = null;

  try {
    perf = await perfPhase();
    a11y = await a11yPhase();
    errors = await errorPhase();
  } catch (e) {
    failure = (e as Error).stack ?? String(e);
    console.error(e);
  } finally {
    await browser?.close();
    browser = null;
    stopVite();
  }

  const tokenRows = auditTokenContrast();
  const tokenFails = tokenRows.filter((r) => !r.pass);
  const a11ySummary = a11y
    ? {
        landmarks: (a11y.probe as { landmarks: Array<{ tag: string; role: string; name: string }> }).landmarks,
        unnamedButtons: (a11y.probe as { unnamedButtons: unknown[] }).unnamedButtons,
        unlabelledFields: (a11y.probe as { unlabelled: unknown[] }).unlabelled,
        buttonCount: (a11y.probe as { buttonCount: number }).buttonCount,
        fieldCount: (a11y.probe as { fieldCount: number }).fieldCount,
        tabbableCount: (a11y.probe as { tabbableCount: number }).tabbableCount,
        focusRing: a11y.focusRing,
        canvas: (a11y.probe as { canvas: unknown }).canvas,
        liveRegions: (a11y.probe as { liveRegions: unknown }).liveRegions,
      }
    : null;

  if (perf) {
    writeFileSync(
      path.join(outDir, 'perf-receipt.json'),
      `${JSON.stringify(
        {
          phase: 'M4 Sprint 2B · Phase 2 · UI QA (performance)',
          generatedAt: new Date().toISOString(),
          commit,
          dirty: gitStatus,
          hardware,
          bridge: 'mock (in-process)',
          devServer: { command: `npx vite --port ${port} --strictPort --host 127.0.0.1`, cwd: 'apps/desktop', url: base },
          hardening: { coldSamples: COLD_SAMPLES, zoomRounds: ZOOM_ROUNDS, dragGestures: DRAG_GESTURES, dragMoves: DRAG_MOVES },
          clips: '236-clip deterministic stress project (`?project=stress220`, mock demo generator scaled to 50 clips per extra row)',
          limits: [
            'synthetic in-page keyboard dispatch for zoom/aspect/clip-select shortcuts (React handler + paint only; excludes the OS/browser input pipeline)',
            'CDP trusted pointer input for drag and clip select (real pointer capture); latency = post-paint task − the event own timeStamp',
            'Vite dev server + React development build (no bundling/minification); a production `vite preview` build was not measured in this phase and would be faster',
            'headless Chromium with --disable-gpu: canvas rasterisation uses the software path',
            'cold_start_ms is measured with a warm Vite module cache (one warm-up load excluded) and a fresh Chrome profile per run',
            'mock bridge only — not `.app` / WKWebView acceptance (Phase 3)',
          ],
          metrics: perf,
          screenshots: ['workbench-stress-220.png', 'workbench-stress-220-light.png', 'workbench-stress-220-9x16.png'],
        },
        null,
        2,
      )}\n`,
    );
  }

  writeFileSync(
    path.join(outDir, 'a11y-receipt.json'),
    `${JSON.stringify(
      {
        phase: 'M4 Sprint 2B · Phase 2 · UI QA (accessibility)',
        generatedAt: new Date().toISOString(),
        commit,
        hardware,
        scope: 'running Vite workbench in headless Chromium (mock bridge); contrast also computed from design tokens for both themes',
        runtime: a11y,
        summary: a11ySummary,
        tokenContrast: { rows: tokenRows, failures: tokenFails },
        fixes: [
          {
            file: 'apps/desktop/src/design-system/tokens.ts',
            change: "light theme success #1E8A5C→#177048, warning #A86B0C→#8E5808",
            reason: 'success/warning are rendered as 11-12px text (job state, notices, badges): 4.01/4.07:1 on surface-1 was below WCAG 1.4.3 4.5:1',
          },
        ],
        residuals: [
          'light/dark --line-strong hairlines are 1.52:1 against surface-1 (decorative separators; controls remain identifiable by label text, hover state and the 5.4:1 accent focus-visible ring) — recorded, not changed',
          'dark --accent (#5B87FF) is never used as a filled button background (primary buttons use --accent-strong, 5.11:1 with white); the 3.30:1 white-on-accent pair is therefore not rendered',
          'timeline track area is a canvas with role=application and an accessible description; individual clips are not exposed as DOM nodes (keyboard clip operations use Delete/arrow keys with the canvas focused — not a full screen-reader clip tree)',
          'no screen-reader pass (VoiceOver) was run in this phase',
          'computed-style contrast covers the selectors present in the current tab (`.job-state`, `.asset-sub` only render in the jobs/media tabs and are covered by the token table instead)',
        ],
        screenshots: ['workbench-stress-220.png', 'workbench-stress-220-light.png', 'workbench-stress-220-9x16.png'],
      },
      null,
      2,
    )}\n`,
  );

  writeFileSync(
    path.join(outDir, 'browser-resilience-receipt.json'),
    `${JSON.stringify(
      {
        phase: 'M4 Sprint 2B · Phase 2 · UI QA (release error states + recovery, running app)',
        generatedAt: new Date().toISOString(),
        commit,
        hardware,
        bridge: 'mock (in-process) — not `.app`/WKWebView',
        notes: 'store-injected states are labelled as injected; the recovery actions (import retry, SyncBanner re-apply, rejected command) go through the real session/bridge command path',
        flows: errors,
        screenshots: ['error-import-missing-asset.png', 'error-job-failed-and-conflict-banner.png', 'recovery-conflict-resolved.png', 'error-command-rejected-notice.png'],
      },
      null,
      2,
    )}\n`,
  );

  console.log(`audit written → ${outDir} (${Date.now() - started} ms)`);
  if (perf) {
    const m = perf as Record<string, any>;
    console.log(`clips=${m.clipCount}`);
    console.log(`cold_start_ms p50=${m.coldStart.p50} p95=${m.coldStart.p95} (n=${m.coldStart.n}, warmup=${m.coldStart.warmupMs})`);
    console.log(`zoom_ms p50=${m.zoom.p50} p95=${m.zoom.p95} (n=${m.zoom.n})`);
    console.log(`drag_ms p50=${m.drag.p50} p95=${m.drag.p95} (n=${m.drag.n}) fps=${m.drag.fpsDuringDrag} rAF p50=${m.drag.timelineRafIntervals.p50}`);
    console.log(`aspect_ms p50=${m.aspectSwitch.p50} p95=${m.aspectSwitch.p95} select_ms p50=${m.clipSelect.p50} p95=${m.clipSelect.p95}`);
  }
  if (tokenFails.length) console.log(`token contrast failures: ${tokenFails.map((f) => `${f.theme}:${f.id}=${f.ratio}`).join(', ')}`);
  if (failure) {
    console.error(failure);
    process.exitCode = 1;
  }
}

main().catch((e) => {
  console.error(e);
  stopVite();
  process.exit(1);
});
