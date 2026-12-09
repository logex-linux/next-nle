/**
 * Workbench capture harness: boots the Vite app against the mock backend in
 * headless Chromium and writes review screenshots. Usage:
 *   npx tsx apps/desktop/scripts/capture.ts [baseUrl] [outDir]
 */
import { mkdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { Browser } from '../../../packages/shot-library/scripts/lib/chrome';

const here = path.dirname(fileURLToPath(import.meta.url));
const outDir = process.argv[3] ?? path.join(here, '..', '.tmp', 'captures');
const base = process.argv[2] ?? 'http://localhost:1421';
const W = 1600;
const H = 1000;

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

async function main() {
  mkdirSync(outDir, { recursive: true });
  const browser = await Browser.launch();
  const page = await browser.newPage(W, H);
  const shot = async (name: string) => writeFileSync(path.join(outDir, `${name}.png`), await page.screenshot({ x: 0, y: 0, width: W, height: H }));
  const click = async (x: number, y: number) => {
    await page.session.send('Input.dispatchMouseEvent', { type: 'mousePressed', x, y, button: 'left', clickCount: 1 });
    await page.session.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x, y, button: 'left', clickCount: 1 });
  };
  const chord = async (key: string, code: string, vk: number, modifiers = 4) => {
    for (const type of ['keyDown', 'keyUp']) {
      await page.session.send('Input.dispatchKeyEvent', { type, key, code, windowsVirtualKeyCode: vk, modifiers, text: type === 'keyDown' ? key : undefined });
    }
  };

  try {
    await page.goto(`${base}/?bridge=mock&titlebar=overlay`);
    await page.evaluate(`new Promise((resolve) => {
      const ready = () => document.querySelector('.app') && document.fonts.status === 'loaded';
      const tick = () => (ready() ? requestAnimationFrame(() => requestAnimationFrame(resolve)) : setTimeout(tick, 50));
      tick();
    })`);
    await sleep(400);

    // 1 — default workbench at the first frame.
    await shot('01-dark-16x9');

    const rect = await page.evaluate<{ left: number; top: number; width: number }>(`(() => { const r = document.querySelector('.tl-canvas').getBoundingClientRect(); return { left: r.left, top: r.top, width: r.width }; })()`);

    // 2 — playhead at ≈2.5 s so the title has resolved.
    await click(rect.left + 82, rect.top + 14);
    await sleep(450);
    await shot('02-dark-playing');

    // 3 — select the opening MG clip and inspect its props.
    await click(rect.left + 60, rect.top + 48 + 46 + 24);
    await sleep(350);
    await shot('03-dark-inspector');

    // 4 — select the chained shot 3.6 s in, scroll to the handoff debugger.
    const pps = (rect.width - 196) / 41.5;
    await click(rect.left + 3.6 * pps + 30, rect.top + 48 + 46 + 24);
    await sleep(350);
    await page.evaluate(`(() => { const b = document.querySelector('.insp-body'); if (b) b.scrollTop = b.scrollHeight; })()`);
    await sleep(250);
    await shot('04-dark-handoff');

    // 5 — portrait program plus portrait thumbnails.
    await chord('2', 'Digit2', 50);
    await sleep(500);
    await shot('05-dark-9x16');

    // 6 — light theme, back at 16:9.
    await chord('1', 'Digit1', 49);
    await page.evaluate(`document.querySelector('button[aria-label="切换到浅色"]')?.click()`);
    await sleep(400);
    await shot('06-light-16x9');

    // 7 — jobs rail with an export in flight.
    await page.evaluate(`(() => {
      const tab = [...document.querySelectorAll('.tabs button')].find((b) => b.textContent.includes('任务'));
      tab && tab.click();
    })()`);
    await sleep(150);
    await page.evaluate(`(() => {
      const b = [...document.querySelectorAll('button')].find((el) => el.textContent.trim() === '开始导出');
      b && b.click();
    })()`);
    await sleep(1200);
    await shot('07-jobs');

    // 8 — shot library back, dark.
    await page.evaluate(`(() => {
      const tab = [...document.querySelectorAll('.tabs button')].find((b) => b.textContent.includes('镜头库'));
      tab && tab.click();
      document.querySelector('button[aria-label="切换到深色"]')?.click();
    })()`);
    await sleep(350);
    await shot('08-dark-shots');

    // 9 — undo the export-driven state is out of scope; verify insert + undo via the mock.
    const before = await page.evaluate<number>(`window.__NLE_TIMELINE__?.clipCount() ?? -1`);
    await page.evaluate(`(() => { const card = document.querySelector('.shot-card'); card && card.click(); })()`);
    await sleep(600);
    const after = await page.evaluate<number>(`window.__NLE_TIMELINE__?.clipCount() ?? -1`);
    await chord('z', 'KeyZ', 90);
    await sleep(500);
    const undone = await page.evaluate<number>(`window.__NLE_TIMELINE__?.clipCount() ?? -1`);
    console.log(`clip count before=${before} afterInsert=${after} afterUndo=${undone}`);
    await shot('09-after-undo');

    console.log(`captured screenshots → ${outDir}`);
  } finally {
    await page.close();
    await browser.close();
  }
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});
