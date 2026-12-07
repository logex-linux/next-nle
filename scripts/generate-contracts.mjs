import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { compileFromFile } from 'json-schema-to-typescript';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const checkOnly = process.argv.includes('--check');
const contracts = [
  ['project.schema.json', 'project.ts'],
  ['command.schema.json', 'command.ts'],
  ['rpc-mcp.schema.json', 'rpc_mcp.ts'],
  ['shot-library.schema.json', 'shot_library.ts'],
  ['quality-audit.schema.json', 'quality_audit.ts'],
];
const banner = `/* eslint-disable */\n/**\n * AUTO-GENERATED from packages/contracts/schemas. Do not edit by hand.\n * Run npm run contracts:generate after an approved schema change.\n */\n\n`;
const tempRoot = await mkdtemp(path.join(tmpdir(), 'next-nle-contracts-'));

try {
  for (const [schemaName, outputName] of contracts) {
    const schemaPath = path.join(root, 'packages/contracts/schemas', schemaName);
    const outputPath = path.join(root, 'packages/contracts/src/generated', outputName);
    const generated = await compileFromFile(schemaPath, path.basename(schemaName, '.schema.json'), {
      bannerComment: '',
      unknownAny: true,
      unreachableDefinitions: true,
      maxItems: -1,
      style: {
        singleQuote: true,
        semi: true,
        trailingComma: 'none',
        printWidth: 100,
      },
    });
    const content = `${banner}${generated.trimEnd()}\n`;

    if (checkOnly) {
      const current = await readFile(outputPath, 'utf8');
      if (current !== content) {
        throw new Error(`Generated contract is stale: ${path.relative(root, outputPath)}. Run npm run contracts:generate.`);
      }
      console.log(`up-to-date ${path.relative(root, outputPath)}`);
    } else {
      await writeFile(path.join(tempRoot, outputName), content, 'utf8');
      await writeFile(outputPath, content, 'utf8');
      console.log(`generated ${path.relative(root, outputPath)}`);
    }
  }
} finally {
  await rm(tempRoot, { recursive: true, force: true });
}
