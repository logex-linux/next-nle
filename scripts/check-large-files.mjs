import { execFileSync } from 'node:child_process';
import { statSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const limitBytes = 10 * 1024 * 1024;
const files = execFileSync('git', ['ls-files', '-z', '--cached', '--others', '--exclude-standard'], {
  cwd: root,
  encoding: 'utf8',
})
  .split('\0')
  .filter(Boolean);

const violations = [];
for (const file of files) {
  const absolute = path.join(root, file);
  let size;
  try {
    size = statSync(absolute).size;
  } catch {
    continue;
  }
  if (size > limitBytes) violations.push({ file, size });
}

if (violations.length > 0) {
  for (const { file, size } of violations) {
    console.error(`Large file blocked (${(size / 1024 / 1024).toFixed(2)} MiB): ${file}`);
  }
  process.exit(1);
}
console.log(`Large-file check passed: ${files.length} candidate files, limit 10 MiB.`);
