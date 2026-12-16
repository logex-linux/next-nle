#!/usr/bin/env node
// Shares the sandboxed Chrome/CDP/PNG approach of scripts/web-scene-render.mjs
// (adapted from OpenFilm, MIT License, Copyright (c) 2026 OpenFilm contributors;
// see THIRD_PARTY_NOTICES.md).
/**
 * M4 Sprint 2B — offline template MG SVG rasterizer.
 *
 * Node built-ins only (no npm dependency). Reads one JSON request on stdin and
 * writes exactly one JSON result on stdout; diagnostics go to stderr (bounded).
 *
 * Request shape (see crates/nle-media/src/template_bake.rs for the Rust side):
 * {
 *   width: number, height: number,      // transparent canvas, 1..=3840 x 1..=2160
 *   svgs: [ string, ... ],              // template SVG frames in clip order, 1..=600
 *   outputPath: string                  // absolute staging path for frames.rgba
 * }
 *
 * Success stdout:
 * { ok: true, frameCount, frameHashes: [ "<64 lowercase hex>", ... ] }
 *   `frameHashes[i]` is the SHA-256 of frame i's width*height*4 straight RGBA
 *   bytes; the Rust side verifies the staged file against these digests and
 *   prefixes them with `sha256:`.
 *
 * Failure stdout: { ok: false, code, message }
 *
 * Sandbox: every frame is drawn as a data: image inside one static shell page
 * served from a loopback listener with a `default-src 'none'` CSP; the browser
 * runs headless with every non-loopback host black-holed, a clean environment
 * and a private temporary profile, and every request other than the shell page,
 * its favicon and the inline `data:image/svg+xml` frames is failed at the CDP
 * layer. The page background is transparent, so uncovered pixels keep alpha 0.
 */
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { closeSync, existsSync, mkdtempSync, openSync, rmSync, writeSync } from 'node:fs';
import http from 'node:http';
import { tmpdir } from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';

const MAX_WIDTH = 3840;
const MAX_HEIGHT = 2160;
const MAX_FRAMES = 600;
const MAX_SVG_BYTES = 2 * 1024 * 1024;
const MAX_TOTAL_BYTES = 16 * 1024 * 1024;
const HELPER_BUDGET_MS = 110_000;
const CHROME_START_MS = 20_000;
const STEP_TIMEOUT_MS = 30_000;
const SHELL_CSP = "default-src 'none'; img-src data:; style-src 'unsafe-inline'";
const active = { chrome: null, profileDir: null };

function fail(code, message) {
  return Object.assign(new Error(message), { code });
}

