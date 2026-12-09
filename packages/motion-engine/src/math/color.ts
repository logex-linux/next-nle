/** sRGB color math for palettes, plate sampling and WCAG contrast QC. */

export interface Rgb {
  r: number;
  g: number;
  b: number;
}

const HEX = /^#([0-9a-fA-F]{6})$/;

export function isHexColor(value: unknown): value is string {
  return typeof value === 'string' && HEX.test(value);
}

export function parseHex(hex: string): Rgb {
  const m = HEX.exec(hex);
  if (!m) throw new Error(`Invalid #RRGGBB color: ${hex}`);
  const n = Number.parseInt(m[1]!, 16);
  return { r: (n >> 16) & 255, g: (n >> 8) & 255, b: n & 255 };
}

function channel(v: number): string {
  return Math.round(Math.min(255, Math.max(0, v))).toString(16).padStart(2, '0');
}

export function toHex(c: Rgb): string {
  return `#${channel(c.r)}${channel(c.g)}${channel(c.b)}`.toUpperCase();
}

/** Linear blend in sRGB space (matches how SVG composites opacity). */
export function mixHex(a: string, b: string, t: number): string {
  const x = parseHex(a);
  const y = parseHex(b);
  return toHex({ r: x.r + (y.r - x.r) * t, g: x.g + (y.g - x.g) * t, b: x.b + (y.b - x.b) * t });
}

/** Result of painting `fg` with `opacity` over `bg`. */
export function compositeHex(fg: string, bg: string, opacity: number): string {
  return mixHex(bg, fg, Math.min(1, Math.max(0, opacity)));
}

function lin(v: number): number {
  const s = v / 255;
  return s <= 0.04045 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
}

export function relativeLuminance(hex: string): number {
  const c = parseHex(hex);
  return 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b);
}

/** WCAG 2.x contrast ratio, 1..21. */
export function contrastRatio(a: string, b: string): number {
  const la = relativeLuminance(a);
  const lb = relativeLuminance(b);
  const [hi, lo] = la > lb ? [la, lb] : [lb, la];
  return (hi + 0.05) / (lo + 0.05);
}

export function toHsl(hex: string): { h: number; s: number; l: number } {
  const { r, g, b } = parseHex(hex);
  const rn = r / 255;
  const gn = g / 255;
  const bn = b / 255;
  const max = Math.max(rn, gn, bn);
  const min = Math.min(rn, gn, bn);
  const l = (max + min) / 2;
  if (max === min) return { h: 0, s: 0, l };
  const d = max - min;
  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
  let h: number;
  if (max === rn) h = (gn - bn) / d + (gn < bn ? 6 : 0);
  else if (max === gn) h = (bn - rn) / d + 2;
  else h = (rn - gn) / d + 4;
  return { h: h * 60, s, l };
}

export function fromHsl(h: number, s: number, l: number): string {
  const hue = (((h % 360) + 360) % 360) / 360;
  if (s === 0) return toHex({ r: l * 255, g: l * 255, b: l * 255 });
  const q = l < 0.5 ? l * (1 + s) : l + s - l * s;
  const p = 2 * l - q;
  const conv = (t0: number) => {
    let t = t0;
    if (t < 0) t += 1;
    if (t > 1) t -= 1;
    if (t < 1 / 6) return p + (q - p) * 6 * t;
    if (t < 1 / 2) return q;
    if (t < 2 / 3) return p + (q - p) * (2 / 3 - t) * 6;
    return p;
  };
  return toHex({ r: conv(hue + 1 / 3) * 255, g: conv(hue) * 255, b: conv(hue - 1 / 3) * 255 });
}

/**
 * Nudge `fg` lightness (keeping hue) until it reaches `minRatio` against `bg`.
 * Deterministic 40-step search; returns the closest candidate if unreachable.
 */
export function ensureContrast(fg: string, bg: string, minRatio: number): string {
  if (contrastRatio(fg, bg) >= minRatio) return fg;
  const { h, s, l } = toHsl(fg);
  const towardLight = relativeLuminance(bg) < 0.4;
  let best = fg;
  for (let i = 1; i <= 40; i += 1) {
    const nl = towardLight ? l + ((1 - l) * i) / 40 : l - (l * i) / 40;
    const candidate = fromHsl(h, s, nl);
    best = candidate;
    if (contrastRatio(candidate, bg) >= minRatio) return candidate;
  }
  return best;
}

/** Most saturated, mid-luminance color from a sampled footage plate (for accent picking). */
export function pickPlateAccent(colors: readonly string[], fallback: string): string {
  let best = fallback;
  let bestScore = -1;
  for (const c of colors) {
    if (!isHexColor(c)) continue;
    const { s, l } = toHsl(c);
    const score = s * (1 - Math.abs(l - 0.55) * 1.6);
    if (score > bestScore) {
      bestScore = score;
      best = c;
    }
  }
  return bestScore < 0.12 ? fallback : best.toUpperCase();
}

/** Average luminance of a plate, used to choose light or dark callout cards. */
export function plateLuminance(colors: readonly string[]): number {
  const valid = colors.filter(isHexColor);
  if (valid.length === 0) return 0.2;
  return valid.reduce((sum, c) => sum + relativeLuminance(c), 0) / valid.length;
}
