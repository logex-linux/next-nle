// Adapted from OpenFilm (MIT License, Copyright (c) 2026 OpenFilm contributors); see THIRD_PARTY_NOTICES.md.
/**
 * `@` mention menu for the director composer: detection, completion and drawing.
 *
 * Derived from OpenFilm's `prompt-editor/MentionMenuPlugin.tsx`. The trigger itself is
 * `mention-menu.ts` (not `\b`-based, so `@片段` works); this file turns it into an
 * insertable reference and draws the list. Everything is pure except the `MentionMenu`
 * view: no clock, no random source, no bridge.
 *
 * A pick replaces the typed `@query` with the visible `@label` followed by the
 * invisible reference token and a space, which is exactly the shape
 * `resolveDirectorMentions` resolves back into `@label` — and the space gives the caret
 * somewhere to go after the mention.
 */
import type { CSSProperties } from 'react'
import { Icon } from '../design-system/Icon'
import {
  buildMentionCandidates,
  filterMentionCandidates,
  matchMentionTrigger,
  type MentionCandidate,
  type MentionTrigger,
} from './mention-menu'
import { promptReferenceToken, type MentionProjectLike } from './prompt-text'
import { PILL_ICON } from './PromptPill'

/** How many candidates the menu offers at once. */
export const MENTION_MENU_LIMIT = 8

export interface MentionSession {
  /** The `@query` before the caret that opened the menu. */
  trigger: MentionTrigger
  candidates: MentionCandidate[]
}

/**
 * Detects an active mention at `caret` and the candidates it offers.
 *
 * Returns `null` when there is nothing to pick: an open menu takes the arrow keys and
 * Enter, so an empty one would lock them while the person probably wants to move the
 * caret or send what they typed.
 */
export function detectMention(
  text: string,
  caret: number,
  project: MentionProjectLike | undefined,
  playheadMicros: number,
  limit: number = MENTION_MENU_LIMIT,
): MentionSession | null {
  const trigger = matchMentionTrigger(text, caret)
  if (!trigger) return null
  const candidates = filterMentionCandidates(
    buildMentionCandidates(project ?? {}, playheadMicros),
    trigger.query,
    limit,
  )
  return candidates.length > 0 ? { trigger, candidates } : null
}

export interface MentionInsertion {
  text: string
  /** Where the caret belongs in `text` once React has written the value back. */
  caret: number
}

/** Replaces the typed `@query` with `@label`, the reference token and a space. */
export function applyMention(
  text: string,
  trigger: MentionTrigger,
  candidate: MentionCandidate,
): MentionInsertion {
  const replacement = `@${candidate.label}${promptReferenceToken(candidate)} `
  return {
    text: `${text.slice(0, trigger.start)}${replacement}${text.slice(trigger.end)}`,
    caret: trigger.start + replacement.length,
  }
}

export type MentionMenuAction =
  | { kind: 'move'; index: number }
  | { kind: 'pick'; index: number }
  | { kind: 'dismiss' }

/**
 * What a key does while the menu is open, or `null` when the key is not the menu's.
 * The composer must handle these before its own Enter-to-send or ESC-to-stop.
 */
export function mentionMenuAction(
  key: string,
  count: number,
  activeIndex: number,
): MentionMenuAction | null {
  if (key === 'Escape') return { kind: 'dismiss' }
  if (count === 0) return null
  if (key === 'ArrowDown') return { kind: 'move', index: (activeIndex + 1) % count }
  if (key === 'ArrowUp') return { kind: 'move', index: (activeIndex - 1 + count) % count }
  if (key === 'Enter' || key === 'Tab') {
    return { kind: 'pick', index: Math.min(Math.max(activeIndex, 0), count - 1) }
  }
  return null
}

const MENU: CSSProperties = {
  position: 'absolute',
  bottom: 'calc(100% + 6px)',
  left: 0,
  zIndex: 40,
  display: 'grid',
  gap: 2,
  width: 'min(360px, 100%)',
  maxHeight: 260,
  overflowY: 'auto',
  padding: 4,
  border: '1px solid var(--line-strong)',
  borderRadius: 8,
  background: 'var(--surface-1)',
  boxShadow: 'var(--shadow-popover)',
}

const ROW: CSSProperties = {
  display: 'grid',
  gridTemplateColumns: 'auto minmax(0, 1fr) auto',
  alignItems: 'center',
  gap: 6,
  padding: '4px 6px',
  border: 'none',
  borderRadius: 6,
  color: 'var(--text-1)',
  fontSize: 'var(--fs-ui)',
  lineHeight: 'var(--lh-ui)',
  textAlign: 'left',
  cursor: 'pointer',
}

export interface MentionMenuProps {
  candidates: readonly MentionCandidate[]
  activeIndex: number
  /** Accessible name of the listbox. */
  label?: string
  onPick: (candidate: MentionCandidate) => void
  onHighlight: (index: number) => void
}

/** The list, drawn above the composer. Picks go through `onMouseDown` so the caret stays in the field. */
export function MentionMenu({
  candidates,
  activeIndex,
  label = '插入引用',
  onPick,
  onHighlight,
}: MentionMenuProps) {
  if (candidates.length === 0) return null

  return (
    <div className="mention-menu" role="listbox" aria-label={label} style={MENU}>
      {candidates.map((candidate, index) => (
        <button
          key={`${candidate.kind}:${candidate.id}`}
          type="button"
          role="option"
          aria-selected={index === activeIndex}
          data-mention-index={index}
          onMouseEnter={() => onHighlight(index)}
          onMouseDown={(event) => {
            // Keep the caret in the field: preventDefault stops the focus change.
            event.preventDefault()
            onPick(candidate)
          }}
          style={{
            ...ROW,
            background: index === activeIndex ? 'var(--surface-2)' : 'transparent',
          }}
        >
          <Icon name={PILL_ICON[candidate.kind]} size={12} style={{ color: 'var(--text-2)' }} />
          <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
            {candidate.label}
          </span>
          {candidate.detail ? (
            <span className="text-3 tnum" style={{ whiteSpace: 'nowrap' }}>
              {candidate.detail}
            </span>
          ) : null}
        </button>
      ))}
    </div>
  )
}
