/**
 * Bounded, read-only record of the actual `nle://revision` events the shell
 * emitted. Nothing here mutates the session: it only keeps the newest public
 * fields so the acceptance receipt can show the real payload that arrived.
 */
export interface RevisionEntry {
  projectId: string;
  revision: number;
  commandId: string | null;
  reason: string | null;
}

/** Oldest entries are dropped; the log never grows without bound. */
export const REVISION_LOG_LIMIT = 8;

let entries: RevisionEntry[] = [];

/** Keeps only validated public fields; anything malformed is dropped, never guessed. */
export function recordRevisionEvent(payload: unknown): void {
  if (typeof payload !== 'object' || payload === null) return;
  const { projectId, revision, commandId, reason } = payload as Record<string, unknown>;
  if (typeof projectId !== 'string' || projectId.length === 0) return;
  if (typeof revision !== 'number' || !Number.isInteger(revision) || revision < 0) return;
  const entry: RevisionEntry = {
    projectId,
    revision,
    commandId: typeof commandId === 'string' && commandId.length > 0 ? commandId : null,
    reason: typeof reason === 'string' && reason.length > 0 ? reason : null,
  };
  entries = [...entries.slice(-(REVISION_LOG_LIMIT - 1)), entry];
}

export function readRevisionLog(): readonly RevisionEntry[] {
  return entries.map((e) => ({ ...e }));
}

/**
 * The frozen, project-filtered view a completed run carries into its receipt:
 * only the events that actually arrived for that project, copied at the moment
 * the run completed. Later events never rewrite an already displayed receipt.
 */
export function freezeRevisionLog(projectId: string): readonly RevisionEntry[] {
  if (typeof projectId !== 'string' || projectId.length === 0) return [];
  return entries.filter((e) => e.projectId === projectId).map((e) => ({ ...e }));
}

export function clearRevisionLog(): void {
  entries = [];
}

/**
 * Separate app-level listener on the real shell event channel. It never emits
 * anything and never touches the bridge's own subscription; when the channel is
 * unavailable nothing is recorded.
 */
export async function subscribeRevisionLog(): Promise<() => void> {
  try {
    const { listen } = await import('@tauri-apps/api/event');
    const unlisten = await listen('nle://revision', (event: { payload?: unknown }) => recordRevisionEvent(event?.payload));
    return () => {
      try {
        void unlisten();
      } catch {
        // Unsubscribing must never surface.
      }
    };
  } catch {
    return () => {};
  }
}
