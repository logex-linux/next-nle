/** Loopback static server + stage page used by headless rendering. Binds an ephemeral port on 127.0.0.1. */
import { createServer, type Server } from 'node:http';
import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
export const SHOT_LIBRARY_ROOT = path.resolve(here, '../..');
export const FONTS_DIR = path.resolve(SHOT_LIBRARY_ROOT, '../motion-engine/fonts');

const FONT_PROBES = [
  '600 32px "NLE Display"',
  '700 32px "NLE Display"',
  '800 32px "NLE Display"',
  '400 32px "NLE Text"',
  '500 32px "NLE Text"',
  '600 32px "NLE Text"',
  '500 32px "NLE Mono"',
  '400 32px "NLE CJK"',
  '900 32px "NLE CJK"',
];

export const STAGE_HTML = `<!doctype html>
<html><head><meta charset="utf-8"><link rel="stylesheet" href="/fonts/fonts.css">
<style>html,body{margin:0;padding:0;background:transparent;overflow:hidden}#stage{position:absolute;left:0;top:0}#stage>svg{display:block}</style>
</head><body><div id="stage"></div>
<script>
const probes = ${JSON.stringify(FONT_PROBES)};
window.__preload = Promise.all(probes.map((f) => document.fonts.load(f, 'Aa0中文，'))).then(() => document.fonts.ready).then(() => true);
window.__show = async (html) => {
  const stage = document.getElementById('stage');
  stage.innerHTML = html;
  stage.getBoundingClientRect();
  await document.fonts.ready;
  await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
  return true;
};
window.__measure = () => [...document.querySelectorAll('[data-qc]')].map((el) => {
  const r = el.getBoundingClientRect();
  return { id: el.getAttribute('data-qc'), x: r.x, y: r.y, width: r.width, height: r.height };
});
window.__fontStatus = () => [...document.fonts].map((f) => f.family + ' ' + f.weight + ' ' + f.status);
window.__sheetHeight = () => Math.ceil(document.getElementById('stage').getBoundingClientRect().height);
// Export-path rasterizer: SVG (with embedded fonts) -> <img> -> canvas, independent of the DOM preview path.
let fontCssPromise = null;
async function embeddedFontCss() {
  if (!fontCssPromise) {
    fontCssPromise = (async () => {
      const css = await (await fetch('/fonts/fonts.css')).text();
      const urls = [...css.matchAll(/url\\('\\.\\/([^']+)'\\)/g)].map((m) => m[1]);
      let out = css;
      for (const file of urls) {
        const buf = new Uint8Array(await (await fetch('/fonts/' + file)).arrayBuffer());
        let bin = '';
        for (let i = 0; i < buf.length; i += 0x8000) bin += String.fromCharCode.apply(null, buf.subarray(i, i + 0x8000));
        out = out.replace("url('./" + file + "')", "url(data:font/woff2;base64," + btoa(bin) + ")");
      }
      return out.replace(/\\/\\*[\\s\\S]*?\\*\\//g, '');
    })();
  }
  return fontCssPromise;
}
window.__rasterize = async (svg, width, height, background) => {
  const css = await embeddedFontCss();
  const withFonts = svg.replace('<style>', '<style>' + css);
  const blob = new Blob([withFonts], { type: 'image/svg+xml' });
  const url = URL.createObjectURL(blob);
  const img = new Image();
  img.decoding = 'sync';
  await new Promise((resolve, reject) => { img.onload = resolve; img.onerror = () => reject(new Error('svg image decode failed')); img.src = url; });
  await img.decode().catch(() => {});
  // Give the image's own font loading a chance to settle, then draw twice (first draw can race font readiness).
  await new Promise((r) => setTimeout(r, 120));
  const canvas = document.createElement('canvas');
  canvas.width = width; canvas.height = height;
  const ctx = canvas.getContext('2d');
  for (let i = 0; i < 2; i += 1) {
    ctx.clearRect(0, 0, width, height);
    if (background) { ctx.fillStyle = background; ctx.fillRect(0, 0, width, height); }
    ctx.drawImage(img, 0, 0, width, height);
    await new Promise((r) => setTimeout(r, 60));
  }
  URL.revokeObjectURL(url);
  return canvas.toDataURL('image/png').slice('data:image/png;base64,'.length);
};
</script></body></html>`;

const MIME: Record<string, string> = {
  '.css': 'text/css; charset=utf-8',
  '.woff2': 'font/woff2',
  '.html': 'text/html; charset=utf-8',
  '.png': 'image/png',
  '.json': 'application/json; charset=utf-8',
};

export interface StaticServer {
  origin: string;
  close(): Promise<void>;
}

/** Serves /fonts/* from the motion-engine fonts and /stage.html; extra roots via `mounts`. */
export async function startServer(mounts: Record<string, string> = {}): Promise<StaticServer> {
  const roots: Record<string, string> = { '/fonts/': FONTS_DIR, ...mounts };
  const server: Server = createServer(async (req, res) => {
    const url = new URL(req.url ?? '/', 'http://127.0.0.1');
    if (url.pathname === '/stage.html') {
      res.writeHead(200, { 'content-type': MIME['.html']! });
      res.end(STAGE_HTML);
      return;
    }
    for (const [prefix, dir] of Object.entries(roots)) {
      if (!url.pathname.startsWith(prefix)) continue;
      const rel = decodeURIComponent(url.pathname.slice(prefix.length));
      const file = path.resolve(dir, rel);
      if (!file.startsWith(path.resolve(dir) + path.sep)) break;
      try {
        const body = await readFile(file);
        res.writeHead(200, { 'content-type': MIME[path.extname(file)] ?? 'application/octet-stream' });
        res.end(body);
      } catch {
        res.writeHead(404);
        res.end();
      }
      return;
    }
    res.writeHead(404);
    res.end();
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  const address = server.address();
  const port = typeof address === 'object' && address ? address.port : 0;
  return {
    origin: `http://127.0.0.1:${port}`,
    close: () => new Promise((resolve) => server.close(() => resolve())),
  };
}