// ---------------------------------------------------------------------------
// PNG decode (8-bit, non-interlaced, RGBA or RGB -> straight RGBA).
// ---------------------------------------------------------------------------
function decodePng(buffer) {
  const signature = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  if (buffer.length < 8 || !buffer.subarray(0, 8).equals(signature)) {
    throw new Error('invalid PNG signature');
  }
  let offset = 8;
  let ihdr = null;
  const idat = [];
  while (offset + 8 <= buffer.length) {
    const length = buffer.readUInt32BE(offset);
    const type = buffer.toString('ascii', offset + 4, offset + 8);
    const dataStart = offset + 8;
    const dataEnd = dataStart + length;
    if (dataEnd + 4 > buffer.length) throw new Error('truncated PNG chunk');
    const data = buffer.subarray(dataStart, dataEnd);
    if (type === 'IHDR') {
      ihdr = {
        width: data.readUInt32BE(0),
        height: data.readUInt32BE(4),
        bitDepth: data[8],
        colorType: data[9],
        compression: data[10],
        filter: data[11],
        interlace: data[12],
      };
    } else if (type === 'IDAT') {
      idat.push(data);
    } else if (type === 'IEND') {
      break;
    }
    offset = dataEnd + 4;
  }
  if (!ihdr) throw new Error('PNG header missing');
  if (ihdr.bitDepth !== 8 || ihdr.interlace !== 0 || ihdr.compression !== 0 || ihdr.filter !== 0) {
    throw new Error(`unsupported PNG format bitDepth=${ihdr.bitDepth} interlace=${ihdr.interlace}`);
  }
  if (ihdr.colorType !== 6 && ihdr.colorType !== 2) {
    throw new Error(`unsupported PNG color type ${ihdr.colorType}`);
  }
  const channels = ihdr.colorType === 6 ? 4 : 3;
  const raw = zlib.inflateSync(Buffer.concat(idat));
  const stride = ihdr.width * channels;
  if (raw.length < ihdr.height * (stride + 1)) {
    throw new Error('truncated PNG image data');
  }
  const pixels = Buffer.alloc(stride * ihdr.height);
  let previous = Buffer.alloc(stride);
  for (let y = 0; y < ihdr.height; y += 1) {
    const filter = raw[y * (stride + 1)];
    const line = raw.subarray(y * (stride + 1) + 1, y * (stride + 1) + 1 + stride);
    const row = pixels.subarray(y * stride, (y + 1) * stride);
    for (let i = 0; i < stride; i += 1) {
      const rawByte = line[i];
      const a = i >= channels ? row[i - channels] : 0;
      const b = previous[i];
      const c = i >= channels ? previous[i - channels] : 0;
      let value;
      switch (filter) {
        case 0:
          value = rawByte;
          break;
        case 1:
          value = rawByte + a;
          break;
        case 2:
          value = rawByte + b;
          break;
        case 3:
          value = rawByte + ((a + b) >> 1);
          break;
        case 4: {
          const p = a + b - c;
          const pa = Math.abs(p - a);
          const pb = Math.abs(p - b);
          const pc = Math.abs(p - c);
          const predictor = pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
          value = rawByte + predictor;
          break;
        }
        default:
          throw new Error(`unsupported PNG filter ${filter}`);
      }
      row[i] = value & 0xff;
    }
    previous = row;
  }
  if (channels === 4) {
    return { width: ihdr.width, height: ihdr.height, rgba: pixels };
  }
  const rgba = Buffer.alloc(ihdr.width * ihdr.height * 4);
  for (let i = 0, j = 0; i < pixels.length; i += 3, j += 4) {
    rgba[j] = pixels[i];
    rgba[j + 1] = pixels[i + 1];
    rgba[j + 2] = pixels[i + 2];
    rgba[j + 3] = 255;
  }
  return { width: ihdr.width, height: ihdr.height, rgba };
}

function sha256(buffer) {
  return createHash('sha256').update(buffer).digest('hex');
}

// ---------------------------------------------------------------------------
// Chrome discovery and CDP plumbing.
// ---------------------------------------------------------------------------
function findChrome() {
  if (typeof process.env.NEXT_NLE_CHROME === 'string' && process.env.NEXT_NLE_CHROME.length > 0) {
    if (existsSync(process.env.NEXT_NLE_CHROME)) return process.env.NEXT_NLE_CHROME;
    return null;
  }
  const candidates = [
    '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
    '/Applications/Chromium.app/Contents/MacOS/Chromium',
    '/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge',
    '/Applications/Google Chrome Canary.app/Contents/MacOS/Google Chrome Canary',
    '/usr/bin/google-chrome',
    '/usr/bin/chromium',
    '/usr/bin/chromium-browser',
  ];
  for (const candidate of candidates) {
    if (existsSync(candidate)) return candidate;
  }
  return null;
}

class Cdp {
  constructor(ws) {
    this.ws = ws;
    this.nextId = 1;
    this.pending = new Map();
    this.handlers = new Map();
    ws.addEventListener('message', (event) => {
      let message;
      try {
        message = JSON.parse(String(event.data));
      } catch {
        return;
      }
      if (message.id !== undefined) {
        const pending = this.pending.get(message.id);
        if (!pending) return;
        this.pending.delete(message.id);
        if (message.error) {
          pending.reject(new Error(`${message.error.message} (${message.error.code})`));
        } else {
          pending.resolve(message.result ?? {});
        }
        return;
      }
      const list = this.handlers.get(message.method);
      if (!list) return;
      for (const handler of list) {
        try {
          handler(message.params ?? {}, message.sessionId);
        } catch {
          /* event handlers never break the driver */
        }
      }
    });
  }

