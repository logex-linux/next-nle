/** Pointer splitters; layout lives in the store and is persisted on release. */
import { useRef, useState } from 'react';
import { app, persistUi } from '../state/store';

const LIMITS = {
  left: [208, 460],
  right: [248, 520],
  timeline: [176, 620],
} as const;

const clamp = (v: number, [min, max]: readonly [number, number]) => Math.min(max, Math.max(min, Math.round(v)));

export function Splitter({ axis, side }: { axis: 'x' | 'y'; side?: 'left' | 'right' }) {
  const [dragging, setDragging] = useState(false);
  const drag = useRef<{ start: number; base: number } | null>(null);

  const begin = (e: React.PointerEvent<HTMLDivElement>) => {
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    const { layout } = app.get();
    const base = axis === 'x' ? (side === 'right' ? layout.right : layout.left) : layout.timeline;
    drag.current = { start: axis === 'x' ? e.clientX : e.clientY, base };
    setDragging(true);
  };

  const move = (e: React.PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d) return;
    const delta = axis === 'x' ? e.clientX - d.start : d.start - e.clientY;
    if (axis === 'x') {
      if (side === 'right') {
        const right = clamp(d.base - delta, LIMITS.right);
        app.set((s) => ({ ...s, layout: { ...s.layout, right } }));
      } else {
        const left = clamp(d.base + delta, LIMITS.left);
        app.set((s) => ({ ...s, layout: { ...s.layout, left } }));
      }
    } else {
      const timeline = clamp(d.base + delta, LIMITS.timeline);
      app.set((s) => ({ ...s, layout: { ...s.layout, timeline } }));
    }
  };

  const end = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!drag.current) return;
    drag.current = null;
    setDragging(false);
    if (e.currentTarget.hasPointerCapture(e.pointerId)) e.currentTarget.releasePointerCapture(e.pointerId);
    persistUi();
  };

  return (
    <div
      className={`splitter splitter-${axis === 'x' ? 'v' : 'h'}${side === 'right' ? ' right' : ''}${dragging ? ' is-dragging' : ''}`}
      role="separator"
      aria-orientation={axis === 'x' ? 'vertical' : 'horizontal'}
      aria-label={axis === 'x' ? (side === 'right' ? '调整检查器宽度' : '调整侧栏宽度') : '调整时间线高度'}
      onPointerDown={begin}
      onPointerMove={move}
      onPointerUp={end}
      onPointerCancel={end}
    />
  );
}
