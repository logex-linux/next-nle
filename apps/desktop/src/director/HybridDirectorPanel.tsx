// Adapted from OpenFilm (MIT License, Copyright (c) 2026 OpenFilm contributors); see THIRD_PARTY_NOTICES.md.
/**
 * Hybrid director panel (M4 Sprint 2A v1.3 · 一键虚实编导).
 *
 * Explicit clicks only: nothing here approves an anchor, records a run or
 * submits an edit by itself. The one-click flow is two phases — one atomic
 * `motion.composite.compile` → `dispatch_v13` edit commit, then per-canvas
 * native preparation: the Web Scene clip is rendered + admitted + ingested
 * (`motion.webscene.render` → `media_cache_ingest_v13`) and every template MG
 * clip is baked from its SVG frames (`motion_template_bake`, Sprint 2B P1-05).
 * Each phase is shown separately (`编辑已提交` / `画幅就绪` / `失败`). A canvas is
 * never reported ready without complete native receipts, and no native evidence
 * is faked. A canvas status only describes the revision it was prepared on: as
 * soon as the project revision moves, it is reset.
 */
import { useEffect, useMemo, useState, type ReactElement } from 'react';
import type { CommandBody, EditorCommand, Project } from '@next-nle/contracts';
import type { ApplyResult, EditorBridge } from '../bridge/types';
import { Icon } from '../design-system/Icon';
import { COLOR_GRADE_PRESETS, type ColorGradePresetId } from '../inspector/ColorGradePanel';
import { proposeAnchorBody, recordRunBody, reviewAnchorBody } from '../perception/commands';
import { dispatchCommandV13 as sessionDispatchCommandV13, getBridge, hasBridge, redo, undo } from '../state/session';
import { app, useStore } from '../state/store';
import {
  formatWebSceneGraphicsLabel,
  formatWebSceneMotionBlurLabel,
  WEB_SCENE_V2_RECIPES,
  type WebSceneV2Recipe,
} from '../webscene/model';
import {
  activeFootageClips,
  buildHybridRecipe,
  CANVAS_KEYS,
  defaultHybridWindow,
  hybridAnchorStatus,
  hybridCanvasPair,
  hybridWindow,
  initialFrameStatus,
  markSubmitted,
  plateSubjectObservations,
  prepareCanvasAll,
  proposedSourcedAnchors,
  reconcileFrameState,
  templateClipIdsFromCommand,
  webSceneClipIdFromCommand,
  windowTimesForClip,
  withCanvasStatus,
  type CanvasKey,
  type EditCommitMark,
  type HybridFrameStatus,
  type NativeMgBound,
} from './hybrid';

export interface HybridDirectorServices {
  /** Injected bridge (tests); defaults to the session bridge. */
  bridge?: EditorBridge;
  /** Injected command submission (tests); defaults to the bridge / session `dispatchV13`. */
  dispatchCommand?: (command: EditorCommand) => Promise<ApplyResult>;
  newId?: () => string;
}

function failureText(e: unknown): string {
  if (e && typeof e === 'object' && 'code' in e) {
    const { code, message } = e as { code?: unknown; message?: unknown };
    return `${String(code)} · ${typeof message === 'string' ? message : '失败'}`;
  }
  return e instanceof Error ? e.message : String(e);
}

const PHASE_LABEL: Record<HybridFrameStatus['canvas169']['phase'], string> = {
  idle: '未准备',
  submitted: '已提交（待原生渲染与烘焙）',
  ready: '已就绪（模板 MG 与 Web Scene 同一 revision 原生绑定）',
  failed: '失败',
};

/** Window event the Program viewer listens to; emitted after each verified native bind. */
const NATIVE_MG_BOUND_EVENT = 'next-nle:native-mg-bound';

function notifyNativeMgBound(bound: NativeMgBound): void {
  if (typeof window === 'undefined') return;
  window.dispatchEvent(new CustomEvent<NativeMgBound>(NATIVE_MG_BOUND_EVENT, { detail: bound }));
}

