#!/usr/bin/env node
// Adapted from OpenFilm (MIT License, Copyright (c) 2026 OpenFilm contributors); see THIRD_PARTY_NOTICES.md.
// Sprint 2: deterministic sub-frame shutter motion blur and SwiftShader WebGL sandbox.
/**
 * M4 Sprint 2A — offline Web Scene sandbox renderer.
 *
 * Node built-ins only (no npm dependency). Reads one JSON request on stdin and
 * writes exactly one JSON result on stdout; diagnostics go to stderr (bounded).
 *
 * Request shape (see crates/nle-media/src/web_scene.rs for the Rust side):
 * {
 *   htmlBase64: string,            // self-contained scene HTML bytes, base64
 *   width: number, height: number,
 *   fps: { numerator, denominator },
 *   frameCount: number,
 *   durationMicros: string,        // canonical i64 micros
 *   orientation: "16:9"|"9:16"|"1:1",
 *   seed: number,
 *   props: object,
 *   overrides: Array<{target,key,property,value}>,
 *   depthLayer: "above_subject"|"behind_subject",
 *   safeArea: { top, right, bottom, left },
 *   scenePath: string,             // project-relative label, never opened here
 *   timeline: { startMicros: string },
 *   subjects: Array<null|{anchorId,box,confidence,tracking?}>  // per frame, approved truth only
 *   samples: number[],             // sorted unique frame indices for shuffled admission
 *   outputPath: string,            // absolute staging path for frames.rgba
 *   graphics?: "dom"|"canvas2d"|"webgl",       // default "dom"
 *   motionBlur?: null|{ enabled, samples, shutterAngle },  // default null
 *   vendorThreePath?: string|null, // only when graphics === "webgl"
 *   budgetMs?: number              // clamped to [10000, 175000], default 110000
 * }
 *
 * Success stdout:
 * { ok:true, frameCount, frameHashes:[hex...],
 *   samples:[{timeMicros,frameIndex,sha256A,sha256B,equal}],
 *   orderA:[...], orderB:[...], sampledTimesMicros:[canonical micros strings],
 *   forbiddenApis, blockedRequests, consoleErrors, fontErrors, textOverflows,
 *   width, height }
 *   `frameHashes[].` / `sha256A` / `sha256B` are raw 64-char lowercase hex digests of
 *   straight RGBA frame bytes; the Rust side prefixes them with `sha256:`.
 *
 * Failure stdout: { ok:false, code, message, detail }
 */
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdtempSync, openSync, closeSync, readFileSync, rmSync, writeSync } from 'node:fs';
import http from 'node:http';
import { tmpdir } from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';

const CSP =
  "default-src 'none'; script-src 'unsafe-inline' 'self'; style-src 'unsafe-inline'; " +
  "img-src data: blob:; font-src data:; connect-src 'none'; media-src 'none'; " +
  "frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'";

const DEFAULT_BUDGET_MS = 110_000;
const MIN_BUDGET_MS = 10_000;
const MAX_BUDGET_MS = 175_000;
const VENDOR_THREE_PATH = '/__nle/vendor/three.js';
const CHROME_START_MS = 20_000;
const STEP_TIMEOUT_MS = 30_000;
const activeChildren = { chrome: null, profileDir: null };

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

function microsOfFrame(index, fps) {
  const n = BigInt(fps.numerator);
  const d = BigInt(fps.denominator);
  return (BigInt(index) * 1_000_000n * d + n - 1n) / n;
}

function clampBigInt(value, lo, hi) {
  return value < lo ? lo : value > hi ? hi : value;
}

function resolveBudgetMs(value) {
  if (typeof value !== 'number' || !Number.isFinite(value)) return DEFAULT_BUDGET_MS;
  return Math.min(MAX_BUDGET_MS, Math.max(MIN_BUDGET_MS, value));
}

// 256-entry sRGB-to-linear LUT plus the exact inverse for deterministic blur.
const SRGB_TO_LINEAR = new Float64Array(256);
for (let i = 0; i < 256; i += 1) {
  const c = i / 255;
  SRGB_TO_LINEAR[i] = c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
}

function linearToSrgbByte(value) {
  const c = value < 0 ? 0 : value > 1 ? 1 : value;
  const encoded = c <= 0.0031308 ? 12.92 * c : 1.055 * Math.pow(c, 1 / 2.4) - 0.055;
  const byte = Math.round(encoded * 255);
  return byte < 0 ? 0 : byte > 255 ? 255 : byte;
}

function accumulateBlurFrames(frames) {
  const count = frames.length;
  const bytes = frames[0].rgba.length;
  const pixels = bytes / 4;
  const sums = new Float64Array(pixels * 4);
  for (const frame of frames) {
    const rgba = frame.rgba;
    for (let p = 0, o = 0; p < pixels; p += 1, o += 4) {
      const alpha = rgba[o + 3] / 255;
      sums[o] += SRGB_TO_LINEAR[rgba[o]] * alpha;
      sums[o + 1] += SRGB_TO_LINEAR[rgba[o + 1]] * alpha;
      sums[o + 2] += SRGB_TO_LINEAR[rgba[o + 2]] * alpha;
      sums[o + 3] += alpha;
    }
  }
  const out = Buffer.alloc(bytes);
  for (let p = 0, o = 0; p < pixels; p += 1, o += 4) {
    const alphaSum = sums[o + 3];
    if (alphaSum > 0) {
      out[o] = linearToSrgbByte(sums[o] / alphaSum);
      out[o + 1] = linearToSrgbByte(sums[o + 1] / alphaSum);
      out[o + 2] = linearToSrgbByte(sums[o + 2] / alphaSum);
    }
    const alpha = alphaSum / count;
    out[o + 3] = Math.round(Math.min(1, Math.max(0, alpha)) * 255);
  }
  return out;
}

