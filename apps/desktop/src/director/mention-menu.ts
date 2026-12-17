/**
 * `@` mention detection and candidate list for the director composer.
 *
 * Derived from the OpenFilm project's `mention-menu.ts`.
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

import { formatMicros, type MentionProjectLike } from './prompt-text'
import type { PromptReference } from './types'

/** A mention entry: a reference without the `approved` flag (nothing is approved yet). */
export type MentionCandidate = Omit<PromptReference, 'approved'>

export interface MentionTrigger {
  /** Index of the `@` that opened the menu. */
  start: number
  /** Caret position the trigger was detected at. */
  end: number
  /** Text typed between `@` and the caret. */
  query: string
}

const MAX_QUERY_LENGTH = 64

/**
 * Any letter or digit (including CJK, thanks to `\p{L}`/`\p{N}`), plus the few
 * separators that appear in clip and canvas names. Deliberately avoids `\b`,
 * which treats CJK as word characters and breaks `@片段` detection.
 */
const QUERY_CHAR = /^[\p{L}\p{N}_.\-·]$/u

/** ASCII characters that would make a preceding `@` part of an email/identifier. */
const ASCII_WORD = /[A-Za-z0-9._%+-]/

/**
 * Detects an active `@` mention right before `caret`. Returns `null` when the
 * caret is not inside a mention query.
 */
export function matchMentionTrigger(
  text: string,
  caret: number = text.length,
): MentionTrigger | null {
  if (!text) return null
  const end = Math.max(0, Math.min(Math.trunc(caret), text.length))

  let index = end
  while (index > 0 && QUERY_CHAR.test(text.charAt(index - 1))) {
    index -= 1
    if (end - index > MAX_QUERY_LENGTH) return null
  }

  if (index === 0) return null
  if (text.charAt(index - 1) !== '@') return null

  const start = index - 1
  if (start > 0 && ASCII_WORD.test(text.charAt(start - 1))) return null

  return { start, end, query: text.slice(index, end) }
}

/**
 * Builds the full candidate list for a project snapshot: the current playhead
 * time first, then clips (from `project.clips` and `project.tracks[*].clips`),
 * canvases and anchors.
 */
export function buildMentionCandidates(
  project: MentionProjectLike,
  playheadMicros: number,
): MentionCandidate[] {
  const candidates: MentionCandidate[] = []
  const seen = new Set<string>()

  const push = (candidate: MentionCandidate): void => {
    const key = `${candidate.kind}:${candidate.id}`
    if (seen.has(key)) return
    seen.add(key)
    candidates.push(candidate)
  }

  const micros = Number.isFinite(playheadMicros) ? Math.max(0, Math.round(playheadMicros)) : 0
  push({
    id: `playhead:${micros}`,
    kind: 'time',
    label: `播放头 ${formatMicros(micros)}`,
    detail: '当前播放头位置',
    target: { timeMicros: micros },
  })

  const pushClip = (raw: unknown): void => {
    const record = asRecord(raw)
    if (!record) return

    const id = readString(record, ['id', '_id', 'uuid', 'clipId'])
    if (!id) return

    const start = readNumber(record, ['startMicros', 'inMicros'])
    const end = resolveClipEnd(record, start)
    const detail =
      start !== undefined && end !== undefined
        ? `${formatMicros(start)} – ${formatMicros(end)}`
        : readString(record, ['trackName'])

    push({
      id,
      kind: 'clip',
      label: readString(record, ['name', 'title', 'label']) ?? id,
      ...(detail ? { detail } : {}),
      target: { clipId: id },
    })

    for (const anchorRaw of readArray(record, 'anchors')) {
      const anchor = asRecord(anchorRaw)
      if (!anchor) continue
      const anchorId = readString(anchor, ['id', '_id', 'uuid', 'anchorId'])
      if (!anchorId) continue
      const at = readNumber(anchor, ['timeMicros', 'atMicros'])
      push({
        id: anchorId,
        kind: 'anchor',
        label: readString(anchor, ['name', 'title', 'label']) ?? anchorId,
        detail: at !== undefined ? `锚点 ${formatMicros(at)}` : '锚点',
        target: { anchorId, clipId: id },
      })
    }
  }

  // `project.clips` is the flat snapshot shape; `project.tracks[*].clips` is the
  // standard `@next-nle/contracts` Project shape. Both are walked and de-duped.
  for (const raw of project.clips ?? []) pushClip(raw)
  for (const rawTrack of project.tracks ?? []) {
    const track = asRecord(rawTrack)
    if (!track) continue
    for (const raw of readArray(track, 'clips')) pushClip(raw)
  }

  for (const raw of project.canvases ?? []) {
    const record = asRecord(raw)
    if (!record) continue
    const id = readString(record, ['id', '_id', 'uuid', 'canvasId'])
    if (!id) continue
    push({
      id,
      kind: 'canvas',
      label: readString(record, ['name', 'title', 'label']) ?? id,
      detail: '画布',
      target: { canvasId: id },
    })
  }

  for (const raw of project.anchors ?? []) {
    const record = asRecord(raw)
    if (!record) continue
    const id = readString(record, ['id', '_id', 'uuid', 'anchorId'])
    if (!id) continue
    const clipId = readString(record, ['clipId'])
    const at = readNumber(record, ['timeMicros', 'atMicros'])
    push({
      id,
      kind: 'anchor',
      label: readString(record, ['name', 'title', 'label']) ?? id,
      detail: at !== undefined ? `锚点 ${formatMicros(at)}` : '锚点',
      target: { anchorId: id, ...(clipId ? { clipId } : {}) },
    })
  }

  return candidates
}

