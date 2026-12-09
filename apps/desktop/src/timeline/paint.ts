/** Canvas timeline painter. Stateless: everything it draws comes from its arguments. */
import { THEMES, type ThemeName } from '../design-system/tokens';
import { MARKER_H, RULER_H, rulerTicks, timeToX, timecode, visibleClips, xToTime, type ClipItem, type TimelineModel, type View } from './geometry';
import { PEAKS_PER_SECOND, proxyPeaks } from './waveform';

export interface DragGhost {
  clipId: string;
  rowIndex: number;
  start: number;
  end: number;
  valid: boolean;
}

export interface PaintState {
  model: TimelineModel;
  view: View;
  theme: ThemeName;
  playhead: number;
  selection: string | null;
  hover: { clipId: string; part: 'body' | 'start' | 'end' } | null;
  ghost: DragGhost | null;
  snapAt: number | null;
  assetHash: (assetId: string) => string;
}

const textWidthCache = new Map<string, number>();
function measure(ctx: CanvasRenderingContext2D, font: string, text: string): number {
  const key = `${font}|${text}`;
  let w = textWidthCache.get(key);
  if (w === undefined) {
    w = ctx.measureText(text).width;
    if (textWidthCache.size > 5000) textWidthCache.clear();
    textWidthCache.set(key, w);
  }
  return w;
}

function fitText(ctx: CanvasRenderingContext2D, font: string, text: string, max: number): string {
  if (max <= 8) return '';
  if (measure(ctx, font, text) <= max) return text;
  const chars = [...text];
  let lo = 0;
  let hi = chars.length;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (measure(ctx, font, `${chars.slice(0, mid).join('')}…`) <= max) lo = mid;
    else hi = mid - 1;
  }
  return lo === 0 ? '' : `${chars.slice(0, lo).join('')}…`;
}

function roundRect(ctx: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, r: number) {
  const rr = Math.max(0, Math.min(r, w / 2, h / 2));
  ctx.beginPath();
  ctx.moveTo(x + rr, y);
  ctx.arcTo(x + w, y, x + w, y + h, rr);
  ctx.arcTo(x + w, y + h, x, y + h, rr);
  ctx.arcTo(x, y + h, x, y, rr);
  ctx.arcTo(x, y, x + w, y, rr);
  ctx.closePath();
}

const FONT_LABEL = '600 11px "NLE Text", "NLE CJK", system-ui, sans-serif';
const FONT_META = '500 10px "NLE Mono", "NLE CJK", ui-monospace, monospace';
const FONT_RULER = '500 10px "NLE Mono", ui-monospace, monospace';

