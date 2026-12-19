/**
 * Double-ESC detection used to stop a running director turn.
 *
 * Derived from the OpenFilm project's `esc-stop.ts`.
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

/** Maximum delay between two ESC presses for them to count as a double press. */
export const ESC_AGAIN_MS = 1000

let lastEscAt: number | null = null

/**
 * Records one ESC press and reports whether it completes a double press,
 * i.e. whether the previous press happened within {@link ESC_AGAIN_MS}.
 */
export function escTaken(now: number = 0): boolean {
  const previous = lastEscAt
  lastEscAt = now
  if (previous === null) return false
  return now - previous <= ESC_AGAIN_MS
}

export interface EscLikeEvent {
  key?: string
  repeat?: boolean
  /** Event timestamp supplied by the host (e.g. `KeyboardEvent.timeStamp`). */
  timeStamp?: number
  preventDefault?: () => void
  stopPropagation?: () => void
}

/**
 * Builds a keydown handler that calls `onStop` only when ESC is pressed twice
 * in quick succession. The handler returns `true` when it consumed the event.
 */
export function escStopper(
  onStop: () => void,
  clock?: () => number,
): (event?: EscLikeEvent) => boolean {
  return (event?: EscLikeEvent): boolean => {
    if (event?.repeat) return false
    const now = clock ? clock() : typeof event?.timeStamp === 'number' ? event.timeStamp : 0
    if (!escTaken(now)) return false
    event?.preventDefault?.()
    event?.stopPropagation?.()
    onStop()
    return true
  }
}
