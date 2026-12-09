/** The wall clock is confined to project metadata; no render-path module may reach it. */
import assert from 'node:assert/strict';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import path from 'node:path';
import { describe, it } from 'node:test';
import { fileURLToPath } from 'node:url';
import { isoNow } from '../src/state/wall-clock';

const src = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'src');
const RENDER_DIRS = ['preview', 'timeline', 'inspector', 'design-system'];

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

  it('is imported only by the session controller', () => {
    const importers = files(src)
      .filter((f) => /from '\.{1,2}\/(?:[\w/.-]*\/)?wall-clock'/.test(readFileSync(f, 'utf8')))
      .map((f) => path.relative(src, f));
    assert.deepEqual(importers, ['state/session.ts']);
    for (const dir of RENDER_DIRS) for (const f of files(path.join(src, dir))) assert.doesNotMatch(readFileSync(f, 'utf8'), /from '[^']*wall-clock'|Intl\.DateTimeFormat\(/, f);
  });
});
