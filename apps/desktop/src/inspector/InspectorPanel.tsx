/** Right dock: schema-driven clip inspector, per-type fields, handoff debugger, continuity diagnostics. */
import { useMemo, type ReactNode } from 'react';
import type { Project } from '@next-nle/contracts';
import { formatSchemaErrors, validateSchema, type SchemaNode } from '@next-nle/motion-engine';
import { getLibraryShot } from '@next-nle/shot-library';
import { removeClipBody, renameClipBody, setClipFieldBody, setMgPropBody, setSeedBody } from '../bridge/commands';
import { CommitText, Field, IconButton, Kbd, ScrubSlider } from '../design-system/components';
import { Icon, type IconName } from '../design-system/Icon';
import { dispatch } from '../state/session';
import { app, notify, useStore } from '../state/store';
import { timecode } from '../timeline/geometry';
import {
  clipKindLabel,
  continuityIssues,
  formatSeconds,
  handoffCarriesOutgoing,
  locateClip,
  mgIncoming,
  nextSeed,
  outgoingHandoff,
  timingOf,
  type AnyClip,
  type ClipLocation,
  type MgClip,
} from './clip-model';
import { ControlField } from './ControlField';
import { HandoffDebugger } from './HandoffDebugger';
import { NativeMgIngest } from './NativeMgIngest';
import { DirectorQcPanel } from '../qc/DirectorQcPanel';
import { HybridDirectorPanel } from '../director/HybridDirectorPanel';
import { OverridesPanel } from '../webscene/OverridesPanel';
import { AdaptiveMotionPanel } from '../perception/AdaptiveMotionPanel';
import { PerceptionWorkspace } from '../perception/PerceptionWorkspace';
import { fieldsFor } from './schema-controls';

const EMPTY_DRAFT: Record<string, unknown> = {};

const TYPE_ICON: Record<string, IconName> = { mg: 'motion', footage: 'film', audio: 'audio', subtitle: 'captions', overlay: 'layers' };

function setDraft(clipId: string, key: string, value: unknown) {
  app.set((s) => ({ ...s, drafts: { ...s.drafts, [clipId]: { ...(s.drafts[clipId] ?? {}), [key]: value } } }));
}

function clearDraft(clipId: string, key: string) {
  app.set((s) => {
    const current = s.drafts[clipId];
    if (!current || !(key in current)) return s;
    const next = { ...current };
    delete next[key];
    return { ...s, drafts: { ...s.drafts, [clipId]: next } };
  });
}

function Section({ title, tail, children, action }: { title: string; tail?: string; children: ReactNode; action?: ReactNode }) {
  return (
    <section className="insp-section">
      <div className="insp-section-head">
        <span>{title}</span>
        {action}
        {tail && <span className="section-tail">{tail}</span>}
      </div>
      {children}
    </section>
  );
}

function KV({ k, v, wrap }: { k: string; v: React.ReactNode; wrap?: boolean }) {
  return (
    <div className="kv-row">
      <span className="kv-key">{k}</span>
      <span className={`kv-val${wrap ? ' wrap' : ''}`}>{v}</span>
    </div>
  );
}

export function InspectorPanel() {
  const project = useStore(app, (s) => s.project);
  const selection = useStore(app, (s) => s.selection);
  const loc = project ? locateClip(project, selection) : null;

  return (
    <aside className="inspector" aria-label="Inspector">
      {project && loc ? <ClipHeader project={project} loc={loc} /> : <div className="insp-head"><span className="insp-title">检查器</span><span className="insp-sub">Inspector</span></div>}
      <div className="insp-body">
        {project && loc ? <ClipInspector project={project} loc={loc} /> : project ? <ProjectOverview project={project} /> : null}
        {project && <PerceptionWorkspace project={project} clip={loc?.clip ?? null} />}
        {project && <HybridDirectorPanel project={project} />}
      </div>
    </aside>
  );
}

