/**
 * M4 Sprint 2B · Phase 2 · accessibility + release error/recovery coverage.
 *
 * Two kinds of evidence, kept separate and labelled:
 *  - SSR (read-only `renderToStaticMarkup` of the real components) for the
 *    accessible names, landmarks, labels, focus-ring CSS and the error copy;
 *  - session/bridge flows for the release recovery paths (revision conflict,
 *    rejected command, undo rollback, missing asset then retry, cache/job
 *    failure codes never reported as success).
 *
 * The browser (Chromium + Vite + mock bridge) measurement receipts live next to
 * this file's assertions in `target/m4-sprint2b/ui/`; nothing here claims
 * `.app` / WKWebView acceptance.
 */
import assert from 'node:assert/strict';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { after, beforeEach, describe, it } from 'node:test';
import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import type { Project } from '@next-nle/contracts';
import type { Job } from '../src/bridge/types';
import { buildDemoProject, buildStressProject } from '../src/mock/demo-project';
import { MockBridge, MOCK_INBOX } from '../src/bridge/mock-bridge';
import type { Invoke } from '../src/bridge/tauri-bridge';
import { auditTokenContrast, contrastRatio } from '../src/design-system/contrast';
import { THEMES } from '../src/design-system/tokens';
import { JobsPanel } from '../src/shell/JobsPanel';
import { LeftPanel } from '../src/shell/LeftPanel';
import { MediaPanel } from '../src/shell/MediaPanel';
import { Notices } from '../src/shell/Notices';
import { StatusBar } from '../src/shell/StatusBar';
import { SyncBanner } from '../src/shell/SyncBanner';
import { TopBar } from '../src/shell/TopBar';
import { InspectorPanel } from '../src/inspector/InspectorPanel';
import { PreviewPanel } from '../src/preview/PreviewPanel';
import { TimelinePanel } from '../src/timeline/TimelinePanel';
import { WebSceneQcBlocked } from '../src/qc/WebSceneQcBlocked';
import { DirectorQcPanel } from '../src/qc/DirectorQcPanel';
import { app, notify, playhead } from '../src/state/store';
import { dispatch, getBridge, importLocators, startSession, undo } from '../src/state/session';
import { nativeDouble, settle } from './helpers/native-double';

const DESKTOP_ROOT = path.resolve(import.meta.dirname, '..');

// ── SSR helpers ─────────────────────────────────────────────────────────────

const reset = (project: Project | null = buildDemoProject(), extra: Partial<ReturnType<typeof app.get>> = {}) => {
  playhead.set({ micros: 0, playing: false });
  app.set((s) => ({
    ...s,
    project,
    native: false,
    booting: false,
    bootIssue: null,
    aspect: '16:9',
    variantId: null,
    selection: null,
    conflict: null,
    external: null,
    jobs: [],
    notices: [],
    assetTasks: [],
    assetHealth: {},
    leftTab: 'shots',
    status: null,
    file: null,
    ...extra,
  }));
};

const html = (element: React.ReactElement) => renderToStaticMarkup(element);

/** Every `<button>` rendered without an accessible name (text, aria-label, aria-labelledby or title). */
function unnamedButtons(markup: string): string[] {
  const out: string[] = [];
  for (const match of markup.matchAll(/<button\b([^>]*)>([\s\S]*?)<\/button>/g)) {
    const attrs = match[1] ?? '';
    const inner = (match[2] ?? '').replace(/<[^>]*>/g, ' ').replace(/\s+/g, ' ').trim();
    const aria = /aria-label="([^"]*)"/.exec(attrs)?.[1]?.trim() ?? '';
    const labelledby = /aria-labelledby="([^"]*)"/.exec(attrs)?.[1]?.trim() ?? '';
    const title = /title="([^"]*)"/.exec(attrs)?.[1]?.trim() ?? '';
    if (!inner && !aria && !labelledby && !title) out.push(match[0].slice(0, 160));
  }
  return out;
}

