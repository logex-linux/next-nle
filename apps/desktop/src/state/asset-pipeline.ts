/**
 * Asset import pipeline: project-relative locator → probe → atomic import →
 * (transcode/proxy when WKWebView cannot decode the source) → ready.
 * Pure state + a runner that talks only to the EditorBridge seam, so it is
 * identical against the mock and the native shell and fully unit-testable.
 */
import type { Project } from '@next-nle/contracts';
import { checkProxyReceipt, SAFE_LOCATOR, type AssetImportReceipt, type AssetKind, type EditorBridge, type MediaProbeReceipt } from '../bridge/types';

export type AssetStage = 'queued' | 'probing' | 'importing' | 'transcoding' | 'proxying' | 'ready' | 'needs-proxy' | 'missing' | 'failed';

/** Derived compatibility artifact actually written by the backend. */
export interface TaskProxy {
  relativePath: string;
  contentHash: string;
  encoder: string;
}

export interface AssetTask {
  id: string;
  locator: string;
  kind: AssetKind | null;
  stage: AssetStage;
  progress: number;
  message: string;
  assetId?: string;
  /** Present only after a valid proxy receipt; the source asset identity is never rewritten. */
  proxy?: TaskProxy;
  error?: { code: string; message: string };
}

export const STAGE_LABEL: Record<AssetStage, string> = {
  queued: '排队',
  probing: '兼容探测中',
  importing: '入库中',
  transcoding: '自动转码中',
  proxying: '代理构建中',
  ready: '就绪',
  'needs-proxy': '需代理',
  missing: '媒体缺失',
  failed: '失败',
};

export const ACTIVE_STAGES: ReadonlySet<AssetStage> = new Set(['queued', 'probing', 'importing', 'transcoding', 'proxying']);

const EXT_KIND: Record<string, AssetKind> = {
  mp4: 'footage', mov: 'footage', m4v: 'footage', mkv: 'footage', webm: 'footage', mxf: 'footage', avi: 'footage',
  wav: 'audio', aif: 'audio', aiff: 'audio', mp3: 'audio', m4a: 'audio', aac: 'audio', flac: 'audio', caf: 'audio',
  png: 'image', jpg: 'image', jpeg: 'image', heic: 'image', webp: 'image', tif: 'image', tiff: 'image',
};

export function kindForLocator(locator: string): AssetKind | null {
  const ext = locator.split('.').pop()?.toLowerCase() ?? '';
  return EXT_KIND[ext] ?? null;
}

/** Probe-based kind wins over the extension (a .mov may be audio-only). */
export function kindFromProbe(probe: MediaProbeReceipt['probe'], fallback: AssetKind | null): AssetKind {
  const kinds = new Set(probe.streams.map((s) => s.kind));
  if (kinds.has('video')) return fallback === 'image' ? 'image' : 'footage';
  if (kinds.has('audio')) return 'audio';
  return fallback ?? 'footage';
}

/** Codecs WKWebView / AVFoundation decode in hardware on Apple Silicon. */
const NATIVE_VIDEO = new Set(['h264', 'hevc', 'h265', 'prores', 'mjpeg', 'png']);
const NATIVE_AUDIO = new Set(['aac', 'mp3', 'pcm_s16le', 'pcm_s24le', 'pcm_f32le', 'alac', 'flac', 'opus']);
const NATIVE_CONTAINER = new Set(['mov', 'mp4', 'm4a', 'mov,mp4,m4a,3gp,3g2,mj2', 'wav', 'aiff', 'mp3', 'png', 'jpeg', 'image2']);

export type Compatibility = { playable: true } | { playable: false; reason: string };

export function playbackCompatibility(probe: MediaProbeReceipt['probe']): Compatibility {
  for (const s of probe.streams) {
    const codec = s.codec.toLowerCase();
    if (s.kind === 'video' && !NATIVE_VIDEO.has(codec)) return { playable: false, reason: `视频编码 ${s.codec} 无法在 WKWebView 中解码` };
    if (s.kind === 'audio' && !NATIVE_AUDIO.has(codec) && !codec.startsWith('pcm_')) return { playable: false, reason: `音频编码 ${s.codec} 无法在 WKWebView 中解码` };
  }
  const container = probe.container.toLowerCase();
  if (![...NATIVE_CONTAINER].some((c) => container === c || container.split(',').includes(c))) {
    return { playable: false, reason: `容器 ${probe.container} 需转封装` };
  }
  return { playable: true };
}

export function validateLocator(locator: string): string | null {
  const trimmed = locator.trim();
  if (!trimmed) return '请输入工程内相对路径';
  if (!SAFE_LOCATOR.test(trimmed)) return '路径必须是工程内相对 POSIX 路径（不能以 / 开头，不能包含 .. 或 \\）';
  if (!kindForLocator(trimmed)) return '不支持的素材扩展名';
  return null;
}

