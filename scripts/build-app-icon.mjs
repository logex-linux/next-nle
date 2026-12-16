#!/usr/bin/env node
// Builds the next-nle app icon set from the hand-authored vector source
// `apps/desktop/src-tauri/icons/icon.svg`.
//
// Pipeline (no third-party binaries beyond Chrome/sips/iconutil on macOS):
//   1. embed icon.svg into a transparent HTML page
//   2. render every icon size with headless Chrome at 1x device scale
//   3. assemble a .iconset and convert it with `iconutil -c icns`
//   4. verify dimensions + alpha channel of every produced PNG
//
// Usage: node scripts/build-app-icon.mjs [--keep-temp]
import { execFileSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { inflateSync } from 'node:zlib';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const iconsDir = path.join(root, 'apps', 'desktop', 'src-tauri', 'icons');
const svgPath = path.join(iconsDir, 'icon.svg');

const CHROME_CANDIDATES = [
  process.env.CHROME_BIN,
  '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
  '/Applications/Chromium.app/Contents/MacOS/Chromium',
  '/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge',
].filter(Boolean);

// Files committed inside icons/: [fileName, pixelSize]
const ICON_OUTPUTS = [
  ['32x32.png', 32],
  ['128x128.png', 128],
  ['128x128@2x.png', 256],
  ['icon.png', 1024],
];

// macOS .iconset contents: [fileName, pixelSize]
const ICONSET_OUTPUTS = [
  ['icon_16x16.png', 16],
  ['icon_16x16@2x.png', 32],
  ['icon_32x32.png', 32],
  ['icon_32x32@2x.png', 64],
  ['icon_128x128.png', 128],
  ['icon_128x128@2x.png', 256],
  ['icon_256x256.png', 256],
  ['icon_256x256@2x.png', 512],
  ['icon_512x512.png', 512],
  ['icon_512x512@2x.png', 1024],
];

function fail(message) {
  console.error(`build-app-icon: ${message}`);
  process.exit(1);
}

function chromePath() {
  for (const candidate of CHROME_CANDIDATES) {
    try {
      statSync(candidate);
      return candidate;
    } catch {
      /* try next */
    }
  }
  fail('no Chrome/Chromium found; set CHROME_BIN to a headless-capable browser binary');
}

function toolPath(name) {
  try {
    return execFileSync('/usr/bin/which', [name], { encoding: 'utf8' }).trim();
  } catch {
    fail(`required macOS tool not found: ${name}`);
  }
}

function sizeSvgRoot(svgSource, size) {
  const openTag = /<svg\b[^>]*>/.exec(svgSource)?.[0];
  if (!openTag) fail('icon.svg has no <svg> root element');
  const sized = openTag
    .replace(/\swidth="[^"]*"/, ` width="${size}"`)
    .replace(/\sheight="[^"]*"/, ` height="${size}"`);
  return svgSource.replace(openTag, sized);
}

// Explicit pixel sizing is used on purpose: viewport units (100vw/100vh) make
// headless Chrome emit fully transparent screenshots for windows around 96-256 px.
function renderHtml(svgSource, size) {
  return `<!doctype html>
<html><head><meta charset="utf-8">
<style>
  html, body { margin: 0; padding: 0; background: transparent; overflow: hidden; }
  svg { display: block; width: ${size}px; height: ${size}px; }
</style></head>
<body>${sizeSvgRoot(svgSource, size)}</body></html>
`;
}

function renderPng({ chrome, tmp, svgSource, size, outFile }) {
  const htmlFile = path.join(tmp, `icon-${size}.html`);
  writeFileSync(htmlFile, renderHtml(svgSource, size), 'utf8');
  // A fresh profile per render keeps repeated headless runs from handing off to an
  // already-running instance (which would ignore --window-size and write a blank tile).
  const profileDir = path.join(tmp, `chrome-profile-${size}`);
  try {
    execFileSync(
      chrome,
      [
        '--headless=new',
        '--disable-gpu',
        '--hide-scrollbars',
        '--force-device-scale-factor=1',
        '--default-background-color=00000000',
        '--run-all-compositor-stages-before-draw',
        `--user-data-dir=${profileDir}`,
        `--window-size=${size},${size}`,
        `--screenshot=${outFile}`,
        pathToFileURL(htmlFile).href,
      ],
      { stdio: ['ignore', 'ignore', 'ignore'] },
    );
  } finally {
    rmSync(profileDir, { recursive: true, force: true });
  }
  const png = readPng(outFile);
  if (png.width !== size || png.height !== size) {
    fail(`headless render for ${path.basename(outFile)} produced ${png.width}x${png.height}, expected ${size}x${size}`);
  }
  return png;
}

// Headless screenshots can race the first paint; retry until the tile is provably painted.
function renderVerified({ chrome, tmp, svgSource, size, outFile, attempts = 6 }) {
  let last = null;
  for (let attempt = 1; attempt <= attempts; attempt += 1) {
    last = renderPng({ chrome, tmp, svgSource, size, outFile });
    if (!last.alphaAt) return last; // unexpected colour model: skip pixel assertions
    const center = last.alphaAt(size >> 1, size >> 1);
    const corner = last.alphaAt(0, 0);
    if (center === 255 && corner === 0) return last;
  }
  fail(
    `headless render for ${size}px stayed blank after ${attempts} attempts ` +
      `(corner alpha ${last?.alphaAt?.(0, 0)}, center alpha ${last?.alphaAt?.(size >> 1, size >> 1)})`,
  );
}

// Minimal 8-bit RGBA PNG reader, enough to assert size + sampled alpha values.
function readPng(file) {
  const buf = readFileSync(file);
  if (buf.readUInt32BE(0) !== 0x89504e47 || buf.readUInt32BE(4) !== 0x0d0a1a0a) {
    fail(`${path.basename(file)} is not a PNG file`);
  }
  let width = 0;
  let height = 0;
  let bitDepth = 0;
  let colorType = 0;
  let interlace = 0;
  const idat = [];
  let offset = 8;
  while (offset < buf.length) {
    const length = buf.readUInt32BE(offset);
    const type = buf.toString('latin1', offset + 4, offset + 8);
    const dataStart = offset + 8;
    if (type === 'IHDR') {
      width = buf.readUInt32BE(dataStart);
      height = buf.readUInt32BE(dataStart + 4);
      bitDepth = buf[dataStart + 8];
      colorType = buf[dataStart + 9];
      interlace = buf[dataStart + 12];
    } else if (type === 'IDAT') {
      idat.push(buf.subarray(dataStart, dataStart + length));
    } else if (type === 'IEND') {
      break;
    }
    offset = dataStart + length + 4;
  }
  const png = { width, height, bitDepth, colorType, alphaAt: null };
  if (colorType !== 6 || bitDepth !== 8 || interlace !== 0) return png;

  const raw = inflateSync(Buffer.concat(idat));
  const bpp = 4;
  const stride = width * bpp;
  const pixels = Buffer.alloc(stride * height);
  let prev = Buffer.alloc(stride);
  for (let y = 0; y < height; y += 1) {
    const filter = raw[y * (stride + 1)];
    const line = raw.subarray(y * (stride + 1) + 1, y * (stride + 1) + 1 + stride);
    const out = pixels.subarray(y * stride, (y + 1) * stride);
    for (let i = 0; i < stride; i += 1) {
      const a = i >= bpp ? out[i - bpp] : 0;
      const b = prev[i];
      const c = i >= bpp ? prev[i - bpp] : 0;
      let value = line[i];
      if (filter === 1) value += a;
      else if (filter === 2) value += b;
      else if (filter === 3) value += (a + b) >> 1;
      else if (filter === 4) {
        const p = a + b - c;
        const pa = Math.abs(p - a);
        const pb = Math.abs(p - b);
        const pc = Math.abs(p - c);
        value += pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
      }
      out[i] = value & 0xff;
    }
    prev = out;
  }
  png.alphaAt = (x, y) => pixels[y * stride + x * bpp + 3];
  return png;
}

function main() {
  const keepTemp = process.argv.includes('--keep-temp');
  const chrome = chromePath();
  const sips = toolPath('sips');
  const iconutil = toolPath('iconutil');
  const svgSource = readFileSync(svgPath, 'utf8').trim();
  if (!/^<svg[\s>]/.test(svgSource) || !svgSource.includes('</svg>')) fail(`${svgPath} is not a standalone SVG document`);

  const tmp = mkdtempSync(path.join(tmpdir(), 'next-nle-icon-'));
  const iconsetDir = path.join(tmp, 'next-nle.iconset');
  mkdirSync(iconsetDir, { recursive: true });
  mkdirSync(iconsDir, { recursive: true });

  const rendered = new Map();
  const render = (size) => {
    if (!rendered.has(size)) {
      const outFile = path.join(tmp, `render-${size}.png`);
      renderVerified({ chrome, tmp, svgSource, size, outFile });
      rendered.set(size, outFile);
    }
    return rendered.get(size);
  };

  const report = [];
  const record = (fileName, size) => {
    const file = path.join(iconsDir, fileName);
    report.push({ fileName, size, bytes: statSync(file).size });
  };

  for (const [fileName, size] of ICON_OUTPUTS) {
    writeFileSync(path.join(iconsDir, fileName), readFileSync(render(size)));
    record(fileName, size);
  }
  for (const [fileName, size] of ICONSET_OUTPUTS) {
    writeFileSync(path.join(iconsetDir, fileName), readFileSync(render(size)));
  }

  const icnsPath = path.join(iconsDir, 'icon.icns');
  execFileSync(iconutil, ['-c', 'icns', iconsetDir, '-o', icnsPath], { stdio: 'inherit' });
  report.push({ fileName: 'icon.icns', size: 0, bytes: statSync(icnsPath).size });

  // Verify on-disk artifacts (dimensions via sips, alpha via PNG decode).
  for (const { fileName, size } of report) {
    const file = path.join(iconsDir, fileName);
    if (size === 0) continue;
    const dims = execFileSync(sips, ['-g', 'pixelWidth', '-g', 'pixelHeight', '-g', 'hasAlpha', file], { encoding: 'utf8' });
    const w = Number(/pixelWidth:\s*(\d+)/.exec(dims)?.[1]);
    const h = Number(/pixelHeight:\s*(\d+)/.exec(dims)?.[1]);
    if (w !== size || h !== size) fail(`${fileName} is ${w}x${h} on disk, expected ${size}x${size}`);
    if (!/hasAlpha:\s*yes/.test(dims)) fail(`${fileName} lost its alpha channel`);
    const png = readPng(file);
    if (png.alphaAt) {
      const corner = png.alphaAt(0, 0);
      const center = png.alphaAt(size >> 1, size >> 1);
      if (corner !== 0) fail(`${fileName} corner pixel should be fully transparent, got alpha ${corner}`);
      if (center !== 255) fail(`${fileName} center pixel should be fully opaque, got alpha ${center}`);
    }
  }

  // Round-trip check: the .icns must decode back into a full .iconset.
  const roundTrip = path.join(tmp, 'roundtrip.iconset');
  execFileSync(iconutil, ['-c', 'iconset', icnsPath, '-o', roundTrip], { stdio: 'inherit' });
  const roundTripCount = ICONSET_OUTPUTS.filter(([fileName]) => {
    try {
      statSync(path.join(roundTrip, fileName));
      return true;
    } catch {
      return false;
    }
  }).length;

  if (!keepTemp) rmSync(tmp, { recursive: true, force: true });

  console.log('next-nle app icon build complete');
  for (const { fileName, size, bytes } of report) {
    console.log(`  ${fileName.padEnd(16)} ${(size === 0 ? 'multi' : `${size}x${size}`).padEnd(10)} ${String(bytes).padStart(8)} bytes`);
  }
  console.log(`  icon.icns round-trip: ${roundTripCount}/${ICONSET_OUTPUTS.length} iconset files recovered`);
  if (keepTemp) console.log(`  temp workspace kept at ${tmp}`);
}

main();
