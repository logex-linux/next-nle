// Adapted from OpenFilm (MIT License, Copyright (c) 2026 OpenFilm contributors); see THIRD_PARTY_NOTICES.md.
/**
 * The director composer prompt field.
 *
 * Text lives in a plain textarea with the invisible reference tokens of `prompt-text.ts`
 * embedded; every token that resolves to a known reference is drawn as a pill above it
 * (`PromptPill`), and `@` opens the mention menu (`detectMention` = `matchMentionTrigger`
 * + `buildMentionCandidates`, drawn by `MentionMenu`). Submitting runs
 * `resolveDirectorMentions`, so the backend gets `@label` text plus the structured
 * references it may target. Menu keys win over Enter-to-send and double-ESC to stop.
 * Drawing and keyboard only: no bridge, no clock, no random source.
 */
import { useEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent } from 'react'
import { Icon } from '../design-system/Icon'
import { escStopper } from './esc-stop'
import { buildMentionCandidates, type MentionCandidate } from './mention-menu'
import { MentionMenu, applyMention, detectMention, mentionMenuAction } from './MentionMenuPlugin'
import { PromptPill } from './PromptPill'
import { parsePromptTokens, promptReferenceToken, resolveDirectorMentions, type MentionProjectLike } from './prompt-text'
import type { PromptReference } from './types'

export interface PromptEditorProps {
  project: MentionProjectLike
  playheadMicros: number
  running: boolean
  disabled?: boolean
  onSubmit: (text: string, references: PromptReference[]) => void
  onStop: () => void
  onRevealPill?: (ref: PromptReference) => void
}

/**
 * The references whose tokens appear in `text`, in document order. Tokens the project
 * snapshot cannot resolve get no pill: they still resolve on submit through
 * `resolveDirectorMentions`' own fallbacks.
 */
export function promptReferences(text: string, project: MentionProjectLike, playheadMicros: number): PromptReference[] {
  const tokens = parsePromptTokens(text)
  if (tokens.length === 0) return []
  const byKey = new Map(
    buildMentionCandidates(project, playheadMicros).map((c) => [`${c.kind}:${c.id}`, c]),
  )
  const references: PromptReference[] = []
  const seen = new Set<string>()
  for (const token of tokens) {
    const key = `${token.kind}:${token.id}`
    const candidate = seen.has(key) ? undefined : byKey.get(key)
    if (!candidate) continue
    seen.add(key)
    references.push({ ...candidate })
  }
  return references
}

/** Drops one reference: its invisible token and the visible `@label` right before it. */
function withoutReference(text: string, reference: PromptReference): string {
  const token = promptReferenceToken(reference)
  const at = token ? text.indexOf(token) : -1
  if (at < 0) return text
  const before = text.slice(0, at)
  const mention = `@${reference.label}`
  const start = before.endsWith(mention) ? before.length - mention.length : at
  return `${text.slice(0, start)}${text.slice(at + token.length)}`.replace(/ {2,}/g, ' ').trimStart()
}

const ROOT: CSSProperties = { display: 'grid', gap: 6 }
const STRIP: CSSProperties = { display: 'flex', flexWrap: 'wrap', gap: 4 }
const FOOTER: CSSProperties = { display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 8 }
const REMOVE: CSSProperties = {
  display: 'inline-flex', padding: 0, border: 'none', background: 'transparent',
  color: 'var(--text-2)', cursor: 'pointer',
}
const FIELD: CSSProperties = {
  width: '100%', boxSizing: 'border-box', padding: '6px 8px', border: '1px solid var(--line)',
  borderRadius: 8, background: 'var(--surface-1)', color: 'var(--text-1)', font: 'inherit',
  fontSize: 'var(--fs-ui)', lineHeight: 'var(--lh-ui)', resize: 'vertical',
}

