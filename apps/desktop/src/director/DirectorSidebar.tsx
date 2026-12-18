/**
 * Right-docked, collapsible and resizable "director" panel.
 *
 * Owns the Director turn stream: it loads the current config + turn history,
 * subscribes to live turn updates, and delegates all editing UI to the child
 * components. Double-ESC (see `./esc-stop`) stops a running turn.
 */

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import type {
  CSSProperties,
  KeyboardEvent as ReactKeyboardEvent,
  PointerEvent as ReactPointerEvent,
} from 'react'

import type {
  DirectorClient,
  DirectorConfig,
  DirectorConfigUpdate,
  DirectorTurn,
  PromptReference,
} from './types'
import { PromptEditor } from './PromptEditor'
import { TurnProposalCard } from './TurnProposalCard'
import { TurnLogDialog } from './TurnLogDialog'
import { ConnectionModal } from './ConnectionModal'
import { escStopper } from './esc-stop'
import type { MentionProjectLike } from './prompt-text'
import { COLOR_GRADE_PRESETS, type ColorGradePresetId } from '../inspector/ColorGradePanel'
import {
  formatWebSceneGraphicsLabel,
  WEB_SCENE_V2_RECIPES,
  type WebSceneV2Recipe,
} from '../webscene/model'

export const DIRECTOR_SIDEBAR_MIN_WIDTH = 280
export const DIRECTOR_SIDEBAR_MAX_WIDTH = 480
export const DIRECTOR_SIDEBAR_DEFAULT_WIDTH = 340

/** Width of the rail shown while the panel is collapsed. */
const COLLAPSED_WIDTH = 48
/** Keyboard resize step for the resize handle. */
const RESIZE_STEP = 16
/** Distance from the bottom (px) that still counts as "pinned to bottom". */
const STICK_TO_BOTTOM_THRESHOLD = 48

const BORDER = '1px solid var(--director-border, rgba(127, 127, 127, 0.25))'

export interface DirectorSidebarProps {
  client: DirectorClient
  /** Project context used by the prompt editor for @-mentions. */
  project: MentionProjectLike
  /** Playhead position (micros) used to resolve time mentions. Defaults to 0. */
  playheadMicros?: number
  /** Controlled panel width (px). Falls back to internal state when omitted. */
  width?: number
  onWidthChange?: (width: number) => void
  /** Controlled collapsed state. Falls back to internal state when omitted. */
  collapsed?: boolean
  onCollapsedChange?: (collapsed: boolean) => void
}

function clampWidth(value: number): number {
  if (!Number.isFinite(value)) return DIRECTOR_SIDEBAR_DEFAULT_WIDTH
  return Math.min(
    DIRECTOR_SIDEBAR_MAX_WIDTH,
    Math.max(DIRECTOR_SIDEBAR_MIN_WIDTH, Math.round(value)),
  )
}

function errorMessage(error: unknown): string {
  if (error instanceof Error) return error.message
  if (typeof error === 'string') return error
  return 'Unexpected error'
}

function statusLabel(status: DirectorTurn['status']): string {
  switch (status) {
    case 'streaming':
      return 'Planning…'
    case 'proposal_ready':
      return 'Proposal ready'
    case 'applied':
      return 'Applied'
    case 'rejected':
      return 'Rejected'
    case 'undone':
      return 'Undone'
    case 'aborted':
      return 'Stopped'
    case 'error':
      return 'Error'
    default:
      return status
  }
}

const linkButtonStyle: CSSProperties = {
  appearance: 'none',
  background: 'none',
  border: 'none',
  padding: 0,
  font: 'inherit',
  fontSize: 11,
  opacity: 0.7,
  cursor: 'pointer',
  textDecoration: 'underline',
}

const iconButtonStyle: CSSProperties = {
  appearance: 'none',
  background: 'none',
  border: BORDER,
  borderRadius: 6,
  padding: '2px 8px',
  font: 'inherit',
  fontSize: 12,
  lineHeight: '18px',
  cursor: 'pointer',
}

interface TurnEntryProps {
  turn: DirectorTurn
  onApprove: () => void
  onReject: (reason?: string) => void
  onUndo: () => void
  onShowLog: () => void
}

