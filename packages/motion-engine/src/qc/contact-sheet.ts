/** Contact-sheet planning: evenly spaced frames that always include entry, peak, and final freeze. */
import type { KeyMoments } from '../runtime/shot';

export type ContactLabel = 'entry' | 'peak' | 'freeze' | null;

export interface ContactFrame {
  frame: number;
  label: ContactLabel;
}

export function planContactSheet(durationInFrames: number, moments: KeyMoments, count = 12): ContactFrame[] {
  const last = Math.max(0, durationInFrames - 1);
  const n = Math.max(3, Math.min(count, durationInFrames));
  const frames = new Map<number, ContactLabel>();
  for (let i = 0; i < n; i += 1) frames.set(Math.round((i / (n - 1)) * last), null);
  const pin = (frame: number, label: Exclude<ContactLabel, null>) => {
    const f = Math.max(0, Math.min(last, frame));
    if (!frames.has(f)) {
      // Replace the nearest unlabeled sample to keep the sheet size stable.
      let nearest = -1;
      let best = Infinity;
      for (const [k, v] of frames) {
        if (v === null && k !== 0 && k !== last && Math.abs(k - f) < best) {
          best = Math.abs(k - f);
          nearest = k;
        }
      }
      if (nearest >= 0) frames.delete(nearest);
    }
    frames.set(f, label);
  };
  pin(moments.entry, 'entry');
  pin(moments.peak, 'peak');
  pin(last, 'freeze');
  return [...frames.entries()].sort((a, b) => a[0] - b[0]).map(([frame, label]) => ({ frame, label }));
}

/** Contiguous frames around a moment, for motion-window QC. */
export function motionWindow(durationInFrames: number, center: number, radius: number): { start: number; end: number } {
  const last = Math.max(0, durationInFrames - 1);
  return { start: Math.max(0, center - radius), end: Math.min(last, center + radius) };
}
