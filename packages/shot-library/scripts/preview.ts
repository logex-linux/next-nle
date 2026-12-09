/**
 * Quick visual probe: renders selected frames of one shot to PNG via headless Chrome.
 *   tsx scripts/preview.ts <shotId> <16:9|9:16|1:1> <zh|en|stress> [frames|key] [outDir]
 */
import { mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import type { Orientation } from '@next-nle/motion-engine';
import { renderShotFrameSvg, sampleRequest, shotKeyMoments, type SampleLocale } from '../src/index';
import { Browser } from './lib/chrome';
import { startServer, SHOT_LIBRARY_ROOT } from './lib/server';
import { composeOverPlate } from './lib/plate';

const [shotId = 'hero-kinetic-title', orientation = '16:9', locale = 'zh', framesArg = 'key', outArg] = process.argv.slice(2);
const outDir = outArg ?? path.join(SHOT_LIBRARY_ROOT, '.tmp/preview');
const request = sampleRequest(shotId, orientation as Orientation, locale as SampleLocale);
const moments = shotKeyMoments(request);
const frames = framesArg === 'key' ? [0, moments.entry, moments.peak, moments.freeze] : framesArg.split(',').map(Number);

await mkdir(outDir, { recursive: true });
const server = await startServer();
const browser = await Browser.launch();
try {
  const { width, height } = request.viewport;
  const page = await browser.newPage(width, height);
  await page.goto(`${server.origin}/stage.html`);
  await page.evaluate('window.__preload');
  for (const frame of frames) {
    const r = renderShotFrameSvg({ ...request, frame });
    const html = r.scene.background === null ? composeOverPlate(r.svg, width, height, request.props) : r.svg;
    await page.evaluate(`window.__show(${JSON.stringify(html)})`);
    const png = await page.screenshot({ x: 0, y: 0, width, height });
    const file = path.join(outDir, `${shotId}_${orientation.replace(':', 'x')}_${locale}_f${String(frame).padStart(3, '0')}.png`);
    await writeFile(file, png);
    console.log(file, r.digest);
  }
} finally {
  await browser.close();
  await server.close();
}