function TurnEntry({ turn, onApprove, onReject, onUndo, onShowLog }: TurnEntryProps) {
  const summary = turn.changeSummary
  return (
    <li
      data-testid="director-turn"
      data-turn-id={turn.turnId}
      data-status={turn.status}
      style={{
        listStyle: 'none',
        display: 'flex',
        flexDirection: 'column',
        gap: 6,
        padding: '10px 12px',
        borderBottom: BORDER,
      }}
    >
      <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
        <span style={{ fontSize: 11, opacity: 0.7 }}>{statusLabel(turn.status)}</span>
        <span style={{ flex: 1 }} />
        <button
          type="button"
          onClick={onShowLog}
          data-testid="director-turn-log"
          style={linkButtonStyle}
        >
          Log ({turn.events.length})
        </button>
      </div>

      <p style={{ margin: 0, fontSize: 13, whiteSpace: 'pre-wrap' }}>{turn.userPrompt}</p>

      {turn.references.length > 0 ? (
        <div style={{ display: 'flex', flexWrap: 'wrap', gap: 4 }}>
          {turn.references.map((reference) => (
            <span
              key={reference.id}
              title={reference.detail}
              style={{
                fontSize: 11,
                padding: '1px 6px',
                borderRadius: 999,
                border: BORDER,
                opacity: reference.approved === false ? 0.55 : 1,
              }}
            >
              {reference.kind}: {reference.label}
            </span>
          ))}
        </div>
      ) : null}

      {turn.assistantText ? (
        <p style={{ margin: 0, fontSize: 12, lineHeight: 1.5, whiteSpace: 'pre-wrap', opacity: 0.85 }}>
          {turn.assistantText}
        </p>
      ) : null}

      {turn.proposal ? (
        <TurnProposalCard
          turn={turn}
          onApprove={onApprove}
          onReject={onReject}
          onUndo={onUndo}
          onOpenLog={() => onShowLog()}
        />
      ) : null}

      {summary ? (
        <div style={{ fontSize: 11, opacity: 0.75 }}>
          {summary.modifiedClips.length} modified · {summary.addedClips.length} added ·{' '}
          {summary.removedClips.length} removed
          {summary.preservedOverrides > 0
            ? ` · ${summary.preservedOverrides} overrides kept`
            : ''}
        </div>
      ) : null}

      {turn.sessionExpired ? (
        <p style={{ margin: 0, fontSize: 11, opacity: 0.75 }}>
          Session expired — start a new turn to continue.
        </p>
      ) : null}

      {turn.error ? (
        <p style={{ margin: 0, fontSize: 11, color: 'var(--director-danger, #e5484d)' }}>
          {turn.error.code}: {turn.error.message}
        </p>
      ) : null}
    </li>
  )
}