  on(method, handler) {
    const list = this.handlers.get(method) ?? [];
    list.push(handler);
    this.handlers.set(method, list);
  }

  send(method, params = {}, sessionId = undefined, timeoutMs = STEP_TIMEOUT_MS) {
    const id = this.nextId;
    this.nextId += 1;
    const payload = { id, method, params };
    if (sessionId) payload.sessionId = sessionId;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`CDP timeout: ${method}`));
      }, timeoutMs);
      this.pending.set(id, {
        resolve: (value) => {
          clearTimeout(timer);
          resolve(value);
        },
        reject: (error) => {
          clearTimeout(timer);
          reject(error);
        },
      });
      try {
        this.ws.send(JSON.stringify(payload));
      } catch (error) {
        clearTimeout(timer);
        this.pending.delete(id);
        reject(error);
      }
    });
  }
}

function killGroup(child) {
  if (!child || child.pid === undefined) return;
  try {
    process.kill(-child.pid, 'SIGKILL');
  } catch {
    /* group already gone */
  }
  try {
    child.kill('SIGKILL');
  } catch {
    /* process already gone */
  }
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function shellHtml(width, height) {
  return Buffer.from(
    '<!doctype html><html><head><meta charset="utf-8"><style>' +
      'html,body{margin:0;padding:0;border:0;background:transparent;overflow:hidden}' +
      `#nleTemplateFrame{position:fixed;left:0;top:0;width:${width}px;height:${height}px;` +
      'display:block;margin:0;padding:0;border:0}' +
      '</style></head><body><img id="nleTemplateFrame" alt=""></body></html>',
    'utf8',
  );
}

function validateRequest(request) {
  if (request === null || typeof request !== 'object' || Array.isArray(request)) {
    throw fail('TEMPLATE_RASTER_INVALID', 'request must be a JSON object');
  }
  const { width, height, svgs, outputPath } = request;
  if (!Number.isInteger(width) || !Number.isInteger(height) || width <= 0 || height <= 0) {
    throw fail('TEMPLATE_RASTER_INVALID', 'template canvas dimensions must be positive integers');
  }
  if (width > MAX_WIDTH || height > MAX_HEIGHT) {
    throw fail('RESOURCE_LIMIT', `template canvas exceeds ${MAX_WIDTH}x${MAX_HEIGHT}`);
  }
  if (!Array.isArray(svgs) || svgs.length === 0) {
    throw fail('TEMPLATE_RASTER_INVALID', 'svgs must be a non-empty array');
  }
  if (svgs.length > MAX_FRAMES) {
    throw fail('RESOURCE_LIMIT', `template frame count ${svgs.length} exceeds ${MAX_FRAMES}`);
  }
  let total = 0;
  for (let index = 0; index < svgs.length; index += 1) {
    const svg = svgs[index];
    if (typeof svg !== 'string' || !svg.includes('<svg')) {
      throw fail('TEMPLATE_RASTER_INVALID', `template frame ${index} is not an SVG string`);
    }
    const bytes = Buffer.byteLength(svg, 'utf8');
    if (bytes > MAX_SVG_BYTES) {
      throw fail('RESOURCE_LIMIT', `template frame ${index} exceeds ${MAX_SVG_BYTES} bytes`);
    }
    total += bytes;
    if (total > MAX_TOTAL_BYTES) {
      throw fail('RESOURCE_LIMIT', `template SVG frames exceed ${MAX_TOTAL_BYTES} total bytes`);
    }
  }
  if (typeof outputPath !== 'string' || outputPath.length === 0 || !path.isAbsolute(outputPath)) {
    throw fail('TEMPLATE_RASTER_FAILED', 'outputPath must be an absolute staging path');
  }
  return { width, height, svgs, outputPath };
}

async function main(request) {
  const { width, height, svgs, outputPath } = validateRequest(request);
  const frameCount = svgs.length;
  const expectedBytes = width * height * 4;
  const chromePath = findChrome();
  if (!chromePath) {
    throw fail('TEMPLATE_RASTER_UNAVAILABLE', 'no Chromium-based browser found (set NEXT_NLE_CHROME)');
  }

  const blocked = [];
  const blockedSeen = new Set();
  const recordBlocked = (value) => {
    if (blockedSeen.has(value)) return;
    blockedSeen.add(value);
    if (blocked.length < 64) blocked.push(value);
  };

  let profileDir = null;
  let server = null;
  let chrome = null;
  let ws = null;
  let framesFd = null;
  let succeeded = false;

  try {
    const shell = shellHtml(width, height);
    server = http.createServer((req, res) => {
      const url = req.url || '';
      if (req.method === 'GET' && url === '/frame.html') {
        res.writeHead(200, {
          'Content-Type': 'text/html; charset=utf-8',
          'Content-Security-Policy': SHELL_CSP,
          'Cache-Control': 'no-store',
          'Content-Length': String(shell.length),
        });
        res.end(shell);
        return;
      }
      if (req.method === 'GET' && url === '/favicon.ico') {
        res.writeHead(204, { 'Content-Security-Policy': "default-src 'none'" });
        res.end();
        return;
      }
      recordBlocked(`${req.method} ${url}`);
      res.writeHead(404, {
        'Content-Type': 'text/plain; charset=utf-8',
        'Content-Security-Policy': "default-src 'none'",
      });
      res.end('not found');
    });
    await new Promise((resolve, reject) => {
      server.once('error', reject);
      server.listen(0, '127.0.0.1', resolve);
    });
    const port = server.address().port;
    const shellUrl = `http://127.0.0.1:${port}/frame.html`;
    const faviconUrl = `http://127.0.0.1:${port}/favicon.ico`;

    profileDir = mkdtempSync(path.join(tmpdir(), 'next-nle-template-raster-'));
    active.profileDir = profileDir;
    const chromeArgs = [
      '--headless=new',
      '--disable-gpu',
      '--hide-scrollbars',
      '--mute-audio',
      '--no-first-run',
      '--no-default-browser-check',
      '--disable-extensions',
      '--disable-background-networking',
      '--force-color-profile=srgb',
      '--font-render-hinting=none',
      '--force-device-scale-factor=1',
      '--disable-lcd-text',
      '--disable-font-subpixel-positioning',
      '--disable-partial-raster',
      '--disable-skia-runtime-opts',
      '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1',
      '--proxy-server=http://127.0.0.1:9',
      '--remote-debugging-port=0',
      `--user-data-dir=${profileDir}`,
      'about:blank',
    ];
    chrome = spawn(chromePath, chromeArgs, {
      stdio: ['ignore', 'ignore', 'pipe'],
      detached: false,
      env: Object.fromEntries(
        Object.entries(process.env).filter(([key]) => !/KEY|TOKEN|SECRET|PASSWORD|CREDENTIAL|COOKIE/i.test(key)),
      ),
    });
    active.chrome = chrome;
    let chromeStderr = '';
    const devtoolsUrl = await new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error('Chrome DevTools endpoint timeout')), CHROME_START_MS);
      chrome.stderr.on('data', (chunk) => {
        chromeStderr = (chromeStderr + chunk.toString('utf8')).slice(-4096);
        const match = /DevTools listening on (ws:\/\/\S+)/.exec(chromeStderr);
        if (match && match[1]) {
          clearTimeout(timer);
          resolve(match[1]);
        }
      });
      chrome.once('exit', (code) => {
        clearTimeout(timer);
        reject(new Error(`Chrome exited early with code ${code}`));
      });
    });
    ws = new WebSocket(devtoolsUrl);
    await new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error('DevTools socket open timeout')), CHROME_START_MS);
      ws.addEventListener(
        'open',
        () => {
          clearTimeout(timer);
          resolve();
        },
        { once: true },
      );
      ws.addEventListener(
        'error',
        () => {
          clearTimeout(timer);
          reject(new Error('DevTools socket error'));
        },
        { once: true },
      );
    });
    const cdp = new Cdp(ws);
    const targets = await cdp.send('Target.getTargets');
    const pageTarget = (targets.targetInfos ?? []).find((target) => target.type === 'page');
    if (!pageTarget) throw new Error('no page target available');
    const attached = await cdp.send('Target.attachToTarget', { targetId: pageTarget.targetId, flatten: true });
    const session = attached.sessionId;

    cdp.on('Fetch.requestPaused', (params, eventSession) => {
      const boundSession = eventSession ?? session;
      const requestId = params.requestId;
      const url = params.request?.url ?? '';
      const allowed =
        url === shellUrl || url === faviconUrl || url.startsWith('data:image/svg+xml');
      if (allowed) {
        cdp.send('Fetch.continueRequest', { requestId }, boundSession).catch(() => {});
      } else {
        recordBlocked(url);
        cdp.send('Fetch.failRequest', { requestId, errorReason: 'BlockedByClient' }, boundSession).catch(() => {});
      }
    });

    await cdp.send('Page.enable', {}, session);
    await cdp.send('Runtime.enable', {}, session);
    await cdp.send('Network.enable', {}, session);
    await cdp.send('Fetch.enable', { patterns: [{ urlPattern: '*' }] }, session);
    await cdp.send(
      'Emulation.setDeviceMetricsOverride',
      { width, height, deviceScaleFactor: 1, mobile: false },
      session,
    );
    await cdp.send(
      'Emulation.setDefaultBackgroundColorOverride',
      { color: { r: 0, g: 0, b: 0, a: 0 } },
      session,
    );

    const evaluate = async (expression, awaitPromise) => {
      const result = await cdp.send(
        'Runtime.evaluate',
        { expression, awaitPromise: Boolean(awaitPromise), returnByValue: true },
        session,
      );
      if (result.exceptionDetails) {
        const description =
          result.exceptionDetails.exception?.description ?? result.exceptionDetails.text ?? 'evaluate threw';
        throw fail('TEMPLATE_RASTER_FAILED', String(description));
      }
      return result.result?.value;
    };

    await cdp.send('Page.navigate', { url: shellUrl }, session);
    const readyDeadline = Date.now() + 15_000;
    let ready = false;
    while (Date.now() < readyDeadline) {
      if (blocked.length > 0) break;
      const state = await evaluate(
        'Boolean(document.getElementById("nleTemplateFrame") && document.readyState === "complete")',
        false,
      );
      if (state) {
        ready = true;
        break;
      }
      await sleep(50);
    }
    if (!ready || blocked.length > 0) {
      throw fail(
        'TEMPLATE_RASTER_FAILED',
        blocked.length > 0
          ? `blocked requests: ${blocked.join(', ')}`
          : 'template raster shell page did not become ready',
      );
    }

    const captureFrame = async (index) => {
      const dataUrl = `data:image/svg+xml;base64,${Buffer.from(svgs[index], 'utf8').toString('base64')}`;
      const outcome = await evaluate(
        `(async () => {
          const img = document.getElementById('nleTemplateFrame');
          img.src = ${JSON.stringify(dataUrl)};
          try {
            await img.decode();
          } catch (error) {
            return { ok: false, message: 'template SVG frame did not decode: ' + String((error && error.message) || error) };
          }
          if (!(img.naturalWidth > 0) || !(img.naturalHeight > 0)) {
            return { ok: false, message: 'template SVG frame produced no image' };
          }
          await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))));
          return { ok: true };
        })()`,
        true,
      );
      if (blocked.length > 0) {
        throw fail('TEMPLATE_RASTER_FAILED', `blocked requests: ${blocked.join(', ')}`);
      }
      if (!outcome || outcome.ok !== true) {
        throw fail('TEMPLATE_RASTER_INVALID', `frame ${index}: ${outcome?.message ?? 'failed'}`);
      }
      const shot = await cdp.send(
        'Page.captureScreenshot',
        { format: 'png', fromSurface: true, captureBeyondViewport: false },
        session,
      );
      const png = Buffer.from(shot.data, 'base64');
      let decoded;
      try {
        decoded = decodePng(png);
      } catch (error) {
        throw fail('TEMPLATE_RASTER_FAILED', `screenshot PNG decode failed: ${error.message}`);
      }
      if (decoded.width !== width || decoded.height !== height || decoded.rgba.length !== expectedBytes) {
        throw fail(
          'TEMPLATE_RASTER_FAILED',
          `screenshot size ${decoded.width}x${decoded.height} differs from ${width}x${height}`,
        );
      }
      return { rgba: decoded.rgba, hash: sha256(decoded.rgba) };
    };

    // Warm-up capture: the first headless screenshot can capture a pre-paint
    // surface, so render and discard one frame before writing the sequence.
    await captureFrame(0);

    framesFd = openSync(outputPath, 'w');
    const frameHashes = new Array(frameCount);
    for (let index = 0; index < frameCount; index += 1) {
      const frame = await captureFrame(index);
      writeSync(framesFd, frame.rgba);
      frameHashes[index] = frame.hash;
    }
    closeSync(framesFd);
    framesFd = null;
    if (blocked.length > 0) {
      throw fail('TEMPLATE_RASTER_FAILED', `blocked requests: ${blocked.join(', ')}`);
    }
    succeeded = true;
    return { ok: true, frameCount, frameHashes };
  } finally {
    if (framesFd !== null) {
      try {
        closeSync(framesFd);
      } catch {
        /* already closed */
      }
    }
    if (!succeeded) {
      try {
        if (outputPath) rmSync(outputPath, { force: true });
      } catch {
        /* nothing to clean */
      }
    }
    if (ws) {
      try {
        ws.close();
      } catch {
        /* already closed */
      }
    }
    killGroup(chrome);
    active.chrome = null;
    if (chrome) {
      chrome.stderr?.destroy();
    }
    if (server) {
      await new Promise((resolve) => server.close(resolve)).catch(() => {});
    }
    if (profileDir) {
      try {
        rmSync(profileDir, { recursive: true, force: true });
      } catch {
        /* best effort temporary profile cleanup */
      }
      active.profileDir = null;
    }
  }
}

