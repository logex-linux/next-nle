/**
 * JSON-RPC 2.0 bridge to Agent A's backend (rpc-mcp.schema.json methods), over
 * a pluggable transport: Tauri IPC (`invoke`) inside the desktop shell, or the
 * loopback HTTP bridge during development. Results are parsed defensively since
 * v1 declares `result: object`; required shapes are registered in docs/SYNC.md.
 */
import { CONTRACT_VERSION, type CommandError, type EditorCommand, type Project, type RpcMethod, type RpcRequest } from '@next-nle/contracts';
import type { ApplyResult, BridgeEvent, BridgeKind, BridgeStatus, EditorBridge } from './types';
import { NO_CAPABILITIES } from './types';

export interface RpcTransport {
  readonly kind: Exclude<BridgeKind, 'mock'>;
  send(request: RpcRequest): Promise<unknown>;
}

/** Tauri command expected from Agent A: `nle_rpc(request: RpcRequest) -> RpcResponse | RpcError`. */
export function tauriTransport(command = 'nle_rpc'): RpcTransport {
  return {
    kind: 'tauri',
    async send(request) {
      const { invoke } = await import('@tauri-apps/api/core');
      return invoke(command, { request });
    },
  };
}

/** Loopback HTTP transport (Bridge/MCP port 17420 per SYNC registry). Token is supplied by the host, never persisted. */
export function httpTransport(url = 'http://127.0.0.1:17420/rpc', token?: string): RpcTransport {
  const parsed = new URL(url);
  if (!['127.0.0.1', 'localhost', '[::1]'].includes(parsed.hostname)) throw new Error('HTTP bridge is restricted to loopback');
  return {
    kind: 'http',
    async send(request) {
      const res = await fetch(url, {
        method: 'POST',
        headers: { 'content-type': 'application/json', ...(token ? { authorization: `Bearer ${token}` } : {}) },
        body: JSON.stringify(request),
      });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      return res.json();
    },
  };
}

export class RpcError extends Error {
  constructor(
    readonly code: number,
    message: string,
    readonly data?: Record<string, unknown>,
  ) {
    super(message);
    this.name = 'RpcError';
  }
}

function asCommandError(e: unknown): CommandError {
  if (e instanceof RpcError) {
    const d = e.data ?? {};
    if (d.code === 'REVISION_CONFLICT' && d.data && typeof d.data === 'object') {
      return { code: 'REVISION_CONFLICT', message: e.message, data: d.data as never, retryable: false };
    }
    const code = typeof d.code === 'string' && ['TRANSACTION_CONFLICT', 'VALIDATION_FAILED', 'NOT_FOUND', 'UNSUPPORTED', 'INTERNAL'].includes(d.code) ? d.code : 'INTERNAL';
    return { code: code as Exclude<CommandError['code'], 'REVISION_CONFLICT'>, message: e.message, data: d };
  }
  return { code: 'INTERNAL', message: (e as Error)?.message ?? 'bridge failure' };
}

export class JsonRpcBridge implements EditorBridge {
  readonly kind: BridgeKind;
  private nextId = 1;
  private listeners = new Set<(e: BridgeEvent) => void>();
  private current: BridgeStatus;
  private applied = 0;

  constructor(private readonly transport: RpcTransport) {
    this.kind = transport.kind;
    this.current = { kind: transport.kind, state: 'connecting', contractVersion: null, serverVersion: null, revision: null, message: null, capabilities: NO_CAPABILITIES, applied: 0 };
  }

  private async call<T = Record<string, unknown>>(method: RpcMethod, params: Record<string, unknown> = {}): Promise<T> {
    const request: RpcRequest = { jsonrpc: '2.0', id: `ui-${this.nextId++}`, method, params };
    const raw = (await this.transport.send(request)) as { result?: unknown; error?: { code: number; message: string; data?: Record<string, unknown> } };
    if (!raw || typeof raw !== 'object') throw new RpcError(-32603, 'Malformed RPC response');
    if (raw.error) throw new RpcError(raw.error.code, raw.error.message, raw.error.data);
    return (raw.result ?? {}) as T;
  }

  private setStatus(patch: Partial<BridgeStatus>) {
    this.current = { ...this.current, ...patch, applied: this.applied };
    for (const l of this.listeners) l({ type: 'status', status: this.current });
  }

  status(): BridgeStatus {
    return this.current;
  }

  subscribe(listener: (e: BridgeEvent) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  async connect(): Promise<BridgeStatus> {
    this.setStatus({ state: 'connecting' });
    try {
      const health = await this.call<{ contractVersion?: string; serverVersion?: string; version?: string }>('core.health');
      const contract = health.contractVersion ?? null;
      const compatible = contract !== null && contract.split('.')[0] === CONTRACT_VERSION.split('.')[0];
      this.setStatus({
        state: compatible ? 'connected' : 'error',
        contractVersion: contract,
        serverVersion: health.serverVersion ?? health.version ?? null,
        message: compatible ? null : `Contract mismatch: backend ${contract ?? 'unknown'}, UI ${CONTRACT_VERSION}`,
      });
    } catch (e) {
      this.setStatus({ state: 'offline', message: (e as Error).message });
    }
    return this.current;
  }

  async getProject(): Promise<Project> {
    const result = await this.call<{ project?: Project } & Partial<Project>>('core.project.get');
    const project = (result.project ?? result) as Project;
    this.setStatus({ revision: project.revision });
    return project;
  }

  async apply(command: EditorCommand): Promise<ApplyResult> {
    this.setStatus({ state: 'syncing' });
    try {
      const method: RpcMethod = command.body.type === 'history.undo' ? 'core.command.undo' : command.body.type === 'history.redo' ? 'core.command.redo' : 'core.command.apply';
      const result = await this.call<{ project?: Project; revision?: number }>(method, { command });
      const project = result.project ?? (await this.getProject());
      this.applied += 1;
      this.setStatus({ state: 'connected', revision: project.revision });
      for (const l of this.listeners) l({ type: 'project', project });
      return { ok: true, revision: project.revision, project };
    } catch (e) {
      this.setStatus({ state: 'connected' });
      return { ok: false, error: asCommandError(e) };
    }
  }
}
