import { mkdirSync, writeFileSync } from 'node:fs';
import { Browser, type Page } from '../../../packages/shot-library/scripts/lib/chrome';

const OUT = '/tmp/nle-m2-captures';
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

(async () => {
  mkdirSync(OUT, { recursive: true });
  const browser = await Browser.launch();
  const page: Page = await browser.newPage(1600, 1000);
  await page.session.send('Page.addScriptToEvaluateOnNewDocument', { source: `Object.defineProperty(window,'__NLE_TITLEBAR__',{value:'overlay'});` });
  await page.goto('http://localhost:1421/?bridge=mock');
  await page.evaluate(`new Promise((res)=>{const ok=()=>document.querySelector('.app')&&document.fonts.status==='loaded';const t=()=>ok()?requestAnimationFrame(()=>requestAnimationFrame(res)):setTimeout(t,50);t();})`);
  await sleep(600);

  // The timeline is a canvas: derive the MG row's vertical centre from its DOM header,
  // then click inside the first MG clip (≈1s into a 3.6s clip at ~32 px/s).
  const target = await page.evaluate<any>(`(() => {
    const canvas = document.querySelector('.tl-canvas');
    const headers = [...document.querySelectorAll('.tl-header')];
    const row = headers.find((h) => h.textContent.includes('MG 动效')) || headers[1] || headers[0];
    if (!canvas || !row) return null;
    const c = canvas.getBoundingClientRect();
    const r = row.getBoundingClientRect();
    return { x: c.left + 90, y: r.top + r.height / 2, name: row.textContent.trim().slice(0, 20) };
  })()`);
  console.log('target', target);
  if (target) {
    const mouse = (type: string) => page.session.send('Input.dispatchMouseEvent', { type, x: target.x, y: target.y, button: 'left', clickCount: 1 });
    await mouse('mousePressed');
    await mouse('mouseReleased');
  }
  await sleep(900);
  writeFileSync(`${OUT}/m2-07-qc-panel.png`, await page.screenshot({ x: 0, y: 0, width: 1600, height: 1000 }));

  const rect = await page.evaluate<any>(`(() => { const el = document.querySelector('.qc-panel'); if (!el) return null; el.scrollIntoView({ block: 'start' }); const r = el.getBoundingClientRect(); return { x: Math.max(0, r.left - 8), y: Math.max(0, r.top - 4), width: Math.min(360, r.width + 16), height: Math.min(950, r.height + 8) }; })()`);
  await sleep(300);
  if (rect) writeFileSync(`${OUT}/m2-08-qc-panel-zoom.png`, await page.screenshot(rect));
  console.log('qc panel found:', !!rect);
  await page.close();
  await browser.close();
})().catch((e) => { console.error(e); process.exit(1); });