async function readStdin() {
  const chunks = [];
  for await (const chunk of process.stdin) chunks.push(chunk);
  return Buffer.concat(chunks).toString('utf8');
}

const startedAt = Date.now();
let watchdog = null;
const result = await Promise.race([
  (async () => {
    let request;
    try {
      request = JSON.parse(await readStdin());
    } catch {
      return { ok: false, code: 'TEMPLATE_RASTER_INVALID', message: 'stdin is not valid JSON' };
    }
    return main(request).catch((error) => ({
      ok: false,
      code: typeof error?.code === 'string' ? error.code : 'TEMPLATE_RASTER_FAILED',
      message: error?.message ? String(error.message) : String(error),
    }));
  })(),
  new Promise((resolve) => {
    watchdog = setTimeout(() => {
      killGroup(active.chrome);
      if (active.profileDir) {
        try {
          rmSync(active.profileDir, { recursive: true, force: true });
        } catch {
          /* best effort temporary profile cleanup */
        }
      }
      resolve({
        ok: false,
        code: 'TEMPLATE_RASTER_TIMEOUT',
        message: `template rasterizer exceeded ${HELPER_BUDGET_MS}ms budget`,
        elapsedMs: Date.now() - startedAt,
      });
    }, HELPER_BUDGET_MS);
  }),
]);
if (watchdog !== null) clearTimeout(watchdog);
process.stdout.write(`${JSON.stringify(result)}\n`);
process.exit(result.ok === true ? 0 : 1);
