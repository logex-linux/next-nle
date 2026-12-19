// Adapted from OpenFilm (MIT License, Copyright (c) 2026 OpenFilm contributors); see THIRD_PARTY_NOTICES.md.
/**
 * A reference pill, in the director composer and in an already-sent prompt.
 *
 * Derived from OpenFilm's `prompt-editor/PromptPill.tsx`: one component draws what was
 * picked in the composer and what was sent, so a sentence looks the same either way.
 * Drawing only — it touches no editor state, no bridge and no clock; the caller passes
 * the remove button through `trailing`.
 */
import type { CSSProperties, MouseEvent, ReactNode } from 'react'
import { Icon, type IconName } from '../design-system/Icon'
import type { PromptReference, PromptReferenceKind } from './types'

/** Each kind's mark. Chosen so `@` menu rows and pills of one kind always agree. */
export const PILL_ICON: Record<PromptReferenceKind, IconName> = {
  clip: 'film',
  time: 'target',
  anchor: 'anchor',
  canvas: 'layers',
}

const PILL: CSSProperties = {
  display: 'inline-flex',
  alignItems: 'center',
  gap: 5,
  maxWidth: 240,
  padding: '2px 6px',
  border: '1px solid var(--line)',
  borderRadius: 6,
  background: 'var(--surface-2)',
  color: 'var(--text-1)',
  fontSize: 'var(--fs-ui)',
  lineHeight: 'var(--lh-ui)',
  whiteSpace: 'nowrap',
}

const ELLIPSIS: CSSProperties = {
  overflow: 'hidden',
  textOverflow: 'ellipsis',
  whiteSpace: 'nowrap',
}

export interface PromptPillProps {
  reference: PromptReference
  /** Clicking the pill. Without it the pill is read-only (its native `title` says what it is). */
  onClick?: (event: MouseEvent<HTMLSpanElement>) => void
  onMouseDown?: (event: MouseEvent<HTMLSpanElement>) => void
  title?: string
  /** The trailing slot: the remove button in the composer, nothing in a sent prompt. */
  trailing?: ReactNode
}

export function PromptPill({ reference, onClick, onMouseDown, title, trailing }: PromptPillProps) {
  const clickable = Boolean(onClick)
  const hoverText = reference.detail ? `${reference.label} · ${reference.detail}` : reference.label

  return (
    <span
      className={`prompt-pill${clickable ? ' is-clickable' : ''}`}
      data-pill-kind={reference.kind}
      data-pill-approved={reference.approved ? '' : undefined}
      contentEditable={false}
      title={title ?? hoverText}
      onClick={onClick}
      onMouseDown={onMouseDown}
      style={{ ...PILL, cursor: clickable ? 'pointer' : undefined }}
    >
      <Icon name={PILL_ICON[reference.kind]} size={12} style={{ flex: 'none', color: 'var(--text-2)' }} />
      <span className="prompt-pill-label" style={ELLIPSIS}>
        {reference.label}
      </span>
      {reference.detail ? (
        <span className="prompt-pill-detail text-3 tnum" style={{ flex: 'none' }}>
          {reference.detail}
        </span>
      ) : null}
      {trailing}
    </span>
  )
}
