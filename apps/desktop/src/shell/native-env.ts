/**
 * Native shell handshake (macOS / WKWebView). Agent A's shell injects, before
 * any page script runs:
 *   window.__NLE_PROJECT__  = { projectRoot, locator }   (frozen; a bare root string is also accepted)
 *   window.__NLE_TITLEBAR__ = 'overlay'                  (or { style, trafficLights: {x, y}, height })
 * Both are untrusted input: parsed, validated, and never written back.
 */
import { SAFE_LOCATOR, type ProjectTarget } from '../bridge/types';

export type ProjectInjection = { ok: true; target: ProjectTarget } | { ok: false; reason: string };

/** Accepts `"/abs/root"` or `{ projectRoot, locator? }`. Returns null when nothing was injected. */
export function parseProjectInjection(raw: unknown): ProjectInjection | null {
  if (raw === undefined || raw === null) return null;
  const candidate = typeof raw === 'string' ? { projectRoot: raw } : raw;
  if (typeof candidate !== 'object') return { ok: false, reason: '__NLE_PROJECT__ 必须是路径字符串或 {projectRoot, locator}' };
  const { projectRoot, locator } = candidate as { projectRoot?: unknown; locator?: unknown };
  if (typeof projectRoot !== 'string' || !projectRoot.startsWith('/') || /[\u0000-\u001f]/.test(projectRoot)) {
    return { ok: false, reason: 'projectRoot 必须是 macOS 绝对路径' };
  }
  if (locator === undefined || locator === null || locator === '') return { ok: true, target: { projectRoot } };
  if (typeof locator !== 'string' || !SAFE_LOCATOR.test(locator)) {
    return { ok: false, reason: `locator「${String(locator)}」必须是工程内相对 POSIX 路径` };
  }
  return { ok: true, target: { projectRoot, locator } };
}

export interface TitlebarMetrics {
  style: 'overlay' | 'native';
  /** Left inset that clears the traffic-light cluster, in CSS px. */
  insetLeft: number;
  /** Bar height whose vertical centre matches the traffic lights. */
  height: number;
  trafficLights: { x: number; y: number };
}

/** macOS standard window buttons: 12 pt circles, 20 pt centre-to-centre → 52 pt cluster. */
const CLUSTER_W = 52;
const BUTTON = 12;
const GAP_AFTER = 16;
/** Matches `trafficLightPosition` in the shell's window config. */
export const DEFAULT_TRAFFIC_LIGHTS = { x: 14, y: 14 } as const;
export const NATIVE_TOPBAR_H = 44;

export function titlebarMetrics(trafficLights: { x: number; y: number } = DEFAULT_TRAFFIC_LIGHTS, height?: number): TitlebarMetrics {
  const centreline = 2 * (trafficLights.y + BUTTON / 2);
  return {
    style: 'overlay',
    insetLeft: Math.ceil(trafficLights.x + CLUSTER_W + GAP_AFTER),
    height: Math.round(Math.min(64, Math.max(36, height ?? centreline))),
    trafficLights,
  };
}

const NATIVE: TitlebarMetrics = { style: 'native', insetLeft: 0, height: NATIVE_TOPBAR_H, trafficLights: { x: 0, y: 0 } };

const finite = (v: unknown, lo: number, hi: number): v is number => typeof v === 'number' && Number.isFinite(v) && v >= lo && v <= hi;

/** Accepts `'overlay'`, `'native'`, or `{ style, trafficLights?: {x, y}, height? }`. Anything else → native. */
export function parseTitlebar(raw: unknown): TitlebarMetrics {
  if (raw === 'overlay') return titlebarMetrics();
  if (!raw || typeof raw !== 'object') return NATIVE;
  const { style, trafficLights, height } = raw as { style?: unknown; trafficLights?: { x?: unknown; y?: unknown }; height?: unknown };
  if (style !== 'overlay') return NATIVE;
  const lights = trafficLights && finite(trafficLights.x, 0, 200) && finite(trafficLights.y, 0, 100) ? { x: trafficLights.x, y: trafficLights.y } : DEFAULT_TRAFFIC_LIGHTS;
  return titlebarMetrics(lights, finite(height, 24, 96) ? height : undefined);
}

/** Applies the metrics as attributes/CSS variables on <html>; the top bar reads them. */
export function applyTitlebar(root: HTMLElement, metrics: TitlebarMetrics): void {
  root.dataset.titlebar = metrics.style;
  root.style.setProperty('--titlebar-inset', `${metrics.insetLeft}px`);
  root.style.setProperty('--topbar-h', `${metrics.height}px`);
}

interface NativeWindow {
  __NLE_PROJECT__?: unknown;
  __NLE_TITLEBAR__?: unknown;
  __TAURI_INTERNALS__?: unknown;
}

/** The exact injected string, but only when it is bounded and free of control characters. */
export type RawInjection = { ok: true; text: string } | { ok: false; reason: string };

const RAW_MAX = 64;

/**
 * Validated view of a raw injected string for read-only receipts. The exact
 * text is exposed only when it is a non-empty string of at most `RAW_MAX`
 * characters without control characters; anything else is reported as rejected
 * and its bytes are never copied into the DOM.
 */
export function rawInjection(raw: unknown): RawInjection | null {
  if (raw === undefined || raw === null) return null;
  if (typeof raw !== 'string') return { ok: false, reason: '不是字符串' };
  if (raw.length === 0 || raw.length > RAW_MAX) return { ok: false, reason: `长度 ${raw.length} 不在 1..${RAW_MAX}` };
  if (/[\u0000-\u001f\u007f]/.test(raw)) return { ok: false, reason: '含控制字符' };
  return { ok: true, text: raw };
}

export function readNativeEnv(win: unknown = typeof window === 'undefined' ? undefined : window) {
  const w = (win ?? {}) as NativeWindow;
  return {
    isNative: w.__TAURI_INTERNALS__ !== undefined,
    project: parseProjectInjection(w.__NLE_PROJECT__),
    titlebar: parseTitlebar(w.__NLE_TITLEBAR__),
    /** Exact raw `__NLE_TITLEBAR__` string when it validates, otherwise why it was refused. */
    titlebarRaw: rawInjection(w.__NLE_TITLEBAR__),
  };
}

/** Converts a dropped absolute file path into a locator inside the project root, or explains why it cannot be used. */
export function locatorFromPath(projectRoot: string, absolute: string): { ok: true; locator: string } | { ok: false; reason: string } {
  const root = projectRoot.replace(/\/+$/, '');
  const path = absolute.normalize('NFC');
  if (!path.startsWith(`${root.normalize('NFC')}/`)) return { ok: false, reason: '素材必须放在工程目录内（项目只保存相对路径）' };
  const locator = path.slice(root.normalize('NFC').length + 1);
  if (!SAFE_LOCATOR.test(locator)) return { ok: false, reason: `路径「${locator}」不是合法的工程相对路径` };
  return { ok: true, locator };
}
