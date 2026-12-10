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

  // Overlay title bar, both themes, full window.
  writeFileSync(`${OUT}/m2-09-titlebar-dark-full.png`, await page.screenshot({ x: 0, y: 0, width: 1600, height: 1000 }));
  await page.evaluate(`document.querySelector('button[aria-label="切换到浅色"]')?.click()`);
  await sleep(500);
  writeFileSync(`${OUT}/m2-10-titlebar-light-full.png`, await page.screenshot({ x: 0, y: 0, width: 1600, height: 1000 }));
  writeFileSync(`${OUT}/m2-11-titlebar-light-zoom.png`, await page.screenshot({ x: 0, y: 0, width: 720, height: 52 }));
  await page.evaluate(`document.querySelector('button[aria-label="切换到深色"]')?.click()`);
  await sleep(400);

  // Narrow window: the bar must not overlap the traffic lights.
  await page.session.send('Emulation.setDeviceMetricsOverride', { width: 1040, height: 760, deviceScaleFactor: 1, mobile: false });
  await sleep(500);
  writeFileSync(`${OUT}/m2-12-titlebar-narrow.png`, await page.screenshot({ x: 0, y: 0, width: 1040, height: 760 }));
  console.log('titlebar captures done');
  await page.close();
  await browser.close();
})().catch((e) => { console.error(e); process.exit(1); });
