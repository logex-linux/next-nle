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
import type { MgClip, MgOverride, Project, WebSceneRef } from '@next-nle/contracts';

/** Supported Web Scene rendering backends (v1.3 / nleScene v2). */
export type WebSceneGraphics = NonNullable<WebSceneRef['graphics']>;
/** Deterministic multi-sample motion blur settings (v1.3 / nleScene v2). */
export type WebSceneMotionBlurConfig = NonNullable<WebSceneRef['motionBlur']>;

export interface WebSceneV2Recipe {
  readonly id: 'kinetic-spring-depth' | 'precision-ruler-metric' | 'spotlight-parallax-stage' | 'terminal-code-callout';
  readonly label: string;
  readonly path: string;
  readonly graphics: WebSceneGraphics;
  readonly depthLayer: 'above_subject' | 'behind_subject';
  readonly motionBlur?: WebSceneMotionBlurConfig;
  readonly defaultTitle: string;
  readonly defaultCallout: string;
  readonly promptHint: string;
}

/** Curated Clean-room nleScene v2 recipes (see `packages/shot-library/web-scenes/`). */
export const WEB_SCENE_V2_RECIPES: readonly WebSceneV2Recipe[] = [
  {
    id: 'kinetic-spring-depth',
    label: '弹性纵深',
    path: 'scenes/kinetic-spring-depth.html',
    graphics: 'dom',
    depthLayer: 'behind_subject',
    motionBlur: { enabled: true, samples: 8, shutterAngle: 180 },
    defaultTitle: 'Kinetic Depth',
    defaultCallout: 'Spring · Blur',
    promptHint: '在人物背后插入 kinetic-spring-depth 弹性纵深标题场景（启用 8x 运动模糊）',
  },
  {
    id: 'precision-ruler-metric',
    label: '精密游标',
    path: 'scenes/precision-ruler-metric.html',
    graphics: 'canvas2d',
    depthLayer: 'above_subject',
    defaultTitle: 'Metric Vernier',
    defaultCallout: 'Canvas 2D',
    promptHint: '在画面前景叠加 precision-ruler-metric Canvas 2D 精密游标与数值里程表',
  },
  {
    id: 'spotlight-parallax-stage',
    label: '聚光舞台',
    path: 'scenes/spotlight-parallax-stage.html',
    graphics: 'webgl',
    depthLayer: 'behind_subject',
    defaultTitle: 'Parallax Stage',
    defaultCallout: 'WebGL · 3D',
    promptHint: '在人物背后挂载 spotlight-parallax-stage WebGL 聚光视差舞台',
  },
  {
    id: 'terminal-code-callout',
    label: '终端代码',
    path: 'scenes/terminal-code-callout.html',
    graphics: 'canvas2d',
    depthLayer: 'above_subject',
    defaultTitle: 'Code Callout',
    defaultCallout: 'Typewriter',
    promptHint: '在锚点处添加 terminal-code-callout 打字机代码标注卡',
  },
] as const;

const GRAPHICS_LABEL: Record<WebSceneGraphics, string> = {
  dom: 'DOM',
  canvas2d: 'Canvas 2D',
  webgl: 'WebGL',
};

/** Resolve the effective graphics backend of a Web Scene ref (defaults to `dom`). */
export function readWebSceneGraphics(webScene: WebSceneRef | undefined): WebSceneGraphics {
  const mode = webScene?.graphics;
  if (mode === 'canvas2d' || mode === 'webgl') return mode;
  return 'dom';
}

/** Normalize optional motion-blur settings on a Web Scene ref, preserving explicit `0` shutter angles. */
export function readWebSceneMotionBlur(webScene: WebSceneRef | undefined): WebSceneMotionBlurConfig | null {
  const mb = webScene?.motionBlur;
  if (!mb || typeof mb !== 'object') return null;
  if (typeof mb.enabled !== 'boolean') return null;
  const samples = typeof mb.samples === 'number' && Number.isFinite(mb.samples) ? Math.round(mb.samples) : 2;
  const shutterAngle = typeof mb.shutterAngle === 'number' && Number.isFinite(mb.shutterAngle) ? mb.shutterAngle : 0;
  return { enabled: mb.enabled, samples, shutterAngle };
}

/** Short display label for a Web Scene graphics backend. */
export function formatWebSceneGraphicsLabel(graphics: WebSceneGraphics): string {
  return GRAPHICS_LABEL[graphics];
}

/** Short display label for optional deterministic motion blur settings. */
export function formatWebSceneMotionBlurLabel(motionBlur: WebSceneMotionBlurConfig | null): string {
  if (!motionBlur || !motionBlur.enabled) return '模糊 关闭';
  return `模糊 ${motionBlur.samples}x · ${motionBlur.shutterAngle}°`;
}

export interface WebSceneMeta {
  path: string;
  graphics: WebSceneGraphics;
  motionBlur: WebSceneMotionBlurConfig | null;
  summary: string;
}

/** Extract display-ready metadata (`path`, `graphics`, `motionBlur`) from an `MgClip`. */
export function webSceneMeta(clip: Pick<MgClip, 'webScene'> | null | undefined): WebSceneMeta | null {
  const ws = clip?.webScene;
  if (!ws || typeof ws.path !== 'string') return null;
  const graphics = readWebSceneGraphics(ws);
  const motionBlur = readWebSceneMotionBlur(ws);
  const parts = [formatWebSceneGraphicsLabel(graphics)];
  if (motionBlur?.enabled) parts.push(formatWebSceneMotionBlurLabel(motionBlur));
  return {
    path: ws.path,
    graphics,
    motionBlur,
    summary: parts.join(' · '),
  };
}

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
  graphics?: WebSceneGraphics;
  motionBlur?: WebSceneMotionBlurConfig;
}

/** Deterministic preview context for one clip at one time (never a render proof). */
export function webSceneCtx(project: Project, clip: MgClip, frameMicros: string): WebSceneCtx {
  const start = Number(clip.startMicros);
  const frame = Number(frameMicros);
  const local = Number.isFinite(frame) && Number.isFinite(start) ? Math.max(0, Math.round(frame - start)) : 0;
  const canvas = project.canvases.find((c) => c.aspectRatio === '16:9') ?? project.canvases[0];
  const graphics = clip.webScene ? readWebSceneGraphics(clip.webScene) : undefined;
  const motionBlur = readWebSceneMotionBlur(clip.webScene) ?? undefined;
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
    ...(graphics !== undefined ? { graphics } : {}),
    ...(motionBlur !== undefined ? { motionBlur } : {}),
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
