/**
 * M4 Sprint 2A plugin + skill compliance scan (static, read-only).
 *
 * Pins the distribution rules from the frozen design (P1-11) without touching
 * the tree:
 *   1. The four agent plugin declarations are valid JSON, name `next-nle`, and
 *      use only whitelisted fields (no upstream brand, domain, logo or invented
 *      homepage / privacy / terms URL).
 *   2. No string value anywhere in those manifests names the upstream project
 *      or one of its assets.
 *   3. The director skill and its QC checklist carry the MIT attribution line,
 *      the required section vocabulary, and no upstream brand domain.
 *   4. THIRD_PARTY_NOTICES.md carries the complete upstream MIT notice and the
 *      derived-file list.
 */
import assert from 'node:assert/strict';
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs';
import path from 'node:path';
import { describe, it } from 'node:test';
import { fileURLToPath } from 'node:url';

const testsDir = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(testsDir, '..', '..', '..');

const CLAUDE_PLUGIN = '.claude-plugin/plugin.json';
const CLAUDE_MARKETPLACE = '.claude-plugin/marketplace.json';
const CODEX_PLUGIN = '.codex-plugin/plugin.json';
const AGENTS_MARKETPLACE = '.agents/plugins/marketplace.json';
const MANIFESTS = [CLAUDE_PLUGIN, CLAUDE_MARKETPLACE, CODEX_PLUGIN, AGENTS_MARKETPLACE] as const;

const SKILL_DIR = 'skills/vibe-motion-director';
const SKILL_FILE = `${SKILL_DIR}/SKILL.md`;
const CHECKLIST_FILE = `${SKILL_DIR}/qc-checklist.md`;
const SKILL_FILES = [SKILL_FILE, CHECKLIST_FILE] as const;

const NOTICES = 'THIRD_PARTY_NOTICES.md';

/** Strings that must never appear in a shipped manifest, case-insensitively. */
const BANNED_MANIFEST_TOKENS = ['openfilm', 'dev.openfilm', 'openfilm.dev', 'icon.png', 'logo'];

/** Keys the upstream declarations carried that next-nle must not ship. */
const BANNED_MANIFEST_KEYS = new Set([
  'logo',
  'icon',
  'homepage',
  'repository',
  'privacyPolicyUrl',
  'termsOfServiceUrl',
  'websiteUrl',
]);

const ALLOWED_KEYS: Record<string, { top: readonly string[]; nested: Record<string, readonly string[]> }> = {
  [CLAUDE_PLUGIN]: {
    top: ['name', 'description', 'author', 'keywords', 'version'],
    nested: { author: ['name'] },
  },
  [CLAUDE_MARKETPLACE]: {
    top: ['name', 'owner', 'description', 'plugins'],
    nested: { owner: ['name'], 'plugins[]': ['name', 'source', 'description'] },
  },
  [CODEX_PLUGIN]: {
    top: ['name', 'description', 'author', 'keywords', 'skills', 'interface'],
    nested: {
      author: ['name'],
      interface: ['displayName', 'shortDescription', 'category', 'developerName'],
    },
  },
  [AGENTS_MARKETPLACE]: {
    top: ['name', 'plugins'],
    nested: {
      'plugins[]': ['name', 'source', 'policy', 'category'],
      'plugins[].source': ['source', 'path'],
      'plugins[].policy': ['installation', 'authentication'],
    },
  },
};

/** Section vocabulary the director skill and its checklist must both carry. */
const REQUIRED_SKILL_KEYWORDS = [
  'window.nleScene',
  'frame(t, ctx)',
  'hybrid_aroll_package',
  'evidenceDomain',
  'plate',
  'WEB_SCENE_NONDETERMINISTIC',
  'WEB_SCENE_NETWORK_BLOCKED',
  'WEB_SCENE_CONSOLE_ERROR',
  'WEB_SCENE_TEXT_OVERFLOW',
  'data-nle-id',
  'waveform',
  'TRACKING_RECOMPILE_REQUIRED',
  'admissionId',
] as const;

const ATTRIBUTION = 'Adapted in part from OpenFilm (MIT License, Copyright (c) 2026 OpenFilm contributors); see THIRD_PARTY_NOTICES.md.';

/** Domains / assets of the upstream project that may never leak into a skill. */
const BANNED_SKILL_PATTERNS = [/openfilm\.dev/i, /dev\.openfilm/i, /github\.com\/openfilm/i, /icon\.png/i, /npx\s+-y\s+openfilm/i] as const;