/** Case-insensitive label/id/detail search, best matches first. */
export function filterMentionCandidates(
  candidates: readonly MentionCandidate[],
  query: string,
  limit = 8,
): MentionCandidate[] {
  const max = Math.max(0, Math.trunc(limit))
  if (max === 0) return []

  const needle = query.trim().toLowerCase()
  if (!needle) return candidates.slice(0, max)

  const scored: Array<{ candidate: MentionCandidate; score: number }> = []
  for (const candidate of candidates) {
    const score = scoreCandidate(candidate, needle)
    if (score > 0) scored.push({ candidate, score })
  }

  scored.sort(
    (a, b) => b.score - a.score || a.candidate.label.localeCompare(b.candidate.label),
  )
  return scored.slice(0, max).map((entry) => entry.candidate)
}

function scoreCandidate(candidate: MentionCandidate, needle: string): number {
  const label = candidate.label.toLowerCase()
  const id = candidate.id.toLowerCase()
  const detail = (candidate.detail ?? '').toLowerCase()

  if (label === needle) return 1000
  if (label.startsWith(needle)) return 900 - Math.min(label.length, 90)
  const labelIndex = label.indexOf(needle)
  if (labelIndex >= 0) return 800 - Math.min(labelIndex, 90)
  if (id === needle) return 700
  if (id.includes(needle)) return 600
  if (detail.includes(needle)) return 500
  if (needle.length > 1 && isSubsequence(needle, label)) return 400
  return 0
}

function isSubsequence(needle: string, haystack: string): boolean {
  let index = 0
  for (const char of haystack) {
    if (char === needle[index]) index += 1
    if (index === needle.length) return true
  }
  return needle.length === 0
}

function asRecord(value: unknown): Record<string, unknown> | undefined {
  return typeof value === 'object' && value !== null
    ? (value as Record<string, unknown>)
    : undefined
}

function readString(record: Record<string, unknown>, keys: readonly string[]): string | undefined {
  for (const key of keys) {
    const value = record[key]
    if (typeof value === 'string' && value.trim()) return value.trim()
  }
  return undefined
}

function readNumber(record: Record<string, unknown>, keys: readonly string[]): number | undefined {
  for (const key of keys) {
    const value = record[key]
    if (typeof value === 'number' && Number.isFinite(value)) return value
  }
  return undefined
}

function readArray(record: Record<string, unknown>, key: string): readonly unknown[] {
  const value = record[key]
  return Array.isArray(value) ? value : []
}

/** Clip end: explicit `endMicros`/`outMicros`, or `start + durationMicros`. */
function resolveClipEnd(
  record: Record<string, unknown>,
  start: number | undefined,
): number | undefined {
  const end = readNumber(record, ['endMicros', 'outMicros'])
  if (end !== undefined) return end
  if (start === undefined) return undefined
  const duration = readNumber(record, ['durationMicros'])
  return duration === undefined ? undefined : start + duration
}
