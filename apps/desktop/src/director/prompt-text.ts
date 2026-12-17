/**
 * Inline prompt reference tokens used by the director composer.
 *
 * A token is encoded as `\u2063<kind>:<id>\u2063` (INVISIBLE SEPARATOR on both
 * sides), so it survives plain-text round-trips without being visible to the
 * user. The visible `@label` text is kept in front of the token whenever the
 * mention menu inserts one.
 *
 * Derived from the OpenFilm project's `prompt-text.ts`.
 *
 * MIT License
 *
 * Copyright (c) OpenFilm contributors
 *
 * Permission is hereby granted, free of charge, to any person obtaining a copy
 * of this software and associated documentation files (the "Software"), to deal
 * in the Software without restriction, including without limitation the rights
 * to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
 * copies of the Software, and to permit persons to whom the Software is
 * furnished to do so, subject to the following conditions:
 *
 * The above copyright notice and this permission notice shall be included in all
 * copies or substantial portions of the Software.
 *
 * THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
 * IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
 * FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
 * AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
 * LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
 * OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
 * SOFTWARE.
 */

import type { PromptReference, PromptReferenceKind } from './types'

const TOKEN_DELIMITER = '\u2063'

const REFERENCE_KINDS: readonly PromptReferenceKind[] = ['clip', 'time', 'anchor', 'canvas']

/**
 * Minimal structural view of a project needed to resolve mentions.
 * Kept intentionally loose so callers can pass their own project snapshot.
 */
export interface MentionProjectLike {
  clips?: readonly unknown[]
  /** Standard `@next-nle/contracts` Project shape: clips live under tracks. */
  tracks?: readonly unknown[]
  canvases?: readonly unknown[]
  anchors?: readonly unknown[]
}

export interface ParsedPromptToken {
  kind: PromptReferenceKind
  id: string
  raw: string
  start: number
  end: number
}

/** Formats micros as `MM:SS.mmm`, or `HH:MM:SS.mmm` past one hour. */
export function formatMicros(micros: number): string {
  const safe = Number.isFinite(micros) ? Math.max(0, Math.round(micros)) : 0
  const totalMs = Math.floor(safe / 1000)
  const ms = totalMs % 1000
  const totalSeconds = Math.floor(totalMs / 1000)
  const seconds = totalSeconds % 60
  const minutes = Math.floor(totalSeconds / 60) % 60
  const hours = Math.floor(totalSeconds / 3600)
  const base = `${pad(minutes)}:${pad(seconds)}.${pad(ms, 3)}`
  return hours > 0 ? `${pad(hours)}:${base}` : base
}

/** Builds the invisible token for a reference. Returns `''` for an empty id. */
export function promptReferenceToken(reference: {
  kind: PromptReferenceKind
  id: string
}): string {
  const id = String(reference.id ?? '')
    .split(TOKEN_DELIMITER)
    .join('')
  if (!id) return ''
  return `${TOKEN_DELIMITER}${reference.kind}:${id}${TOKEN_DELIMITER}`
}

/** Extracts every valid reference token from `text`, in document order. */
export function parsePromptTokens(text: string): ParsedPromptToken[] {
  const tokens: ParsedPromptToken[] = []
  if (!text || !text.includes(TOKEN_DELIMITER)) return tokens

  const pattern = /\u2063([a-z]+):([^\u2063]+)\u2063/g
  let match: RegExpExecArray | null
  while ((match = pattern.exec(text)) !== null) {
    const kind = match[1]
    if (!isReferenceKind(kind)) continue
    tokens.push({
      kind,
      id: match[2],
      raw: match[0],
      start: match.index,
      end: match.index + match[0].length,
    })
  }
  return tokens
}

/**
 * Turns composer text into the prompt that is sent to the director backend:
 * known tokens become `@label` mentions, unknown tokens are dropped, and any
 * leftover invisible delimiters are stripped.
 */