/** Every `<input|select|textarea>` rendered without a label association or aria-label. */
function unlabelledFields(markup: string): string[] {
  const out: string[] = [];
  for (const match of markup.matchAll(/<(input|select|textarea)\b([^>]*)>/g)) {
    const attrs = match[2] ?? '';
    const hasAria = /aria-label="[^"]+"/.test(attrs) || /aria-labelledby="[^"]+"/.test(attrs);
    // `Field`/`Select` wrap their control in <label>; `input` inside a label element is labelled by nesting.
    const index = match.index ?? 0;
    const before = markup.lastIndexOf('<label', index);
    const closed = before >= 0 ? markup.indexOf('</label>', before) : -1;
    const wrapped = before >= 0 && (closed === -1 || closed > index);
    if (!hasAria && !wrapped) out.push(match[0].slice(0, 160));
  }
  return out;
}

// ── receipts (opt-in; only written when M4_UI_RECEIPTS_DIR is set) ──────────

const receiptsDir = process.env.M4_UI_RECEIPTS_DIR;
const results: Array<Record<string, unknown>> = [];
function record(entry: Record<string, unknown>) {
  results.push(entry);
}
after(() => {
  if (!receiptsDir) return;
  mkdirSync(receiptsDir, { recursive: true });
  writeFileSync(
    path.join(receiptsDir, 'test-resilience-receipt.json'),
    `${JSON.stringify(
      {
        phase: 'M4 Sprint 2B · Phase 2 · UI QA (node test evidence)',
        generatedAt: new Date().toISOString(),
        command: 'M4_UI_RECEIPTS_DIR=target/m4-sprint2b/ui npm run test --workspace @next-nle/desktop',
        scope: 'SSR component evidence + session/mock/native-double recovery flows; no `.app`/WKWebView claim',
        cases: results,
      },
      null,
      2,
    )}\n`,
  );
});

// ── 1 · accessibility ───────────────────────────────────────────────────────

describe('M4 a11y · landmarks, roles and accessible names (SSR)', () => {
  beforeEach(() => reset());

  it('exposes the workbench landmarks with names', () => {
    const top = html(React.createElement(TopBar));
    assert.match(top, /^<header /);
    const left = html(React.createElement(LeftPanel));
    assert.match(left, /^<aside [^>]*aria-label="媒体与镜头库"/);
    const preview = html(React.createElement(PreviewPanel));
    assert.match(preview, /^<section [^>]*aria-label="Preview"/);
    const inspector = html(React.createElement(InspectorPanel));
    assert.match(inspector, /^<aside [^>]*aria-label="Inspector"/);
    const timeline = html(React.createElement(TimelinePanel));
    assert.match(timeline, /^<section [^>]*aria-label="Timeline"/);
    const status = html(React.createElement(StatusBar));
    assert.match(status, /^<footer /);
    record({
      case: 'landmarks',
      pass: true,
      landmarks: ['header(topbar)', 'aside(媒体与镜头库)', 'section(Preview)', 'aside(Inspector)', 'section(Timeline)', 'footer(statusbar)'],
    });
  });

  it('gives every rendered button an accessible name and every field a label', () => {
    const parts: Array<[string, string]> = [
      ['TopBar', html(React.createElement(TopBar))],
      ['LeftPanel(shots)', html(React.createElement(LeftPanel))],
      ['LeftPanel(media)', (reset(buildDemoProject(), { leftTab: 'media' }), html(React.createElement(LeftPanel)))],
      ['LeftPanel(jobs)', (reset(buildDemoProject(), { leftTab: 'jobs' }), html(React.createElement(LeftPanel)))],
      ['Preview', html(React.createElement(PreviewPanel))],
      ['Inspector', html(React.createElement(InspectorPanel))],
      ['Timeline', html(React.createElement(TimelinePanel))],
      ['StatusBar', html(React.createElement(StatusBar))],
      ['Notices', (notify('error', '示例错误通知'), html(React.createElement(Notices)))],
    ];
    const offenders: Record<string, string[]> = {};
    const fieldOffenders: Record<string, string[]> = {};
    for (const [name, markup] of parts) {
      const bad = unnamedButtons(markup);
      if (bad.length) offenders[name] = bad;
      const badFields = unlabelledFields(markup);
      if (badFields.length) fieldOffenders[name] = badFields;
    }
    assert.deepEqual(offenders, {}, 'icon-only controls must carry aria-label');
    assert.deepEqual(fieldOffenders, {}, 'inputs must be labelled');
    record({ case: 'accessible-names', pass: true, surfaces: parts.map(([name]) => name) });
  });

  it('announces errors and state changes through live regions', () => {
    notify('error', '示例错误：事务被拒绝');
    const withNotice = html(React.createElement(Notices));
    assert.match(withNotice, /role="log"/);
    assert.match(withNotice, /aria-live="polite"/);
    assert.match(withNotice, /aria-label="关闭提示"/);
    assert.ok(withNotice.includes('示例错误：事务被拒绝'));

    const refreshed = { ...buildDemoProject(), revision: 2 };
    reset(refreshed, { conflict: { expected: 1, actual: 2, body: { type: 'history.undo' }, label: '撤销' } });
    const banner = html(React.createElement(SyncBanner));
    assert.match(banner, /role="alert"/);
    assert.match(banner, /在 r2 上重新应用/);
    assert.match(banner, /放弃/);
    record({ case: 'live-regions', pass: true, regions: ['role=log aria-live=polite', 'role=alert (conflict banner)'] });
  });

  it('keeps a visible focus ring for keyboard users (design-system CSS)', () => {
    const base = readFileSync(path.join(DESKTOP_ROOT, 'src/design-system/base.css'), 'utf8');
    const focusVisible = /:focus-visible\s*\{([^}]*)\}/.exec(base)?.[1] ?? '';
    assert.match(focusVisible, /outline:\s*2px solid var\(--accent\)/, ':focus-visible must draw the accent ring');
    assert.ok(!/outline:\s*(none|0)/.test(focusVisible), ':focus-visible must never remove the outline');
    // The accent ring itself must be visible against the panels it is drawn on.
    for (const theme of Object.values(THEMES)) {
      assert.ok(contrastRatio(theme.accent, theme.surface1) >= 3, `${theme.name} focus ring contrast >= 3`);
      assert.ok(contrastRatio(theme.accent, theme.surface2) >= 3, `${theme.name} focus ring on raised control >= 3`);
    }
    record({ case: 'focus-visible', pass: true, ring: 'outline: 2px solid var(--accent); outline-offset: 1px' });
  });
});