export function HybridDirectorPanel({ project, services }: { project: Project; services?: HybridDirectorServices }): ReactElement {
  const native = useStore(app, (s) => s.native);
  const variantId = useStore(app, (s) => s.variantId);
  const newId = services?.newId ?? (() => crypto.randomUUID());

  const footage = useMemo(() => activeFootageClips(project), [project]);
  const [footageChoice, setFootageChoice] = useState('');
  const footageClip = footage.find((entry) => entry.clip.id === footageChoice)?.clip ?? footage[0]?.clip ?? null;
  const defaults = footageClip ? defaultHybridWindow(footageClip) : { startMicros: '0', durationMicros: '0' };
  const [startInput, setStartInput] = useState('');
  const [durationInput, setDurationInput] = useState('');
  const startMicros = startInput.trim() || defaults.startMicros;
  const durationMicros = durationInput.trim() || defaults.durationMicros;

  const [packageId, setPackageId] = useState('hybrid-package');
  const [title, setTitle] = useState('Hybrid Title');
  const [subtitle, setSubtitle] = useState('');
  const [calloutLabel, setCalloutLabel] = useState('Callout');
  const [calloutDetail, setCalloutDetail] = useState('');
  const [webScenePath, setWebScenePath] = useState('');
  const [gradeChoice, setGradeChoice] = useState<ColorGradePresetId | ''>('');
  const [gradeStatus, setGradeStatus] = useState<string | null>(null);
  const [actor, setActor] = useState('editor');

  const [observationChoice, setObservationChoice] = useState('');
  const [anchorChoice, setAnchorChoice] = useState('');
  const [busy, setBusy] = useState(false);
  const [perceptionStatus, setPerceptionStatus] = useState<string | null>(null);
  const [reviewStatus, setReviewStatus] = useState<string | null>(null);
  const [flowStatus, setFlowStatus] = useState<string | null>(null);
  const [flowError, setFlowError] = useState<string | null>(null);
  const [editCommitted, setEditCommitted] = useState<EditCommitMark | null>(null);
  const [frameStatus, setFrameStatus] = useState<HybridFrameStatus>(initialFrameStatus);

  // Per-revision convergence: a prepared status only describes the revision it
  // was prepared on. Any later revision (edit, Undo/Redo, external writer) or
  // another project invalidates it instead of leaving a stale `ready` behind.
  useEffect(() => {
    if (!editCommitted) return;
    const next = reconcileFrameState({ frameStatus, flowStatus, mark: editCommitted }, { id: project.id, revision: project.revision });
    if (next.mark === editCommitted) return;
    setFrameStatus(next.frameStatus);
    setFlowStatus(next.flowStatus);
    setEditCommitted(null);
  }, [project.id, project.revision, editCommitted, frameStatus, flowStatus]);

  const pair = useMemo(() => hybridCanvasPair(project), [project]);
  const window = useMemo(() => hybridWindow(startMicros, durationMicros), [startMicros, durationMicros]);
  const anchorStatus = useMemo(() => (window ? hybridAnchorStatus(project, window) : null), [project, window]);
  const observations = useMemo(() => plateSubjectObservations(project), [project]);
  const proposed = useMemo(() => proposedSourcedAnchors(project), [project]);
  const observation = observations.find((entry) => `${entry.run.id}:${entry.observation.observationId}` === observationChoice) ?? null;
  const proposedAnchor = proposed.find((anchor) => anchor.id === anchorChoice) ?? null;

  const reason = (() => {
    if (!pair.ok) return pair.message;
    if (!window) return '窗口时间必须是规范微秒字符串且 duration > 0';
    if (!anchorStatus || !anchorStatus.ok) return anchorStatus && !anchorStatus.ok ? anchorStatus.message : '锚点状态不可用';
    const missing: string[] = [];
    if (!anchorStatus.canvas169.approved) missing.push('16:9');
    if (!anchorStatus.canvas916.approved) missing.push('9:16');
    return missing.length ? `画幅未批准：${missing.join(' / ')}` : null;
  })();
  const canOneClick = reason === null && !busy && footageClip !== null;

  const resolveBridge = (): EditorBridge | null => {
    if (services?.bridge) return services.bridge;
    return hasBridge() ? getBridge() : null;
  };

  const submitCommand = async (command: EditorCommand): Promise<ApplyResult> => {
    if (services?.dispatchCommand) return services.dispatchCommand(command);
    if (services?.bridge) return services.bridge.dispatchV13 ? services.bridge.dispatchV13(command) : services.bridge.apply(command);
    return sessionDispatchCommandV13(command);
  };

  const submitBody = (body: CommandBody): Promise<ApplyResult> =>
    submitCommand({ commandId: newId(), expectedRevision: project.revision, body });

  const activeRecipe = useMemo(
    () => WEB_SCENE_V2_RECIPES.find((recipe) => recipe.path === webScenePath.trim()) ?? null,
    [webScenePath],
  );

  const selectRecipe = (recipe: WebSceneV2Recipe) => {
    if (webScenePath.trim() === recipe.path) {
      setWebScenePath('');
      return;
    }
    setWebScenePath(recipe.path);
    const defaultTitles = ['Hybrid Title', ...WEB_SCENE_V2_RECIPES.map((r) => r.defaultTitle)];
    const defaultCallouts = ['Callout', ...WEB_SCENE_V2_RECIPES.map((r) => r.defaultCallout)];
    if (defaultTitles.includes(title.trim())) setTitle(recipe.defaultTitle);
    if (defaultCallouts.includes(calloutLabel.trim())) setCalloutLabel(recipe.defaultCallout);
  };

  const applyOptionalGrade = async () => {
    if (!gradeChoice) return;
    setBusy(true);
    setGradeStatus(null);
    try {
      const result = await submitBody({ type: 'timeline.set_color_grade', colorGrade: { enabled: true, preset: gradeChoice } });
      const label = COLOR_GRADE_PRESETS.find((p) => p.id === gradeChoice)?.label ?? gradeChoice;
      setGradeStatus(result.ok ? `已应用调色预设「${label}」· r${result.revision}` : `${result.error.code} · ${result.error.message}`);
    } catch (e) {
      setGradeStatus(failureText(e));
    } finally {
      setBusy(false);
    }
  };

  const runPerceptionWindow = async () => {
    const bridge = resolveBridge();
    if (!bridge || !footageClip || !pair.ok || !window) {
      setPerceptionStatus('VALIDATION_FAILED · 缺少可用的 bridge、footage 或画幅');
      return;
    }
    const client = bridge.perception?.();
    if (!client) {
      setPerceptionStatus('UNSUPPORTED · 当前后端没有感知通道');
      return;
    }
    const times = windowTimesForClip(project, footageClip, startMicros);
    if (!times.ok) {
      setPerceptionStatus(`${times.code} · ${times.message}`);
      return;
    }
    setBusy(true);
    try {
      let revision = project.revision;
      const done: string[] = [];
      for (const key of CANVAS_KEYS) {
        const canvas = key === 'canvas169' ? pair.pair.canvas169 : pair.pair.canvas916;
        if (anchorStatus && anchorStatus.ok && anchorStatus[key].approved) continue;
        const result = await client.analyzeRun({
          expectedRevision: revision,
          analysisMicros: times.analysisMicros,
          windowTimesMicros: times.windowTimesMicros,
          canvasId: canvas.id,
          selection: { kind: 'base' },
          evidenceDomain: 'plate',
        });
        const applied = await submitBody(recordRunBody(result));
        if (!applied.ok) {
          setPerceptionStatus(`${applied.error.code} · ${applied.error.message}`);
          return;
        }
        revision = applied.revision;
        done.push(`${canvas.aspectRatio} 已记录 plate 运行 r${applied.revision}`);
      }
      setPerceptionStatus(done.length ? done.join(' · ') : '两画幅均已有批准锚点，无需重新运行');
    } catch (e) {
      setPerceptionStatus(failureText(e));
    } finally {
      setBusy(false);
    }
  };

  const proposeAnchor = async () => {
    if (!observation || actor.trim().length === 0) return;
    setBusy(true);
    try {
      const result = await submitBody(proposeAnchorBody({ runId: observation.run.id, observationId: observation.observation.observationId, actor }));
      setReviewStatus(result.ok ? `锚点已提议 · r${result.revision}（尚未批准）` : `${result.error.code} · ${result.error.message}`);
    } catch (e) {
      setReviewStatus(failureText(e));
    } finally {
      setBusy(false);
    }
  };

  const approveAnchor = async () => {
    if (!proposedAnchor || actor.trim().length === 0) return;
    setBusy(true);
    try {
      const result = await submitBody(reviewAnchorBody({ anchorId: proposedAnchor.id, actor, status: 'approved' }));
      setReviewStatus(result.ok ? `锚点已批准 · r${result.revision}（⌘Z 可撤销）` : `${result.error.code} · ${result.error.message}`);
    } catch (e) {
      setReviewStatus(failureText(e));
    } finally {
      setBusy(false);
    }
  };

  const oneClick = async () => {
    const bridge = resolveBridge();
    if (!bridge || !footageClip || !pair.ok) {
      setFlowError('UNSUPPORTED · 缺少可用的 bridge、footage 或画幅');
      return;
    }
    const built = buildHybridRecipe({
      project,
      packageId: packageId.trim(),
      footageClipId: footageClip.id,
      startMicros,
      durationMicros,
      title,
      subtitle,
      calloutLabel,
      calloutDetail,
      webScenePath,
    });
    if (!built.ok) {
      setFlowError(`${built.code} · ${built.message}`);
      return;
    }
    setBusy(true);
    setFlowError(null);
    setFlowStatus(null);
    setFrameStatus(initialFrameStatus());
    try {
      if (!bridge.motionCompositeCompile) throw { code: 'UNSUPPORTED', message: '当前后端未开放 motion.composite.compile' };
      const compiled = await bridge.motionCompositeCompile({ commandId: newId(), expectedRevision: project.revision, recipe: built.recipe });
      const submitted = await submitCommand(compiled);
      if (!submitted.ok) {
        setFlowError(`${submitted.error.code} · ${submitted.error.message}`);
        return;
      }
      const newRevision = submitted.revision;
      setEditCommitted({ projectId: submitted.project.id, revision: newRevision });
      const projectAfter = submitted.project;
      // Every template MG clip the compiled command manages is auto-baked on
      // both canvases, with or without a Web Scene (Sprint 2B P1-05).
      const templateClipIds = templateClipIdsFromCommand(compiled, projectAfter);
      const clipId = built.recipe.webScenePath ? webSceneClipIdFromCommand(compiled, projectAfter) : null;
      if (built.recipe.webScenePath && !clipId) {
        setFlowError('VALIDATION_FAILED · 编译结果中没有 web-scene clip');
        return;
      }
      if (!clipId && templateClipIds.length === 0) {
        setFlowError('VALIDATION_FAILED · 编译结果中没有可烘焙的模板 MG 片段');
        return;
      }
      if (clipId && (!bridge.motionWebsceneRender || !bridge.mediaCacheIngestV13)) {
        throw { code: 'UNSUPPORTED', message: '当前后端未开放 Web Scene 准入渲染' };
      }
      if (templateClipIds.length > 0 && !bridge.motionTemplateBake) {
        throw { code: 'UNSUPPORTED', message: '当前后端未开放模板 MG 原生烘焙（motion_template_bake）' };
      }
      setFrameStatus(markSubmitted());
      const io = {
        ...(clipId && bridge.motionWebsceneRender ? { renderWebScene: bridge.motionWebsceneRender.bind(bridge) } : {}),
        ...(clipId && bridge.mediaCacheIngestV13 ? { ingestWebScene: bridge.mediaCacheIngestV13.bind(bridge) } : {}),
        ...(bridge.motionTemplateBake ? { templateBake: bridge.motionTemplateBake.bind(bridge) } : {}),
        notifyBound: notifyNativeMgBound,
      };
      let allReady = true;
      for (const key of CANVAS_KEYS) {
        const canvas = key === 'canvas169' ? pair.pair.canvas169 : pair.pair.canvas916;
        const outcome = await prepareCanvasAll(
          {
            project: projectAfter,
            canvasId: canvas.id,
            expectedRevision: newRevision,
            ...(variantId ? { variantId } : {}),
            webSceneClipId: clipId,
            templateClipIds,
          },
          io,
        );
        const row = {
          phase: outcome.phase,
          ...(outcome.error ? { error: outcome.error } : {}),
          ...(outcome.admissionId ? { admissionId: outcome.admissionId } : {}),
          webScene: clipId ? (outcome.webSceneBound ? ('ready' as const) : ('failed' as const)) : ('none' as const),
          templates: outcome.templateCount,
        };
        setFrameStatus((current) => withCanvasStatus(current, key, row));
        if (outcome.phase === 'failed') {
          allReady = false;
          setFlowError(`${canvas.aspectRatio}：${outcome.error ?? '失败'}`);
        }
      }
      if (allReady) setFlowStatus('两画幅模板与 Web Scene 已就绪（同一 revision 原生绑定；可预览/导出）');
    } catch (e) {
      setFlowError(failureText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="insp-section" aria-label="虚实编导" data-hybrid-director data-hybrid-native={native ? 'true' : 'false'}>
      <div className="insp-section-head">
        <span>虚实编导（Hybrid A-roll）</span>
        <span className="section-tail">{`r${project.revision}`}</span>
      </div>
      <div className="insp-fields">
        {!pair.ok && (
          <div className="insp-note is-error" role="alert" data-hybrid-error>
            <Icon name="warning" size={12} />
            <span>{`${pair.code} · ${pair.message}`}</span>
          </div>
        )}

        <label className="field">
          <span className="field-label">footage 片段</span>
          <span className="field-control">
            <select className="input" aria-label="footage 片段" value={footageClip?.id ?? ''} disabled={busy || footage.length === 0} onChange={(e) => setFootageChoice(e.target.value)}>
              {footage.length === 0 && <option value="">— 无活动未静音的 footage —</option>}
              {footage.map((entry) => (
                <option key={entry.clip.id} value={entry.clip.id}>
                  {`${entry.clip.name} · ${entry.clip.startMicros}µs`}
                </option>
              ))}
            </select>
          </span>
        </label>

        <div className="insp-grid2">
          <label className="field">
            <span className="field-label">startMicros</span>
            <span className="field-control">
              <input className="input mono" aria-label="startMicros" value={startInput} placeholder={defaults.startMicros} disabled={busy} onChange={(e) => setStartInput(e.target.value)} />
            </span>
          </label>
          <label className="field">
            <span className="field-label">durationMicros</span>
            <span className="field-control">
              <input className="input mono" aria-label="durationMicros" value={durationInput} placeholder={defaults.durationMicros} disabled={busy} onChange={(e) => setDurationInput(e.target.value)} />
            </span>
          </label>
        </div>

        <label className="field">
          <span className="field-label">packageId</span>
          <span className="field-control">
            <input className="input mono" aria-label="packageId" value={packageId} disabled={busy} onChange={(e) => setPackageId(e.target.value)} />
          </span>
        </label>
        <label className="field">
          <span className="field-label">title</span>
          <span className="field-control">
            <input className="input" aria-label="title" value={title} disabled={busy} onChange={(e) => setTitle(e.target.value)} />
          </span>
        </label>
        <label className="field">
          <span className="field-label">subtitle</span>
          <span className="field-control">
            <input className="input" aria-label="subtitle" value={subtitle} disabled={busy} onChange={(e) => setSubtitle(e.target.value)} />
          </span>
        </label>
        <label className="field">
          <span className="field-label">callout label</span>
          <span className="field-control">
            <input className="input" aria-label="callout label" value={calloutLabel} disabled={busy} onChange={(e) => setCalloutLabel(e.target.value)} />
          </span>
        </label>
        <label className="field">
          <span className="field-label">callout detail</span>
          <span className="field-control">
            <input className="input" aria-label="callout detail" value={calloutDetail} disabled={busy} onChange={(e) => setCalloutDetail(e.target.value)} />
          </span>
        </label>
        <div className="recipe-picker" data-hybrid-recipe-picker>
          <div className="recipe-picker-head">
            <span>Web Scene v2 配方</span>
            {activeRecipe && (
              <span className="mono">{formatWebSceneGraphicsLabel(activeRecipe.graphics)}</span>
            )}
          </div>
          <div className="recipe-grid" role="group" aria-label="Web Scene v2 配方快捷选择">
            {WEB_SCENE_V2_RECIPES.map((recipe) => {
              const selected = activeRecipe?.id === recipe.id;
              return (
                <button
                  key={recipe.id}
                  type="button"
                  className={`recipe-pill${selected ? ' is-on' : ''}`}
                  data-hybrid-recipe={recipe.id}
                  aria-pressed={selected}
                  disabled={busy}
                  title={`${recipe.id} · ${recipe.path}`}
                  onClick={() => selectRecipe(recipe)}
                >
                  <span className="recipe-pill-name">{recipe.label}</span>
                  {recipe.graphics === 'webgl' && <span className="recipe-badge">WebGL</span>}
                  {recipe.graphics === 'canvas2d' && <span className="recipe-badge">2D</span>}
                </button>
              );
            })}
          </div>
          {activeRecipe && (
            <p className="insp-note recipe-meta" data-hybrid-recipe-meta={activeRecipe.id}>
              {`${activeRecipe.id} · ${formatWebSceneGraphicsLabel(activeRecipe.graphics)} · ${activeRecipe.depthLayer}${
                activeRecipe.motionBlur ? ` · ${formatWebSceneMotionBlurLabel(activeRecipe.motionBlur)}` : ''
              }`}
            </p>
          )}
        </div>
        <label className="field">
          <span className="field-label">webScenePath（可选）</span>
          <span className="field-control">
            <input className="input mono" aria-label="webScenePath" value={webScenePath} disabled={busy} onChange={(e) => setWebScenePath(e.target.value)} placeholder="scenes/intro.html" />
          </span>
        </label>
        <div className="field">
          <span className="field-label">电影调色预设（可选）</span>
          <div style={{ display: 'flex', gap: 6, alignItems: 'center' }}>
            <select
              className="input"
              aria-label="虚实编导调色预设"
              value={gradeChoice}
              disabled={busy}
              onChange={(e) => setGradeChoice(e.target.value as ColorGradePresetId | '')}
            >
              <option value="">— 保持当前 —</option>
              {COLOR_GRADE_PRESETS.map((preset) => (
                <option key={preset.id} value={preset.id}>
                  {preset.label}
                </option>
              ))}
            </select>
            <button
              type="button"
              className="btn btn-secondary btn-sm"
              data-hybrid-apply-grade
              disabled={busy || !gradeChoice}
              onClick={() => void applyOptionalGrade()}
            >
              应用
            </button>
          </div>
          {gradeStatus !== null && (
            <p className="insp-note" role="status" data-hybrid-grade-status>
              {gradeStatus}
            </p>
          )}
        </div>
        <label className="field">
          <span className="field-label">操作者 actor</span>
          <span className="field-control">
            <input className="input" aria-label="虚实编导 actor" value={actor} disabled={busy} onChange={(e) => setActor(e.target.value)} />
          </span>
        </label>

        <div className="insp-fields" aria-label="画幅锚点状态">
          {(['canvas169', 'canvas916'] as const).map((key) => {
            const entry = anchorStatus && anchorStatus.ok ? anchorStatus[key] : null;
            return (
              <div key={key} className="kv-row" data-hybrid-anchor={key} data-approved={entry?.approved ? 'true' : 'false'}>
                <span className="kv-key">{entry?.aspectRatio ?? (key === 'canvas169' ? '16:9' : '9:16')}</span>
                <span className="kv-val mono">{entry?.approved ? `已批准(plate) · ${entry.anchorId}` : '未批准'}</span>
              </div>
            );
          })}
        </div>

        <div role="group" aria-label="底片感知">
          <button type="button" className="btn btn-secondary btn-sm" data-hybrid-run-perception disabled={busy || !footageClip || !pair.ok} onClick={() => void runPerceptionWindow()}>
            {busy ? '处理中…' : '运行底片感知窗口（3 帧）'}
          </button>
        </div>
        {perceptionStatus !== null && (
          <p className="insp-note" role="status" data-hybrid-perception-status>
            {perceptionStatus}
          </p>
        )}

        <label className="field">
          <span className="field-label">semantic subject observation</span>
          <span className="field-control">
            <select className="input" aria-label="semantic subject observation" value={observationChoice} disabled={busy} onChange={(e) => setObservationChoice(e.target.value)}>
              <option value="">— 选择 plate run 的 semantic subject 观察 —</option>
              {observations.map((entry) => (
                <option key={`${entry.run.id}:${entry.observation.observationId}`} value={`${entry.run.id}:${entry.observation.observationId}`}>
                  {`${entry.run.id} · ${entry.observation.observationId} · ${entry.observation.label}`}
                </option>
              ))}
            </select>
          </span>
        </label>
        <div role="group" aria-label="锚点提议">
          <button type="button" className="btn btn-secondary btn-sm" data-hybrid-propose disabled={busy || observation === null || actor.trim().length === 0} onClick={() => void proposeAnchor()}>
            提议锚点
          </button>
        </div>

        <label className="field">
          <span className="field-label">待批准锚点</span>
          <span className="field-control">
            <select className="input" aria-label="待批准锚点" value={proposedAnchor?.id ?? ''} disabled={busy} onChange={(e) => setAnchorChoice(e.target.value)}>
              <option value="">— 选择 proposed 的 sourced 锚点 —</option>
              {proposed.map((anchor) => (
                <option key={anchor.id} value={anchor.id}>
                  {`${anchor.id} · ${anchor.label}`}
                </option>
              ))}
            </select>
          </span>
        </label>
        <div role="group" aria-label="锚点批准">
          <button type="button" className="btn btn-primary btn-sm" data-hybrid-approve disabled={busy || proposedAnchor === null || actor.trim().length === 0} onClick={() => void approveAnchor()}>
            批准锚点
          </button>
        </div>
        {reviewStatus !== null && (
          <p className="insp-note" role="status" data-hybrid-review-status>
            {reviewStatus}
          </p>
        )}

        <button
          type="button"
          className="btn btn-primary btn-sm"
          data-hybrid-oneclick
          data-hybrid-reason={reason ?? undefined}
          disabled={!canOneClick}
          title={reason ?? '编译并提交 hybrid_aroll_package，再逐画幅准备'}
          onClick={() => void oneClick()}
        >
          {busy ? '处理中…' : '一键虚实编导'}
        </button>
        {reason !== null && (
          <p className="insp-note" role="status" data-hybrid-reason>
            {reason}
          </p>
        )}
        {flowError !== null && (
          <div className="insp-note is-error" role="alert" data-hybrid-flow-error>
            <Icon name="warning" size={12} />
            <span>{flowError}</span>
          </div>
        )}
        {flowStatus !== null && (
          <p className="insp-note" role="status" data-hybrid-flow-status>
            {flowStatus}
          </p>
        )}
        {editCommitted !== null && (
          <p className="insp-note mono" data-hybrid-committed={editCommitted.revision}>
            {`编辑已提交 · r${editCommitted.revision}（Undo 可回滚）`}
          </p>
        )}

        <table className="qc-metrics" data-hybrid-status aria-label="画幅准备状态">
          <tbody>
            {CANVAS_KEYS.map((key: CanvasKey) => {
              const row = frameStatus[key];
              const label = pair.ok ? (key === 'canvas169' ? pair.pair.canvas169.aspectRatio : pair.pair.canvas916.aspectRatio) : key;
              return (
                <tr key={key} data-hybrid-status-row={key} data-phase={row.phase} data-webscene={row.webScene ?? 'none'} data-templates={row.templates ?? 0}>
                  <td>{label}</td>
                  <td>{PHASE_LABEL[row.phase]}</td>
                  <td className="mono">{row.error ?? row.admissionId ?? ''}</td>
                </tr>
              );
            })}
          </tbody>
        </table>

        <div role="group" aria-label="撤销重做">
          <button type="button" className="btn btn-secondary btn-sm" data-hybrid-undo disabled={busy || Boolean(services)} onClick={() => { setFrameStatus(initialFrameStatus()); setEditCommitted(null); setFlowStatus('已撤销：画幅状态已重置，需重新准备'); void undo(); }}>
            撤销（⌘Z）
          </button>{' '}
          <button type="button" className="btn btn-secondary btn-sm" data-hybrid-redo disabled={busy || Boolean(services)} onClick={() => { setFrameStatus(initialFrameStatus()); setEditCommitted(null); setFlowStatus('已重做：画幅状态已重置，需重新准备'); void redo(); }}>
            重做（⇧⌘Z）
          </button>
        </div>
        {footageClip && (
          <p className="insp-note mono">{`窗口 ${startMicros} → +${durationMicros}µs`}</p>
        )}
      </div>
    </section>
  );
}
