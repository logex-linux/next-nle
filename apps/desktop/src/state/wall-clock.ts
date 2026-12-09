/**
 * The only wall-clock read in the desktop app: the `createdAt` / `updatedAt`
 * metadata of a project the user creates. Rendering never imports this module
 * (enforced by tests/wall-clock.test.ts); frames stay a pure function of
 * frame/fps/props/viewport/seed/handoff.
 */
export function isoNow(): string {
  const parts = Object.fromEntries(
    new Intl.DateTimeFormat('en-CA', { timeZone: 'UTC', year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', second: '2-digit', hourCycle: 'h23' })
      .formatToParts()
      .map((p) => [p.type, p.value]),
  );
  return `${parts.year}-${parts.month}-${parts.day}T${parts.hour}:${parts.minute}:${parts.second}Z`;
}
