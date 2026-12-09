/**
 * The UI ↔ backend seam. The workbench depends only on this interface, typed by
 * @next-nle/contracts, so swapping the mock for Agent A's Tauri/JSON-RPC
 * backend requires no UI change.
 */
import type { CommandError, EditorCommand, Project } from '@next-nle/contracts';

export type BridgeKind = 'mock' | 'tauri' | 'http';
export type ConnectionState = 'connecting' | 'connected' | 'syncing' | 'offline' | 'error';

export interface BridgeCapabilities {
  /** Probe/import of media files (not in contract v1; mock only until A exposes it). */
  mediaImport: boolean;
  /** Transcode/export jobs (not in contract v1). */
  jobs: boolean;
  /** Backend `motion.preview.frame` (else the in-process shared render entry is used). */
  motionPreview: boolean;
}

export interface BridgeStatus {
  kind: BridgeKind;
  state: ConnectionState;
  contractVersion: string | null;
  serverVersion: string | null;
  revision: number | null;
  message: string | null;
  capabilities: BridgeCapabilities;
  /** Count of commands applied through this bridge in the session. */
  applied: number;
}

export type ApplyResult = { ok: true; revision: number; project: Project } | { ok: false; error: CommandError };

export interface MediaImportRequest {
  name: string;
  sizeBytes: number;
  mime: string;
}

export type JobKind = 'transcode' | 'export';
export type JobState = 'queued' | 'running' | 'done' | 'failed' | 'canceled';

export interface Job {
  id: string;
  kind: JobKind;
  label: string;
  detail: string;
  state: JobState;
  progress: number;
  /** Frames processed / total (for export) or bytes for transcode. */
  done: number;
  total: number;
  message?: string;
}

export interface ExportPreset {
  id: string;
  label: string;
  orientation: '16:9' | '9:16' | '1:1';
  codec: string;
  width: number;
  height: number;
}

export type BridgeEvent = { type: 'status'; status: BridgeStatus } | { type: 'project'; project: Project } | { type: 'jobs'; jobs: Job[] };

export interface EditorBridge {
  readonly kind: BridgeKind;
  connect(): Promise<BridgeStatus>;
  status(): BridgeStatus;
  subscribe(listener: (event: BridgeEvent) => void): () => void;
  getProject(): Promise<Project>;
  /** The only mutation entry point. */
  apply(command: EditorCommand): Promise<ApplyResult>;
  importMedia?(files: MediaImportRequest[], expectedRevision: number): Promise<ApplyResult>;
  jobs?(): Job[];
  startExport?(preset: ExportPreset): Job;
  cancelJob?(id: string): void;
  /** Advance simulated work by n display frames (mock only; real jobs report progress). */
  tick?(frames: number): void;
}

export const NO_CAPABILITIES: BridgeCapabilities = { mediaImport: false, jobs: false, motionPreview: false };
