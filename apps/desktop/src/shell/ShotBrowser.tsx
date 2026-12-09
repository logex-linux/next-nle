/** Shot browser: semantic retrieval + one deterministic thumbnail per library shot. */
import { useEffect, useMemo, useRef, useState } from 'react';
import type { NarrativeRole } from '@next-nle/contracts';
import { durationInFramesFromMicros, sceneToSvg } from '@next-nle/motion-engine';
import { renderShotFrame, sampleRequest, searchShots, shotLibrary } from '@next-nle/shot-library';
import { Icon } from '../design-system/Icon';
import { insertMgClipBody } from '../bridge/commands';
import { dispatch } from '../state/session';
import { app, notify, playhead, useStore } from '../state/store';
import { planInsert, seedFor } from './shot-insert';

const ROLES: Array<{ value: NarrativeRole | 'all'; label: string }> = [
  { value: 'all', label: '全部' },
  { value: 'hook', label: '钩子' },
  { value: 'input', label: '输入' },
  { value: 'action', label: '动作' },
  { value: 'response', label: '反应' },
  { value: 'result', label: '结果' },
  { value: 'callout', label: '标注' },
  { value: 'handoff', label: '接力' },
];

const thumbCache = new Map<string, string | null>();

function thumbnail(shotId: string, orientation: '16:9' | '9:16' | '1:1'): string | null {
  const key = `${shotId}|${orientation}`;
  if (thumbCache.has(key)) return thumbCache.get(key) ?? null;
  try {
    const base = sampleRequest(shotId, orientation, 'zh', { scale: 0.2 });
    const frame = Math.max(0, Math.round(base.durationInFrames * 0.45));
    const svg = sceneToSvg(renderShotFrame({ ...base, frame }).scene);
    thumbCache.set(key, svg);
    return svg;
  } catch {
    thumbCache.set(key, null);
    return null;
  }
}

function ShotThumb({ shotId, orientation, durationInFrames }: { shotId: string; orientation: '16:9' | '9:16' | '1:1'; durationInFrames: number }) {
  const svg = useMemo(() => thumbnail(shotId, orientation), [shotId, orientation]);
  return (
    <div className="shot-thumb">
      {svg ? <div dangerouslySetInnerHTML={{ __html: svg }} /> : <div className="shot-thumb-fallback">无预览</div>}
      <span className="thumb-badge">{durationInFrames}f</span>
    </div>
  );
}

export function ShotBrowser() {
  const project = useStore(app, (s) => s.project);
  const aspect = useStore(app, (s) => s.aspect);
  const [text, setText] = useState('');
  const [role, setRole] = useState<NarrativeRole | 'all'>('all');
  const searchRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.metaKey && e.key.toLowerCase() === 'f') {
        e.preventDefault();
        searchRef.current?.focus();
        searchRef.current?.select();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  const matches = useMemo(() => {
    const query = { text: text.trim() || undefined, role: role === 'all' ? undefined : role } as const;
    // Default view follows the library's narrative order; a query keeps relevance order.
    if (!query.text && !query.role) return shotLibrary.shots.map((shot) => ({ shot, score: 1, reasons: [] }));
    return searchShots(shotLibrary.shots, query);
  }, [text, role]);

  const insert = async (shotId: string) => {
    if (!project) return;
    const start = playhead.get().micros;
    const plan = planInsert(project, shotId, start, crypto.randomUUID(), seedFor(shotId, start));
    if (!plan.ok) {
      notify('error', plan.error);
      return;
    }
    const c = plan.plan.clip;
    const result = await dispatch(
      insertMgClipBody(plan.plan.trackId, {
        id: c.id,
        name: c.name,
        shotId: c.shotId,
        startMicros: Number(c.startMicros),
        durationMicros: Number(c.durationMicros),
        seed: c.seed,
        props: c.props,
        handoff: c.handoff,
      }),
    );
    if (result.ok) {
      app.set((s) => ({ ...s, selection: plan.plan.clip.id }));
      notify('success', plan.plan.chainedFrom ? `已插入「${plan.plan.clip.name}」· 接力自 ${plan.plan.chainedFrom}` : `已插入「${plan.plan.clip.name}」`);
    }
  };

  return (
    <div className="browser">
      <div className="browser-tools">
        <label className="search-box">
          <Icon name="search" size={13} />
          <input ref={searchRef} value={text} onChange={(e) => setText(e.target.value)} placeholder="搜索镜头 / 标签 / 角色" aria-label="搜索镜头" spellCheck={false} />
          <kbd className="kbd">⌘F</kbd>
        </label>
        <div className="chip-row" role="group" aria-label="叙事角色">
          {ROLES.map((r) => (
            <button key={r.value} type="button" className={`chip${role === r.value ? ' is-on' : ''}`} aria-pressed={role === r.value} onClick={() => setRole(r.value)}>
              {r.label}
            </button>
          ))}
        </div>
      </div>
      <div className="shot-list">
        {matches.length === 0 && <div className="insp-note">没有匹配的镜头。试试「hook」「代码」「结果」。</div>}
        {matches.map(({ shot }) => (
          <article
            key={shot.shotId}
            className="shot-card"
            role="button"
            tabIndex={0}
            title={`插入到播放头 · ${shot.title}`}
            onClick={() => void insert(shot.shotId)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' || e.key === ' ') {
                e.preventDefault();
                void insert(shot.shotId);
              }
            }}
          >
            <ShotThumb
              shotId={shot.shotId}
              orientation={aspect}
              durationInFrames={project ? durationInFramesFromMicros(shot.renderHints.defaultDurationMicros, project.timebase.fps.numerator, project.timebase.fps.denominator) : 0}
            />
            <div className="shot-meta">
              <span className="shot-title">{shot.title.split(' / ')[0]}</span>
              <span className="shot-sub">
                <span className="badge">{shot.narrativeRole}</span>
                <span className="dot-sep">·</span>
                <span>{(Number(shot.renderHints.defaultDurationMicros) / 1e6).toFixed(1)}s</span>
              </span>
              <span className="shot-sub">{shot.semanticTags.slice(0, 3).join(' · ')}</span>
            </div>
            <span className="shot-insert">
              <span className="btn btn-primary btn-sm">
                <Icon name="plus" size={12} /> 插入
              </span>
            </span>
          </article>
        ))}
      </div>
    </div>
  );
}
