/**
 * M5 Sprint 2 compliance scan (static, read-only).
 *
 * Pins the clean-room and distribution rules for the M5 Sprint 2 additions:
 *   1. THIRD_PARTY_NOTICES.md carries the OpenFilm MIT notice, the Sprint 2
 *      adapted files, and the vendored Three.js MIT notice.
 *   2. The Tauri bundle ships THIRD_PARTY_NOTICES.md as an app resource.
 *   3. The vendored three.min.js is small, deterministic and offline.
 *   4. The clean-room boundary holds: no .py files (except the allowlisted
 *      legacy M1 font-table generator), no remotion / p5.js /
 *      ref-vibe-motion-skills imports or dependencies.
 *   5. The four new Clean-room Web Scene recipes exist, are self-contained and
 *      deterministic.
 */
import assert from 'node:assert/strict';
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs';
import path from 'node:path';
import { describe, it } from 'node:test';
import { fileURLToPath } from 'node:url';

const testsDir = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(testsDir, '..', '..', '..');

const NOTICES = 'THIRD_PARTY_NOTICES.md';
const TAURI_CONF = 'apps/desktop/src-tauri/tauri.conf.json';
const THREE_VENDOR = 'scripts/vendor/three.min.js';
const THREE_MAX_BYTES = 2 * 1024 * 1024;

const WEB_SCENE_DIR = 'packages/shot-library/web-scenes';
const CLEAN_ROOM_RECIPES = [
  'kinetic-spring-depth.html',
  'precision-ruler-metric.html',
  'spotlight-parallax-stage.html',
  'terminal-code-callout.html',
] as const;

const CLEAN_ROOM_ROOTS = ['packages', 'apps/desktop/src', 'crates', 'scripts', 'skills'] as const;

/**
 * The only tolerated .py file: a pre-existing legacy M1 offline tool that
 * generates font tables. It is NOT a runtime dependency and is not imported by
 * any app or package code. Any other .py file anywhere in the clean-room roots
 * still fails this scan.
 */
const LEGACY_PY_ALLOWLIST = new Set(['packages/motion-engine/tools/build-fonts.py']);

const CLEAN_ROOM_SKILL_DOCS = [
  'skills/vibe-motion-director/principles-disney12.md',
  'skills/vibe-motion-director/pacing-continuity.md',
  'skills/vibe-motion-director/recipes-v2.md',
] as const;

const CLEAN_ROOM_BANNED_DEPS = [/remotion/i, /p5\.js/i, /ref-vibe-motion-skills/i] as const;