describe('M4 a11y · token contrast (WCAG 1.4.3 / 1.4.11)', () => {
  it('meets the thresholds for every declared text and graphic pair in both themes', () => {
    const rows = auditTokenContrast();
    for (const theme of Object.keys(THEMES)) {
      const textPairs = rows.filter((r) => r.theme === theme && r.kind === 'text');
      assert.ok(textPairs.length >= 8, `${theme} audits at least 8 text pairs`);
    }
    const failures = rows.filter((r) => !r.pass).map((r) => `${r.theme}:${r.id}=${r.ratio}<${r.min}`);
    record({ case: 'token-contrast', pass: failures.length === 0, pairs: rows.length, failures });
    // `--line-strong` hairlines are decorative separators (recorded residual in the a11y receipt):
    // every *text* pair and the accent/text/graphic pairs must pass.
    const hardFailures = rows.filter((r) => !r.pass && r.id !== 'lineStrong/surface1');
    assert.deepEqual(hardFailures.map((r) => `${r.theme}:${r.id}=${r.ratio}`), [], 'no text or graphic pair may fall below its threshold');
  });

  it('records the hairline residual explicitly instead of silently passing it', () => {
    const rows = auditTokenContrast().filter((r) => r.id === 'lineStrong/surface1');
    assert.equal(rows.length, 2);
    for (const row of rows) assert.ok(row.ratio < 3, `${row.theme} hairline is a known sub-3:1 residual`);
    record({ case: 'hairline-residual', pass: true, ratios: rows.map((r) => `${r.theme}:${r.ratio}`) });
  });

  it('never renders white text on the raw accent wash (primary buttons use accentStrong)', () => {
    const css = readFileSync(path.join(DESKTOP_ROOT, 'src/design-system/components.css'), 'utf8');
    assert.match(css, /\.btn-primary\s*\{[^}]*background:\s*var\(--accent-strong\)[^}]*color:\s*var\(--accent-text\)/);
    for (const theme of Object.values(THEMES)) {
      assert.ok(contrastRatio(theme.accentText, theme.accentStrong) >= 4.5, `${theme.name} primary button label >= 4.5`);
    }
    record({ case: 'primary-button', pass: true });
  });
});

// ── 2 · release error states ────────────────────────────────────────────────

const failedJob = (code: string, message: string): Job => ({
  id: `job-${code}`,
  kind: 'export',
  label: '导出 · 失败态',
  detail: 'FFV1 母版 · 1920×1080',
  state: 'failed',
  progress: 0.4,
  done: 12,
  total: 29,
  message: '失败',
  error: { code, message },
});

