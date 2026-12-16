#!/usr/bin/env node
// Adapted from OpenFilm (MIT License, Copyright (c) 2026 OpenFilm contributors); see THIRD_PARTY_NOTICES.md.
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
 *   outputPath: string             // absolute staging path for frames.rgba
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
import { existsSync, mkdtempSync, openSync, closeSync, rmSync, writeSync } from 'node:fs';
import http from 'node:http';
import { tmpdir } from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';

const CSP =
  "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; " +
  "img-src data: blob:; font-src data:; connect-src 'none'; media-src 'none'; " +
  "frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'";

const HELPER_BUDGET_MS = 110_000;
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

  function frameMicros(index) {
    const n = BigInt(DATA.fps.numerator);
    const d = BigInt(DATA.fps.denominator);
    return (BigInt(index) * 1000000n * d + n - 1n) / n;
  }

  function makeCtx(index) {
    const micros = frameMicros(index);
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
    const bad = document.querySelectorAll('canvas,video,audio,iframe,object,embed');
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
      const f = forbiddenSince(before);
      if (f) return f;
      return failure('WEB_SCENE_FAILED', 'bootstrap failed: ' + (error && error.message ? error.message : String(error)));
    }
  };

  const nleFrame = async function (index) {
    const before = forbidden.length;
    try {
      const micros = frameMicros(index);
      const timeSeconds = Number(micros) / 1e6;
      const ctx = makeCtx(index);
      const result = window.nleScene.frame(timeSeconds, ctx);
      if (result && typeof result.then === 'function') await result;
      const f0 = forbiddenSince(before);
      if (f0) return f0;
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
      const f2 = forbiddenSince(before);
      if (f2) return f2;
      await window.__nleSettlePaint();
      return { ok: true };
    } catch (error) {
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
async function main() {
  const chunks = [];
  for await (const chunk of process.stdin) chunks.push(chunk);
  const request = JSON.parse(Buffer.concat(chunks).toString('utf8'));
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

    // Chrome in its own process group with a private profile and a clean env.
    profileDir = mkdtempSync(path.join(tmpdir(), 'next-nle-webscene-'));
    activeChildren.profileDir = profileDir;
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
      if (url === allowedUrl) {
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
        if (url === allowedUrl) {
          if (params.type === 'Document') state.mainDocumentFailed = params.errorText ?? 'document load failed';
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

    const captureFrame = async (index) => {
      const outcome = await evaluate(`window.__nleFrame(${index})`, true);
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
      return { rgba: decoded.rgba, hash: sha256(decoded.rgba) };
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
const result = await Promise.race([
  main().catch((error) => ({
    ok: false,
    code: typeof error?.code === 'string' ? error.code : 'WEB_SCENE_FAILED',
    message: error?.message ? String(error.message) : String(error),
    detail: null,
  })),
  new Promise((resolve) => {
    watchdog = setTimeout(() => {
      // The helper budget expired while Chrome may still be running: tear the
      // detached process group down before reporting the timeout.
      killGroup(activeChildren.chrome);
      if (activeChildren.profileDir) rmSync(activeChildren.profileDir, { recursive: true, force: true });
      resolve({
        ok: false,
        code: 'WEB_SCENE_TIMEOUT',
        message: `web scene renderer exceeded ${HELPER_BUDGET_MS}ms budget`,
        detail: { elapsedMs: Date.now() - startedAt },
      });
    }, HELPER_BUDGET_MS);
  }),
]);
if (watchdog !== null) clearTimeout(watchdog);
process.stdout.write(`${JSON.stringify(result)}\n`);
process.exit(result.ok === true ? 0 : 1);
