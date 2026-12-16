/**
 * Native MG cache ingest (C06): binds a provider artifact (raw `.rgba` or a
 * transparent video) to the active native session for the selected MG clip.
 *
 * Nothing here guesses determinants: the operator edits the `MgKey` JSON and the
 * locator, the panel only forwards them 1:1 through `mediaCacheIngest` after the
 * freshly read render context still matches the project id / revision on screen.
 * A mismatch is reported and nothing is invoked.
 *
 * Prepopulation comes from the project manifest only (clip + canvas + timebase).
 * The panel renders exclusively inside a real native session: there is no
 * fixture, no placeholder manifest and no standalone validation-only mode.
 */
import { useEffect, useMemo, useState } from 'react';
import type { MgClip, Project } from '@next-nle/contracts';
import { getRenderContext, mediaCacheIngest, type MediaCacheIngestInput, type MediaCacheKey } from '../bridge/native-render';
import { Button } from '../design-system/components';
import { Icon } from '../design-system/Icon';
import { app, useStore } from '../state/store';
import { canvasFor } from '../preview/composition';

/** Event other surfaces listen to once a native ingest bound the clip. */
export const NATIVE_MG_BOUND_EVENT = 'next-nle:native-mg-bound';

export interface NativeMgBoundDetail {
  projectId: string;
  revision: number;
  /** Canvas of the viewport the key was built for; the Program viewer filters on it. */
  canvasId: string;
  clipId: string;
  locator: string;
  variantId: string | null;
  video: boolean;
  receipt: unknown;
}

const CODECS: MediaCacheKey['codec'][] = ['preferred', 'ffv1', 'lossless', 'hevc-alpha', 'prores4444'];

type Phase = 'idle' | 'running' | 'bound' | 'error';

function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === 'object' && v !== null && !Array.isArray(v);
}

/** Shape check only: the native side remains the authority on every determinant. */
export function checkKey(v: unknown): string | null {
  if (!isRecord(v)) return 'key 必须是 JSON 对象';
  if (typeof v.shotId !== 'string' || !v.shotId) return 'key.shotId 缺失';
  if (typeof v.sourceHash !== 'string' || !v.sourceHash) return 'key.sourceHash 缺失（来自 provider manifest）';
  if (typeof v.seed !== 'number' || !Number.isInteger(v.seed)) return 'key.seed 必须是整数';
  if (typeof v.codec !== 'string' || !CODECS.includes(v.codec as MediaCacheKey['codec'])) return `key.codec 必须是 ${CODECS.join(' | ')}`;
  for (const k of ['props', 'viewport', 'fps', 'handoffIn', 'handoffOut'] as const) {
    if (!isRecord(v[k])) return `key.${k} 必须是对象`;
  }
  if (v.durationMicros !== undefined && typeof v.durationMicros !== 'string') return 'key.durationMicros 必须是十进制微秒字符串';
  // v1.3 members: optional, but when present they must already be the shape
  // Rust `MgKey` accepts (`deny_unknown_fields`, `overrides <= 64`).
  if (v.overrides !== undefined) {
    if (!Array.isArray(v.overrides)) return 'key.overrides 必须是数组';
    if (v.overrides.length > 64) return 'key.overrides 最多 64 条';
    if (!v.overrides.every(isRecord)) return 'key.overrides 的每一项必须是对象';
  }
  if (v.webScene !== undefined) {
    if (!isRecord(v.webScene)) return 'key.webScene 必须是对象';
    if (typeof v.webScene.path !== 'string' || !v.webScene.path) return 'key.webScene.path 缺失';
    for (const field of ['sha256', 'contextHash', 'overridesHash'] as const) {
      if (typeof v.webScene[field] !== 'string' || !v.webScene[field]) return `key.webScene.${field} 缺失（来自 motion.webscene.render 回执）`;
    }
  }
  return null;
}

/**
 * The `MgKey` prefilled from the manifest (clip + canvas + timebase) for the
 * native cache ingest. `props` stays the clip's raw props and the template
 * overrides travel in their own `overrides` field — the effective (merged)
 * props belong to the provider render, never to the key identity, because the
 * backend compares `key` field by field against the clip.
 */
export function mgKeyPrefill(project: Project, clip: MgClip, canvas: Project['canvases'][number]): MediaCacheKey {
  const fps = project.timebase.fps;
  const handoff = clip.handoff ?? {};
  const overrides = clip.overrides;
  return {
    shotId: clip.shotId,
    sourceHash: '',
    props: { ...clip.props },
    viewport: { ...canvas },
    seed: clip.seed,
    handoffIn: (handoff.handoffIn ?? {}) as Record<string, unknown>,
    handoffOut: (handoff.handoffOut ?? {}) as Record<string, unknown>,
    codec: 'preferred',
    fps: { numerator: fps.numerator, denominator: fps.denominator },
    durationMicros: String(clip.durationMicros),
    ...(overrides && overrides.length > 0 ? { overrides: overrides.map((o) => ({ ...o })) } : {}),
  };
}

function errorText(e: unknown): string {
  if (e && typeof e === 'object' && 'code' in e) {
    const { code, message } = e as { code?: unknown; message?: unknown };
    return `${String(code)} · ${typeof message === 'string' ? message : '原生调用失败'}`;
  }
  return e instanceof Error ? e.message : String(e);
}

