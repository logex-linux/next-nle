/**
 * Anchor overlay (M3 · C01): the raw run rectangle next to the approved
 * override, drawn as absolute percentages inside an already positioned canvas
 * parent.
 *
 * Display only: it reads the frozen view, dispatches nothing, writes no
 * project or perception truth and takes no pointer input. An anchor without an
 * explicit `approved` review never renders the override box, and a rectangle
 * the shared contract checker rejects is never drawn.
 */
import type { CSSProperties, ReactElement } from 'react';
import { isPerceptionRect } from '@next-nle/contracts';
import type { AnchorObservationView } from './view';

type Rect = NonNullable<AnchorObservationView['bbox']>;
type Source = 'raw' | 'approved-override';

/** A rectangle is drawable only when it is a valid perception rect. */
const usable = (rect: Rect | null | undefined): Rect | null => (isPerceptionRect(rect) ? rect : null);
const pct = (unit: number): string => `${(unit * 100).toFixed(3)}%`;
const sameRect = (a: Rect, b: Rect): boolean => a.x === b.x && a.y === b.y && a.width === b.width && a.height === b.height;

/** Raw reads dashed, the approved override solid: the comparison never relies on hue alone. */
const boxStyle = (rect: Rect, source: Source): CSSProperties => ({
  position: 'absolute',
  left: pct(rect.x),
  top: pct(rect.y),
  width: pct(rect.width),
  height: pct(rect.height),
  pointerEvents: 'none',
  boxSizing: 'border-box',
  border: source === 'raw' ? '1px dashed var(--warning)' : '2px solid var(--success)',
  background: source === 'raw' ? 'transparent' : 'color-mix(in srgb, var(--success) 12%, transparent)',
});

function Box({ anchorId, source, rect, title }: { anchorId: string; source: Source; rect: Rect; title: string }): ReactElement {
  return <div aria-hidden="true" data-anchor-id={anchorId} data-source={source} title={title} style={boxStyle(rect, source)} />;
}

export function AnchorOverlay({ views }: { views: readonly AnchorObservationView[] }): ReactElement {
  const boxes: ReactElement[] = [];
  for (const view of views) {
    const raw = usable(view.raw?.bbox);
    const effective = usable(view.bbox);
    const approved = view.review?.status === 'approved';
    // The override box exists only for an explicit approval whose rectangle differs from raw truth.
    const override = approved && effective !== null && (raw === null || !sameRect(raw, effective));
    if (raw !== null) {
      const label = view.raw?.label ?? view.label;
      const confidence = view.raw?.confidence ?? view.confidence;
      boxes.push(<Box key={`${view.anchorId}:raw`} anchorId={view.anchorId} source="raw" rect={raw} title={`${label} · 置信度 ${confidence} · 原始观测 raw`} />);
    }
    if (override) {
      // With no raw observation there is nothing to compare against, and the title says so.
      const note = raw === null ? '已批准 · 无原始观测可对照' : '已批准覆盖 approved-override';
      boxes.push(<Box key={`${view.anchorId}:approved-override`} anchorId={view.anchorId} source="approved-override" rect={effective} title={`${view.label} · 置信度 ${view.confidence} · ${note}`} />);
    }
  }
  return <>{boxes}</>;
}

export default AnchorOverlay;