function ClipHeader({ project, loc }: { project: Project; loc: ClipLocation }) {
  const clip = loc.clip;
  const t = timingOf(clip);
  return (
    <header className="insp-head">
      <div className="insp-title">
        <Icon name={TYPE_ICON[clip.type] ?? 'layers'} size={14} />
        <span className="insp-name" title={clip.name}>
          {clip.name}
        </span>
        <span className="badge">{clipKindLabel(clip)}</span>
      </div>
      <IconButton
        icon="trash"
        label="删除片段"
        shortcut="⌫"
        onClick={async () => {
          const result = await dispatch(removeClipBody(clip.id));
          if (result.ok) app.set((s) => ({ ...s, selection: null }));
        }}
      />
      <div className="insp-sub">
        <span>{loc.track.name}</span>
        <span>·</span>
        <span className="tnum">
          {timecode(t.start, project.timebase.fps)} → {timecode(t.end, project.timebase.fps)}
        </span>
        <span>·</span>
        <span className="tnum">{formatSeconds(t.duration)}</span>
      </div>
    </header>
  );
}

function ProjectOverview({ project }: { project: Project }) {
  const clips = project.tracks.reduce((n, t) => n + t.clips.length, 0);
  const fps = project.timebase.fps;
  return (
    <>
      <Section title="项目" tail={`r${project.revision}`}>
        <div className="insp-fields">
          <KV k="名称" v={project.name} wrap />
          <KV k="时基" v={`${fps.numerator}/${fps.denominator} fps · µs`} />
          <KV k="轨道 / 片段" v={`${project.tracks.length} / ${clips}`} />
          <KV k="画布" v={project.canvases.map((c) => `${c.aspectRatio} ${c.width}×${c.height}`).join(' · ')} wrap />
          <KV k="锚点" v={`${project.semanticAnchors.length}`} />
          <KV k="Cue → SFX" v={`${project.cueToSfx.length}`} />
          <KV k="变体" v={`${project.variants.length}`} />
        </div>
      </Section>
      <Section title="使用提示">
        <div className="insp-fields">
          <div className="insp-note">
            <Icon name="dot" size={12} />
            <span>
              在时间线选择片段编辑参数；<Kbd>Space</Kbd> 播放，<Kbd>⌘Z</Kbd> 撤销，<Kbd>S</Kbd> 吸附，<Kbd>⌘0</Kbd> 适配窗口。
            </span>
          </div>
        </div>
      </Section>
    </>
  );
}

function ClipInspector({ project, loc }: { project: Project; loc: ClipLocation }) {
  const clip = loc.clip;
  const t = timingOf(clip);
  const issues = useMemo(() => continuityIssues(project, clip), [project, clip]);

  return (
    <>
      <Section title="片段">
        <div className="insp-fields">
          <Field label="名称">
            <CommitText value={clip.name} label="片段名称" onCommit={(v) => void dispatch(renameClipBody(clip.id, v))} />
          </Field>
          <div className="insp-grid2">
            <KV k="入点" v={timecode(t.start, project.timebase.fps)} />
            <KV k="出点" v={timecode(t.end, project.timebase.fps)} />
          </div>
          <KV k="时长" v={`${formatSeconds(t.duration)} · ${Math.round((t.duration / 1_000_000) * (project.timebase.fps.numerator / project.timebase.fps.denominator))} 帧`} />
          <KV k="轨道" v={`${loc.track.name}${loc.track.locked ? ' · 已锁定' : ''}`} />
        </div>
      </Section>

      {clip.type === 'mg' && <MgSections project={project} clip={clip} />}
      {clip.type === 'footage' && <FootageSection project={project} clip={clip} />}
      {clip.type === 'audio' && <AudioSection project={project} clip={clip} />}
      {clip.type === 'subtitle' && <SubtitleSection clip={clip} />}
      {clip.type === 'overlay' && (
        <Section title="叠加层">
          <div className="insp-fields">
            <KV k="变体" v={clip.variantId} wrap />
            <KV k="启用" v={clip.enabled ? '是' : '否'} />
          </div>
        </Section>
      )}

      <Section title="连续性" tail={issues.length ? `${issues.length} 项` : '通过'}>
        <div className="insp-fields">
          {issues.length === 0 ? (
            <div className="insp-note">
              <Icon name="check" size={12} />
              <span>安全区、片段边界与信号范围检查通过。</span>
            </div>
          ) : (
            issues.map((issue) => (
              <div key={issue.code + issue.text} className={`insp-note ${issue.level === 'error' ? 'is-error' : 'is-warn'}`}>
                <Icon name="warning" size={12} />
                <span>
                  <b>{issue.level === 'error' ? '错误' : '提示'}</b> · {issue.text}
                </span>
              </div>
            ))
          )}
        </div>
      </Section>
    </>
  );
}

