/**
 * Workbench capture harness: boots the Vite app in headless Chromium and writes
 * review screenshots. The macOS shell handshake is injected exactly as the
 * native shell does it — a script that runs before any page script — never via
 * query strings. Usage:
 *   npx tsx apps/desktop/scripts/capture.ts [baseUrl] [outDir] [scenario]
 * scenario: workbench (default) | m2
 */
import { mkdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { Browser, type Page } from '../../../packages/shot-library/scripts/lib/chrome';

const here = path.dirname(fileURLToPath(import.meta.url));
const base = process.argv[2] ?? 'http://localhost:1421';
const outDir = process.argv[3] ?? path.join(here, '..', '.tmp', 'captures');
const scenario = process.argv[4] ?? 'workbench';
const W = 1600;
const H = 1000;

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

/** Same payload as startup::initialization_script (project target is only meaningful inside the shell). */
const SHELL_HANDSHAKE = `Object.defineProperty(window, '__NLE_TITLEBAR__', { value: 'overlay' });`;

class Session {
  constructor(readonly page: Page) {}

  async shot(name: string, clip = { x: 0, y: 0, width: W, height: H }) {
    writeFileSync(path.join(outDir, `${name}.png`), await this.page.screenshot(clip));
  }

  async click(x: number, y: number) {
    await this.page.session.send('Input.dispatchMouseEvent', { type: 'mousePressed', x, y, button: 'left', clickCount: 1 });
    await this.page.session.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x, y, button: 'left', clickCount: 1 });
  }

  async chord(key: string, code: string, vk: number, modifiers = 4) {
    for (const type of ['keyDown', 'keyUp']) {
      await this.page.session.send('Input.dispatchKeyEvent', { type, key, code, windowsVirtualKeyCode: vk, modifiers, text: type === 'keyDown' ? key : undefined });
    }
  }

  async ready() {
    await this.page.evaluate(`new Promise((resolve) => {
      const ok = () => document.querySelector('.app') && document.fonts.status === 'loaded';
      const tick = () => (ok() ? requestAnimationFrame(() => requestAnimationFrame(resolve)) : setTimeout(tick, 50));
      tick();
    })`);
    await sleep(400);
  }

  async tab(label: string) {
    await this.page.evaluate(`(() => { const t = [...document.querySelectorAll('.tabs button')].find((b) => b.textContent.includes(${JSON.stringify(label)})); t && t.click(); })()`);
    await sleep(200);
  }

  async theme(light: boolean) {
    await this.page.evaluate(`document.querySelector('button[aria-label="${light ? '切换到浅色' : '切换到深色'}"]')?.click()`);
    await sleep(300);
  }

  async canvasRect() {
    return this.page.evaluate<{ left: number; top: number; width: number }>(`(() => { const r = document.querySelector('.tl-canvas').getBoundingClientRect(); return { left: r.left, top: r.top, width: r.width }; })()`);
  }
}

async function open(browser: Browser, url: string, width = W, height = H) {
  const page = await browser.newPage(width, height);
  await page.session.send('Page.addScriptToEvaluateOnNewDocument', { source: SHELL_HANDSHAKE });
  await page.goto(url);
  const s = new Session(page);
  await s.ready();
  return s;
}

async function workbench(browser: Browser) {
  const s = await open(browser, `${base}/?bridge=mock`);
  try {
    await s.shot('01-dark-16x9');
    const rect = await s.canvasRect();
    await s.click(rect.left + 82, rect.top + 14);
    await sleep(450);
    await s.shot('02-dark-playing');
    await s.click(rect.left + 60, rect.top + 48 + 46 + 24);
    await sleep(350);
    await s.shot('03-dark-inspector');
    await s.chord('2', 'Digit2', 50);
    await sleep(500);
    await s.shot('04-dark-9x16');
    await s.chord('1', 'Digit1', 49);
    await s.theme(true);
    await s.shot('05-light-16x9');
    await s.theme(false);
    const before = await s.page.evaluate<number>(`window.__NLE_TIMELINE__?.clipCount() ?? -1`);
    await s.page.evaluate(`(() => { const card = document.querySelector('.shot-card'); card && card.click(); })()`);
    await sleep(600);
    const after = await s.page.evaluate<number>(`window.__NLE_TIMELINE__?.clipCount() ?? -1`);
    await s.chord('z', 'KeyZ', 90);
    await sleep(500);
    const undone = await s.page.evaluate<number>(`window.__NLE_TIMELINE__?.clipCount() ?? -1`);
    console.log(`clip count before=${before} afterInsert=${after} afterUndo=${undone}`);
  } finally {
    await s.page.close();
  }
}

async function m2(browser: Browser) {
  const s = await open(browser, `${base}/?bridge=mock`);
  try {
    // Overlay titlebar, dark and light, full width and a close-up of the traffic-light inset.
    await s.shot('m2-01-titlebar-dark');
    await s.shot('m2-02-titlebar-dark-zoom', { x: 0, y: 0, width: 640, height: 56 });
    await s.theme(true);
    await s.shot('m2-03-titlebar-light-zoom', { x: 0, y: 0, width: 640, height: 56 });
    await s.theme(false);

    // Media: import a native codec, a codec that needs a proxy, and a missing file.
    await s.tab('媒体');
    await s.page.evaluate(`(() => { const b = [...document.querySelectorAll('.inbox-row')].find((x) => x.textContent.includes('screen-capture')); b && b.click(); })()`);
    await sleep(250);
    await s.shot('m2-04-import-proxying', { x: 0, y: 40, width: 300, height: 620 });
    await sleep(1500);
    await s.page.evaluate(`(() => { const b = [...document.querySelectorAll('.inbox-row')].find((x) => x.textContent.includes('launch-keynote')); b && b.click(); })()`);
    await sleep(600);
    const set = `(() => { const i = document.querySelector('input[aria-label="工程内相对路径"]'); const v = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; v.call(i, 'media/inbox/missing-take.mov'); i.dispatchEvent(new Event('input', { bubbles: true })); })()`;
    await s.page.evaluate(set);
    await sleep(100);
    await s.page.evaluate(`document.querySelector('.import-form button[type="submit"]').click()`);
    await sleep(600);
    await s.shot('m2-05-import-states', { x: 0, y: 40, width: 300, height: 620 });

    // Jobs: an export in flight with backend phase labels.
    await s.tab('任务');
    await s.page.evaluate(`(() => { const b = [...document.querySelectorAll('button')].find((el) => el.textContent.trim() === '开始导出'); b && b.click(); })()`);
    await sleep(900);
    await s.shot('m2-06-export-running', { x: 0, y: 40, width: 300, height: 620 });
  } finally {
    await s.page.close();
  }
}

async function main() {
  mkdirSync(outDir, { recursive: true });
  const browser = await Browser.launch();
  try {
    if (scenario === 'm2') await m2(browser);
    else await workbench(browser);
    console.log(`captured ${scenario} → ${outDir}`);
  } finally {
    await browser.close();
  }
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});