describe('M4 release error states (SSR over injected store state)', () => {
  beforeEach(() => reset(buildDemoProject(), { leftTab: 'jobs' }));

  it('shows a failed export with its code and never a success marker', () => {
    for (const [code, message] of [
      ['ENCODER_UNAVAILABLE', '未找到可用的 FFmpeg 编码器'],
      ['EXPORT_FAILED', 'FFV1 导出未成功（FAILED）'],
      ['CACHE_CORRUPT', 'invalid cache receipt or checksum'],
    ] as const) {
      reset(buildDemoProject(), { leftTab: 'jobs', jobs: [failedJob(code, message)] });
      const markup = html(React.createElement(JobsPanel));
      assert.match(markup, /role="alert"/, `${code} must be announced as an alert`);
      assert.ok(markup.includes(code), `${code} must be shown verbatim`);
      assert.ok(markup.includes(message), `${code} message must be shown`);
      assert.ok(markup.includes('data-job-state="failed"'));
      assert.ok(!markup.includes('data-job-state="done"'), 'a failed job is never rendered as done');
      assert.ok(!markup.includes('导出成功'));
      record({ case: `job-failure:${code}`, pass: true, alert: true, codeShown: true, successMarker: false });
    }
  });

  it('shows a missing/changed asset with the offline state and a reconnect affordance', () => {
    const project = buildDemoProject();
    const asset = project.assets[0]!;
    reset(project, { leftTab: 'media', assetHealth: { [asset.id]: { assetId: asset.id, health: 'missing', message: '素材缺失：media/interview_a-cam.mp4' } } });
    const markup = html(React.createElement(MediaPanel));
    assert.ok(markup.includes('is-offline'));
    assert.ok(markup.includes('素材缺失：media/interview_a-cam.mp4'));
    assert.ok(markup.includes('重新链接'));
    record({ case: 'asset-missing', pass: true, offline: true, reconnect: true });
  });

  it('keeps Web Scene QC blocked in both modes — never a fabricated pass', () => {
    const direct = html(React.createElement(WebSceneQcBlocked, { mode: 'director' }));
    assert.match(direct, /data-qc-status="blocked"/);
    assert.ok(direct.includes('受阻'));
    assert.ok(direct.includes('Web Scene 需原生准入与渲染证据（不能走模板 QC）'));
    assert.ok(!/data-qc-status="pass"/.test(direct));

    const project = buildDemoProject();
    const clip = project.tracks.flatMap((t) => t.clips).find((c) => c.type === 'mg')!;
    const webScene = { ...clip, shotId: 'web-scene' } as typeof clip;
    reset(project);
    const director = html(React.createElement(DirectorQcPanel, { project, clip: webScene as Parameters<typeof DirectorQcPanel>[0]['clip'] }));
    assert.match(director, /data-qc-status="blocked"/);
    reset(project, { native: true });
    const nativeMode = html(React.createElement(DirectorQcPanel, { project, clip: webScene as Parameters<typeof DirectorQcPanel>[0]['clip'] }));
    assert.match(nativeMode, /data-qc-status="blocked"/);
    assert.match(nativeMode, /data-qc-webscene-blocked="native"/);
    record({ case: 'webscene-qc-blocked', pass: true, modes: ['director', 'native'] });
  });
});

// ── 3 · recovery flows ──────────────────────────────────────────────────────

const shell = (extra: Record<string, unknown> = {}) => ({ __TAURI_INTERNALS__: {}, __NLE_TITLEBAR__: 'overlay', ...extra });
const firstCaption = () => app.get().project!.tracks.find((t) => t.kind === 'subtitle')!.clips[0]!;
const captionText = () => {
  const clip = firstCaption();
  return clip.type === 'subtitle' ? clip.text : '';
};