export function paintTimeline(ctx: CanvasRenderingContext2D, s: PaintState) {
  const t = THEMES[s.theme];
  const { view, model } = s;
  const W = view.width;
  const H = view.height;
  ctx.clearRect(0, 0, W, H);
  ctx.fillStyle = t.surface1;
  ctx.fillRect(0, 0, W, H);
  const t0 = xToTime(0, view);
  const t1 = xToTime(W, view);
  const tracksTop = RULER_H + MARKER_H;
  const endX = timeToX(model.duration, view);

  // Track rows.
  ctx.save();
  ctx.beginPath();
  ctx.rect(0, tracksTop, W, H - tracksTop);
  ctx.clip();
  for (const row of model.rows) {
    const y = tracksTop + row.y - view.scrollY;
    if (y > H || y + row.height < tracksTop) continue;
    ctx.fillStyle = row.index % 2 === 0 ? t.surface1 : t.surface0;
    ctx.fillRect(0, y, W, row.height);
    // Past-the-end region is visually quieter.
    if (endX < W) {
      ctx.fillStyle = t.surface0;
      ctx.fillRect(Math.max(0, endX), y, W - Math.max(0, endX), row.height);
    }
    ctx.fillStyle = t.line;
    ctx.fillRect(0, y + row.height, W, 1);
    const colors = t.track[row.category];
    for (const clip of visibleClips(row, t0, t1)) paintClip(ctx, s, clip, y, row.height, colors, row.muted, row.locked);
  }
  // Drag ghost.
  if (s.ghost) {
    const row = model.rows[s.ghost.rowIndex];
    if (row) {
      const y = tracksTop + row.y - view.scrollY;
      const x0 = timeToX(s.ghost.start, view);
      const x1 = timeToX(s.ghost.end, view);
      ctx.save();
      ctx.setLineDash(s.ghost.valid ? [] : [4, 3]);
      ctx.strokeStyle = s.ghost.valid ? t.accent : t.danger;
      ctx.lineWidth = 1.5;
      ctx.fillStyle = s.ghost.valid ? t.accentWash : 'rgba(236, 91, 82, 0.12)';
      roundRect(ctx, x0 + 0.75, y + 3.75, Math.max(2, x1 - x0 - 1.5), row.height - 7.5, 4);
      ctx.fill();
      ctx.stroke();
      ctx.restore();
    }
  }
  ctx.restore();

  // Ruler.
  ctx.fillStyle = t.surface2;
  ctx.fillRect(0, 0, W, RULER_H);
  ctx.fillStyle = t.line;
  ctx.fillRect(0, RULER_H - 1, W, 1);
  ctx.font = FONT_RULER;
  ctx.textBaseline = 'alphabetic';
  for (const tick of rulerTicks(view, model.fps)) {
    const x = Math.round(tick.x) + 0.5;
    ctx.fillStyle = tick.major ? t.lineStrong : t.line;
    ctx.fillRect(x - 0.5, tick.major ? 12 : 20, 1, tick.major ? RULER_H - 13 : RULER_H - 21);
    if (tick.label) {
      ctx.fillStyle = t.text3;
      ctx.fillText(tick.label, x + 4, 11);
    }
  }

  // Marker lane: semantic anchors and cue→SFX links.
  ctx.fillStyle = t.surface1;
  ctx.fillRect(0, RULER_H, W, MARKER_H);
  ctx.fillStyle = t.line;
  ctx.fillRect(0, RULER_H + MARKER_H - 1, W, 1);
  for (const m of model.markers) {
    if (m.end < t0 || m.at > t1) continue;
    const x = timeToX(m.at, view);
    const mid = RULER_H + MARKER_H / 2;
    if (m.kind === 'cue') {
      ctx.fillStyle = t.track.sfx.edge;
      ctx.beginPath();
      ctx.moveTo(x, mid - 4.5);
      ctx.lineTo(x + 4.5, mid);
      ctx.lineTo(x, mid + 4.5);
      ctx.lineTo(x - 4.5, mid);
      ctx.closePath();
      ctx.fill();
    } else if (m.subkind === 'transcript' || m.subkind === 'subject') {
      const x1 = timeToX(m.end, view);
      ctx.fillStyle = m.subkind === 'subject' ? t.track.video.edge : t.lineStrong;
      ctx.globalAlpha = m.subkind === 'subject' ? 0.55 : 0.9;
      ctx.fillRect(x, RULER_H + 4, Math.max(1, x1 - x - 1), 2);
      ctx.globalAlpha = 1;
    } else {
      ctx.fillStyle = t.track.mg.edge;
      ctx.fillRect(Math.round(x), RULER_H + 3, 1.5, MARKER_H - 6);
      ctx.beginPath();
      ctx.moveTo(x + 1.5, RULER_H + 3);
      ctx.lineTo(x + 7, RULER_H + 6);
      ctx.lineTo(x + 1.5, RULER_H + 9);
      ctx.fill();
    }
  }

  // Snap guide.
  if (s.snapAt !== null) {
    const x = Math.round(timeToX(s.snapAt, view)) + 0.5;
    ctx.strokeStyle = t.warning;
    ctx.lineWidth = 1;
    ctx.setLineDash([3, 3]);
    ctx.beginPath();
    ctx.moveTo(x, RULER_H);
    ctx.lineTo(x, H);
    ctx.stroke();
    ctx.setLineDash([]);
  }

  // Playhead.
  const px = Math.round(timeToX(s.playhead, view)) + 0.5;
  if (px >= -8 && px <= W + 8) {
    ctx.fillStyle = t.accent;
    ctx.fillRect(px - 0.5, RULER_H - 2, 1, H);
    ctx.beginPath();
    ctx.moveTo(px - 6, 2);
    ctx.lineTo(px + 6, 2);
    ctx.lineTo(px + 6, RULER_H - 10);
    ctx.lineTo(px, RULER_H - 3);
    ctx.lineTo(px - 6, RULER_H - 10);
    ctx.closePath();
    ctx.fill();
  }
}

