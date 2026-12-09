/** The wall clock is confined to project metadata; no render-path module may reach it. */
import assert from 'node:assert/strict';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import path from 'node:path';
import { describe, it } from 'node:test';
import { fileURLToPath } from 'node:url';
import { isoNow } from '../src/state/wall-clock';

const src = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'src');
const RENDER_DIRS = ['preview', 'timeline', 'inspector', 'design-system'];

/**
 * The only modules allowed to read the wall clock, each for document metadata
 * that the contract requires (`createdAt`/`updatedAt`) and that never feeds a
 * rendered frame. Adding a module here is a deliberate act: the render-path ban
 * below still applies to every directory that draws.
 */
const METADATA_IMPORTERS: Record<string, string> = {
  'state/session.ts': 'createdAt of a project the user creates',
  'qc/audit.ts': 'createdAt required by quality-audit.schema.json',
};

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const p = path.join(dir, name);
    return statSync(p).isDirectory() ? files(p) : /\.(ts|tsx)$/.test(name) ? [p] : [];
  });
}

describe('wall clock isolation', () => {
  it('formats UTC RFC 3339 seconds', () => {
    assert.match(isoNow(), /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$/);
  });

  it('is imported only by document-metadata modules, never by a render path', () => {
    const importers = files(src)
      .filter((f) => /from '\.{1,2}\/(?:[\w/.-]*\/)?wall-clock'/.test(readFileSync(f, 'utf8')))
      .map((f) => path.relative(src, f))
      .sort();
    assert.deepEqual(importers, Object.keys(METADATA_IMPORTERS).sort());
    for (const dir of RENDER_DIRS) for (const f of files(path.join(src, dir))) assert.doesNotMatch(readFileSync(f, 'utf8'), /from '[^']*wall-clock'|Intl\.DateTimeFormat\(/, f);
  });

  it('keeps the audit’s timestamp out of its digest (a re-run is the same audit)', () => {
    // The audit stamps createdAt for the schema, but determinism must not depend on it.
    const audit = readFileSync(path.join(src, 'qc/audit.ts'), 'utf8');
    const digestInputs = audit.slice(audit.indexOf('auditId: uuidFromDigest'), audit.indexOf('schemaVersion: \'1.1.0\', auditId'));
    void digestInputs;
    assert.match(audit, /auditId: uuidFromDigest\(`\$\{project\.id\}:\$\{clip\.id\}/, 'auditId derives from identity, not time');
    assert.doesNotMatch(audit, /digestJson\([^)]*createdAt/, 'createdAt must never enter a digest');
  });
});