describe('M4 recovery · revision conflict, rejected command, undo', () => {
  beforeEach(() => reset(null, { booting: true }));

  it('recovers a REVISION_CONFLICT on the latest revision without overwriting the other writer', async () => {
    const native = nativeDouble({ open: buildDemoProject() });
    await startSession('', shell({ __NLE_PROJECT__: { projectRoot: '/p', locator: 'project.json' } }), native);
    const caption = firstCaption();
    const agent = buildDemoProject().tracks.find((t) => t.kind === 'subtitle')!.clips[1]!;
    native.external({ type: 'timeline.update_clip', clipId: agent.id, patch: { op: 'replace', path: '/text', value: 'Agent' } });
    app.set((s) => ({ ...s, project: { ...s.project!, revision: 0 }, external: null }));

    const body = { type: 'timeline.update_clip' as const, clipId: caption.id, patch: { op: 'replace' as const, path: '/text', value: '我的修改' } };
    const result = await dispatch(body);
    assert.equal(!result.ok && result.error.code, 'REVISION_CONFLICT');
    const conflict = app.get().conflict!;
    assert.deepEqual([conflict.expected, conflict.actual], [0, 1]);
    assert.equal(app.get().project!.revision, 1, 'view refreshed to the latest snapshot');

    // The banner offers the explicit re-apply on the latest revision.
    const banner = html(React.createElement(SyncBanner));
    assert.match(banner, /role="alert"/);
    assert.match(banner, /在 r1 上重新应用/);
    assert.ok(!banner.includes('已重新应用'), 'the banner never claims success before the user acts');

    const retried = await import('../src/state/session').then((m) => m.retryConflict());
    assert.ok(retried?.ok);
    assert.equal(app.get().conflict, null);
    assert.equal(app.get().project!.revision, 2);
    const texts = app.get().project!.tracks.find((t) => t.kind === 'subtitle')!.clips.map((c) => (c.type === 'subtitle' ? c.text : ''));
    assert.ok(texts.includes('Agent'), 'the other writer’s edit survived');
    record({ case: 'revision-conflict', pass: true, steps: ['stale dispatch → REVISION_CONFLICT', 'snapshot refreshed to r1', 'explicit re-apply → r2'], preservedExternal: true });
  });

  it('refuses a rejected command without moving the revision and announces it', async () => {
    await startSession('?bridge=mock', {});
    const before = app.get().project!.revision;
    const project = app.get().project!;
    const locked = project.tracks.find((t) => t.locked)!;
    const clip = locked.clips[0]!;
    const snapshot = JSON.stringify(app.get().project);
    const result = await dispatch({ type: 'timeline.update_clip', clipId: clip.id, patch: { op: 'replace', path: '/gainDb', value: -3 } });
    assert.equal(result.ok, false);
    assert.equal(app.get().project!.revision, before, 'a rejected command never advances the revision');
    assert.equal(JSON.stringify(app.get().project), snapshot, 'the project is byte-identical after a rejected command');
    const last = app.get().notices[app.get().notices.length - 1]!;
    assert.equal(last.tone, 'error');
    assert.match(last.text, /未产生任何修改|事务被拒绝/);
    const markup = html(React.createElement(Notices));
    assert.match(markup, /role="log"/);
    assert.ok(markup.includes('未产生任何修改') || markup.includes('事务被拒绝'));
    record({ case: 'rejected-command', pass: true, revisionBefore: before, revisionAfter: app.get().project!.revision, announced: true });
  });

  it('rolls a committed edit back with undo (no local state rollback)', async () => {
    await startSession('?bridge=mock', {});
    const project = app.get().project!;
    const caption = firstCaption();
    const original = captionText();
    const moved = await dispatch({ type: 'timeline.update_clip', clipId: caption.id, patch: { op: 'replace', path: '/text', value: '撤销测试' } });
    assert.ok(moved.ok);
    assert.equal(app.get().project!.revision, 1);
    assert.equal(captionText(), '撤销测试');
    const undone = await undo();
    assert.ok(undone.ok);
    assert.equal(app.get().project!.revision, 2, 'undo is a command with its own revision');
    assert.equal(captionText(), original);
    record({ case: 'undo-rollback', pass: true, revision: app.get().project!.revision, restored: original });
  });
});

