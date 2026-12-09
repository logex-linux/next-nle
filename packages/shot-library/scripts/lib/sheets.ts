/** HTML builders for evidence artifacts: contact sheets, safe-area overlays, continuity strips. */
import { escapeXml, safeRect, type QcBox, type Viewport } from '@next-nle/motion-engine';
import { plateSvg } from './plate';

const SHEET_CSS = `
*{box-sizing:border-box}body{margin:0}
.sheet{background:#0A0B0E;color:#E8EAF0;font:500 14px/1.4 "NLE Text","NLE CJK",sans-serif;padding:28px 32px 32px}
.hd{display:flex;justify-content:space-between;align-items:baseline;margin-bottom:18px;gap:24px}
.hd h1{font:700 22px/1.2 "NLE Display","NLE CJK",sans-serif;margin:0;letter-spacing:-0.01em}
.hd .meta{font:500 12px/1.4 "NLE Mono",monospace;color:#9AA3B5;text-align:right}
.grid{display:grid;gap:14px}
.cell{position:relative}
.frame{position:relative;overflow:hidden;border-radius:6px;outline:1px solid #23262E;background:#000}
.frame>svg,.frame>div{position:absolute;left:0;top:0}
.safe{position:absolute;border:1px dashed rgba(255,255,255,0.55);pointer-events:none}
.cap{display:flex;justify-content:space-between;margin-top:6px;font:500 12px/1.3 "NLE Mono",monospace;color:#9AA3B5;font-variant-numeric:tabular-nums}
.tag{color:#0A0B0E;background:#5B8CFF;border-radius:4px;padding:1px 6px;font-weight:700}
.tag.peak{background:#43D69B}.tag.freeze{background:#FF6A3D}
.legend{margin-top:16px;font:500 12px/1.4 "NLE Mono",monospace;color:#9AA3B5}
`;

export interface SheetCell {
  svg: string;
  frame: number;
  timecode: string;
  label: 'entry' | 'peak' | 'freeze' | null;
  transparent: boolean;
}

export function cellFrameHtml(cell: SheetCell, w: number, h: number, viewport: Viewport, props: Record<string, unknown>, showSafe: boolean): string {
  const safe = safeRect(viewport);
  const k = w / viewport.width;
  const plate = cell.transparent ? plateSvg(viewport.width, viewport.height, props).replace(`width="${viewport.width}" height="${viewport.height}"`, `width="${w}" height="${h}"`) : '';
  const safeBox = showSafe ? `<div class="safe" style="left:${safe.x * k}px;top:${safe.y * k}px;width:${safe.width * k}px;height:${safe.height * k}px"></div>` : '';
  return `<div class="frame" style="width:${w}px;height:${h}px">${plate}${cell.svg}${safeBox}</div>`;
}

export function contactSheetHtml(o: {
  title: string;
  meta: string[];
  cells: SheetCell[];
  viewport: Viewport;
  props: Record<string, unknown>;
  cellWidth: number;
  columns: number;
}): { html: string; width: number; height: number } {
  const cw = o.cellWidth;
  const ch = Math.round((cw * o.viewport.height) / o.viewport.width);
  const rows = Math.ceil(o.cells.length / o.columns);
  const width = 64 + o.columns * cw + (o.columns - 1) * 14;
  const height = 28 + 60 + rows * (ch + 28) + (rows - 1) * 14 + 60;
  const cells = o.cells
    .map(
      (c) =>
        `<div class="cell">${cellFrameHtml(c, cw, ch, o.viewport, o.props, true)}<div class="cap"><span>f${String(c.frame).padStart(3, '0')} · ${c.timecode}</span>${c.label ? `<span class="tag ${c.label}">${c.label.toUpperCase()}</span>` : ''}</div></div>`,
    )
    .join('');
  const html =
    `<style>${SHEET_CSS}</style><div class="sheet" style="width:${width}px">` +
    `<div class="hd"><h1>${escapeXml(o.title)}</h1><div class="meta">${o.meta.map(escapeXml).join('<br>')}</div></div>` +
    `<div class="grid" style="grid-template-columns:repeat(${o.columns},${cw}px)">${cells}</div>` +
    `<div class="legend">Dashed: safe area · ENTRY / PEAK / FREEZE = representative frames · every cell rendered by renderShotFrameSvg (shared entry)</div></div>`;
  return { html, width, height };
}

/** Freeze frame with safe-area, title-safe and QC boxes drawn on top. */
export function overlayHtml(o: { svg: string; viewport: Viewport; transparent: boolean; props: Record<string, unknown>; boxes: QcBox[] }): string {
  const { width, height } = o.viewport;
  const safe = safeRect(o.viewport);
  const plate = o.transparent ? plateSvg(width, height, o.props) : '';
  const rects = o.boxes
    .filter((b) => b.opacity > 0.02)
    .map((b) => {
      const color = b.role === 'subject' ? '#FF3EA5' : b.role === 'hero' ? '#22D3EE' : b.critical ? '#3BFF8A' : '#FFC53D';
      const r = b.rect;
      return `<rect x="${r.x}" y="${r.y}" width="${Math.max(1, r.width)}" height="${Math.max(1, r.height)}" fill="none" stroke="${color}" stroke-width="2" stroke-opacity="0.9"/>`;
    })
    .join('');
  const overlay =
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} ${height}" width="${width}" height="${height}" style="position:absolute;left:0;top:0">` +
    `<rect x="${safe.x}" y="${safe.y}" width="${safe.width}" height="${safe.height}" fill="none" stroke="#FFFFFF" stroke-width="2" stroke-dasharray="12 8"/>` +
    `<path d="M${width / 3} 0V${height}M${(2 * width) / 3} 0V${height}M0 ${height / 3}H${width}M0 ${(2 * height) / 3}H${width}" stroke="#FFFFFF" stroke-opacity="0.18" stroke-width="1"/>` +
    rects +
    `</svg>`;
  return `<div style="position:relative;width:${width}px;height:${height}px">${plate}<div style="position:absolute;left:0;top:0">${o.svg}</div>${overlay}</div>`;
}

export function continuityStripHtml(o: {
  title: string;
  pairs: Array<{ from: string; to: string; last: string; first: string; settle: string; transparentA: boolean; transparentB: boolean }>;
  viewport: Viewport;
  cellWidth: number;
}): { html: string; width: number; height: number } {
  const cw = o.cellWidth;
  const ch = Math.round((cw * o.viewport.height) / o.viewport.width);
  const width = 64 + 3 * cw + 2 * 14;
  const height = 100 + o.pairs.length * (ch + 46);
  const rows = o.pairs
    .map((p) => {
      const cell = (svg: string, transparent: boolean, label: string) =>
        `<div class="cell">${cellFrameHtml({ svg, frame: 0, timecode: '', label: null, transparent }, cw, ch, o.viewport, {}, false)}<div class="cap"><span>${escapeXml(label)}</span></div></div>`;
      return `<div class="grid" style="grid-template-columns:repeat(3,${cw}px);margin-bottom:14px">${cell(p.last, p.transparentA, `${p.from} · last frame`)}${cell(p.first, p.transparentB, `${p.to} · frame 0`)}${cell(p.settle, p.transparentB, `${p.to} · after carry`)}</div>`;
    })
    .join('');
  return {
    html: `<style>${SHEET_CSS}</style><div class="sheet" style="width:${width}px"><div class="hd"><h1>${escapeXml(o.title)}</h1><div class="meta">handoffOut(A) → handoffIn(B): focal object continues, stage never resets</div></div>${rows}</div>`,
    width,
    height,
  };
}
