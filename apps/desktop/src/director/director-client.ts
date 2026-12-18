/**
 * Concrete implementations of the desktop "director" (AI edit planning) client.
 *
 * - `TauriDirectorClient` forwards every call to the Rust backend through the
 *   Tauri command bridge and receives streamed turn updates from the
 *   `nle://director-turn` event channel.
 * - `MockDirectorClient` is a dependency-free, in-memory simulation that never
 *   leaves the renderer. It is used when no backend is available (tests, story
 *   book style previews, offline UI work).
 *
 * Both satisfy `DirectorClient` from `./types`.
 */

import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

import type {
  DirectorBeat,
  DirectorClient,
  DirectorConfig,
  DirectorConfigUpdate,
  DirectorPreviewFrame,
  DirectorProposal,
  DirectorTurn,
  PromptReference,
} from './types'

/** Event channel the backend uses to push turn snapshots to the renderer. */
const TURN_EVENT = 'nle://director-turn'

/** Fail-closed code for an undo whose turn end revision is no longer the head. */
const UNDO_CONFLICT_CODE = 'DIRECTOR_TURN_UNDO_CONFLICT'

/** Command names exposed by the Rust director backend. */
const COMMAND = {
  getConfig: 'director_get_config',
  setConfig: 'director_set_config',
  testConnection: 'director_test_connection',
  listTurns: 'director_list_turns',
  startTurn: 'director_start_turn',
  stopTurn: 'director_stop_turn',
  approveTurn: 'director_approve_turn',
  rejectTurn: 'director_reject_turn',
  undoTurn: 'director_undo_turn',
} as const

export class TauriDirectorClient implements DirectorClient {
  getConfig(): Promise<DirectorConfig> {
    return invoke<DirectorConfig>(COMMAND.getConfig)
  }

  setConfig(update: DirectorConfigUpdate): Promise<DirectorConfig> {
    return invoke<DirectorConfig>(COMMAND.setConfig, { update })
  }

  testConnection(update?: DirectorConfigUpdate): Promise<{ ok: boolean; message: string }> {
    return invoke<{ ok: boolean; message: string }>(COMMAND.testConnection, {
      update: update ?? null,
    })
  }

  listTurns(): Promise<DirectorTurn[]> {
    return invoke<DirectorTurn[]>(COMMAND.listTurns)
  }

  startTurn(input: { prompt: string; references?: PromptReference[] }): Promise<DirectorTurn> {
    return invoke<DirectorTurn>(COMMAND.startTurn, {
      input: { prompt: input.prompt, references: input.references ?? [] },
    })
  }

  stopTurn(turnId: string): Promise<void> {
    return invoke<void>(COMMAND.stopTurn, { turnId })
  }

  approveTurn(turnId: string): Promise<DirectorTurn> {
    return invoke<DirectorTurn>(COMMAND.approveTurn, { turnId })
  }

  rejectTurn(turnId: string, reason?: string): Promise<DirectorTurn> {
    return invoke<DirectorTurn>(COMMAND.rejectTurn, { turnId, reason: reason ?? null })
  }

  undoTurn(turnId: string): Promise<DirectorTurn> {
    return invoke<DirectorTurn>(COMMAND.undoTurn, { turnId })
  }

  subscribe(listener: (turn: DirectorTurn) => void): () => void {
    let disposed = false
    let unlisten: (() => void) | null = null

    void listen<DirectorTurn>(TURN_EVENT, (event) => {
      if (disposed) return
      listener(event.payload)
    })
      .then((fn) => {
        // The caller may have unsubscribed before `listen` resolved.
        if (disposed) {
          fn()
        } else {
          unlisten = fn
        }
      })
      .catch(() => {
        // Event bridge unavailable (e.g. running outside Tauri): nothing to clean up.
      })

    return () => {
      if (disposed) return
      disposed = true
      unlisten?.()
      unlisten = null
    }
  }
}

// ---------------------------------------------------------------------------
// Mock implementation
// ---------------------------------------------------------------------------

function cloneTurn(turn: DirectorTurn): DirectorTurn {
  return JSON.parse(JSON.stringify(turn)) as DirectorTurn
}

function truncate(text: string, max: number): string {
  const trimmed = text.trim()
  return trimmed.length > max ? `${trimmed.slice(0, max)}…` : trimmed
}