export function resolveDirectorMentions(
  text: string,
  refs: readonly PromptReference[],
  project: MentionProjectLike,
  playheadMicros: number,
): string {
  if (!text) return ''

  const tokens = parsePromptTokens(text)
  if (tokens.length === 0) return stripDelimiters(text)

  const byKey = new Map<string, PromptReference>()
  for (const ref of refs) byKey.set(`${ref.kind}:${ref.id}`, ref)

  let output = ''
  let cursor = 0
  for (const token of tokens) {
    output += text.slice(cursor, token.start)
    cursor = token.end

    const label = resolveTokenLabel(token, byKey, project, playheadMicros)
    if (!label) continue

    const mention = `@${label}`
    // The composer usually keeps the visible `@label` right before the token.
    if (output.trimEnd().endsWith(mention)) continue
    output += mention
  }
  output += text.slice(cursor)
  return stripDelimiters(output)
}

function isReferenceKind(value: string): value is PromptReferenceKind {
  return (REFERENCE_KINDS as readonly string[]).includes(value)
}

function stripDelimiters(text: string): string {
  return text.split(TOKEN_DELIMITER).join('')
}

function pad(value: number, size = 2): string {
  return String(Math.floor(value)).padStart(size, '0')
}

function resolveTokenLabel(
  token: ParsedPromptToken,
  byKey: ReadonlyMap<string, PromptReference>,
  project: MentionProjectLike,
  playheadMicros: number,
): string | undefined {
  const ref = byKey.get(`${token.kind}:${token.id}`)
  if (ref) return ref.label || ref.id

  switch (token.kind) {
    case 'time': {
      if (token.id === 'playhead' || token.id === 'current') return formatMicros(playheadMicros)
      const micros = timeFromId(token.id)
      return micros === undefined ? undefined : formatMicros(micros)
    }
    case 'clip':
      return findEntityLabel(collectClips(project), token.id)
    case 'canvas':
      return findEntityLabel(project.canvases ?? [], token.id)
    case 'anchor':
      return (
        findEntityLabel(project.anchors ?? [], token.id) ??
        findAnchorLabel(collectClips(project), token.id)
      )
  }
  return undefined
}

function timeFromId(id: string): number | undefined {
  const match = /(\d+)\s*$/.exec(id)
  if (!match) return undefined
  const value = Number(match[1])
  return Number.isFinite(value) ? value : undefined
}

function asRecord(value: unknown): Record<string, unknown> | undefined {
  return typeof value === 'object' && value !== null
    ? (value as Record<string, unknown>)
    : undefined
}

function entityId(record: Record<string, unknown>): string | undefined {
  for (const key of ['id', '_id', 'uuid', 'clipId', 'canvasId', 'anchorId']) {
    const value = record[key]
    if (typeof value === 'string' && value) return value
    if (typeof value === 'number' && Number.isFinite(value)) return String(value)
  }
  return undefined
}

function entityLabel(record: Record<string, unknown>): string | undefined {
  for (const key of ['name', 'title', 'label']) {
    const value = record[key]
    if (typeof value === 'string' && value.trim()) return value.trim()
  }
  return undefined
}

function findEntityLabel(list: readonly unknown[], id: string): string | undefined {
  for (const raw of list) {
    const record = asRecord(raw)
    if (!record) continue
    if (entityId(record) === id) return entityLabel(record) ?? id
  }
  return undefined
}

/** Flattens `project.clips` and `project.tracks[*].clips` into one clip list. */
function collectClips(project: MentionProjectLike): unknown[] {
  const clips: unknown[] = [...(project.clips ?? [])]
  for (const rawTrack of project.tracks ?? []) {
    const track = asRecord(rawTrack)
    if (!track) continue
    const nested = track['clips']
    if (Array.isArray(nested)) clips.push(...nested)
  }
  return clips
}

function findAnchorLabel(clips: readonly unknown[], id: string): string | undefined {
  for (const raw of clips) {
    const record = asRecord(raw)
    if (!record) continue
    const anchors = record['anchors']
    if (!Array.isArray(anchors)) continue
    const label = findEntityLabel(anchors, id)
    if (label) return label
  }
  return undefined
}