// ---------------------------------------------------------------------------
// Chrome discovery and CDP plumbing.
// ---------------------------------------------------------------------------
function findChrome() {
  const candidates = [
    process.env.NEXT_NLE_CHROME,
    '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
    '/Applications/Chromium.app/Contents/MacOS/Chromium',
    '/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge',
    '/Applications/Google Chrome Canary.app/Contents/MacOS/Google Chrome Canary',
    '/usr/bin/google-chrome',
    '/usr/bin/chromium',
    '/usr/bin/chromium-browser',
  ].filter((value) => typeof value === 'string' && value.length > 0);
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

// ---------------------------------------------------------------------------
// Injected page harness. `DATA` is the parsed request (minus html bytes).
// ---------------------------------------------------------------------------
function buildHarness(data) {
  return `(() => {
  'use strict';
  const DATA = ${JSON.stringify(data)};
  const g = globalThis;
  const forbidden = [];
  Object.defineProperty(g, '__nleForbiddenSnapshot', { value: function () { return forbidden.slice(); }, writable: false, configurable: false });

  function ban(name) {
    forbidden.push(name);
    throw new Error('NLE_FORBIDDEN_API:' + name);
  }
  function define(obj, prop, descriptor) {
    try {
      Object.defineProperty(obj, prop, descriptor);
    } catch {
      /* a non-configurable global cannot be replaced; forbidden list stays empty */
    }
  }
  const realRaf = typeof g.requestAnimationFrame === 'function' ? g.requestAnimationFrame.bind(g) : null;
  Object.defineProperty(g, '__nleSettlePaint', {
    value: function () {
      if (!realRaf) return Promise.resolve(true);
      return new Promise(function (resolve) {
        realRaf(function () { realRaf(function () { resolve(true); }); });
      });
    },
    writable: false,
    configurable: false,
  });
  const RealDate = Date;
  function BannedDate() {
    return ban('new Date');
  }
  BannedDate.now = function () {
    return ban('Date.now');
  };
  BannedDate.parse = RealDate.parse;
  BannedDate.UTC = RealDate.UTC;
  BannedDate.prototype = RealDate.prototype;
  define(g, 'Date', { value: BannedDate, writable: false, configurable: false });
  for (const [owner, prop, name] of [
    [Math, 'random', 'Math.random'],
    [performance, 'now', 'performance.now'],
    [g, 'requestAnimationFrame', 'requestAnimationFrame'],
    [g, 'setTimeout', 'setTimeout'],
    [g, 'setInterval', 'setInterval'],
    [g, 'setImmediate', 'setImmediate'],
    [g, 'queueMicrotask', 'queueMicrotask'],
    [g, 'fetch', 'fetch'],
    [g, 'XMLHttpRequest', 'XMLHttpRequest'],
    [g, 'WebSocket', 'WebSocket'],
    [g, 'EventSource', 'EventSource'],
    [g, 'Worker', 'Worker'],
    [g, 'SharedWorker', 'SharedWorker'],
    [g, 'open', 'window.open'],
  ]) {
    const banned = function () {
      return ban(name);
    };
    define(owner, prop, { value: banned, writable: false, configurable: false });
  }
  if (typeof crypto !== 'undefined') {
    for (const [prop, name] of [
      ['getRandomValues', 'crypto.getRandomValues'],
      ['randomUUID', 'crypto.randomUUID'],
    ]) {
      define(crypto, prop, {
        value: function () {
          return ban(name);
        },
        writable: false,
        configurable: false,
      });
    }
  }
  if (typeof navigator !== 'undefined') {
    define(navigator, 'sendBeacon', {
      value: function () {
        return ban('navigator.sendBeacon');
      },
      writable: false,
      configurable: false,
    });
  }
  for (const name of ['localStorage', 'sessionStorage']) {
    let applied = false;
    try {
      Object.defineProperty(g, name, {
        configurable: false,
        get() {
          return ban(name);
        },
      });
      applied = true;
    } catch {
      /* fall through to prototype */
    }
    if (!applied && typeof Window !== 'undefined' && Window.prototype) {
      try {
        Object.defineProperty(Window.prototype, name, {
          configurable: false,
          get() {
            return ban(name);
          },
        });
      } catch {
        /* ignore */
      }
    }
  }

  function deepFreeze(value, seen) {
    if (value === null || typeof value !== 'object') return value;
    if (seen.has(value)) return value;
    seen.add(value);
    for (const key of Object.keys(value)) deepFreeze(value[key], seen);
    return Object.freeze(value);
  }
  function freshClone(value) {
    return deepFreeze(JSON.parse(JSON.stringify(value)), new Set());
  }

  // Deterministic vendored Three.js clock/randomness.  Scene code still faces
  // the banned Math.random/Date.now/performance.now globals above.
  let vendorRandomState = 0;
  let vendorNowMs = 0;
  function vendorSeed(frameIndex, sampleIndex) {
    let h = ((Number(DATA.seed) || 0) >>> 0) ^ 0x9e3779b9;
    h = Math.imul(h ^ ((frameIndex + 1) | 0), 0x85ebca6b) >>> 0;
    h = Math.imul(h ^ ((sampleIndex + 1) | 0), 0xc2b2ae35) >>> 0;
    h ^= h >>> 16;
    return h >>> 0;
  }
  function resetVendorRandom(frameIndex, sampleIndex) {
    vendorRandomState = vendorSeed(frameIndex, sampleIndex);
  }
  function vendorRandomNext() {
    vendorRandomState = (vendorRandomState + 0x6d2b79f5) | 0;
    let t = vendorRandomState;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  }
  Object.defineProperty(g, '__nleVendorRandom', {
    value: function () {
      return vendorRandomNext();
    },
    writable: false,
    configurable: false,
  });
  Object.defineProperty(g, '__nleVendorNow', {
    value: function () {
      return vendorNowMs;
    },
    writable: false,
    configurable: false,
  });

  function makePrng(seed) {
    let state = Math.trunc(Number(seed) || 0) >>> 0;
    return function () {
      state = (state + 0x6d2b79f5) | 0;
      let t = state;
      t = Math.imul(t ^ (t >>> 15), t | 1);
      t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
      return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
  }
  function motionClamp(v, lo, hi) {
    return v < lo ? lo : v > hi ? hi : v;
  }
  function motionLerp(a, b, t) {
    return a + (b - a) * t;
  }
  function motionRemap(v, inMin, inMax, outMin, outMax, clamped) {
    if (inMax === inMin) return outMin;
    let t = (v - inMin) / (inMax - inMin);
    if (clamped !== false) t = t < 0 ? 0 : t > 1 ? 1 : t;
    return outMin + (outMax - outMin) * t;
  }
  function motionStagger(t, index, step) {
    return t - index * step;
  }
  function motionSpring(t, opts) {
    const o = opts || {};
    const stiffness = o.stiffness === undefined ? 180 : o.stiffness;
    const damping = o.damping === undefined ? 18 : o.damping;
    const mass = o.mass === undefined ? 1 : o.mass;
    const from = o.from === undefined ? 0 : o.from;
    const to = o.to === undefined ? 1 : o.to;
    const velocity = o.velocity === undefined ? 0 : o.velocity;
    if (!(t > 0)) return from;
    const w0 = Math.sqrt(stiffness / mass);
    const zeta = damping / (2 * Math.sqrt(stiffness * mass));
    const x0 = from - to;
    const v0 = velocity;
    let x;
    if (Math.abs(zeta - 1) < 1e-9) {
      x = (x0 + (v0 + w0 * x0) * t) * Math.exp(-w0 * t);
    } else if (zeta < 1) {
      const wd = w0 * Math.sqrt(1 - zeta * zeta);
      x = Math.exp(-zeta * w0 * t) *
        (x0 * Math.cos(wd * t) + ((v0 + zeta * w0 * x0) / wd) * Math.sin(wd * t));
    } else {
      const sq = Math.sqrt(zeta * zeta - 1);
      const r1 = -w0 * (zeta - sq);
      const r2 = -w0 * (zeta + sq);
      const c1 = (v0 - r2 * x0) / (r1 - r2);
      const c2 = (r1 * x0 - v0) / (r1 - r2);
      x = c1 * Math.exp(r1 * t) + c2 * Math.exp(r2 * t);
    }
    return to + x;
  }
  const NLE_EASE = Object.freeze({
    linear: function (t) {
      return t;
    },
    inOutCubic: function (t) {
      return t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2;
    },
    outCubic: function (t) {
      return 1 - Math.pow(1 - t, 3);
    },
    outExpo: function (t) {
      return t <= 0 ? 0 : t >= 1 ? 1 : 1 - Math.pow(2, -10 * t);
    },
    inOutExpo: function (t) {
      if (t <= 0) return 0;
      if (t >= 1) return 1;
      return t < 0.5 ? Math.pow(2, 20 * t - 10) / 2 : (2 - Math.pow(2, -20 * t + 10)) / 2;
    },
    outBack: function (t) {
      const c1 = 1.70158;
      const c3 = c1 + 1;
      return 1 + c3 * Math.pow(t - 1, 3) + c1 * Math.pow(t - 1, 2);
    },
    anticipate: function (t) {
      const c1 = 1.70158;
      const c3 = c1 + 1;
      return c3 * t * t * t - c1 * t * t;
    },
  });
  Object.defineProperty(g, 'NLEMotion', {
    value: Object.freeze({
      prng: makePrng,
      spring: motionSpring,
      ease: NLE_EASE,
      clamp: motionClamp,
      lerp: motionLerp,
      remap: motionRemap,
      stagger: motionStagger,
    }),
    writable: false,
    configurable: false,
  });

  // WebGL / Canvas fail-closed determinism: lock getContext non-writable across
  // all modes, block OffscreenCanvas, reject WebGL contexts unless graphics === 'webgl',
  // and force preserved drawing buffer + SwiftShader verification in WebGL mode.
  const glContexts = [];
  let glRendererFailure = null;
  const GL_RENDERER_RE = /swiftshader|llvmpipe|software/i;
  if (typeof g.OffscreenCanvas !== 'undefined') {
    define(g, 'OffscreenCanvas', {
      value: function () {
        return ban('OffscreenCanvas');
      },
      writable: false,
      configurable: false,
    });
  }
  if (typeof HTMLCanvasElement !== 'undefined' && HTMLCanvasElement.prototype) {
    const realGetContext = HTMLCanvasElement.prototype.getContext;
    const guardedGetContext = function (type, attrs) {
      const isGl = type === 'webgl' || type === 'webgl2' || type === 'experimental-webgl';
      if (isGl && DATA.graphics !== 'webgl') {
        glRendererFailure = 'WebGL context requires graphics="webgl" (current: ' + DATA.graphics + ')';
        throw new Error('NLE_UNSUPPORTED_GL_RENDERER:' + DATA.graphics);
      }
      if (isGl) {
        const options = Object.assign({}, attrs || {}, { preserveDrawingBuffer: true });
        if (DATA.depthLayer === 'behind_subject') options.alpha = true;
        const gl = realGetContext.call(this, type, options);
        if (gl) {
          let renderer = '';
          try {
            renderer = String(gl.getParameter(gl.RENDERER));
          } catch {
            renderer = '';
          }
          if (!GL_RENDERER_RE.test(renderer)) {
            let unmasked = '';
            try {
              const info = typeof gl.getExtension === 'function' ? gl.getExtension('WEBGL_debug_renderer_info') : null;
              if (info && info.UNMASKED_RENDERER_WEBGL) {
                unmasked = String(gl.getParameter(info.UNMASKED_RENDERER_WEBGL));
              }
            } catch {
              unmasked = '';
            }
            if (!GL_RENDERER_RE.test(unmasked)) {
              glRendererFailure = 'unsupported GL renderer: ' + (renderer || unmasked || 'unknown');
              throw new Error('NLE_UNSUPPORTED_GL_RENDERER:' + (renderer || unmasked || 'unknown'));
            }
          }
          if (glContexts.indexOf(gl) === -1) glContexts.push(gl);
        }
        return gl;
      }
      return realGetContext.call(this, type, attrs);
    };
    define(HTMLCanvasElement.prototype, 'getContext', {
      value: guardedGetContext,
      writable: false,
      configurable: false,
    });
  }
  function glFailure() {
    if (!glRendererFailure) return null;
    return failure('WEB_SCENE_UNSUPPORTED_CONTENT', glRendererFailure);
  }
  function finishGlContexts() {
    if (DATA.graphics !== 'webgl') return;
    for (const gl of glContexts) {
      try {
        gl.finish();
      } catch {
        /* a lost context cannot finish */
      }
    }
  }

  function frameMicros(index) {
    const n = BigInt(DATA.fps.numerator);
    const d = BigInt(DATA.fps.denominator);
    return (BigInt(index) * 1000000n * d + n - 1n) / n;
  }

  function makeCtx(index, microsValue) {
    const micros = microsValue === undefined ? frameMicros(index) : microsValue;
    const sa = DATA.safeArea;
    const subject = DATA.subjects && DATA.subjects[index] ? freshClone(DATA.subjects[index]) : null;
    return freshClone({
      width: DATA.width,
      height: DATA.height,
      fps: { numerator: DATA.fps.numerator, denominator: DATA.fps.denominator },
      orientation: DATA.orientation,
      frameInClip: index,
      timeMicros: micros.toString(),
      timeSeconds: Number(micros) / 1e6,
      durationMicros: DATA.durationMicros,
      safeArea: { top: sa.top, right: sa.right, bottom: sa.bottom, left: sa.left },
      safeRect: {
        x: sa.left * DATA.width,
        y: sa.top * DATA.height,
        width: (1 - sa.left - sa.right) * DATA.width,
        height: (1 - sa.top - sa.bottom) * DATA.height,
      },
      seed: DATA.seed,
      props: DATA.props,
      overrides: DATA.overrides,
      depthLayer: DATA.depthLayer,
      subject,
    });
  }

  function failure(code, message, detail) {
    return { ok: false, code, message, detail: detail === undefined ? null : detail };
  }

  function cssEscape(value) {
    if (typeof CSS !== 'undefined' && typeof CSS.escape === 'function') return CSS.escape(value);
    return String(value).replace(/["\\\\]/g, '\\\\$&');
  }

  const SCENE_PROPERTIES = new Set([
    'text', 'x', 'y', 'width', 'height', 'fontSize', 'color', 'opacity', 'rotation', 'scale', 'visible',
  ]);

  function applyOverrides() {
    for (const item of DATA.overrides) {
      if (item.target === 'template') continue;
      if (item.target !== 'scene') {
        return failure('WEB_SCENE_OVERRIDE_INVALID', 'unknown override target', item.target);
      }
      if (!SCENE_PROPERTIES.has(item.property)) {
        return failure('WEB_SCENE_OVERRIDE_INVALID', 'unsupported scene override property', item.property);
      }
      const nodes = document.querySelectorAll('[data-nle-id="' + cssEscape(item.key) + '"]');
      if (nodes.length !== 1) {
        return failure(
          'WEB_SCENE_OVERRIDE_INVALID',
          'scene override key must match exactly one [data-nle-id] element',
          item.key + ' matched ' + nodes.length,
        );
      }
      const el = nodes[0];
      const value = item.value;
      const typeError = (expected) =>
        failure('WEB_SCENE_OVERRIDE_INVALID', 'override value type ' + expected + ' required', item.key + '.' + item.property);
      switch (item.property) {
        case 'text': {
          if (typeof value !== 'string' || value.length > 2000) return typeError('string');
          el.textContent = value;
          break;
        }
        case 'color': {
          if (typeof value !== 'string' || value.length === 0 || value.length > 64 || !/^[A-Za-z0-9#(),.% \\-]+$/.test(value)) {
            return typeError('safe color string');
          }
          el.style.color = value;
          break;
        }
        case 'visible': {
          if (typeof value !== 'boolean') return typeError('boolean');
          el.style.display = value ? '' : 'none';
          break;
        }
        case 'opacity': {
          if (typeof value !== 'number' || !Number.isFinite(value) || value < 0 || value > 1) return typeError('number in [0,1]');
          el.style.opacity = String(value);
          break;
        }
        case 'scale': {
          if (typeof value !== 'number' || !Number.isFinite(value) || value < 0.01 || value > 10) return typeError('number in [0.01,10]');
          el.style.setProperty('scale', String(value));
          break;
        }
        case 'rotation': {
          if (typeof value !== 'number' || !Number.isFinite(value)) return typeError('finite number');
          el.style.setProperty('rotate', String(value) + 'deg');
          break;
        }
        case 'x':
        case 'y':
        case 'width':
        case 'height':
        case 'fontSize': {
          if (typeof value !== 'number' || !Number.isFinite(value) || value < 0) return typeError('nonnegative number');
          const prop = { x: 'left', y: 'top', width: 'width', height: 'height', fontSize: 'fontSize' }[item.property];
          el.style[prop] = String(value) + 'px';
          break;
        }
        default:
          return failure('WEB_SCENE_OVERRIDE_INVALID', 'unsupported scene override property', item.property);
      }
    }
    return null;
  }

  function isHidden(el) {
    let node = el;
    while (node && node.nodeType === 1) {
      const cs = getComputedStyle(node);
      if (cs.display === 'none' || cs.visibility === 'hidden' || cs.visibility === 'collapse') return true;
      node = node.parentElement;
    }
    return false;
  }

  function clipBounds(el) {
    // Nearest ancestor (or self) that clips: per-axis nearest overflow hidden/clip box.
    let x = null;
    let y = null;
    let node = el;
    while (node && node.nodeType === 1) {
      const cs = getComputedStyle(node);
      const r = node.getBoundingClientRect();
      if (x === null && (cs.overflowX === 'hidden' || cs.overflowX === 'clip')) {
        x = { min: r.left, max: r.right };
      }
      if (y === null && (cs.overflowY === 'hidden' || cs.overflowY === 'clip')) {
        y = { min: r.top, max: r.bottom };
      }
      if (x !== null && y !== null) break;
      node = node.parentElement;
    }
    return { x, y };
  }

  function describe(el) {
    const tag = el.tagName ? el.tagName.toLowerCase() : 'node';
    const id = el.getAttribute && el.getAttribute('data-nle-id');
    return id ? '<' + tag + ' data-nle-id="' + id + '">' : '<' + tag + '>';
  }

  function detectOverflows(label) {
    const found = [];
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const escaped = (value) => value.replace(/\\s+/g, ' ').trim().slice(0, 32);
    if (document.body) {
      const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
      const range = document.createRange();
      let node = walker.nextNode();
      while (node) {
        const text = node.nodeValue || '';
        if (text.trim().length > 0 && node.parentElement && !isHidden(node.parentElement)) {
          range.selectNodeContents(node);
          const rects = range.getClientRects();
          let violated = null;
          for (const rect of rects) {
            if (rect.width <= 0 || rect.height <= 0) continue;
            if (rect.left < -1 || rect.top < -1 || rect.right > vw + 1 || rect.bottom > vh + 1) {
              violated = 'text outside viewport';
              break;
            }
            const clip = clipBounds(node.parentElement);
            if (clip.x && (rect.left < clip.x.min - 1 || rect.right > clip.x.max + 1)) {
              violated = 'text crosses horizontal clip box';
              break;
            }
            if (clip.y && (rect.top < clip.y.min - 1 || rect.bottom > clip.y.max + 1)) {
              violated = 'text crosses vertical clip box';
              break;
            }
          }
          if (violated) {
            found.push(label + ': ' + violated + ' ' + describe(node.parentElement) + ' "' + escaped(text) + '"');
          }
          range.detach();
        }
        node = walker.nextNode();
      }
      for (const el of document.body.querySelectorAll('*')) {
        if (isHidden(el)) continue;
        const text = el.textContent || '';
        if (text.trim().length === 0) continue;
        if (el.scrollWidth > el.clientWidth + 1 || el.scrollHeight > el.clientHeight + 1) {
          found.push(
            label + ': element ' + describe(el) + ' scroll overflow ' +
              el.scrollWidth + 'x' + el.scrollHeight + ' > ' + el.clientWidth + 'x' + el.clientHeight,
          );
        }
      }
    }
    return found.slice(0, 16);
  }

  function checkContent() {
    const selector =
      DATA.graphics === 'dom' ? 'canvas,video,audio,iframe,object,embed' : 'video,audio,iframe,object,embed';
    const bad = document.querySelectorAll(selector);
    if (bad.length > 0) {
      const names = [];
      for (const el of bad) names.push(el.tagName.toLowerCase());
      return failure('WEB_SCENE_UNSUPPORTED_CONTENT', 'forbidden embedded content elements', names.join(','));
    }
    const generated = [];
    for (const el of document.querySelectorAll('*')) {
      for (const pseudo of ['::before', '::after']) {
        const content = getComputedStyle(el, pseudo).content;
        if (!content) continue;
        if (content === 'none' || content === 'normal' || content === '""' || content === "''") continue;
        generated.push(el.tagName.toLowerCase() + pseudo);
        if (generated.length >= 8) break;
      }
      if (generated.length >= 8) break;
    }
    if (generated.length > 0) {
      return failure('WEB_SCENE_UNSUPPORTED_CONTENT', 'pseudo-element generated text is not allowed', generated.join(','));
    }
    return null;
  }

  async function checkResources() {
    const errors = [];
    const fontErrors = [];
    if (document.fonts) {
      if (document.fonts.status !== 'loaded') {
        fontErrors.push('document.fonts.status=' + document.fonts.status);
      }
      document.fonts.forEach((face) => {
        if (face.status === 'error') fontErrors.push('font ' + face.family + ' failed to load');
      });
    }
    const images = document.images ? Array.from(document.images) : [];
    for (const img of images) {
      if (!img.complete || img.naturalWidth === 0) {
        try {
          await img.decode();
        } catch {
          /* reported below */
        }
      }
      if (!img.complete || img.naturalWidth === 0) {
        const src = img.currentSrc || img.getAttribute('src') || '';
        errors.push('image failed to decode: ' + String(src).slice(0, 160));
      }
    }
    return { errors, fontErrors };
  }

  function forbiddenSince(before) {
    if (forbidden.length <= before) return null;
    const names = forbidden.slice(before);
    return failure('WEB_SCENE_NONDETERMINISTIC', 'forbidden non-deterministic API called', names.join(','));
  }

  const nleBootstrap = async function () {
    const before = forbidden.length;
    resetVendorRandom(0, 0);
    vendorNowMs = 0;
    try {
      const scene = window.nleScene;
      if (!scene || typeof scene.frame !== 'function') {
        return failure('WEB_SCENE_INVALID', 'window.nleScene.frame is not a function');
      }
      if (scene.ready !== undefined && scene.ready !== null) {
        if (typeof scene.ready === 'function') await scene.ready();
        else if (typeof scene.ready.then === 'function') await scene.ready;
      }
      const f0 = forbiddenSince(before);
      if (f0) return f0;
      const glErr = glFailure();
      if (glErr) return glErr;
      if (document.fonts && document.fonts.ready) await document.fonts.ready;
      const content = checkContent();
      if (content) return content;
      const resources = await checkResources();
      if (resources.errors.length > 0) {
        return failure('WEB_SCENE_RESOURCE_MISSING', resources.errors[0], {
          resources: resources.errors,
          fontErrors: resources.fontErrors,
        });
      }
      if (resources.fontErrors.length > 0) {
        return failure('WEB_SCENE_RESOURCE_MISSING', resources.fontErrors[0], { fontErrors: resources.fontErrors });
      }
      const overrideError = applyOverrides();
      if (overrideError) return overrideError;
      const overflows = detectOverflows('bootstrap');
      if (overflows.length > 0) {
        return failure('WEB_SCENE_TEXT_OVERFLOW', overflows[0], overflows);
      }
      const f1 = forbiddenSince(before);
      if (f1) return f1;
      return { ok: true, fontErrors: resources.fontErrors };
    } catch (error) {
      const glErr = glFailure();
      if (glErr) return glErr;
      const f = forbiddenSince(before);
      if (f) return f;
      return failure('WEB_SCENE_FAILED', 'bootstrap failed: ' + (error && error.message ? error.message : String(error)));
    }
  };

  const nleFrame = async function (index, subMicrosStr, sample, samples) {
    const before = forbidden.length;
    const sampleIndex = Number.isInteger(sample) && sample >= 0 ? sample : 0;
    const sampleCount = Number.isInteger(samples) && samples > 0 ? samples : 1;
    try {
      const micros =
        typeof subMicrosStr === 'string' && subMicrosStr.length > 0 ? BigInt(subMicrosStr) : frameMicros(index);
      const timeSeconds = Number(micros) / 1e6;
      resetVendorRandom(index, sampleIndex);
      vendorNowMs = timeSeconds * 1000;
      const ctx = makeCtx(index, micros);
      const result = window.nleScene.frame(timeSeconds, ctx);
      if (result && typeof result.then === 'function') await result;
      const f0 = forbiddenSince(before);
      if (f0) return f0;
      const glErr = glFailure();
      if (glErr) return glErr;
      const content = checkContent();
      if (content) return content;
      if (document.getAnimations) {
        for (const animation of document.getAnimations()) {
          try {
            animation.pause();
            animation.currentTime = timeSeconds * 1000;
          } catch {
            /* an animation without an effect cannot be sampled */
          }
        }
      }
      const overrideError = applyOverrides();
      if (overrideError) return overrideError;
      await Promise.resolve();
      const f1 = forbiddenSince(before);
      if (f1) return f1;
      if (sampleIndex === 0) {
        const overflows = detectOverflows('frame ' + index);
        if (overflows.length > 0) {
          return failure('WEB_SCENE_TEXT_OVERFLOW', overflows[0], overflows);
        }
        const resources = await checkResources();
        if (resources.errors.length > 0) {
          return failure('WEB_SCENE_RESOURCE_MISSING', resources.errors[0], {
            resources: resources.errors,
            fontErrors: resources.fontErrors,
          });
        }
        if (resources.fontErrors.length > 0) {
          return failure('WEB_SCENE_RESOURCE_MISSING', resources.fontErrors[0], { fontErrors: resources.fontErrors });
        }
      }
      const f2 = forbiddenSince(before);
      if (f2) return f2;
      finishGlContexts();
      await window.__nleSettlePaint();
      return { ok: true };
    } catch (error) {
      const glErr = glFailure();
      if (glErr) return glErr;
      const f = forbiddenSince(before);
      if (f) return f;
      return failure(
        'WEB_SCENE_FAILED',
        'frame threw: ' + (error && error.message ? error.message : String(error)),
      );
    }
  };
  Object.defineProperty(g, '__nleBootstrap', { value: nleBootstrap, writable: false, configurable: false });
  Object.defineProperty(g, '__nleFrame', { value: nleFrame, writable: false, configurable: false });
})();`;
}

// ---------------------------------------------------------------------------
// Main driver.
// ---------------------------------------------------------------------------
async function main(request) {
  const graphicsInput = request.graphics;
  let graphics = 'dom';
  if (graphicsInput !== undefined && graphicsInput !== null) {
    if (graphicsInput !== 'dom' && graphicsInput !== 'canvas2d' && graphicsInput !== 'webgl') {
      throw Object.assign(new Error('invalid graphics mode'), { code: 'WEB_SCENE_INVALID' });
    }
    graphics = graphicsInput;
  }
  let motionBlur = null;
  if (request.motionBlur !== undefined && request.motionBlur !== null) {
    const raw = request.motionBlur;
    const invalidBlur = (why) =>
      Object.assign(new Error('invalid motionBlur: ' + why), { code: 'WEB_SCENE_INVALID' });
    if (typeof raw !== 'object' || Array.isArray(raw)) throw invalidBlur('object required');
    if (typeof raw.enabled !== 'boolean') throw invalidBlur('enabled must be boolean');
    if (!Number.isInteger(raw.samples) || raw.samples < 2 || raw.samples > 16) {
      throw invalidBlur('samples must be an integer in [2,16]');
    }
    if (typeof raw.shutterAngle !== 'number' || !Number.isFinite(raw.shutterAngle) || raw.shutterAngle < 0 || raw.shutterAngle > 360) {
      throw invalidBlur('shutterAngle must be a number in [0,360]');
    }
    motionBlur = raw.enabled
      ? { enabled: true, samples: raw.samples, shutterAngle: raw.shutterAngle }
      : null;
  }
  let vendorThreeBytes = null;
  if (graphics === 'webgl' && typeof request.vendorThreePath === 'string' && request.vendorThreePath.length > 0) {
    try {
      vendorThreeBytes = readFileSync(request.vendorThreePath);
    } catch (error) {
      throw Object.assign(
        new Error('vendor three bundle unreadable: ' + (error && error.message ? error.message : String(error))),
        { code: 'WEB_SCENE_INVALID' },
      );
    }
  }
  const data = {
    width: request.width,
    height: request.height,
    fps: request.fps,
    frameCount: request.frameCount,
    durationMicros: request.durationMicros,
    orientation: request.orientation,
    seed: request.seed,
    props: request.props,
    overrides: request.overrides ?? [],
    depthLayer: request.depthLayer,
    safeArea: request.safeArea,
    scenePath: request.scenePath,
    timeline: request.timeline,
    graphics,
    motionBlur,
    subjects: request.subjects ?? [],
  };
  const html = Buffer.from(request.htmlBase64, 'base64');
  const outputPath = request.outputPath;
  const width = data.width;
  const height = data.height;
  const frameCount = data.frameCount;
  const expectedBytes = width * height * 4;
  if (!Number.isInteger(width) || !Number.isInteger(height) || width <= 0 || height <= 0) {
    throw Object.assign(new Error('invalid canvas dimensions'), { code: 'WEB_SCENE_INVALID' });
  }
  if (!Number.isInteger(frameCount) || frameCount < 1 || frameCount > 600) {
    throw Object.assign(new Error('invalid frame count'), { code: 'WEB_SCENE_INVALID' });
  }
  const samplesRequested = Array.isArray(request.samples) ? request.samples.slice() : [];
  if (
    samplesRequested.length === 0 ||
    samplesRequested.length > 6 ||
    samplesRequested.some((value) => !Number.isInteger(value) || value < 0 || value >= frameCount)
  ) {
    throw Object.assign(new Error('invalid admission samples'), { code: 'WEB_SCENE_INVALID' });
  }
  const sampledIndices = [...new Set(samplesRequested)].sort((a, b) => a - b);
  if (sampledIndices.length !== samplesRequested.length) {
    throw Object.assign(new Error('duplicate admission samples'), { code: 'WEB_SCENE_INVALID' });
  }

  const chromePath = findChrome();
  if (!chromePath) {
    throw Object.assign(new Error('no Chromium-based browser found (set NEXT_NLE_CHROME)'), {
      code: 'WEB_SCENE_UNAVAILABLE',
    });
  }

  const state = {
    blockedRequests: [],
    consoleErrors: [],
    pathViolations: [],
    mainDocumentFailed: null,
  };
  const seenRequests = new Map();
  const blockedSeen = new Set();
  const consoleSeen = new Set();
  const recordBlocked = (value) => {
    if (blockedSeen.has(value)) return;
    blockedSeen.add(value);
    if (state.blockedRequests.length < 64) state.blockedRequests.push(value);
  };
  const recordConsoleError = (value) => {
    const text = String(value).slice(0, 500);
    if (consoleSeen.has(text)) return;
    consoleSeen.add(text);
    if (state.consoleErrors.length < 64) state.consoleErrors.push(text);
  };

  let profileDir = null;
  let server = null;
  let chrome = null;
  let ws = null;
  let framesFd = null;
  let succeeded = false;

  try {
    // Local single-document server.
    server = http.createServer((req, res) => {
      const url = req.url || '';
      if (req.method === 'GET' && url === '/scene.html') {
        res.writeHead(200, {
          'Content-Type': 'text/html; charset=utf-8',
          'Content-Security-Policy': CSP,
          'Cache-Control': 'no-store',
          'Content-Length': String(html.length),
        });
        res.end(html);
        return;
      }
      if (req.method === 'GET' && vendorThreeBytes !== null && url === VENDOR_THREE_PATH) {
        res.writeHead(200, {
          'Content-Type': 'application/javascript; charset=utf-8',
          'Cache-Control': 'no-store',
          'Content-Length': String(vendorThreeBytes.length),
        });
        res.end(vendorThreeBytes);
        return;
      }
      if (state.pathViolations.length < 64) state.pathViolations.push(`${req.method} ${url}`);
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
    const allowedUrl = `http://127.0.0.1:${port}/scene.html`;
    const allowedVendorUrl =
      graphics === 'webgl' ? `http://127.0.0.1:${port}${VENDOR_THREE_PATH}` : null;

    // Chrome in its own process group with a private profile and a clean env.
    profileDir = mkdtempSync(path.join(tmpdir(), 'next-nle-webscene-'));
    activeChildren.profileDir = profileDir;
    const graphicsFlags =
      graphics === 'webgl'
        ? [
            '--use-gl=angle',
            '--use-angle=swiftshader',
            '--enable-unsafe-swiftshader',
            '--ignore-gpu-blocklist',
            '--enable-webgl',
          ]
        : ['--disable-gpu'];
    const chromeArgs = [
      '--headless=new',
      ...graphicsFlags,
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
      env: Object.fromEntries(Object.entries(process.env).filter(([key]) => !/KEY|TOKEN|SECRET|PASSWORD|CREDENTIAL|COOKIE/i.test(key))),
    });
    activeChildren.chrome = chrome;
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
      if (url === allowedUrl || (allowedVendorUrl !== null && url === allowedVendorUrl)) {
        cdp.send('Fetch.continueRequest', { requestId }, boundSession).catch(() => {});
      } else {
        recordBlocked(url);
        cdp
          .send('Fetch.failRequest', { requestId, errorReason: 'BlockedByClient' }, boundSession)
          .catch(() => {});
      }
    });
    cdp.on('Network.requestWillBeSent', (params) => {
      if (params.requestId && params.request?.url) seenRequests.set(params.requestId, params.request.url);
    });
    cdp.on('Network.loadingFailed', (params) => {
      if (params.type === 'Document' || params.requestId) {
        const url = seenRequests.get(params.requestId) ?? '';
        if (url === allowedUrl || (allowedVendorUrl !== null && url === allowedVendorUrl)) {
          if (url === allowedUrl && params.type === 'Document') {
            state.mainDocumentFailed = params.errorText ?? 'document load failed';
          }
        } else if (url) {
          recordBlocked(url);
        }
      }
    });
    cdp.on('Runtime.exceptionThrown', (params) => {
      const details = params.exceptionDetails ?? {};
      const text =
        details.exception?.description ??
        details.exception?.value ??
        details.text ??
        'uncaught exception';
      recordConsoleError(`exception: ${text}`);
    });
    cdp.on('Runtime.consoleAPICalled', (params) => {
      const type = params.type ?? '';
      if (type !== 'error' && type !== 'assert') return;
      const text = (params.args ?? [])
        .map((arg) => (arg.value !== undefined ? String(arg.value) : arg.description ?? arg.type ?? ''))
        .join(' ');
      recordConsoleError(`console.${type}: ${text}`);
    });
    cdp.on('Log.entryAdded', (params) => {
      const entry = params.entry ?? {};
      if (entry.level !== 'error') return;
      recordConsoleError(`log: ${entry.text ?? ''} ${entry.url ?? ''}`.trim());
    });

    await cdp.send('Page.enable', {}, session);
    await cdp.send('Runtime.enable', {}, session);
    await cdp.send('Log.enable', {}, session);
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
    await cdp.send('Page.addScriptToEvaluateOnNewDocument', { source: buildHarness(data) }, session);

    const evaluate = async (expression, awaitPromise) => {
      const result = await cdp.send(
        'Runtime.evaluate',
        { expression, awaitPromise: Boolean(awaitPromise), returnByValue: true },
        session,
      );
      if (result.exceptionDetails) {
        const description =
          result.exceptionDetails.exception?.description ?? result.exceptionDetails.text ?? 'evaluate threw';
        throw Object.assign(new Error(String(description)), { code: 'WEB_SCENE_FAILED' });
      }
      return result.result?.value;
    };

    await cdp.send('Page.navigate', { url: allowedUrl }, session);
    // Wait for the scene to declare itself; a missing scene is an invalid scene.
    const sceneDeadline = Date.now() + 15_000;
    let sceneReady = false;
    while (Date.now() < sceneDeadline) {
      if (state.mainDocumentFailed) {
        throw Object.assign(new Error(state.mainDocumentFailed), { code: 'WEB_SCENE_FAILED' });
      }
      const present = await evaluate(
        'Boolean(window.nleScene && typeof window.nleScene.frame === "function")',
        false,
      );
      if (present) {
        sceneReady = true;
        break;
      }
      if (state.consoleErrors.length > 0) break;
      await sleep(50);
    }
    if (!sceneReady) {
      if (state.consoleErrors.length > 0) {
        throw Object.assign(new Error(`console errors: ${state.consoleErrors.join(' | ')}`), {
          code: 'WEB_SCENE_CONSOLE_ERROR',
        });
      }
      throw Object.assign(new Error('window.nleScene.frame is not available'), { code: 'WEB_SCENE_INVALID' });
    }

    const bootstrap = await evaluate('window.__nleBootstrap()', true);
    const forbiddenNow = await evaluate('window.__nleForbiddenSnapshot()', false);
    const failFromPage = (location, outcome) => {
      const detail = outcome.detail === null || outcome.detail === undefined ? '' : JSON.stringify(outcome.detail);
      return Object.assign(new Error(`${location}: ${outcome.message ?? 'failed'} ${detail}`.trim()), {
        code: outcome.code ?? 'WEB_SCENE_FAILED',
      });
    };
    if (!bootstrap || bootstrap.ok !== true) {
      // A blocked network request or a recorded forbidden API call outranks the
      // page-level resource error it caused.
      if (forbiddenNow && forbiddenNow.length > 0) {
        throw Object.assign(new Error(`forbidden API: ${forbiddenNow.join(',')}`), {
          code: 'WEB_SCENE_NONDETERMINISTIC',
        });
      }
      if (state.blockedRequests.length > 0) {
        throw Object.assign(new Error(`blocked requests: ${state.blockedRequests.join(', ')}`), {
          code: 'WEB_SCENE_NETWORK_BLOCKED',
        });
      }
      if (state.pathViolations.length > 0) {
        throw Object.assign(new Error(`path denied: ${state.pathViolations.join(', ')}`), {
          code: 'WEB_SCENE_PATH_DENIED',
        });
      }
      throw failFromPage('bootstrap', bootstrap);
    }
    if (forbiddenNow && forbiddenNow.length > 0) {
      throw Object.assign(new Error(`forbidden API: ${forbiddenNow.join(',')}`), {
        code: 'WEB_SCENE_NONDETERMINISTIC',
      });
    }
    // Path violations are only a failure when the page tried to reach another path.
    if (state.blockedRequests.length > 0) {
      throw Object.assign(new Error(`blocked requests: ${state.blockedRequests.join(', ')}`), {
        code: 'WEB_SCENE_NETWORK_BLOCKED',
      });
    }
    if (state.pathViolations.length > 0) {
      throw Object.assign(new Error(`path denied: ${state.pathViolations.join(', ')}`), {
        code: 'WEB_SCENE_PATH_DENIED',
      });
    }
    if (state.consoleErrors.length > 0) {
      throw Object.assign(new Error(`console errors: ${state.consoleErrors.join(' | ')}`), {
        code: 'WEB_SCENE_CONSOLE_ERROR',
      });
    }

    const checkFrameOutcome = async (index, expression) => {
      const outcome = await evaluate(expression, true);
      if (state.blockedRequests.length > 0) {
        throw Object.assign(new Error(`blocked requests: ${state.blockedRequests.join(', ')}`), {
          code: 'WEB_SCENE_NETWORK_BLOCKED',
        });
      }
      if (!outcome || outcome.ok !== true) {
        if ((!outcome || outcome.code === 'WEB_SCENE_FAILED') && state.consoleErrors.length > 0) {
          throw Object.assign(new Error(`console errors: ${state.consoleErrors.join(' | ')}`), {
            code: 'WEB_SCENE_CONSOLE_ERROR',
          });
        }
        throw failFromPage(`frame ${index}`, outcome ?? { message: 'frame check returned no receipt' });
      }
      if (state.consoleErrors.length > 0) {
        throw Object.assign(new Error(`console errors: ${state.consoleErrors.join(' | ')}`), {
          code: 'WEB_SCENE_CONSOLE_ERROR',
        });
      }
    };
    const captureScreenshot = async () => {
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
        throw Object.assign(new Error(`screenshot PNG decode failed: ${error.message}`), {
          code: 'WEB_SCENE_FAILED',
        });
      }
      if (decoded.width !== width || decoded.height !== height || decoded.rgba.length !== expectedBytes) {
        throw Object.assign(
          new Error(
            `screenshot size ${decoded.width}x${decoded.height} differs from ${width}x${height}`,
          ),
          { code: 'WEB_SCENE_FAILED' },
        );
      }
      return decoded.rgba;
    };
    const captureSample = async (index, expression) => {
      await checkFrameOutcome(index, expression);
      return captureScreenshot();
    };
    const frameDurationMicros =
      (1_000_000n * BigInt(data.fps.denominator)) / BigInt(data.fps.numerator);
    const captureFrame = async (index) => {
      if (motionBlur === null) {
        // Single-sample path: unchanged behaviour for legacy scenes.
        const rgba = await captureSample(index, `window.__nleFrame(${index})`);
        return { rgba, hash: sha256(rgba) };
      }
      const samplesCount = motionBlur.samples;
      const shutterScaled = BigInt(Math.round(motionBlur.shutterAngle * 1000));
      const denominator = BigInt(2 * samplesCount) * 360000n;
      const baseMicros = microsOfFrame(index, data.fps);
      const durationCap = BigInt(data.durationMicros);
      const frames = [];
      for (let sample = 0; sample < samplesCount; sample += 1) {
        const offsetMicros =
          (BigInt(2 * sample + 1 - samplesCount) * shutterScaled * frameDurationMicros) / denominator;
        const subMicros = clampBigInt(baseMicros + offsetMicros, 0n, durationCap);
        const expression = `window.__nleFrame(${index}, ${JSON.stringify(subMicros.toString())}, ${sample}, ${samplesCount})`;
        frames.push(await captureSample(index, expression));
      }
      const rgba = accumulateBlurFrames(frames.map((bytes) => ({ rgba: bytes })));
      return { rgba, hash: sha256(rgba) };
    };

    // Warm-up render: the first headless screenshot can capture a pre-paint frame.
    // Render and discard one frame before the published natural-order pass.
    await captureFrame(0);

    // Natural order pass: write every frame sequentially.
    framesFd = openSync(outputPath, 'w');
    const frameHashes = new Array(frameCount);
    for (let index = 0; index < frameCount; index += 1) {
      const frame = await captureFrame(index);
      writeSync(framesFd, frame.rgba);
      frameHashes[index] = frame.hash;
    }
    closeSync(framesFd);
    framesFd = null;

    // Double-shuffled admission over deterministic samples.
    const rotateLeft = (list) => (list.length <= 1 ? list.slice() : [...list.slice(1), list[0]]);
    let orderA = rotateLeft(sampledIndices);
    let orderB = sampledIndices.slice().reverse();
    const sameOrder =
      orderA.length === orderB.length && orderA.every((value, index) => value === orderB[index]);
    if (sampledIndices.length === 1 || sameOrder) {
      if (orderA.length >= 2) {
        orderB = sampledIndices.slice();
        if (orderA.every((value, index) => value === orderB[index])) orderA = orderA.slice().reverse();
      }
    }
    const hashOrder = async (order) => {
      const hashes = new Map();
      for (const index of order) {
        const frame = await captureFrame(index);
        if (hashes.has(index) && hashes.get(index) !== frame.hash) {
          throw Object.assign(new Error(`frame ${index} differs within one admission order`), { code: 'WEB_SCENE_NONDETERMINISTIC' });
        }
        hashes.set(index, frame.hash);
      }
      return hashes;
    };
    const hashA = await hashOrder(orderA);
    const hashB = await hashOrder(orderB);
    const sampleRecords = [];
    for (const index of sampledIndices) {
      const natural = frameHashes[index];
      const a = hashA.get(index) ?? '';
      const b = hashB.get(index) ?? '';
      const equal = natural === a && natural === b;
      sampleRecords.push({
        timeMicros: microsOfFrame(index, data.fps).toString(),
        frameIndex: index,
        sha256A: a,
        sha256B: b,
        equal,
      });
      if (!equal) {
        throw Object.assign(
          new Error(`frame ${index} differs across render order (${natural} vs ${a} vs ${b})`),
          { code: 'WEB_SCENE_NONDETERMINISTIC' },
        );
      }
    }

    const result = {
      ok: true,
      frameCount,
      frameHashes,
      samples: sampleRecords,
      orderA,
      orderB,
      sampledTimesMicros: sampledIndices.map((index) => microsOfFrame(index, data.fps).toString()),
      forbiddenApis: await evaluate('window.__nleForbiddenSnapshot()', false),
      blockedRequests: state.blockedRequests,
      consoleErrors: state.consoleErrors,
      fontErrors: Array.isArray(bootstrap?.fontErrors) ? bootstrap.fontErrors : [],
      textOverflows: [],
      width,
      height,
    };
    succeeded = true;
    return result;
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
    activeChildren.chrome = null;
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
      activeChildren.profileDir = null;
    }
  }
}