export class MockDirectorClient implements DirectorClient {
  private config: DirectorConfig = {
    channel: 'openai',
    baseUrl: 'https://api.openai.com/v1',
    model: 'gpt-4o-mini',
    cliAgent: 'codex',
    hasApiKey: false,
  }

  private turns: DirectorTurn[] = []
  private readonly timers = new Map<string, Array<ReturnType<typeof setTimeout>>>()
  private readonly listeners = new Set<(turn: DirectorTurn) => void>()

  private sequence = 0
  private revision = 0

  /** `latencyMs` is the base delay used to fake streaming assistant output. */
  constructor(private readonly latencyMs = 40) {}

  async getConfig(): Promise<DirectorConfig> {
    return { ...this.config }
  }

  async setConfig(update: DirectorConfigUpdate): Promise<DirectorConfig> {
    this.config = {
      channel: update.channel,
      baseUrl: update.baseUrl,
      model: update.model,
      cliAgent: update.cliAgent,
      hasApiKey:
        update.apiKey === undefined ? this.config.hasApiKey : update.apiKey.trim().length > 0,
    }
    return { ...this.config }
  }

  async testConnection(update?: DirectorConfigUpdate): Promise<{ ok: boolean; message: string }> {
    const candidate = this.candidateConfig(update)
    if (candidate.channel === 'cli') {
      return { ok: true, message: `Mock 连接正常：本地 CLI (${candidate.cliAgent})` }
    }
    const key = candidate.hasApiKey ? '' : '（未提供 API Key）'
    return { ok: true, message: `Mock 连接正常：${candidate.baseUrl} · ${candidate.model}${key}` }
  }

  async listTurns(): Promise<DirectorTurn[]> {
    return this.turns.map(cloneTurn)
  }

  async startTurn(input: { prompt: string; references?: PromptReference[] }): Promise<DirectorTurn> {
    const turn: DirectorTurn = {
      turnId: `mock-turn-${++this.sequence}`,
      userPrompt: input.prompt,
      references: input.references ?? [],
      assistantText: '',
      status: 'streaming',
      turnStartRevision: this.revision,
      events: [],
    }
    this.turns.push(turn)
    this.record(turn, 'turn_started', {
      prompt: turn.userPrompt,
      references: turn.references.length,
    })
    this.emit(turn)

    this.schedule(
      turn.turnId,
      () => {
        if (turn.status !== 'streaming') return
        const delta = '正在规划镜头顺序…'
        turn.assistantText += delta
        this.record(turn, 'assistant_delta', { text: delta })
        this.emit(turn)
      },
      this.latencyMs,
    )

    this.schedule(
      turn.turnId,
      () => {
        if (turn.status !== 'streaming') return
        const delta = '\n已生成剪辑方案，等待确认。'
        turn.assistantText += delta
        this.record(turn, 'assistant_delta', { text: delta })
        turn.proposal = this.buildProposal(turn)
        turn.status = 'proposal_ready'
        this.record(turn, 'proposal_ready', { proposalHash: turn.proposal.proposalHash })
        this.emit(turn)
      },
      this.latencyMs * 3,
    )

    return cloneTurn(turn)
  }

  async stopTurn(turnId: string): Promise<void> {
    const turn = this.requireTurn(turnId)
    this.cancelTimers(turnId)
    if (turn.status !== 'streaming') return
    turn.status = 'aborted'
    this.record(turn, 'turn_aborted', {})
    this.emit(turn)
  }

  async approveTurn(turnId: string): Promise<DirectorTurn> {
    const turn = this.requireTurn(turnId)
    this.cancelTimers(turnId)
    if (turn.status !== 'proposal_ready') {
      throw new Error(`consent required: turn ${turnId} is ${turn.status}`)
    }
    this.revision += 1
    turn.status = 'applied'
    turn.turnEndRevision = this.revision
    turn.changeSummary = {
      modifiedClips: [`mock-clip-${this.sequence}`],
      addedClips: [],
      removedClips: [],
      canvases: [],
      preservedOverrides: turn.references.filter((ref) => ref.approved).length,
    }
    this.record(turn, 'turn_applied', { revision: this.revision })
    this.emit(turn)
    return cloneTurn(turn)
  }

  async rejectTurn(turnId: string, reason?: string): Promise<DirectorTurn> {
    const turn = this.requireTurn(turnId)
    this.cancelTimers(turnId)
    turn.status = 'rejected'
    this.record(turn, 'turn_rejected', { reason: reason ?? null })
    this.emit(turn)
    return cloneTurn(turn)
  }

