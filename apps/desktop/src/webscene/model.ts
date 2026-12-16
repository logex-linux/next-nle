// Adapted from OpenFilm (MIT License, Copyright (c) 2026 OpenFilm contributors); see THIRD_PARTY_NOTICES.md.
/**
 * Web Scene preview model (M4 Sprint 2A v1.3).
 *
 * A Web Scene is a single self-contained HTML document that is only ever
 * rendered under native admission (`motion.webscene.render`). The browser
 * preview can never prove admission, so it renders the document in a sandboxed
 * iframe with a strict CSP and no same-origin access: scripts may run (the
 * scene's own `frame(t, ctx)`), but the document cannot reach the app, the
 * network or any storage. Nothing here is a substitute for native evidence.
 */
import type { MgClip, MgOverride, Project } from '@next-nle/contracts';

/** The exact CSP a Web Scene preview document runs under (mirrors the native helper). */
export const WEB_SCENE_CSP =
  "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; connect-src 'none'";

/** Placeholder text whenever no admitted native render exists. */
export const WEB_SCENE_PENDING_TEXT = 'Web Scene 需原生准入渲染（motion.webscene.render）';

/** Text shown by QC surfaces: a Web Scene clip can never be template-audited. */
export const WEB_SCENE_QC_BLOCKED_TEXT = 'Web Scene 需原生准入与渲染证据（不能走模板 QC）';

/** True when the clip is a Web Scene clip (either the dedicated shot or a `webScene` member). */
export function isWebSceneClip(clip: { shotId?: unknown; webScene?: unknown } | null | undefined): boolean {
  if (!clip) return false;
  return clip.webScene !== undefined || clip.shotId === 'web-scene';
}

export interface WebSceneCtx {
  clipId: string;
  projectId: string;
  revision: number;
  /** Absolute timeline position, canonical i64 microseconds. */
  frameMicros: string;
  /** Clip-local position, canonical i64 microseconds. */
  localMicros: string;
  durationMicros: string;
  /** Clip-local position in seconds, the unit `nleScene.frame(t, ctx)` consumes. */
  timeSeconds: number;
  canvas: { width: number; height: number };
  overrides: readonly MgOverride[];
}

/** Deterministic preview context for one clip at one time (never a render proof). */
export function webSceneCtx(project: Project, clip: MgClip, frameMicros: string): WebSceneCtx {
  const start = Number(clip.startMicros);
  const frame = Number(frameMicros);
  const local = Number.isFinite(frame) && Number.isFinite(start) ? Math.max(0, Math.round(frame - start)) : 0;
  const canvas = project.canvases.find((c) => c.aspectRatio === '16:9') ?? project.canvases[0];
  return {
    clipId: clip.id,
    projectId: project.id,
    revision: project.revision,
    frameMicros,
    localMicros: String(local),
    durationMicros: String(clip.durationMicros),
    timeSeconds: local / 1_000_000,
    canvas: { width: canvas?.width ?? 1920, height: canvas?.height ?? 1080 },
    overrides: clip.overrides ?? [],
  };
}

/** JSON safe to embed inside an inline `<script>`: `<` is escaped so `</script>` can never break out. */
export function webSceneCtxJson(ctx: WebSceneCtx): string {
  return JSON.stringify(ctx).replace(/</g, '\\u003c');
}

/**
 * The `srcDoc` for a sandboxed Web Scene preview: CSP meta, the injected
 * context and a minimal driver that calls `window.nleScene.frame(t, ctx)` when
 * the document defines it and then applies the scene overrides in array order.
 */
export function webSceneSrcDoc(sceneHtml: string, ctx: WebSceneCtx): string {
  const meta = `<meta http-equiv="Content-Security-Policy" content="${WEB_SCENE_CSP}">`;
  const bootstrap = `<script>window.__NLE_WS_CTX__=${webSceneCtxJson(ctx)};</script>`;
  const driver = `<script>(function(){
var ctx = window.__NLE_WS_CTX__ || {};
try {
  if (window.nleScene && typeof window.nleScene.frame === 'function') window.nleScene.frame(typeof ctx.timeSeconds === 'number' ? ctx.timeSeconds : 0, ctx);
} catch (e) {
  document.documentElement.setAttribute('data-webscene-error', String((e && e.message) || e));
}
var list = Array.isArray(ctx.overrides) ? ctx.overrides : [];
for (var i = 0; i < list.length; i += 1) {
  var o = list[i];
  if (!o || o.target !== 'scene') continue;
  var nodes = document.querySelectorAll('[data-nle-id=' + JSON.stringify(String(o.key)) + ']');
  if (nodes.length !== 1) continue;
  apply(nodes[0], o);
}
function apply(el, o) {
  if (o.property === 'visible') { el.style.display = o.value ? '' : 'none'; return; }
  if (o.property === 'text') { el.textContent = String(o.value); return; }
  if (o.property === 'opacity') { el.style.opacity = String(o.value); return; }
  if (o.property === 'rotation' || o.property === 'scale') {
    var fn = o.property + '(' + (o.property === 'rotation' ? String(o.value) + 'deg' : String(o.value)) + ')';
    el.style.transform = (el.style.transform ? el.style.transform + ' ' : '') + fn;
    return;
  }
  el.style[o.property] = typeof o.value === 'number' ? String(o.value) + 'px' : String(o.value);
}
})();</script>`;
  const head = meta + bootstrap + driver;
  if (/<head[^>]*>/i.test(sceneHtml)) return sceneHtml.replace(/<head[^>]*>/i, (m) => m + head);
  if (/<html[^>]*>/i.test(sceneHtml)) return sceneHtml.replace(/<html[^>]*>/i, (m) => `${m}<head>${head}</head>`);
  return head + sceneHtml;
}
