/**
 * The single canonical scene → SVG serializer. Attribute order and number
 * formatting are fixed so identical scenes produce byte-identical SVG (and thus
 * identical sha256) on every platform.
 */
import type { GradientStop, GroupNode, Scene, SceneDef, SceneNode, TextNode, Transform } from './types';

/** Quantize to 1/1000 px; strips -0 and trailing zeros. */
export function fmt(n: number): string {
  if (!Number.isFinite(n)) throw new Error(`SVG serializer received non-finite number: ${n}`);
  const r = Math.round(n * 1000) / 1000;
  if (Object.is(r, -0) || r === 0) return '0';
  return String(r);
}

export function escapeXml(text: string): string {
  return text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
}

function transformAttr(t: Transform | undefined): string {
  if (!t) return '';
  const parts: string[] = [];
  const x = t.x ?? 0;
  const y = t.y ?? 0;
  if (x !== 0 || y !== 0) parts.push(`translate(${fmt(x)} ${fmt(y)})`);
  const sx = (t.scaleX ?? 1) * (t.scale ?? 1);
  const sy = (t.scaleY ?? 1) * (t.scale ?? 1);
  const rot = t.rotate ?? 0;
  if (rot !== 0 || sx !== 1 || sy !== 1) {
    const ox = t.originX ?? 0;
    const oy = t.originY ?? 0;
    const pivot = ox !== 0 || oy !== 0;
    if (pivot) parts.push(`translate(${fmt(ox)} ${fmt(oy)})`);
    if (rot !== 0) parts.push(`rotate(${fmt(rot)})`);
    if (sx !== 1 || sy !== 1) parts.push(sx === sy ? `scale(${fmt(sx)})` : `scale(${fmt(sx)} ${fmt(sy)})`);
    if (pivot) parts.push(`translate(${fmt(-ox)} ${fmt(-oy)})`);
  }
  return parts.length ? ` transform="${parts.join(' ')}"` : '';
}

function common(node: SceneNode): string {
  let out = '';
  if (node.opacity !== undefined && node.opacity < 1) out += ` opacity="${fmt(Math.max(0, node.opacity))}"`;
  if (node.blend && node.blend !== 'normal') out += ` style="mix-blend-mode:${node.blend}"`;
  if (node.filter) out += ` filter="url(#${node.filter})"`;
  return out;
}

function paintAttrs(fill: string | undefined, stroke: string | undefined, strokeWidth: number | undefined): string {
  let out = ` fill="${fill ?? 'none'}"`;
  if (stroke && stroke !== 'none') out += ` stroke="${stroke}" stroke-width="${fmt(strokeWidth ?? 1)}"`;
  return out;
}

function stopsXml(stops: GradientStop[]): string {
  return stops
    .map((s) => `<stop offset="${fmt(s.offset)}" stop-color="${s.color}"${s.opacity !== undefined && s.opacity < 1 ? ` stop-opacity="${fmt(s.opacity)}"` : ''}/>`)
    .join('');
}

function defXml(def: SceneDef): string {
  switch (def.kind) {
    case 'linearGradient':
      return `<linearGradient id="${def.id}" gradientUnits="${def.units}" x1="${fmt(def.x1)}" y1="${fmt(def.y1)}" x2="${fmt(def.x2)}" y2="${fmt(def.y2)}">${stopsXml(def.stops)}</linearGradient>`;
    case 'radialGradient':
      return `<radialGradient id="${def.id}" gradientUnits="${def.units}" cx="${fmt(def.cx)}" cy="${fmt(def.cy)}" r="${fmt(def.r)}">${stopsXml(def.stops)}</radialGradient>`;
    case 'blur':
      return `<filter id="${def.id}" x="-50%" y="-50%" width="200%" height="200%" color-interpolation-filters="sRGB"><feGaussianBlur stdDeviation="${fmt(def.stdDeviation)}"/></filter>`;
    case 'dotGrid': {
      const s = def.spacing;
      const ox = ((def.offsetX % s) + s) % s;
      const oy = ((def.offsetY % s) + s) % s;
      return (
        `<pattern id="${def.id}" patternUnits="userSpaceOnUse" width="${fmt(s)}" height="${fmt(s)}" patternTransform="translate(${fmt(ox)} ${fmt(oy)})">` +
        `<circle cx="${fmt(s / 2)}" cy="${fmt(s / 2)}" r="${fmt(def.radius)}" fill="${def.color}" fill-opacity="${fmt(def.opacity)}"/></pattern>`
      );
    }
  }
}

function textXml(node: TextNode): string {
  let out = `<text x="${fmt(node.x)}" y="${fmt(node.y)}" font-size="${fmt(node.size)}" fill="${node.fill}"${common(node)}${node.qc ? ` data-qc="${escapeXml(node.qc.id)}"` : ''}>`;
  for (const run of node.runs) {
    out += `<tspan font-family="${run.family}" font-weight="${run.weight}"`;
    if (run.dx !== 0) out += ` dx="${fmt(run.dx)}"`;
    if (run.letterSpacing !== 0) out += ` letter-spacing="${fmt(run.letterSpacing)}"`;
    if (run.tabular) out += ` style="font-variant-numeric:tabular-nums"`;
    out += `>${escapeXml(run.text)}</tspan>`;
  }
  return `${out}</text>`;
}

interface SerializeState {
  clipDefs: string[];
}