const NOTICE_REQUIRED = [
  'MIT License',
  'Copyright (c) 2026 OpenFilm contributors',
  'Permission is hereby granted',
  'THE SOFTWARE IS PROVIDED "AS IS"',
  'scripts/web-scene-render.mjs',
  'crates/nle-media/src/web_scene.rs',
  'skills/vibe-motion-director/SKILL.md',
  '.codex-plugin/plugin.json',
] as const;

function abs(rel: string): string {
  return path.join(repoRoot, rel);
}

function readText(rel: string): string {
  return readFileSync(abs(rel), 'utf8');
}

function readJson(rel: string): unknown {
  const text = readText(rel);
  assert.doesNotThrow(() => JSON.parse(text), `${rel} must be valid JSON`);
  return JSON.parse(text) as unknown;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function record(value: unknown, label: string): Record<string, unknown> {
  assert.ok(isRecord(value), `${label} must be a JSON object`);
  return value;
}

/** Every string value in a JSON tree, with its path, for token scanning. */
function stringValues(value: unknown, at: string, out: Array<{ at: string; value: string }> = []): Array<{ at: string; value: string }> {
  if (typeof value === 'string') out.push({ at, value });
  else if (Array.isArray(value)) value.forEach((item, index) => stringValues(item, `${at}[${index}]`, out));
  else if (isRecord(value)) for (const [key, item] of Object.entries(value)) stringValues(item, `${at}.${key}`, out);
  return out;
}

function keysOf(value: unknown, label: string): string[] {
  return Object.keys(record(value, label));
}

function filesUnder(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const p = path.join(dir, name);
    return statSync(p).isDirectory() ? filesUnder(p) : [p];
  });
}