export function PromptEditor({
  project, playheadMicros, running, disabled = false, onSubmit, onStop, onRevealPill,
}: PromptEditorProps) {
  const [text, setText] = useState('')
  const [caret, setCaret] = useState(0)
  const [activeIndex, setActiveIndex] = useState(0)
  const [dismissed, setDismissed] = useState<number | null>(null)
  const fieldRef = useRef<HTMLTextAreaElement | null>(null)
  const pendingCaret = useRef<number | null>(null)

  // The stopper keeps module-level ESC state, so it is built once and calls the latest prop.
  const onStopRef = useRef(onStop)
  onStopRef.current = onStop
  const stopper = useMemo(() => escStopper(() => onStopRef.current()), [])

  const references = useMemo(() => promptReferences(text, project, playheadMicros), [text, project, playheadMicros])
  const session = useMemo(() => {
    if (disabled) return null
    const found = detectMention(text, caret, project, playheadMicros)
    return found && found.trigger.start !== dismissed ? found : null
  }, [text, caret, project, playheadMicros, disabled, dismissed])
  const index = session ? Math.min(Math.max(activeIndex, 0), session.candidates.length - 1) : 0

  // A pick writes the text back through React, so the caret is restored afterwards.
  useEffect(() => {
    const target = pendingCaret.current
    if (target === null) return
    pendingCaret.current = null
    fieldRef.current?.focus()
    fieldRef.current?.setSelectionRange(target, target)
    setCaret(target)
  }, [text])

  const change = (value: string, nextCaret: number) => {
    setText(value)
    setCaret(nextCaret)
    setDismissed(null)
    setActiveIndex(0)
  }

  const pick = (candidate: MentionCandidate) => {
    if (!session) return
    const insertion = applyMention(text, session.trigger, candidate)
    pendingCaret.current = insertion.caret
    change(insertion.text, insertion.caret)
  }

  const submit = () => {
    if (disabled || running) return
    const prompt = resolveDirectorMentions(text, references, project, playheadMicros).trim()
    if (!prompt) return
    onSubmit(prompt, references)
    change('', 0)
  }

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (session) {
      const action = mentionMenuAction(event.key, session.candidates.length, index)
      if (action) {
        event.preventDefault()
        if (action.kind === 'move') setActiveIndex(action.index)
        else if (action.kind === 'pick') pick(session.candidates[action.index]!)
        else setDismissed(session.trigger.start)
        return
      }
    }
    if (event.key === 'Enter' && !event.shiftKey) {
      event.preventDefault()
      submit()
    } else if (event.key === 'Escape' && running) {
      stopper(event)
    }
  }

  return (
    <div className="director-prompt-editor" style={ROOT}>
      {references.length > 0 && (
        <div className="prompt-pill-strip" style={STRIP}>
          {references.map((reference) => (
            <PromptPill
              key={`${reference.kind}:${reference.id}`}
              reference={reference}
              onClick={onRevealPill ? () => onRevealPill(reference) : undefined}
              trailing={
                <button
                  type="button" className="prompt-pill-remove" aria-label={`移除 ${reference.label}`}
                  disabled={disabled} style={REMOVE}
                  onMouseDown={(event) => event.stopPropagation()}
                  onClick={(event) => {
                    event.stopPropagation()
                    change(withoutReference(text, reference), caret)
                  }}
                >
                  <Icon name="close" size={10} />
                </button>
              }
            />
          ))}
        </div>
      )}
      <div style={{ position: 'relative' }}>
        {session ? (
          <MentionMenu candidates={session.candidates} activeIndex={index} onPick={pick} onHighlight={setActiveIndex} />
        ) : null}
        <textarea
          ref={fieldRef} className="director-prompt-field" value={text} rows={3} disabled={disabled}
          placeholder="描述你想怎么剪：@ 引用片段、时间或画布，Enter 发送，Shift+Enter 换行"
          style={FIELD} onKeyDown={onKeyDown}
          onChange={(event) => change(event.target.value, event.target.selectionStart ?? event.target.value.length)}
          onSelect={(event) => setCaret(event.currentTarget.selectionStart ?? 0)}
          onClick={(event) => setCaret(event.currentTarget.selectionStart ?? 0)}
        />
      </div>
      <div style={FOOTER}>
        <span className="text-3">双击 Esc 停止</span>
        {running ? (
          <button type="button" className="director-prompt-stop" onClick={onStop}>停止 (Esc)</button>
        ) : (
          <button type="button" className="director-prompt-send" disabled={disabled} onClick={submit}>发送</button>
        )}
      </div>
    </div>
  )
}