function paintClip(
  ctx: CanvasRenderingContext2D,
  s: PaintState,
  clip: ClipItem,
  y: number,
  rowH: number,
  colors: { fill: string; fillSelected: string; edge: string; label: string },
  muted: boolean,
  locked: boolean,
) {
  const t = THEMES[s.theme];
  const x0 = timeToX(clip.start, s.view);
  const x1 = timeToX(clip.end, s.view);
  const left = Math.max(x0, -4);
  const right = Math.min(x1, s.view.width + 4);
  const w = right - left;
  if (w <= 0.5) return;
  const top = y + 3;
  const h = rowH - 6;
  const selected = s.selection === clip.id;
  const dragging = s.ghost?.clipId === clip.id;
  ctx.globalAlpha = muted ? 0.4 : dragging ? 0.45 : locked ? 0.72 : 1;
  ctx.fillStyle = selected ? colors.fillSelected : colors.fill;
  roundRect(ctx, left + 0.5, top, Math.max(1, w - 1), h, 4);
  ctx.fill();

  // Content layer, clipped to the clip body.
  ctx.save();
  ctx.clip();
  if ((clip.category === 'audio' || clip.category === 'sfx') && w > 6) {
    const speech = /旁白|vo|voice/i.test(clip.name);
    const seconds = (clip.end - clip.start + clip.sourceIn) / 1e6 + 1;
    const peaks = proxyPeaks(s.assetHash(clip.assetId ?? clip.id), seconds, speech);
    const mid = top + h / 2 + (h > 30 ? 5 : 0);
    const amp = (h > 30 ? h - 18 : h - 6) / 2;
    ctx.fillStyle = colors.edge;
    ctx.globalAlpha *= 0.7;
    const step = 2;
    for (let px = Math.max(left, 0); px < Math.min(right, s.view.width); px += step) {
      const tt = xToTime(px, s.view) - clip.start + clip.sourceIn;
      const peak = peaks[Math.min(peaks.length - 1, Math.max(0, Math.floor((tt / 1e6) * PEAKS_PER_SECOND)))] ?? 0;
      const a = Math.max(0.5, peak * amp);
      ctx.fillRect(px, mid - a, 1.2, a * 2);
    }
    ctx.globalAlpha = muted ? 0.4 : 1;
  }
  const labelX = Math.max(x0, 0) + 8;
  const avail = Math.min(x1, s.view.width) - labelX - 6;
  if (avail > 12) {
    ctx.fillStyle = colors.label;
    ctx.font = FONT_LABEL;
    let ix = labelX;
    if (clip.category === 'mg' && clip.chainedIn) {
      // Continuity notch: this clip receives the abutting MG clip's handoff.
      ctx.strokeStyle = colors.edge;
      ctx.lineWidth = 1.5;
      ctx.beginPath();
      ctx.arc(Math.max(x0, 0) + 1, top + h / 2, 4, -Math.PI / 2, Math.PI / 2);
      ctx.stroke();
    }
    const label = fitText(ctx, FONT_LABEL, clip.name, avail);
    ctx.fillText(label, ix, top + (h > 30 ? 14 : h / 2 + 4));
    if (h > 30 && avail > 60) {
      ctx.font = FONT_META;
      ctx.fillStyle = colors.label;
      ctx.globalAlpha *= 0.72;
      const meta = clip.category === 'mg' ? clip.shotId ?? '' : clip.category === 'subtitle' ? clip.text ?? '' : timecode(clip.end - clip.start, s.model.fps);
      ix = labelX;
      if (clip.category !== 'audio' && clip.category !== 'sfx') ctx.fillText(fitText(ctx, FONT_META, meta, avail), ix, top + h - 7);
      ctx.globalAlpha = 1;
    }
  }
  ctx.restore();

  // Outline: selection (accent) or hover; trim handles on hover/selection.
  ctx.globalAlpha = 1;
  if (selected) {
    ctx.strokeStyle = t.accent;
    ctx.lineWidth = 1.5;
    roundRect(ctx, left + 0.75, top + 0.25, Math.max(1, w - 1.5), h - 0.5, 4);
    ctx.stroke();
  }
  const hover = s.hover?.clipId === clip.id ? s.hover.part : null;
  if (hover === 'start' || hover === 'end' || (selected && w > 24)) {
    ctx.fillStyle = hover ? t.text1 : colors.edge;
    const hy = top + h / 2 - 7;
    if (x0 >= -2 && (hover !== 'end')) ctx.fillRect(x0 + 2, hy, 2, 14);
    if (x1 <= s.view.width + 2 && hover !== 'start') ctx.fillRect(x1 - 4, hy, 2, 14);
  }
}
