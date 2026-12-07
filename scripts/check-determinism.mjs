import { readdir, readFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const scanRoots = [
  'packages/motion-engine/src',
  'packages/shot-library/src',
  'apps/desktop/src',
];
const banned = [
  ['Math.random', /\bMath\s*\.\s*random\s*\(/],
  ['Date.now', /\bDate\s*\.\s*now\s*\(/],
  ['new Date', /\bnew\s+Date\s*\(/],
  ['performance.now', /\bperformance\s*\.\s*now\s*\(/],
];
let checked = 0;
const violations = [];

async function walk(dir) {
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const filePath = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      await walk(filePath);
      continue;
    }
    if (!entry.isFile() || !/\.(ts|tsx|js|jsx)$/.test(entry.name)) continue;
    const source = await readFile(filePath, 'utf8');
    checked += 1;
    for (const [label, pattern] of banned) {
      if (pattern.test(source)) violations.push(`${path.relative(root, filePath)}: ${label}`);
    }
  }
}

for (const scanRoot of scanRoots) await walk(path.join(root, scanRoot));
if (violations.length > 0) {
  for (const violation of violations) console.error(`Non-deterministic render API blocked: ${violation}`);
  process.exit(1);
}
console.log(`Determinism static check passed for ${checked} render-source files.`);