describe('agent plugin manifests', () => {
  it('exists as four valid JSON declarations named next-nle', () => {
    for (const rel of MANIFESTS) {
      assert.ok(existsSync(abs(rel)), `${rel} must exist`);
      const manifest = record(readJson(rel), rel);
      assert.equal(manifest.name, 'next-nle', `${rel} name`);
    }
  });

  it('declares the plugin in both marketplaces with the repository as source', () => {
    const claude = record(readJson(CLAUDE_MARKETPLACE), CLAUDE_MARKETPLACE);
    const claudePlugins = claude.plugins as Array<Record<string, unknown>>;
    assert.equal(claudePlugins.length, 1);
    assert.equal(claudePlugins[0]!.name, 'next-nle');
    assert.equal(claudePlugins[0]!.source, './');
    assert.equal(record(claude.owner, 'owner').name, 'next-nle contributors');

    const agents = record(readJson(AGENTS_MARKETPLACE), AGENTS_MARKETPLACE);
    const agentPlugins = agents.plugins as Array<Record<string, unknown>>;
    assert.equal(agentPlugins.length, 1);
    assert.equal(agentPlugins[0]!.name, 'next-nle');
    const source = record(agentPlugins[0]!.source, 'plugins[0].source');
    assert.equal(source.source, 'local');
    assert.equal(source.path, './');
    const policy = record(agentPlugins[0]!.policy, 'plugins[0].policy');
    assert.equal(policy.installation, 'AVAILABLE');
    assert.equal(policy.authentication, 'ON_INSTALL');
    assert.equal(agentPlugins[0]!.category, 'Coding');
  });

  it('keeps the codex skill root pointing at the director skill', () => {
    const codex = record(readJson(CODEX_PLUGIN), CODEX_PLUGIN);
    const skills = codex.skills as unknown[];
    assert.ok(Array.isArray(skills) && skills.length > 0, 'codex skills must be a non-empty array');
    for (const entry of skills) {
      assert.equal(typeof entry, 'string', 'codex skill entry must be a string');
      const dir = path.resolve(repoRoot, entry as string);
      assert.ok(existsSync(dir) && statSync(dir).isDirectory(), `codex skill root ${String(entry)} must exist`);
    }
    assert.ok(existsSync(abs(SKILL_FILE)), `${SKILL_FILE} must exist`);
    assert.ok(
      skills.some((entry) => path.resolve(repoRoot, entry as string) === path.resolve(repoRoot, 'skills')),
      'codex skills must include ./skills/',
    );
    const iface = record(codex.interface, 'codex interface');
    assert.equal(iface.displayName, 'next-nle');
    assert.equal(iface.category, 'Coding');
    assert.equal(iface.developerName, 'next-nle contributors');
    assert.equal(typeof iface.shortDescription, 'string');
    assert.ok((iface.shortDescription as string).length > 0);
  });

  it('uses only whitelisted fields', () => {
    for (const rel of MANIFESTS) {
      const manifest = record(readJson(rel), rel);
      const allowed = ALLOWED_KEYS[rel]!;
      for (const key of Object.keys(manifest)) {
        assert.ok(allowed.top.includes(key), `${rel} has non-whitelisted top-level field ${key}`);
        assert.ok(!BANNED_MANIFEST_KEYS.has(key), `${rel} must not carry ${key}`);
      }
      for (const [nestedPath, fields] of Object.entries(allowed.nested)) {
        const targets: unknown[] = [];
        if (nestedPath === 'author') targets.push(manifest.author);
        else if (nestedPath === 'owner') targets.push(manifest.owner);
        else if (nestedPath === 'interface') targets.push(manifest.interface);
        else if (nestedPath === 'plugins[]') targets.push(...((manifest.plugins as unknown[]) ?? []));
        else if (nestedPath === 'plugins[].source') targets.push(...((manifest.plugins as Array<Record<string, unknown>>) ?? []).map((p) => p.source));
        else if (nestedPath === 'plugins[].policy') targets.push(...((manifest.plugins as Array<Record<string, unknown>>) ?? []).map((p) => p.policy));
        else assert.fail(`unknown nested whitelist path ${nestedPath}`);
        for (const target of targets) {
          if (target === undefined) continue;
          for (const key of keysOf(target, `${rel} ${nestedPath}`)) {
            assert.ok(fields.includes(key), `${rel} ${nestedPath} has non-whitelisted field ${key}`);
            assert.ok(!BANNED_MANIFEST_KEYS.has(key), `${rel} ${nestedPath} must not carry ${key}`);
          }
        }
      }
    }
  });

  it('carries no upstream brand, domain, logo or invented URL in any string value', () => {
    for (const rel of MANIFESTS) {
      const manifest = readJson(rel);
      for (const { at, value } of stringValues(manifest, rel)) {
        const lower = value.toLowerCase();
        for (const token of BANNED_MANIFEST_TOKENS) {
          assert.ok(!lower.includes(token), `${at} must not contain ${token}: ${value}`);
        }
        assert.doesNotMatch(value, /https?:\/\//i, `${at} must not invent a URL: ${value}`);
      }
    }
  });
});

describe('director skill attribution and vocabulary', () => {
  it('carries the attribution line in both skill documents', () => {
    for (const rel of SKILL_FILES) {
      const text = readText(rel);
      assert.ok(text.includes(ATTRIBUTION), `${rel} must carry the attribution line`);
      assert.match(text, /THIRD_PARTY_NOTICES\.md/, `${rel} must point at the notices file`);
      assert.match(text, /MIT License/, `${rel} must name the license`);
    }
  });

  it('documents the Web Scene, hybrid, tracking and waveform vocabulary', () => {
    for (const rel of SKILL_FILES) {
      const text = readText(rel);
      for (const keyword of REQUIRED_SKILL_KEYWORDS) {
        assert.ok(text.includes(keyword), `${rel} must document ${keyword}`);
      }
    }
  });

  it('names no upstream brand domain anywhere under skills/', () => {
    for (const file of filesUnder(abs('skills'))) {
      const rel = path.relative(repoRoot, file);
      const text = readFileSync(file, 'utf8');
      for (const pattern of BANNED_SKILL_PATTERNS) {
        assert.doesNotMatch(text, pattern, `${rel} must not reference the upstream brand asset ${pattern}`);
      }
      for (const [index, line] of text.split('\n').entries()) {
        if (!/openfilm/i.test(line)) continue;
        const attributionContext = /MIT License/.test(line) || /THIRD_PARTY_NOTICES\.md/.test(line);
        assert.ok(attributionContext, `${rel}:${index + 1} mentions the upstream project outside the attribution/compliance line: ${line}`);
      }
    }
  });
});

describe('third-party notices', () => {
  it('reproduces the complete upstream MIT notice', () => {
    assert.ok(existsSync(abs(NOTICES)), `${NOTICES} must exist`);
    const text = readText(NOTICES);
    for (const needle of NOTICE_REQUIRED) assert.ok(text.includes(needle), `${NOTICES} must contain ${needle}`);
    assert.match(text, /MIT License\n\nCopyright \(c\) 2026 OpenFilm contributors/);
    assert.match(text, /WITHOUT WARRANTY OF ANY KIND/);
  });

  it('lists the adapted files that actually exist in the tree', () => {
    const text = readText(NOTICES);
    for (const rel of [SKILL_FILE, CHECKLIST_FILE, CLAUDE_PLUGIN, CLAUDE_MARKETPLACE, CODEX_PLUGIN, AGENTS_MARKETPLACE]) {
      assert.ok(existsSync(abs(rel)), `${rel} must exist`);
    }
    for (const rel of [SKILL_FILE, CLAUDE_PLUGIN, CODEX_PLUGIN]) {
      assert.ok(text.includes(rel), `${NOTICES} must list ${rel}`);
    }
  });
});