function MgSections({ project, clip }: { project: Project; clip: MgClip }) {
  const shot = getLibraryShot(clip.shotId);
  const drafts = (useStore(app, (s) => s.drafts[clip.id]) ?? EMPTY_DRAFT) as Record<string, unknown>;
  const incoming = useMemo(() => mgIncoming(project, clip), [project, clip]);
  const carries = handoffCarriesOutgoing(clip, incoming?.clip ?? null);
  const out = useMemo(() => outgoingHandoff(project, clip), [project, clip]);
  const values = { ...clip.props, ...drafts };
  const schema = shot?.definition.propsSchema as SchemaNode | undefined;
  // `adaptive` is derived, read-only props owned by AdaptiveMotionPanel; it is
  // persisted only through that panel's explicit EditorCommand.
  const fields = useMemo(() => (schema ? fieldsFor(schema).filter((field) => field.key !== 'adaptive') : []), [schema]);
  const consumesAdaptive = useMemo(() => !!schema?.properties && Object.prototype.hasOwnProperty.call(schema.properties, 'adaptive'), [schema]);

  const commitProp = async (key: string, value: unknown) => {
    const next = { ...clip.props, [key]: value };
    if (schema) {
      const errors = validateSchema(schema, next);
      if (errors.length) {
        notify('error', `props 未通过校验：${formatSchemaErrors(errors.slice(0, 2))}`);
        return;
      }
    }
    clearDraft(clip.id, key);
    await dispatch(setMgPropBody(clip, key, value));
  };

  return (
    <>
      <Section title="镜头" tail={shot?.definition.narrativeRole ?? 'unknown'}>
        <div className="insp-fields">
          {shot ? (
            <>
              <KV k="Shot ID" v={shot.definition.shotId} wrap />
              <KV k="标题" v={shot.definition.title} wrap />
              <KV k="类别" v={`${shot.definition.category} · ${shot.definition.supportedOrientations.join(' / ')}`} wrap />
            </>
          ) : (
            <div className="insp-note is-error">
              <Icon name="warning" size={12} />
              <span>镜头库中不存在「{clip.shotId}」。</span>
            </div>
          )}
          <div className="seed-row">
            <Field label="Seed（确定性随机源）">
              <CommitText
                value={String(clip.seed)}
                label="Seed"
                mono
                onCommit={(v) => {
                  const n = Number(v);
                  if (Number.isInteger(n) && n >= 0 && n <= 0xffffffff) void dispatch(setSeedBody(clip.id, n));
                  else notify('error', 'seed 必须是 0–4294967295 的整数');
                }}
              />
            </Field>
            <IconButton icon="redo" label="下一个 seed" onClick={() => void dispatch(setSeedBody(clip.id, nextSeed(clip.seed)))} />
          </div>
          <label className="field">
            <span className="field-label">景深层级</span>
            <span className="field-control">
              <select
                className="input"
                aria-label="景深层级"
                value={clip.depthLayer ?? 'above_subject'}
                onChange={(e) => void dispatch(setClipFieldBody(clip.id, '/depthLayer', e.target.value))}
              >
                <option value="above_subject">画面前景（above_subject）</option>
                <option value="behind_subject">人物背后（behind_subject）</option>
              </select>
            </span>
          </label>
          <div className={`insp-note${carries ? '' : ' is-error'}`}>
            <Icon name={carries ? 'check' : 'warning'} size={12} />
            <span>
              {incoming
                ? carries
                  ? `与「${incoming.clip.name}」无缝衔接：焦点、动量与 outgoing 层均已携带。`
                  : `「${incoming.clip.name}」紧邻本镜头，但 handoff.outgoing 缺失或不匹配。`
                : '无前序 MG 片段：镜头从默认 handoffIn 开始。'}
            </span>
          </div>
        </div>
      </Section>

      <Section title="参数 Props" tail={`${fields.length}`}>
        <div className="insp-fields">
          {fields.length === 0 && <div className="insp-note">该镜头没有可编辑参数。</div>}
          {fields.map((field) => (
            <ControlField
              key={field.key}
              field={field}
              value={values[field.key]}
              committed={clip.props[field.key]}
              onInput={(v) => setDraft(clip.id, field.key, v)}
              onCommit={(v) => void commitProp(field.key, v)}
            />
          ))}
        </div>
      </Section>

      {consumesAdaptive && <AdaptiveMotionPanel project={project} clip={clip} />}

      <Section title="Handoff" tail={out.handoff ? 'outgoing ready' : 'outgoing missing'}>
        <HandoffDebugger clip={clip} />
      </Section>

      <DirectorQcPanel project={project} clip={clip} />
      <NativeMgIngest project={project} clip={clip} />
      <OverridesPanel project={project} clip={clip} />
    </>
  );
}

