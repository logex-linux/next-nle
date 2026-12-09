/** Minimal PNG decoder (8-bit, non-interlaced; gray/RGB/RGBA) for pixel QC sampling. */
import { inflateSync } from 'node:zlib';

export interface DecodedImage {
  width: number;
  height: number;
  /** RGBA, row-major. */
  data: Uint8Array;
}

export function decodePng(buf: Buffer): DecodedImage {
  const sig = '89504e470d0a1a0a';
  if (buf.subarray(0, 8).toString('hex') !== sig) throw new Error('Not a PNG');
  let offset = 8;
  let width = 0;
  let height = 0;
  let colorType = 0;
  let bitDepth = 0;
  const idat: Buffer[] = [];
  while (offset < buf.length) {
    const len = buf.readUInt32BE(offset);
    const type = buf.subarray(offset + 4, offset + 8).toString('ascii');
    const data = buf.subarray(offset + 8, offset + 8 + len);
    if (type === 'IHDR') {
      width = data.readUInt32BE(0);
      height = data.readUInt32BE(4);
      bitDepth = data[8]!;
      colorType = data[9]!;
      if (data[12] !== 0) throw new Error('Interlaced PNG not supported');
    } else if (type === 'IDAT') idat.push(data);
    else if (type === 'IEND') break;
    offset += 12 + len;
  }
  if (bitDepth !== 8) throw new Error(`Unsupported PNG bit depth ${bitDepth}`);
  const channels = colorType === 6 ? 4 : colorType === 2 ? 3 : colorType === 0 ? 1 : colorType === 4 ? 2 : 0;
  if (!channels) throw new Error(`Unsupported PNG color type ${colorType}`);
  const raw = inflateSync(Buffer.concat(idat));
  const stride = width * channels;
  const out = new Uint8Array(width * height * 4);
  const prev = new Uint8Array(stride);
  const cur = new Uint8Array(stride);
  let p = 0;
  for (let y = 0; y < height; y += 1) {
    const filter = raw[p++]!;
    for (let x = 0; x < stride; x += 1) {
      const v = raw[p++]!;
      const a = x >= channels ? cur[x - channels]! : 0;
      const b = prev[x]!;
      const c = x >= channels ? prev[x - channels]! : 0;
      let r: number;
      switch (filter) {
        case 0: r = v; break;
        case 1: r = v + a; break;
        case 2: r = v + b; break;
        case 3: r = v + ((a + b) >> 1); break;
        case 4: {
          const pa = Math.abs(b - c);
          const pb = Math.abs(a - c);
          const pc = Math.abs(a + b - 2 * c);
          r = v + (pa <= pb && pa <= pc ? a : pb <= pc ? b : c);
          break;
        }
        default: throw new Error(`Bad PNG filter ${filter}`);
      }
      cur[x] = r & 255;
    }
    for (let x = 0; x < width; x += 1) {
      const o = (y * width + x) * 4;
      const i = x * channels;
      if (channels >= 3) {
        out[o] = cur[i]!;
        out[o + 1] = cur[i + 1]!;
        out[o + 2] = cur[i + 2]!;
        out[o + 3] = channels === 4 ? cur[i + 3]! : 255;
      } else {
        out[o] = out[o + 1] = out[o + 2] = cur[i]!;
        out[o + 3] = channels === 2 ? cur[i + 1]! : 255;
      }
    }
    prev.set(cur);
  }
  return { width, height, data: out };
}

export function pixelHex(img: DecodedImage, x: number, y: number): string {
  const xi = Math.max(0, Math.min(img.width - 1, Math.round(x)));
  const yi = Math.max(0, Math.min(img.height - 1, Math.round(y)));
  const o = (yi * img.width + xi) * 4;
  const h = (v: number) => v.toString(16).padStart(2, '0');
  return `#${h(img.data[o]!)}${h(img.data[o + 1]!)}${h(img.data[o + 2]!)}`.toUpperCase();
}

/** Median color of a rectangular ring just outside `rect` (the local background). */
export function ringMedian(img: DecodedImage, rect: { x: number; y: number; width: number; height: number }, margin: number): string {
  const samples: Array<[number, number, number]> = [];
  const push = (x: number, y: number) => {
    if (x < 0 || y < 0 || x >= img.width || y >= img.height) return;
    const o = (Math.round(y) * img.width + Math.round(x)) * 4;
    samples.push([img.data[o]!, img.data[o + 1]!, img.data[o + 2]!]);
  };
  const x0 = rect.x - margin;
  const y0 = rect.y - margin;
  const x1 = rect.x + rect.width + margin;
  const y1 = rect.y + rect.height + margin;
  const steps = 48;
  for (let i = 0; i <= steps; i += 1) {
    const t = i / steps;
    push(x0 + (x1 - x0) * t, y0);
    push(x0 + (x1 - x0) * t, y1);
    push(x0, y0 + (y1 - y0) * t);
    push(x1, y0 + (y1 - y0) * t);
  }
  if (samples.length === 0) return '#000000';
  const med = (k: 0 | 1 | 2) => samples.map((s) => s[k]).sort((a, b) => a - b)[samples.length >> 1]!;
  const h = (v: number) => v.toString(16).padStart(2, '0');
  return `#${h(med(0))}${h(med(1))}${h(med(2))}`.toUpperCase();
}
