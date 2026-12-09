/**
 * Synthetic "footage plate" for evidence of transparent (A-roll overlay) shots.
 * Built from the shot's own plateColors and subject box so contrast/occlusion
 * evidence reflects a realistic background. Evidence-only; never part of a shot.
 */
import { isHexColor } from '@next-nle/motion-engine';

interface Box {
  x: number;
  y: number;
  width: number;
  height: number;
}

export function plateSvg(width: number, height: number, props: Record<string, unknown>): string {
  const colors = (Array.isArray(props.plateColors) ? props.plateColors : []).filter(isHexColor) as string[];
  const c = colors.length >= 3 ? colors : ['#2B3A4A', '#C8A27A', '#6E7F8F', '#E9E4DC', '#3E5C76'];
  const subject = ((props.target ?? props.subject) as Box | undefined) ?? { x: 0.4, y: 0.15, width: 0.28, height: 0.65 };
  const sx = subject.x * width;
  const sy = subject.y * height;
  const sw = subject.width * width;
  const sh = subject.height * height;
  const headR = Math.min(sw, sh) * 0.2;
  return (
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} ${height}" width="${width}" height="${height}" style="position:absolute;left:0;top:0">` +
    `<defs><linearGradient id="pl" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="${c[0]}"/><stop offset="0.55" stop-color="${c[2]}"/><stop offset="1" stop-color="${c[4] ?? c[0]}"/></linearGradient>` +
    `<radialGradient id="win" cx="0.82" cy="0.22" r="0.5"><stop offset="0" stop-color="${c[3]}" stop-opacity="0.85"/><stop offset="1" stop-color="${c[3]}" stop-opacity="0"/></radialGradient>` +
    `<filter id="soft"><feGaussianBlur stdDeviation="${Math.min(width, height) * 0.012}"/></filter></defs>` +
    `<rect width="${width}" height="${height}" fill="url(#pl)"/><rect width="${width}" height="${height}" fill="url(#win)"/>` +
    `<g filter="url(#soft)" opacity="0.92"><ellipse cx="${sx + sw / 2}" cy="${sy + headR * 1.25}" rx="${headR}" ry="${headR * 1.18}" fill="${c[1]}"/>` +
    `<path d="M${sx + sw * 0.08} ${sy + sh}C${sx + sw * 0.1} ${sy + sh * 0.5} ${sx + sw * 0.9} ${sy + sh * 0.5} ${sx + sw * 0.92} ${sy + sh}Z" fill="${c[0]}"/></g>` +
    `</svg>`
  );
}

/** Wrap a transparent shot SVG over the synthetic plate (two stacked SVGs). */
export function composeOverPlate(shotSvg: string, width: number, height: number, props: Record<string, unknown>): string {
  return `<div style="position:relative;width:${width}px;height:${height}px">${plateSvg(width, height, props)}<div style="position:absolute;left:0;top:0">${shotSvg}</div></div>`;
}
