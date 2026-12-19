/**
 * Shared types for the desktop "director" (AI edit planning) client.
 *
 * Kept dependency-free so the same definitions can be imported from the main
 * process, the preload bridge and the renderer without pulling in runtime code.
 */

export type DirectorChannel = 'openai' | 'cli'

export type CliAgentKind = 'pi' | 'codex' | 'claude'

export interface DirectorConfig {
  channel: DirectorChannel
  baseUrl: string
  model: string
  cliAgent: CliAgentKind
  hasApiKey: boolean
}

export interface DirectorConfigUpdate {
  channel: DirectorChannel
  baseUrl: string
  model: string
  cliAgent: CliAgentKind
  apiKey?: string
}

export type PromptReferenceKind = 'clip' | 'time' | 'anchor' | 'canvas'

export interface PromptReference {
  id: string
  kind: PromptReferenceKind
  label: string
  detail?: string
  approved?: boolean
  target: Record<string, unknown>
}

export interface DirectorBeat {
  timeMicros: number
  endMicros: number
  spokenCue: string
  visualAction: string
  label?: string
}

export interface DirectorPreviewFrame {
  timeMicros: number
  path: string
  dataUrl?: string
}

export interface DirectorProposal {
  proposalHash: string
  title: string
  summary: string
  beats: DirectorBeat[]
  commands: unknown[]
  previews: DirectorPreviewFrame[]
}

export interface TurnChangeSummary {
  modifiedClips: string[]
  addedClips: string[]
  removedClips: string[]
  canvases: string[]
  preservedOverrides: number
}

export type DirectorTurnStatus =
  | 'streaming'
  | 'proposal_ready'
  | 'applied'
  | 'rejected'
  | 'undone'
  | 'aborted'
  | 'error'

export interface DirectorTurn {
  turnId: string
  userPrompt: string
  references: PromptReference[]
  assistantText: string
  status: DirectorTurnStatus
  proposal?: DirectorProposal
  turnStartRevision?: number
  turnEndRevision?: number
  changeSummary?: TurnChangeSummary
  sessionExpired?: boolean
  error?: { code: string; message: string }
  events: Array<{ ts: string; kind: string; payload: unknown }>
}

export interface DirectorClient {
  getConfig(): Promise<DirectorConfig>
  setConfig(update: DirectorConfigUpdate): Promise<DirectorConfig>
  testConnection(update?: DirectorConfigUpdate): Promise<{ ok: boolean; message: string }>
  listTurns(): Promise<DirectorTurn[]>
  startTurn(input: { prompt: string; references?: PromptReference[] }): Promise<DirectorTurn>
  stopTurn(turnId: string): Promise<void>
  approveTurn(turnId: string): Promise<DirectorTurn>
  rejectTurn(turnId: string, reason?: string): Promise<DirectorTurn>
  undoTurn(turnId: string): Promise<DirectorTurn>
  subscribe(listener: (turn: DirectorTurn) => void): () => void
}