const NONDETERMINISTIC_PATTERNS = [
  /Math\.random\(/,
  /performance\.now\(/,
  /Date\.now\(/,
] as const;

const RECIPE_BANNED_PATTERNS = [
  /Math\.random\(/,
  /Date\.now\(/,
  /new Date\(/,
  /performance\.now\(/,
  /requestAnimationFrame\(/,
] as const;

const SKIP_DIRS = new Set(['node_modules', 'target', 'dist', '.git']);

function abs(rel: string): string {
  return path.join(repoRoot, rel);
}

function readText(rel: string): string {
  return readFileSync(abs(rel), 'utf8');
}

function filesUnder(dir: string): string[] {
  if (!existsSync(dir)) return [];
  return readdirSync(dir).flatMap((name) => {
    if (SKIP_DIRS.has(name)) return [];
    const p = path.join(dir, name);
    return statSync(p).isDirectory() ? filesUnder(p) : [p];
  });
}

/** Drop comment lines that carry the license / copyright header. */
function stripLicenseComments(text: string): string {
  return text
    .split('\n')
    .filter((line) => !/License|Copyright|THIRD_PARTY_NOTICES/i.test(line))
    .join('\n');
}

describe('third-party notices for M5 Sprint 2', () => {
  it('carries the OpenFilm MIT notice and the Sprint 2 adapted files', () => {
    assert.ok(existsSync(abs(NOTICES)), `${NOTICES} must exist`);
    const text = readText(NOTICES);
    assert.match(text, /MIT License\n\nCopyright \(c\) 2026 OpenFilm contributors/);
    assert.ok(text.includes('Permission is hereby granted'), `${NOTICES} must carry the MIT permission grant`);
    assert.ok(text.includes('THE SOFTWARE IS PROVIDED "AS IS"'), `${NOTICES} must carry the MIT warranty disclaimer`);
    assert.ok(text.includes('color_grade.rs'), `${NOTICES} must list the Sprint 2 color_grade.rs adaptation`);
    assert.ok(text.includes('web-scene-render.mjs'), `${NOTICES} must list the Sprint 2 web-scene-render.mjs adaptation`);
    const sprint2 = text.slice(text.indexOf('M5 Sprint 2'));
    assert.ok(sprint2.includes('color_grade.rs'), `${NOTICES} must list color_grade.rs under M5 Sprint 2`);
    assert.ok(sprint2.includes('web-scene-render.mjs'), `${NOTICES} must list web-scene-render.mjs under M5 Sprint 2`);
  });

  it('carries the vendored Three.js MIT notice', () => {
    const text = readText(NOTICES);
    assert.ok(
      text.includes('Copyright © 2010-2024 three.js authors'),
      `${NOTICES} must carry the Three.js copyright line`,
    );
    assert.ok(text.includes('scripts/vendor/three.min.js'), `${NOTICES} must name the vendored three.min.js`);
    const three = text.slice(text.indexOf('## Three.js'));
    assert.ok(three.includes('MIT License'), `${NOTICES} must name the Three.js MIT License`);
    assert.ok(three.includes('Permission is hereby granted'), `${NOTICES} must carry the Three.js permission grant`);
    assert.ok(three.includes('THE SOFTWARE IS PROVIDED "AS IS"'), `${NOTICES} must carry the Three.js warranty disclaimer`);
  });

  it('is bundled by the Tauri app as a resource', () => {
    assert.ok(existsSync(abs(TAURI_CONF)), `${TAURI_CONF} must exist`);
    const conf = JSON.parse(readText(TAURI_CONF)) as Record<string, unknown>;
    const bundle = conf.bundle as Record<string, unknown> | undefined;
    assert.ok(bundle && typeof bundle === 'object', `${TAURI_CONF} must declare bundle`);
    const resources = bundle.resources as Record<string, unknown> | undefined;
    assert.ok(resources && typeof resources === 'object', `${TAURI_CONF} must declare bundle.resources`);
    assert.equal(
      resources['../../../THIRD_PARTY_NOTICES.md'],
      'THIRD_PARTY_NOTICES.md',
      `${TAURI_CONF} must bundle THIRD_PARTY_NOTICES.md into the app resources`,
    );
  });
});

describe('vendored Three.js bundle', () => {
  it('exists and stays under 2 MiB', () => {
    assert.ok(existsSync(abs(THREE_VENDOR)), `${THREE_VENDOR} must exist`);
    const size = statSync(abs(THREE_VENDOR)).size;
    assert.ok(size > 0, `${THREE_VENDOR} must be non-empty`);
    assert.ok(size < THREE_MAX_BYTES, `${THREE_VENDOR} must be smaller than 2 MiB (got ${size} bytes)`);
  });

  it('is deterministic and free of runtime network fetches', () => {
    const body = stripLicenseComments(readText(THREE_VENDOR));
    for (const pattern of NONDETERMINISTIC_PATTERNS) {
      assert.doesNotMatch(body, pattern, `${THREE_VENDOR} must not call ${pattern}`);
    }
    // Only XML namespace URI literals (no transport) are tolerated.
    const urls = body.match(/https?:\/\/[^\s"'`)]*/g) ?? [];
    const offending = urls.filter((url) => !/^http:\/\/www\.w3\.org\//.test(url));
    assert.deepEqual(offending, [], `${THREE_VENDOR} must not carry runtime fetch URLs: ${offending.join(', ')}`);
  });
});

describe('clean-room boundary', () => {
  it('contains no .py files beyond the allowlisted legacy M1 font-table generator', () => {
    const unexpected: string[] = [];
    for (const root of CLEAN_ROOM_ROOTS) {
      const files = filesUnder(abs(root));
      for (const file of files) {
        const rel = path.relative(repoRoot, file).split(path.sep).join('/');
        if (!rel.endsWith('.py')) continue;
        if (LEGACY_PY_ALLOWLIST.has(rel)) continue;
        unexpected.push(rel);
      }
    }
    assert.deepEqual(
      unexpected,
      [],
      `clean-room roots must contain no .py files (only ${[...LEGACY_PY_ALLOWLIST].join(', ')} is allowlisted): ${unexpected.join(', ')}`,
    );
  });

  it('keeps the clean-room skill docs free of openfilm mentions', () => {
    for (const rel of CLEAN_ROOM_SKILL_DOCS) {
      assert.ok(existsSync(abs(rel)), `${rel} must exist`);
      const text = readText(rel);
      assert.doesNotMatch(text, /openfilm/i, `${rel} must contain zero openfilm mentions`);
    }
  });

  it('declares no remotion, p5.js or ref-vibe-motion-skills imports or dependencies', () => {
    const manifests = new Set<string>(['package.json', 'Cargo.toml']);
    for (const root of CLEAN_ROOM_ROOTS) {
      for (const file of filesUnder(abs(root))) {
        const name = path.basename(file);
        if (name === 'package.json' || name === 'Cargo.toml') manifests.add(path.relative(repoRoot, file));
      }
    }
    for (const rel of manifests) {
      if (!existsSync(abs(rel))) continue;
      const text = readText(rel);
      for (const pattern of CLEAN_ROOM_BANNED_DEPS) {
        assert.doesNotMatch(text, pattern, `${rel} must not import or depend on ${pattern}`);
      }
    }
  });
});

describe('clean-room Web Scene recipes', () => {
  it('ships the four Sprint 2 recipes with the frame(t, ctx) contract', () => {
    assert.ok(existsSync(abs(WEB_SCENE_DIR)), `${WEB_SCENE_DIR} must exist`);
    for (const recipe of CLEAN_ROOM_RECIPES) {
      const rel = `${WEB_SCENE_DIR}/${recipe}`;
      assert.ok(existsSync(abs(rel)), `${rel} must exist`);
      const text = readText(rel);
      assert.ok(text.includes('window.nleScene'), `${rel} must expose the Web Scene surface`);
      assert.match(text, /frame\(t,\s*ctx\)/, `${rel} must declare frame(t, ctx)`);
    }
  });

  it('is offline and deterministic', () => {
    for (const recipe of CLEAN_ROOM_RECIPES) {
      const rel = `${WEB_SCENE_DIR}/${recipe}`;
      const text = readText(rel);
      assert.doesNotMatch(text, /https?:\/\//i, `${rel} must not reference any external URL`);
      for (const pattern of RECIPE_BANNED_PATTERNS) {
        assert.doesNotMatch(text, pattern, `${rel} must not use ${pattern}`);
      }
    }
  });
});