export function newTask(id: string, locator: string): AssetTask {
  const error = validateLocator(locator);
  return error
    ? { id, locator, kind: null, stage: 'failed', progress: 0, message: error, error: { code: 'VALIDATION_FAILED', message: error } }
    : { id, locator: locator.trim(), kind: kindForLocator(locator), stage: 'queued', progress: 0, message: STAGE_LABEL.queued };
}

const MISSING_CODES = new Set(['IO_ERROR', 'NOT_FOUND', 'MEDIA_MISSING', 'PATH_NOT_FOUND']);

function failure(e: unknown): { code: string; message: string } {
  if (e && typeof e === 'object' && typeof (e as { code?: unknown }).code === 'string') {
    const { code: fallbackCode, message, data } = e as {
      code: string;
      message?: string;
      data?: { nativeCode?: string; expectedRevision?: unknown; actualRevision?: unknown };
    };
    const code = data?.nativeCode ?? fallbackCode;
    const text = message ?? fallbackCode;
    if (code === 'REVISION_CONFLICT' && data && typeof data === 'object' && !Array.isArray(data)) {
      const { expectedRevision, actualRevision } = data;
      if (
        typeof expectedRevision === 'number' && Number.isSafeInteger(expectedRevision) && expectedRevision >= 0 &&
        typeof actualRevision === 'number' && Number.isSafeInteger(actualRevision) && actualRevision >= 0
      ) {
        return { code, message: `${text} · expectedRevision=${expectedRevision} · actualRevision=${actualRevision}` };
      }
    }
    return { code, message: text };
  }
  return { code: 'INTERNAL', message: e instanceof Error ? e.message : String(e) };
}

export interface ImportDeps {
  bridge: EditorBridge;
  /** Current revision at the moment of import (never cached across awaits). */
  revision: () => number;
  newId: () => string;
  update: (task: AssetTask) => void;
  /** Called with the committed project after a successful import. */
  committed?: (project: Project) => void;
}

/** Drives one task to a terminal stage. Never throws; every failure is reported on the task. */
export async function runImport(task: AssetTask, deps: ImportDeps): Promise<AssetTask> {
  let current = task;
  const set = (patch: Partial<AssetTask>) => {
    current = { ...current, ...patch };
    deps.update(current);
    return current;
  };
  if (current.stage === 'failed') return current;
  const { bridge } = deps;
  if (!bridge.probeMedia || !bridge.importAsset) {
    return set({ stage: 'failed', message: '当前后端不支持工程内素材导入', error: { code: 'UNSUPPORTED', message: 'media import unavailable' } });
  }
  const owner = bridge.sessionIdentity?.();
  const sourceRoot = bridge.fileInfo?.()?.projectRoot ?? null;
  let receipt: MediaProbeReceipt;
  try {
    set({ stage: 'probing', progress: 0.1, message: STAGE_LABEL.probing });
    receipt = await bridge.probeMedia(current.locator);
  } catch (e) {
    const err = failure(e);
    const missing = MISSING_CODES.has(err.code);
    return set({ stage: missing ? 'missing' : 'failed', progress: 0, message: missing ? `文件不存在：${current.locator}` : `${err.code}: ${err.message}`, error: err });
  }
  const kind = kindFromProbe(receipt.probe, current.kind);
  const degraded = receipt.probeBackend !== 'ffprobe' && receipt.probeBackend !== 'mock';
  let imported: AssetImportReceipt;
  try {
    set({ kind, stage: 'importing', progress: 0.4, message: degraded ? `入库中（探测降级：${receipt.probeBackend}）` : STAGE_LABEL.importing });
    if (bridge.sessionIdentity?.() !== owner) throw { code: 'SESSION_CONFLICT', message: '探测后原生会话已切换' };
    const assetId = deps.newId();
    imported = await bridge.importAsset({ locator: current.locator, assetId, kind, commandId: deps.newId(), expectedRevision: deps.revision() });
    deps.committed?.(imported.project);
    set({ assetId: imported.asset.id, progress: 0.6 });
  } catch (e) {
    const err = failure(e);
    return set({ stage: 'failed', progress: 0, message: `${err.code}: ${err.message}`, error: err });
  }
  const compat = playbackCompatibility(receipt.probe);
  if (compat.playable) return set({ stage: 'ready', progress: 1, message: degraded ? `就绪 · 探测降级（${receipt.probeBackend}）` : '就绪 · 原生可解码' });
  if (!bridge.prepareProxy || !bridge.status().capabilities.proxyPrepare) {
    return set({ stage: 'needs-proxy', progress: 1, message: `${compat.reason}；后端未开放代理构建，预览使用占位帧` });
  }
  // The proxy must be prepared in the session/file context the source was imported into.
  const source = { sessionId: owner, projectId: imported.project.id, projectRoot: sourceRoot ?? undefined, expectedSourceHash: imported.asset.contentHash };
  try {
    set({ stage: 'transcoding', progress: 0.65, message: compat.reason });
    const raw = await bridge.prepareProxy(current.locator, (p) => set({ stage: p.phase, progress: 0.6 + 0.4 * Math.max(0, Math.min(1, p.progress)), message: STAGE_LABEL[p.phase] }), source);
    const checked = checkProxyReceipt(raw, current.locator);
    if (!checked.ok) throw { code: 'PROXY_RECEIPT_INVALID', message: checked.reason };
    const proxy: TaskProxy = { relativePath: checked.receipt.relativePath, contentHash: checked.receipt.contentHash, encoder: checked.receipt.encoder };
    return set({ stage: 'ready', progress: 1, proxy, message: `就绪 · 代理已生成 ${proxy.relativePath}（${proxy.encoder}）` });
  } catch (e) {
    const err = failure(e);
    return set({ stage: 'needs-proxy', progress: 1, proxy: undefined, message: `代理失败 ${err.code}: ${err.message}`, error: err });
  }
}