function FootageSection({ project, clip }: { project: Project; clip: Extract<AnyClip, { type: 'footage' }> }) {
  const asset = project.assets.find((a) => a.id === clip.assetId);
  const probe = asset?.probe;
  const rate = clip.playbackRate.numerator / clip.playbackRate.denominator;
  const sourceIn = Number(clip.sourceInMicros);
  const t = timingOf(clip);
  return (
    <Section title="素材">
      <div className="insp-fields">
        <KV k="文件" v={asset?.relativePath ?? '缺失'} wrap />
        <KV k="源入点" v={timecode(sourceIn, project.timebase.fps)} />
        <KV k="源出点" v={timecode(sourceIn + t.duration * rate, project.timebase.fps)} />
        <KV k="播放速率" v={`${clip.playbackRate.numerator}/${clip.playbackRate.denominator}`} />
        {probe && (
          <>
            <KV k="容器" v={probe.container} />
            <KV k="源时长" v={formatSeconds(Number(probe.durationMicros ?? 0))} />
            <KV k="流" v={probe.streams.map((s) => (s.kind === 'video' ? `${s.codec} ${s.width}×${s.height}` : `${s.codec} ${s.sampleRate}Hz`)).join(' · ')} wrap />
          </>
        )}
        {clip.transform && <KV k="变换" v={`${clip.transform.x.toFixed(2)}, ${clip.transform.y.toFixed(2)} · ${clip.transform.width.toFixed(2)}×${clip.transform.height.toFixed(2)}`} wrap />}
      </div>
    </Section>
  );
}

function AudioSection({ project, clip }: { project: Project; clip: Extract<AnyClip, { type: 'audio' }> }) {
  const asset = project.assets.find((a) => a.id === clip.assetId);
  return (
    <Section title="音频">
      <div className="insp-fields">
        <KV k="文件" v={asset?.relativePath ?? '缺失'} wrap />
        <KV k="源入点" v={formatSeconds(Number(clip.sourceInMicros))} />
        <Field label="增益 Gain">
          <ScrubSlider
            value={clip.gainDb}
            min={-60}
            max={12}
            step={0.5}
            label="Gain dB"
            format={(v) => `${v.toFixed(1)} dB`}
            onInput={() => {}}
            onCommit={(v) => void dispatch(setClipFieldBody(clip.id, '/gainDb', v))}
          />
        </Field>
        <Field label="声像 Pan">
          <ScrubSlider
            value={clip.pan ?? 0}
            min={-1}
            max={1}
            step={0.05}
            label="Pan"
            format={(v) => (Math.abs(v) < 0.01 ? 'C' : `${v < 0 ? 'L' : 'R'}${Math.round(Math.abs(v) * 100)}`)}
            onInput={() => {}}
            onCommit={(v) => void dispatch(setClipFieldBody(clip.id, '/pan', v))}
          />
        </Field>
      </div>
    </Section>
  );
}

function SubtitleSection({ clip }: { clip: Extract<AnyClip, { type: 'subtitle' }> }) {
  return (
    <Section title="字幕">
      <div className="insp-fields">
        <Field label="文本">
          <CommitText value={clip.text} label="字幕文本" multiline maxLength={160} onCommit={(v) => void dispatch(setClipFieldBody(clip.id, '/text', v))} />
        </Field>
        <div className="insp-grid2">
          <Field label="语言">
            <CommitText value={clip.language} label="语言" onCommit={(v) => void dispatch(setClipFieldBody(clip.id, '/language', v.trim() || 'und'))} />
          </Field>
          <Field label="样式引用">
            <CommitText value={clip.styleRef ?? ''} label="样式引用" onCommit={(v) => void dispatch(setClipFieldBody(clip.id, '/styleRef', v.trim()))} />
          </Field>
        </div>
      </div>
    </Section>
  );
}