function nodeXml(node: SceneNode, state: SerializeState): string {
  if (node.opacity !== undefined && node.opacity <= 0.0005) return '';
  switch (node.kind) {
    case 'group':
      return groupXml(node, state);
    case 'rect': {
      if (node.width <= 0 || node.height <= 0) return '';
      let out = `<rect x="${fmt(node.x)}" y="${fmt(node.y)}" width="${fmt(node.width)}" height="${fmt(node.height)}"`;
      if (node.rx) out += ` rx="${fmt(Math.min(node.rx, node.width / 2, node.height / 2))}"`;
      out += paintAttrs(node.fill, node.stroke, node.strokeWidth);
      if (node.dash?.length) out += ` stroke-dasharray="${node.dash.map(fmt).join(' ')}"`;
      return `${out}${common(node)}/>`;
    }
    case 'circle': {
      if (node.r <= 0) return '';
      return `<circle cx="${fmt(node.cx)}" cy="${fmt(node.cy)}" r="${fmt(node.r)}"${paintAttrs(node.fill, node.stroke, node.strokeWidth)}${common(node)}/>`;
    }
    case 'path': {
      let trimAttr = '';
      if (node.trim) {
        const start = Math.max(0, Math.min(1, node.trim.start));
        const end = Math.max(0, Math.min(1, node.trim.end));
        const len = end - start;
        if (len <= 0.0005) return '';
        if (start > 0.0005 || len < 0.9995) {
          trimAttr = ` pathLength="1" stroke-dasharray="${fmt(len)} 2" stroke-dashoffset="${fmt(-start)}"`;
        }
      }
      let out = `<path d="${node.d}"${paintAttrs(node.fill, node.stroke, node.strokeWidth)}`;
      if (node.stroke && node.stroke !== 'none') {
        if (node.cap && node.cap !== 'butt') out += ` stroke-linecap="${node.cap}"`;
        if (node.join && node.join !== 'miter') out += ` stroke-linejoin="${node.join}"`;
      }
      if (!trimAttr && node.dash?.length) out += ` stroke-dasharray="${node.dash.map(fmt).join(' ')}"`;
      return `${out}${trimAttr}${common(node)}/>`;
    }
    case 'text':
      return node.runs.length ? textXml(node) : '';
  }
}

function groupXml(node: GroupNode, state: SerializeState): string {
  let clipAttr = '';
  if (node.clip) {
    const id = `clip${state.clipDefs.length}`;
    const c = node.clip;
    state.clipDefs.push(
      `<clipPath id="${id}"><rect x="${fmt(c.x)}" y="${fmt(c.y)}" width="${fmt(Math.max(0, c.width))}" height="${fmt(Math.max(0, c.height))}"${c.rx ? ` rx="${fmt(c.rx)}"` : ''}/></clipPath>`,
    );
    clipAttr = ` clip-path="url(#${id})"`;
  }
  const inner = node.children.map((child) => nodeXml(child, state)).join('');
  if (!inner) return '';
  const attrs = `${transformAttr(node.transform)}${clipAttr}${common(node)}`;
  return attrs ? `<g${attrs}>${inner}</g>` : inner;
}

export interface SvgOptions {
  /** Extra CSS injected into <style>, e.g. embedded @font-face rules for rasterization. */
  fontCss?: string;
  /** Render at a different pixel size while keeping the scene's coordinate system. */
  outputWidth?: number;
  outputHeight?: number;
}

const BASE_CSS = 'text{white-space:pre;font-kerning:normal;text-rendering:geometricPrecision;font-synthesis:none}';

/** FNV-1a over UTF-16 code units: cheap, deterministic, and stable across platforms. */
function fnv1a(text: string): string {
  let h = 2166136261;
  for (let i = 0; i < text.length; i += 1) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return (h >>> 0).toString(36);
}

/**
 * SVG `id`s are document-global: two scenes on one page (a program monitor plus
 * a thumbnail, or two MG layers) would otherwise resolve `url(#clip0)` to the
 * first definition in DOM order and clip the wrong layer. Prefix every id with a
 * digest of the unprefixed markup so output stays byte-deterministic while
 * instances stay independent. Identical scenes share a prefix, which is safe
 * because their definitions are identical.
 */
export function namespaceSvgIds(svg: string): string {
  const prefix = `nle${fnv1a(svg)}${svg.length.toString(36)}-`;
  return svg.replace(/\b(id="|url\(#|href="#)([A-Za-z_][\w.:-]*)/g, (_match, lead: string, id: string) => `${lead}${prefix}${id}`);
}

export function sceneToSvg(scene: Scene, options: SvgOptions = {}): string {
  const state: SerializeState = { clipDefs: [] };
  const body = groupXml(scene.root, state);
  const w = options.outputWidth ?? scene.width;
  const h = options.outputHeight ?? scene.height;
  const defs = scene.defs.map(defXml).join('') + state.clipDefs.join('');
  const css = `${options.fontCss ?? ''}${BASE_CSS}`;
  const bg = scene.background ? `<rect width="${fmt(scene.width)}" height="${fmt(scene.height)}" fill="${scene.background}"/>` : '';
  return namespaceSvgIds(
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${fmt(scene.width)} ${fmt(scene.height)}" width="${fmt(w)}" height="${fmt(h)}" xml:space="preserve">` +
      `<style>${css}</style>` +
      (defs ? `<defs>${defs}</defs>` : '') +
      bg +
      body +
      `</svg>`,
  );
}