export type AssetHealth = 'ok' | 'missing' | 'changed' | 'unknown';

export interface AssetCheck {
  assetId: string;
  health: AssetHealth;
  message: string;
  /** Hash found on disk when it differs from the project. */
  diskHash?: string;
}

/** Re-probes every asset path to detect missing or replaced media. */
export async function verifyAssets(bridge: EditorBridge, project: Project): Promise<AssetCheck[]> {
  if (!bridge.probeMedia) return project.assets.map((a) => ({ assetId: a.id, health: 'unknown', message: '后端不支持素材校验' }));
  const out: AssetCheck[] = [];
  for (const asset of project.assets) {
    if (asset.kind === 'mg' || asset.kind === 'font') {
      out.push({ assetId: asset.id, health: 'ok', message: '内置资源' });
      continue;
    }
    try {
      const receipt = await bridge.probeMedia(asset.relativePath);
      out.push(
        receipt.contentHash === asset.contentHash
          ? { assetId: asset.id, health: 'ok', message: '在线' }
          : { assetId: asset.id, health: 'changed', message: '磁盘文件内容已变化', diskHash: receipt.contentHash },
      );
    } catch (e) {
      const err = failure(e);
      out.push({ assetId: asset.id, health: MISSING_CODES.has(err.code) ? 'missing' : 'unknown', message: `${err.code}: ${err.message}` });
    }
  }
  return out;
}

/**
 * Reconnect a missing asset to a new locator through one EditorCommand
 * (`project.patch`). Content must match unless `acceptDifferentContent`.
 */
export async function planReconnect(
  bridge: EditorBridge,
  project: Project,
  assetId: string,
  locator: string,
  acceptDifferentContent = false,
): Promise<{ ok: true; body: import('@next-nle/contracts').CommandBody; sameContent: boolean } | { ok: false; reason: string; sameContent?: false }> {
  const index = project.assets.findIndex((a) => a.id === assetId);
  if (index < 0) return { ok: false, reason: '素材不存在' };
  const invalid = SAFE_LOCATOR.test(locator.trim()) ? null : '路径必须是工程内相对 POSIX 路径';
  if (invalid) return { ok: false, reason: invalid };
  if (!bridge.probeMedia) return { ok: false, reason: '当前后端不支持探测' };
  let receipt: MediaProbeReceipt;
  try {
    receipt = await bridge.probeMedia(locator.trim());
  } catch (e) {
    const err = failure(e);
    return { ok: false, reason: `${err.code}: ${err.message}` };
  }
  const asset = project.assets[index]!;
  const sameContent = receipt.contentHash === asset.contentHash;
  if (!sameContent && !acceptDifferentContent) return { ok: false, reason: '新文件内容与原素材不同（contentHash 不一致）', sameContent: false };
  const base = `/assets/${index}`;
  const operations = [
    { op: 'test' as const, path: `${base}/id`, value: asset.id },
    { op: 'replace' as const, path: `${base}/relativePath`, value: receipt.relativePath },
    ...(sameContent
      ? []
      : [
          { op: 'replace' as const, path: `${base}/contentHash`, value: receipt.contentHash },
          { op: 'add' as const, path: `${base}/probe`, value: receipt.probe },
        ]),
  ];
  return { ok: true, sameContent, body: { type: 'project.patch', patch: { operations: operations as [typeof operations[number], ...typeof operations] } } };
}
