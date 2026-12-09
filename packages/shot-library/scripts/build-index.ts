/**
 * Generates shot-library.json (the published semantic index) from the TypeScript
 * definitions. `--check` fails if the committed JSON is stale.
 */
import { readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { buildShotLibrary } from '../src/library';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const target = path.join(root, 'shot-library.json');
const content = `${JSON.stringify(buildShotLibrary(), null, 2)}\n`;

if (process.argv.includes('--check')) {
  const current = await readFile(target, 'utf8');
  if (current !== content) {
    console.error('shot-library.json is stale. Run: npm run build:index --workspace @next-nle/shot-library');
    process.exit(1);
  }
  console.log('shot-library.json is up to date.');
} else {
  await writeFile(target, content, 'utf8');
  console.log(`Wrote ${path.relative(process.cwd(), target)} (${buildShotLibrary().shots.length} shots).`);
}