const startedAt = Date.now();
let watchdog = null;
let request = null;
let inputError = null;
try {
  const chunks = [];
  for await (const chunk of process.stdin) chunks.push(chunk);
  request = JSON.parse(Buffer.concat(chunks).toString('utf8'));
} catch (error) {
  inputError = error;
}
const budgetMs = resolveBudgetMs(request ? request.budgetMs : undefined);
const failureResult = (error) => ({
  ok: false,
  code: typeof error?.code === 'string' ? error.code : 'WEB_SCENE_FAILED',
  message: error?.message ? String(error.message) : String(error),
  detail: null,
});
const result = inputError
  ? failureResult(inputError)
  : await Promise.race([
      main(request).catch(failureResult),
      new Promise((resolve) => {
        watchdog = setTimeout(() => {
          // The helper budget expired while Chrome may still be running: tear the
          // detached process group down before reporting the timeout.
          killGroup(activeChildren.chrome);
          if (activeChildren.profileDir) rmSync(activeChildren.profileDir, { recursive: true, force: true });
          resolve({
            ok: false,
            code: 'WEB_SCENE_TIMEOUT',
            message: `web scene renderer exceeded ${budgetMs}ms budget`,
            detail: { elapsedMs: Date.now() - startedAt },
          });
        }, budgetMs);
      }),
    ]);
if (watchdog !== null) clearTimeout(watchdog);
process.stdout.write(`${JSON.stringify(result)}\n`);
process.exit(result.ok === true ? 0 : 1);