export function DirectorSidebar({
  client,
  project,
  playheadMicros = 0,
  width: widthProp,
  onWidthChange,
  collapsed: collapsedProp,
  onCollapsedChange,
}: DirectorSidebarProps) {
  const [widthState, setWidthState] = useState(() =>
    clampWidth(widthProp ?? DIRECTOR_SIDEBAR_DEFAULT_WIDTH),
  )
  const [collapsedState, setCollapsedState] = useState(collapsedProp ?? false)

  const [turns, setTurns] = useState<DirectorTurn[]>([])
  const [config, setConfig] = useState<DirectorConfig | null>(null)
  const [connection, setConnection] = useState<{ ok: boolean; message: string } | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [actionError, setActionError] = useState<string | null>(null)
  const [starting, setStarting] = useState(false)
  const [connectionOpen, setConnectionOpen] = useState(false)
  const [logTurnId, setLogTurnId] = useState<string | null>(null)
  const [selectedRecipeId, setSelectedRecipeId] = useState<WebSceneV2Recipe['id'] | null>(null)
  const [selectedGradePreset, setSelectedGradePreset] = useState<ColorGradePresetId | ''>('')

  const width = widthProp !== undefined ? clampWidth(widthProp) : widthState
  const collapsed = collapsedProp ?? collapsedState

  const setCollapsed = useCallback(
    (next: boolean) => {
      setCollapsedState(next)
      onCollapsedChange?.(next)
    },
    [onCollapsedChange],
  )

  const turnsRef = useRef<DirectorTurn[]>(turns)
  useEffect(() => {
    turnsRef.current = turns
  }, [turns])

  // Initial load: config + turn history.
  useEffect(() => {
    let cancelled = false
    void (async () => {
      try {
        const [nextConfig, existingTurns] = await Promise.all([
          client.getConfig(),
          client.listTurns(),
        ])
        if (cancelled) return
        setConfig(nextConfig)
        setTurns(existingTurns)
        setLoadError(null)
      } catch (error) {
        if (!cancelled) setLoadError(errorMessage(error))
      }
    })()
    return () => {
      cancelled = true
    }
  }, [client])

  // Live turn updates from the main process.
  useEffect(() => {
    return client.subscribe((updated) => {
      setTurns((previous) => {
        const index = previous.findIndex((turn) => turn.turnId === updated.turnId)
        if (index === -1) return [...previous, updated]
        if (previous[index] === updated) return previous
        const next = previous.slice()
        next[index] = updated
        return next
      })
    })
  }, [client])

  // Connection badge status.
  useEffect(() => {
    let cancelled = false
    setConnection(null)
    void client
      .testConnection()
      .then((result) => {
        if (!cancelled) setConnection(result)
      })
      .catch((error: unknown) => {
        if (!cancelled) setConnection({ ok: false, message: errorMessage(error) })
      })
    return () => {
      cancelled = true
    }
  }, [client, config])

  const streamingTurns = useMemo(
    () => turns.filter((turn) => turn.status === 'streaming'),
    [turns],
  )
  const running = starting || streamingTurns.length > 0

  const stopRunning = useCallback(() => {
    const active = turnsRef.current.filter((turn) => turn.status === 'streaming')
    if (active.length === 0) return
    void Promise.all(
      active.map((turn) => client.stopTurn(turn.turnId).catch(() => undefined)),
    )
  }, [client])

  // Double-ESC stops the running turn.
  useEffect(() => {
    if (!running) return
    const stopper = escStopper(() => {
      stopRunning()
    })
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return
      stopper(event)
    }
    window.addEventListener('keydown', handleKeyDown)
    return () => window.removeEventListener('keydown', handleKeyDown)
  }, [running, stopRunning])

  const handleSubmit = useCallback(
    async (prompt: string, references?: PromptReference[]) => {
      const trimmed = prompt.trim()
      if (!trimmed || running) return
      setActionError(null)
      setStarting(true)
      try {
        const started = await client.startTurn({ prompt: trimmed, references })
        setTurns((previous) => {
          const index = previous.findIndex((turn) => turn.turnId === started.turnId)
          if (index === -1) return [...previous, started]
          const next = previous.slice()
          next[index] = started
          return next
        })
      } catch (error) {
        setActionError(errorMessage(error))
      } finally {
        setStarting(false)
      }
    },
    [client, running],
  )

  const runTurnAction = useCallback(
    async (turnId: string, action: () => Promise<DirectorTurn>) => {
      setActionError(null)
      try {
        const updated = await action()
        setTurns((previous) =>
          previous.map((turn) => (turn.turnId === turnId ? updated : turn)),
        )
      } catch (error) {
        setActionError(errorMessage(error))
      }
    },
    [],
  )

  const saveConfig = useCallback(
    async (update: DirectorConfigUpdate): Promise<void> => {
      const next = await client.setConfig(update)
      setConfig(next)
      setConnectionOpen(false)
    },
    [client],
  )

  // Keep the stream pinned to the newest turn while the user is at the bottom.
  const streamRef = useRef<HTMLDivElement | null>(null)
  const pinnedToBottomRef = useRef(true)

  const handleStreamScroll = useCallback(() => {
    const element = streamRef.current
    if (!element) return
    pinnedToBottomRef.current =
      element.scrollHeight - element.scrollTop - element.clientHeight <
      STICK_TO_BOTTOM_THRESHOLD
  }, [])

  useEffect(() => {
    const element = streamRef.current
    if (!element || !pinnedToBottomRef.current) return
    element.scrollTop = element.scrollHeight
  }, [turns])

  const handleResizePointerDown = useCallback(
    (event: ReactPointerEvent<HTMLDivElement>) => {
      if (event.button !== 0) return
      event.preventDefault()
      const startX = event.clientX
      const startWidth = width
      let latest = startWidth

      const handleMove = (moveEvent: PointerEvent) => {
        // The panel is docked to the right edge: dragging left widens it.
        latest = clampWidth(startWidth + (startX - moveEvent.clientX))
        setWidthState(latest)
      }
      const handleEnd = () => {
        window.removeEventListener('pointermove', handleMove)
        window.removeEventListener('pointerup', handleEnd)
        window.removeEventListener('pointercancel', handleEnd)
        if (latest !== startWidth) onWidthChange?.(latest)
      }

      window.addEventListener('pointermove', handleMove)
      window.addEventListener('pointerup', handleEnd)
      window.addEventListener('pointercancel', handleEnd)
    },
    [onWidthChange, width],
  )

  const handleResizeKeyDown = useCallback(
    (event: ReactKeyboardEvent<HTMLDivElement>) => {
      let next: number
      if (event.key === 'ArrowLeft') next = clampWidth(width + RESIZE_STEP)
      else if (event.key === 'ArrowRight') next = clampWidth(width - RESIZE_STEP)
      else if (event.key === 'Home') next = DIRECTOR_SIDEBAR_MIN_WIDTH
      else if (event.key === 'End') next = DIRECTOR_SIDEBAR_MAX_WIDTH
      else return
      event.preventDefault()
      if (next === width) return
      setWidthState(next)
      onWidthChange?.(next)
    },
    [onWidthChange, width],
  )

  const badgeTone = connection === null ? 'checking' : connection.ok ? 'ok' : 'warn'
  const badgeLabel =
    config === null
      ? 'Not configured'
      : config.channel === 'cli'
        ? `CLI · ${config.cliAgent}`
        : `${config.model || 'OpenAI'}${config.hasApiKey ? '' : ' (no key)'}`

  const selectedRecipe = useMemo(
    () => (selectedRecipeId ? (WEB_SCENE_V2_RECIPES.find((recipe) => recipe.id === selectedRecipeId) ?? null) : null),
    [selectedRecipeId],
  )

  const handlePlanRecipe = useCallback(() => {
    if (running) return
    const parts: string[] = []
    if (selectedRecipe) parts.push(selectedRecipe.promptHint)
    if (selectedGradePreset) {
      const gradeLabel = COLOR_GRADE_PRESETS.find((preset) => preset.id === selectedGradePreset)?.label ?? selectedGradePreset
      parts.push(
        selectedRecipe
          ? `并应用电影调色预设「${gradeLabel}」（${selectedGradePreset}）`
          : `应用电影调色预设「${gradeLabel}」（${selectedGradePreset}）`,
      )
    }
    const composed = parts.join('，')
    if (!composed) return
    void handleSubmit(composed)
    setSelectedRecipeId(null)
    setSelectedGradePreset('')
  }, [handleSubmit, running, selectedGradePreset, selectedRecipe])

  const logTurn = useMemo(
    () => (logTurnId ? (turns.find((turn) => turn.turnId === logTurnId) ?? null) : null),
    [logTurnId, turns],
  )

  return (
    <section
      data-testid="director-sidebar"
      data-collapsed={collapsed ? 'true' : 'false'}
      data-running={running ? 'true' : 'false'}
      style={{
        position: 'relative',
        display: 'flex',
        flexDirection: 'column',
        boxSizing: 'border-box',
        height: '100%',
        width: collapsed ? COLLAPSED_WIDTH : width,
        minWidth: collapsed ? COLLAPSED_WIDTH : DIRECTOR_SIDEBAR_MIN_WIDTH,
        maxWidth: collapsed ? COLLAPSED_WIDTH : DIRECTOR_SIDEBAR_MAX_WIDTH,
        borderLeft: BORDER,
        background: 'var(--director-bg, transparent)',
      }}
    >
      {!collapsed ? (
        <div
          role="separator"
          aria-orientation="vertical"
          aria-label="Resize director panel"
          aria-valuemin={DIRECTOR_SIDEBAR_MIN_WIDTH}
          aria-valuemax={DIRECTOR_SIDEBAR_MAX_WIDTH}
          aria-valuenow={width}
          tabIndex={0}
          data-testid="director-sidebar-resize"
          onPointerDown={handleResizePointerDown}
          onKeyDown={handleResizeKeyDown}
          style={{
            position: 'absolute',
            top: 0,
            left: -3,
            width: 6,
            height: '100%',
            cursor: 'col-resize',
            touchAction: 'none',
          }}
        />
      ) : null}

      {collapsed ? (
        <div
          style={{
            display: 'flex',
            flexDirection: 'column',
            alignItems: 'center',
            gap: 8,
            padding: '10px 0',
          }}
        >
          <button
            type="button"
            onClick={() => setCollapsed(false)}
            aria-label="Expand director panel"
            title="Director"
            data-testid="director-expand"
            style={{ ...iconButtonStyle, padding: '2px 6px' }}
          >
            ‹
          </button>
        </div>
      ) : (
        <>
          <header
            data-testid="director-header"
            style={{
              display: 'flex',
              alignItems: 'center',
              gap: 8,
              padding: '8px 10px',
              borderBottom: BORDER,
            }}
          >
            <span style={{ fontSize: 13, fontWeight: 600 }}>Director</span>
            <span
              data-testid="director-connection-badge"
              data-status={badgeTone}
              title={connection?.message ?? config?.baseUrl ?? ''}
              style={{
                display: 'inline-flex',
                alignItems: 'center',
                gap: 4,
                maxWidth: 150,
                overflow: 'hidden',
                textOverflow: 'ellipsis',
                whiteSpace: 'nowrap',
                fontSize: 11,
                padding: '1px 6px',
                borderRadius: 999,
                border: BORDER,
              }}
            >
              <span
                aria-hidden
                style={{
                  width: 6,
                  height: 6,
                  borderRadius: '50%',
                  background:
                    badgeTone === 'ok'
                      ? 'var(--director-ok, #30a46c)'
                      : badgeTone === 'warn'
                        ? 'var(--director-danger, #e5484d)'
                        : 'var(--director-idle, #9e9e9e)',
                }}
              />
              {badgeLabel}
            </span>
            <span style={{ flex: 1 }} />
            <button
              type="button"
              onClick={() => setConnectionOpen(true)}
              disabled={config === null}
              title={config === null ? 'Config not loaded yet' : undefined}
              data-testid="director-settings"
              style={iconButtonStyle}
            >
              Settings
            </button>
            <button
              type="button"
              onClick={() => setCollapsed(true)}
              aria-label="Collapse director panel"
              title="Collapse"
              data-testid="director-collapse"
              style={iconButtonStyle}
            >
              ›
            </button>
          </header>

          {loadError ? (
            <p
              role="alert"
              style={{
                margin: 0,
                padding: '6px 12px',
                fontSize: 11,
                color: 'var(--director-danger, #e5484d)',
                borderBottom: BORDER,
              }}
            >
              {loadError}
            </p>
          ) : null}

          <div
            ref={streamRef}
            onScroll={handleStreamScroll}
            data-testid="director-turn-stream"
            role="log"
            style={{ flex: 1, minHeight: 0, overflowY: 'auto' }}
          >
            {turns.length === 0 ? (
              <p style={{ margin: 0, padding: '16px 12px', fontSize: 12, opacity: 0.7 }}>
                Describe the edit you want. Mention clips with @ to point at them.
              </p>
            ) : (
              <ul style={{ margin: 0, padding: 0 }}>
                {turns.map((turn) => (
                  <TurnEntry
                    key={turn.turnId}
                    turn={turn}
                    onApprove={() =>
                      void runTurnAction(turn.turnId, () => client.approveTurn(turn.turnId))
                    }
                    onReject={(reason) =>
                      void runTurnAction(turn.turnId, () =>
                        client.rejectTurn(turn.turnId, reason),
                      )
                    }
                    onUndo={() =>
                      void runTurnAction(turn.turnId, () => client.undoTurn(turn.turnId))
                    }
                    onShowLog={() => setLogTurnId(turn.turnId)}
                  />
                ))}
              </ul>
            )}
          </div>

          {actionError ? (
            <p
              role="alert"
              style={{
                margin: 0,
                padding: '6px 12px',
                fontSize: 11,
                color: 'var(--director-danger, #e5484d)',
                borderTop: BORDER,
              }}
            >
              {actionError}
            </p>
          ) : null}

          <footer style={{ borderTop: BORDER, padding: 8, display: 'grid', gap: 8 }}>
            <div
              data-testid="director-recipe-picker"
              style={{ display: 'grid', gap: 5 }}
            >
              <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', fontSize: 10, opacity: 0.78 }}>
                <span>Web Scene v2 配方</span>
                {selectedRecipe ? (
                  <span style={{ fontFamily: 'var(--font-mono, ui-monospace, monospace)' }}>
                    {formatWebSceneGraphicsLabel(selectedRecipe.graphics)}
                  </span>
                ) : null}
              </div>
              <div
                role="group"
                aria-label="Web Scene v2 配方快捷选择"
                style={{ display: 'grid', gridTemplateColumns: 'repeat(2, minmax(0, 1fr))', gap: 4 }}
              >
                {WEB_SCENE_V2_RECIPES.map((recipe) => {
                  const active = selectedRecipeId === recipe.id
                  return (
                    <button
                      key={recipe.id}
                      type="button"
                      data-testid={`director-recipe-${recipe.id}`}
                      aria-pressed={active}
                      disabled={running}
                      title={`${recipe.id} · ${recipe.promptHint}`}
                      onClick={() => setSelectedRecipeId((prev) => (prev === recipe.id ? null : recipe.id))}
                      style={{
                        appearance: 'none',
                        display: 'flex',
                        alignItems: 'center',
                        justifyContent: 'space-between',
                        gap: 4,
                        height: 24,
                        padding: '0 6px',
                        border: active ? '1px solid var(--accent, #5B87FF)' : BORDER,
                        borderRadius: 4,
                        background: active ? 'var(--accent-wash, rgba(91, 135, 255, 0.14))' : 'var(--surface-0, transparent)',
                        color: active ? 'var(--text-1, inherit)' : 'var(--text-2, inherit)',
                        font: 'inherit',
                        fontSize: 10,
                        whiteSpace: 'nowrap',
                        overflow: 'hidden',
                        cursor: running ? 'default' : 'pointer',
                        opacity: running ? 0.45 : 1,
                      }}
                    >
                      <span style={{ overflow: 'hidden', textOverflow: 'ellipsis' }}>{recipe.label}</span>
                      {recipe.graphics === 'webgl' ? (
                        <span style={{ fontSize: 8, fontFamily: 'var(--font-mono, ui-monospace, monospace)', opacity: 0.85 }}>WebGL</span>
                      ) : recipe.graphics === 'canvas2d' ? (
                        <span style={{ fontSize: 8, fontFamily: 'var(--font-mono, ui-monospace, monospace)', opacity: 0.75 }}>2D</span>
                      ) : null}
                    </button>
                  )
                })}
              </div>
              <div style={{ display: 'flex', alignItems: 'center', gap: 4 }}>
                <select
                  aria-label="AI 导演调色预设"
                  data-testid="director-grade-select"
                  value={selectedGradePreset}
                  disabled={running}
                  onChange={(event) => setSelectedGradePreset(event.target.value as ColorGradePresetId | '')}
                  style={{
                    flex: 1,
                    minWidth: 0,
                    height: 24,
                    padding: '0 6px',
                    border: BORDER,
                    borderRadius: 4,
                    background: 'var(--surface-0, transparent)',
                    color: 'var(--text-1, inherit)',
                    font: 'inherit',
                    fontSize: 10,
                  }}
                >
                  <option value="">调色预设（可选）</option>
                  {COLOR_GRADE_PRESETS.map((preset) => (
                    <option key={preset.id} value={preset.id}>
                      {preset.label}
                    </option>
                  ))}
                </select>
                <button
                  type="button"
                  data-testid="director-recipe-submit"
                  disabled={running || (!selectedRecipe && !selectedGradePreset)}
                  onClick={handlePlanRecipe}
                  style={{
                    ...iconButtonStyle,
                    height: 24,
                    padding: '0 8px',
                    fontSize: 10,
                    borderRadius: 4,
                    opacity: running || (!selectedRecipe && !selectedGradePreset) ? 0.45 : 1,
                    cursor: running || (!selectedRecipe && !selectedGradePreset) ? 'default' : 'pointer',
                  }}
                >
                  规划
                </button>
              </div>
            </div>
            <PromptEditor
              project={project}
              playheadMicros={playheadMicros}
              running={running}
              onSubmit={handleSubmit}
              onStop={stopRunning}
            />
          </footer>

          {connectionOpen && config ? (
            <ConnectionModal
              config={config}
              onTest={(update) => client.testConnection(update)}
              onSave={saveConfig}
              onClose={() => setConnectionOpen(false)}
            />
          ) : null}

          {logTurn ? (
            <TurnLogDialog turn={logTurn} onClose={() => setLogTurnId(null)} />
          ) : null}
        </>
      )}
    </section>
  )
}

export default DirectorSidebar
