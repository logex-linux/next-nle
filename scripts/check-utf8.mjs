import { readdir, readFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const ignoredDirs = new Set(['.git', 'node_modules', 'target', 'dist', '.vite', 'coverage']);
const binaryExtensions = new Set(['.png', '.jpg', '.jpeg', '.gif', '.webp', '.ico', '.icns', '.mp4', '.mov', '.wav', '.mp3', '.pdf', '.woff', '.woff2', '.ttf', '.otf']);
const binaryNames = new Set(['nle-vision-helper']);
const decoder = new TextDecoder('utf-8', { fatal: true });
let checked = 0;

async function walk(dir) {
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    if (entry.isDirectory()) {
      if (!ignoredDirs.has(entry.name)) await walk(path.join(dir, entry.name));
      continue;
    }
    if (!entry.isFile()) continue;
    const filePath = path.join(dir, entry.name);
    if (binaryExtensions.has(path.extname(entry.name).toLowerCase()) || binaryNames.has(entry.name)) continue;
    const bytes = await readFile(filePath);
    try {
      decoder.decode(bytes);
    } catch {
      throw new Error(`File is not valid UTF-8: ${path.relative(root, filePath)}`);
    }
    checked += 1;
  }
}

await walk(root);
console.log(`UTF-8 check passed for ${checked} text files.`);