  async undoTurn(turnId: string): Promise<DirectorTurn> {
    const turn = this.requireTurn(turnId)
    this.cancelTimers(turnId)
    if (turn.status !== 'applied') {
      throw new Error(`cannot undo: turn ${turnId} is ${turn.status}`)
    }
    if (this.revision !== turn.turnEndRevision) {
      // Fail closed: the project moved past this turn's end revision, so the
      // undo would clobber later edits. The turn itself stays `applied`.
      throw new Error(
        `${UNDO_CONFLICT_CODE}: cannot undo turn ${turnId} (turn ended at revision ${turn.turnEndRevision}, current revision is ${this.revision})`,
      )
    }
    this.revision += 1
    turn.status = 'undone'
    this.record(turn, 'turn_undone', {
      revision: this.revision,
      restoredRevision: turn.turnStartRevision ?? null,
    })
    this.emit(turn)
    return cloneTurn(turn)
  }

  subscribe(listener: (turn: DirectorTurn) => void): () => void {
    this.listeners.add(listener)
    return () => {
      this.listeners.delete(listener)
    }
  }

  // -- internals ------------------------------------------------------------

  private candidateConfig(update?: DirectorConfigUpdate): DirectorConfig {
    if (!update) return this.config
    return {
      channel: update.channel,
      baseUrl: update.baseUrl,
      model: update.model,
      cliAgent: update.cliAgent,
      hasApiKey:
        update.apiKey === undefined ? this.config.hasApiKey : update.apiKey.trim().length > 0,
    }
  }

  private buildProposal(turn: DirectorTurn): DirectorProposal {
    const cue = truncate(turn.userPrompt, 24) || '开场'
    const beats: DirectorBeat[] = [
      {
        timeMicros: 0,
        endMicros: 2_000_000,
        spokenCue: cue,
        visualAction: '保留原始开场镜头，作为上下文锚点。',
        label: '开场',
      },
      {
        timeMicros: 2_000_000,
        endMicros: 4_500_000,
        spokenCue: '推进叙事节奏',
        visualAction: '压缩冗余停顿，切入关键动作。',
        label: '推进',
      },
      {
        timeMicros: 4_500_000,
        endMicros: 6_000_000,
        spokenCue: '收束',
        visualAction: '收尾定格并淡出。',
        label: '收束',
      },
    ]

    const commands = beats.map((beat, index) => ({
      kind: 'trim',
      target: { beatIndex: index },
      range: { startMicros: beat.timeMicros, endMicros: beat.endMicros },
    }))

    const previews: DirectorPreviewFrame[] = beats.map((beat, index) => ({
      timeMicros: Math.round((beat.timeMicros + beat.endMicros) / 2),
      path: `mock://previews/${turn.turnId}/${index}.jpg`,
    }))

    return {
      proposalHash: `mock-${turn.turnId}-${beats.length}`,
      title: 'Mock 剪辑方案',
      summary: `按 “${truncate(turn.userPrompt, 32)}” 生成 ${beats.length} 个节拍。`,
      beats,
      commands,
      previews,
    }
  }

  private requireTurn(turnId: string): DirectorTurn {
    const turn = this.turns.find((candidate) => candidate.turnId === turnId)
    if (!turn) throw new Error(`unknown turn: ${turnId}`)
    return turn
  }

  private schedule(turnId: string, fn: () => void, delay: number): void {
    const timer = setTimeout(() => {
      const pending = this.timers.get(turnId)
      if (pending) {
        const next = pending.filter((candidate) => candidate !== timer)
        if (next.length === 0) {
          this.timers.delete(turnId)
        } else {
          this.timers.set(turnId, next)
        }
      }
      fn()
    }, delay)
    const pending = this.timers.get(turnId)
    if (pending) {
      pending.push(timer)
    } else {
      this.timers.set(turnId, [timer])
    }
  }

  private cancelTimers(turnId: string): void {
    const pending = this.timers.get(turnId)
    if (!pending) return
    for (const timer of pending) clearTimeout(timer)
    this.timers.delete(turnId)
  }

  private record(turn: DirectorTurn, kind: string, payload: unknown): void {
    turn.events.push({ ts: `turn-${turn.turnId}#${turn.events.length}`, kind, payload })
  }

  private emit(turn: DirectorTurn): void {
    const snapshot = cloneTurn(turn)
    for (const listener of [...this.listeners]) {
      listener(snapshot)
    }
  }
}