export function NativeMgIngest({ project, clip }: { project: Project; clip: MgClip }) {
  const native = useStore(app, (s) => s.native);
  const variantId = useStore(app, (s) => s.variantId);
  const aspect = useStore(app, (s) => s.aspect);
  const [locator, setLocator] = useState('');
  const [keyText, setKeyText] = useState('');
  const [video, setVideo] = useState(false);
  const [phase, setPhase] = useState<Phase>('idle');
  const [message, setMessage] = useState('');

  const canvas = useMemo(() => canvasFor(project, aspect), [project, aspect]);

  // Prepopulate from the manifest when the clip identity changes; edits are never overwritten.
  useEffect(() => {
    setKeyText(JSON.stringify(mgKeyPrefill(project, clip, canvas), null, 2));
    setLocator('');
    setVideo(false);
    setPhase('idle');
    setMessage('');
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [clip.id, project.revision, canvas.id]);

  const submit = async () => {
    const locatorText = locator.trim();
    if (!locatorText) {
      setPhase('error');
      setMessage('locator 不能为空（项目内相对 POSIX 路径）');
      return;
    }
    let parsed: unknown;
    try {
      parsed = JSON.parse(keyText);
    } catch (e) {
      setPhase('error');
      setMessage(`MgKey JSON 解析失败：${(e as Error).message}`);
      return;
    }
    const invalid = checkKey(parsed);
    if (invalid) {
      setPhase('error');
      setMessage(invalid);
      return;
    }
    setPhase('running');
    setMessage('读取原生会话…');
    try {
      const context = await getRenderContext(variantId ?? undefined);
      const current = app.get().project;
      // Both halves of the identity must still match what is on screen, or nothing is invoked.
      if (!current || current.id !== context.projectId) {
        setPhase('error');
        setMessage(`SESSION_CONFLICT · 原生会话工程 ${context.projectId} 与当前项目 ${current?.id ?? '—'} 不一致，未调用 ingest`);
        return;
      }
      if (current.revision !== context.revision) {
        setPhase('error');
        setMessage(`REVISION_CONFLICT · 原生会话 r${context.revision} 与当前项目 r${current.revision} 不一致，未调用 ingest`);
        return;
      }
      const input: MediaCacheIngestInput = {
        clipId: clip.id,
        locator: locatorText,
        expectedRevision: context.revision,
        ...(variantId ? { variantId } : {}),
        ...(video ? { video: true } : {}),
        key: parsed as MediaCacheKey,
      };
      setMessage('调用 media.cache.ingest…');
      const receipt = await mediaCacheIngest(context, input);
      const detail: NativeMgBoundDetail = {
        projectId: context.projectId,
        revision: context.revision,
        canvasId: canvas.id,
        clipId: clip.id,
        locator: locatorText,
        variantId,
        video,
        receipt,
      };
      window.dispatchEvent(new CustomEvent<NativeMgBoundDetail>(NATIVE_MG_BOUND_EVENT, { detail }));
      setPhase('bound');
      setMessage(`已绑定 · ${context.projectId} r${context.revision} · ${locatorText}`);
    } catch (e) {
      setPhase('error');
      setMessage(errorText(e));
    }
  };

  // Only a real native session renders this panel: no standalone / mock mode.
  if (!native) return null;

  return (
    <section className="insp-section" aria-label="原生 MG 缓存绑定">
      <div className="insp-section-head">
        <span>原生缓存 Ingest</span>
        <span className="section-tail">{`r${project.revision}`}</span>
      </div>
      <div className="insp-fields">
        <label className="field">
          <span className="field-label">Locator（项目相对 POSIX 路径）</span>
          <span className="field-control">
            <input
              className="input mono"
              value={locator}
              placeholder="例如 providers/<clipId>.rgba"
              aria-label="MG provider locator"
              onChange={(e) => setLocator(e.target.value)}
            />
          </span>
        </label>
        <label className="field">
          <span className="field-label">MgKey JSON</span>
          <span className="field-control">
            <textarea
              className="input mono"
              rows={10}
              spellCheck={false}
              value={keyText}
              aria-label="MgKey JSON"
              onChange={(e) => setKeyText(e.target.value)}
            />
          </span>
          <span className="field-hint">
            由项目 manifest 预填；sourceHash 需来自 provider manifest，占位值不会被接受。
          </span>
        </label>
        <label className="field field-inline">
          <span className="field-label">video</span>
          <span className="field-control">
            <input type="checkbox" checked={video} aria-label="video：透明视频源" onChange={(e) => setVideo(e.target.checked)} />
          </span>
        </label>
        <Button variant="primary" icon="check" disabled={phase === 'running'} onClick={() => void submit()}>
          {phase === 'running' ? '绑定中…' : '绑定到当前会话'}
        </Button>
        {phase !== 'idle' && (
          <div className={`insp-note${phase === 'error' ? ' is-error' : ''}`} role={phase === 'error' ? 'alert' : 'status'}>
            <Icon name={phase === 'error' ? 'warning' : phase === 'bound' ? 'check' : 'dot'} size={12} />
            <span>{message}</span>
          </div>
        )}
      </div>
    </section>
  );
}