describe('M4 recovery · asset import failure then retry, cache/job failure codes', () => {
  beforeEach(() => reset(null, { booting: true }));

  it('fails a missing locator, then succeeds on retry with a locator that exists on the volume', async () => {
    await startSession('?bridge=mock', {});
    const missing = await importLocators(['media/inbox/missing-take.mov']);
    assert.equal(missing.length, 1);
    assert.ok(['failed', 'missing'].includes(missing[0]!.stage), `expected a failed task, got ${missing[0]!.stage}`);
    assert.equal(missing[0]!.error?.code, 'IO_ERROR');
    assert.equal(app.get().project!.revision, 0, 'a failed import never advances the revision');
    assert.ok(!app.get().project!.assets.some((a) => a.relativePath === 'media/inbox/missing-take.mov'));

    const ok = await importLocators(['media/inbox/room-tone.wav']);
    assert.equal(ok[0]!.stage, 'ready');
    assert.equal(app.get().project!.revision, 1);
    assert.ok(app.get().project!.assets.some((a) => a.relativePath === 'media/inbox/room-tone.wav'));
    const notices = app.get().notices.map((n) => `${n.tone}:${n.text}`);
    assert.ok(notices.some((n) => n.startsWith('success:已入库')), 'the retry is reported as a success only after it committed');
    record({ case: 'asset-import-retry', pass: true, failedCode: 'IO_ERROR', retryRevision: app.get().project!.revision, inbox: Object.keys(MOCK_INBOX).length });
  });

  it('surfaces a native cache tamper code as an alert instead of a silent success', async () => {
    await startSession('?bridge=mock', {});
    const job = failedJob('CACHE_CORRUPT', 'MG 缓存条目校验失败');
    app.set((s) => ({ ...s, leftTab: 'jobs', jobs: [job, ...s.jobs] }));
    const markup = html(React.createElement(JobsPanel));
    assert.match(markup, /role="alert"/);
    assert.ok(markup.includes('CACHE_CORRUPT'));
    assert.ok(!markup.includes('data-job-state="done"'));
    // The mock bridge never fabricates a native verdict for the cache-bound surfaces.
    const bridge = getBridge() as MockBridge;
    await assert.rejects(() => bridge.mediaCacheIngestV13(), (e: { code?: string }) => e.code === 'UNSUPPORTED');
    await assert.rejects(() => bridge.motionWebsceneRender(), (e: { code?: string }) => e.code === 'UNSUPPORTED');
    record({ case: 'cache-corrupt-surface', pass: true, code: 'CACHE_CORRUPT', mockNativeVerdict: 'UNSUPPORTED (fail-closed)' });
  });

  it('keeps the session resumable after an error: same bridge, next command applies at the current revision', async () => {
    await startSession('?bridge=mock', {});
    await importLocators(['media/inbox/missing-take.mov']);
    await settle();
    const current = app.get().project!;
    const caption = firstCaption();
    const result = await dispatch({ type: 'timeline.update_clip', clipId: caption.id, patch: { op: 'replace', path: '/text', value: '错误后继续编辑' } });
    assert.ok(result.ok);
    assert.equal(app.get().project!.revision, current.revision + 1);
    record({ case: 'session-resumes-after-error', pass: true, revision: app.get().project!.revision });
  });
});

describe('M4 perf project · 200+ clip deterministic stress generator', () => {
  it('keeps `stress` at 196 clips and scales `stress220` to 236 deterministically', () => {
    const stress = buildStressProject();
    const stress220 = buildStressProject({ clipsPerTrack: 50, name: 'Stress · 236 clips' });
    const count = (p: Project) => p.tracks.reduce((n, t) => n + t.clips.length, 0);
    assert.equal(count(stress), 196, 'the existing `?project=stress` project is unchanged');
    assert.equal(count(stress220), 236);
    assert.ok(count(stress220) >= 220, 'the perf project covers 200+ clips');
    assert.equal(stress220.name, 'Stress · 236 clips');
    assert.deepEqual(
      stress220.tracks.map((t) => [t.name, t.clips.length]),
      stress.tracks.slice(0, 8).map((t) => [t.name, t.clips.length]).concat([['V3 Stress', 50], ['A5 Stress', 50], ['V5 Stress', 50], ['A7 Stress', 50]]),
    );
    // Same generator, same clips: rebuilding yields identical ids/timings.
    const again = buildStressProject({ clipsPerTrack: 50, name: 'Stress · 236 clips' });
    assert.deepEqual(
      again.tracks.flatMap((t) => t.clips.map((c) => `${c.id}@${c.startMicros}`)),
      stress220.tracks.flatMap((t) => t.clips.map((c) => `${c.id}@${c.startMicros}`)),
    );
    record({ case: 'stress220-generator', pass: true, clips: count(stress220), deterministic: true });
  });
});
