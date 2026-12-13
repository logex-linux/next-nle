/** Media rail: project-relative import with probe/transcode/proxy states, health check and reconnect, plus the anchor/cue index. */
import { useMemo, useState } from 'react';
import type { MockBridge } from '../bridge/mock-bridge';
import { checkAssets, clearFinishedAssetTasks, getBridge, hasBridge, importLocators, reconnectAsset } from '../state/session';
import { ACTIVE_STAGES, STAGE_LABEL, validateLocator, type AssetTask } from '../state/asset-pipeline';
import { app, notify, playhead, useStore } from '../state/store';
import { Icon, type IconName } from '../design-system/Icon';
import { Button, Progress } from '../design-system/components';
import { formatSeconds } from '../inspector/clip-model';
import { locatorFromPath } from './native-env';

const KIND_ICON: Record<string, IconName> = { footage: 'film', audio: 'audio', image: 'film', font: 'sheet' };
const KIND_ORDER: Record<string, number> = { footage: 0, image: 1, audio: 2, font: 3 };

function TaskRow({ task }: { task: AssetTask }) {
  const active = ACTIVE_STAGES.has(task.stage);
  const tone = task.error || task.stage === 'failed' || task.stage === 'missing' ? 'danger' : task.stage === 'ready' ? 'success' : 'accent';
  return (
    <div className={`asset-task is-${task.stage}`} data-stage={task.stage}>
      <div className="job-line">
        <span className="job-label" title={task.locator}>
          {task.locator.split('/').pop()}
        </span>
        <span className={`job-state is-${task.stage}`}>{STAGE_LABEL[task.stage]}</span>
      </div>
      {active && <Progress value={task.progress} tone={tone} label={task.locator} />}
      <span className="job-detail" title={task.message}>
        {task.message}
      </span>
      {task.proxy && (
        <span className="job-detail" title={`代理产物 ${task.proxy.relativePath} · ${task.proxy.contentHash}`} style={{ whiteSpace: 'normal', overflowWrap: 'anywhere' }}>
          代理产物 {task.proxy.relativePath} · {task.proxy.encoder}
        </span>
      )}
      {task.error && (
        <span className="job-detail" role="alert" style={{ color: 'var(--danger)', whiteSpace: 'normal', overflowWrap: 'anywhere' }}>
          {task.error.code}: {task.error.message}
        </span>
      )}
    </div>
  );
}

export function MediaPanel() {
  const project = useStore(app, (s) => s.project);
  const selection = useStore(app, (s) => s.selection);
  const tasks = useStore(app, (s) => s.assetTasks);
  const health = useStore(app, (s) => s.assetHealth);
  const file = useStore(app, (s) => s.file);
  const status = useStore(app, (s) => s.status);
  const [locator, setLocator] = useState('');
  const [reconnecting, setReconnecting] = useState<{ assetId: string; locator: string; confirm: boolean } | null>(null);

  const usage = useMemo(() => {
    const map = new Map<string, number>();
    for (const track of project?.tracks ?? []) for (const clip of track.clips) if ('assetId' in clip) map.set(clip.assetId, (map.get(clip.assetId) ?? 0) + 1);
    return map;
  }, [project]);

  if (!project) return null;
  const canImport = status?.capabilities.mediaImport ?? false;
  const isMock = status?.kind === 'mock';
  const inbox = isMock && hasBridge() ? (getBridge() as MockBridge).volumeLocators().filter((l) => !project.assets.some((a) => a.relativePath === l)) : [];
  const assets = [...project.assets].sort((a, b) => (KIND_ORDER[a.kind] ?? 9) - (KIND_ORDER[b.kind] ?? 9) || a.relativePath.localeCompare(b.relativePath));
  const markers = [
    ...project.semanticAnchors.map((a) => ({ id: a.id, at: Number(a.startMicros), kind: 'anchor' as const, label: a.label, sub: a.kind })),
    ...project.cueToSfx.map((c) => ({ id: c.id, at: Number(c.atMicros), kind: 'cue' as const, label: c.cueId, sub: 'sfx' })),
  ].sort((a, b) => a.at - b.at);
  const draftError = locator ? validateLocator(locator) : null;
  const busy = tasks.some((t) => ACTIVE_STAGES.has(t.stage));

  const seek = (micros: number, clipId?: string) => {
    playhead.set({ micros: Math.max(0, Math.round(micros)), playing: false });
    if (clipId) app.set((s) => ({ ...s, selection: clipId }));
  };

  const submit = (values: string[]) => {
    const list = values.map((v) => v.trim()).filter(Boolean);
    if (!list.length) return;
    setLocator('');
    void importLocators(list);
  };

  /** Finder drag-and-drop: WKWebView exposes `file.path` for dropped files inside the shell. */
  const onDrop = (e: React.DragEvent) => {
    e.preventDefault();
    const root = file?.projectRoot;
    const dropped = [...e.dataTransfer.files].map((f) => (f as File & { path?: string }).path).filter((p): p is string => !!p);
    if (!root || !dropped.length) {
      notify('info', '请把素材放进工程目录后，输入其相对路径导入');
      return;
    }
    const ok: string[] = [];
    for (const path of dropped) {
      const r = locatorFromPath(root, path);
      if (r.ok) ok.push(r.locator);
      else notify('error', r.reason);
    }
    submit(ok);
  };

  const doReconnect = async () => {
    if (!reconnecting) return;
    const r = await reconnectAsset(reconnecting.assetId, reconnecting.locator, reconnecting.confirm);
    if (r.ok) {
      setReconnecting(null);
      notify('success', '素材已重新链接（⌘Z 可撤销）');
    } else if (r.needsConfirm) {
      setReconnecting({ ...reconnecting, confirm: true });
      notify('info', `${r.reason}；再次点击「重连」确认替换`);
    } else notify('error', r.reason ?? '重连失败');
  };

  return (
    <div onDragOver={(e) => e.preventDefault()} onDrop={onDrop}>
      <div className="list-head">
        <span>导入</span>
        <span className="text-3">{file ? `根目录 ${file.projectRoot.split('/').slice(-2).join('/')}` : isMock ? 'Mock 虚拟卷' : ''}</span>
      </div>
      <form
        className="import-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (!draftError) submit([locator]);
        }}
      >
        <input
          className={`input mono ${draftError ? 'is-invalid' : ''}`}
          aria-label="工程内相对路径"
          placeholder="media/interview.mov"
          value={locator}
          disabled={!canImport}
          spellCheck={false}
          onChange={(e) => setLocator(e.target.value)}
        />
        <Button size="sm" variant="primary" icon="upload" type="submit" disabled={!canImport || !locator || !!draftError}>
          导入
        </Button>
      </form>
      {draftError && <div className="field-error import-error">{draftError}</div>}
      {inbox.length > 0 && (
        <div className="inbox">
          <span className="text-3">工程目录中未入库的文件</span>
          {inbox.map((l) => (
            <button key={l} type="button" className="inbox-row" disabled={busy} onClick={() => submit([l])}>
              <Icon name="upload" size={12} />
              <span className="mono">{l}</span>
            </button>
          ))}
        </div>
      )}
      {tasks.length > 0 && (
        <>
          <div className="list-head">
            <span>导入任务 {tasks.length}</span>
            <Button size="sm" variant="ghost" disabled={busy} onClick={clearFinishedAssetTasks}>
              清除已完成
            </Button>
          </div>
          <div className="asset-tasks">
            {tasks.map((t) => (
              <TaskRow key={t.id} task={t} />
            ))}
          </div>
        </>
      )}

      <div className="list-head">
        <span>素材 {assets.length}</span>
        <Button size="sm" variant="ghost" icon="check" disabled={!canImport} onClick={() => void checkAssets()}>
          校验
        </Button>
      </div>
      <div className="asset-list">
        {assets.map((asset) => {
          const first = project.tracks.flatMap((t) => t.clips).find((c) => 'assetId' in c && c.assetId === asset.id);
          const probe = asset.probe;
          const h = health[asset.id];
          const offline = h?.health === 'missing' || h?.health === 'changed';
          return (
            <div key={asset.id} className={`asset-item ${offline ? 'is-offline' : ''}`}>
              <button type="button" className="asset-row" title={asset.relativePath} onClick={() => first && seek(Number(first.startMicros), first.id)}>
                <span className="asset-icon">
                  <Icon name={offline ? 'warning' : (KIND_ICON[asset.kind] ?? 'layers')} size={13} />
                </span>
                <span>
                  <span className="asset-name">{asset.relativePath.split('/').pop()}</span>
                  <span className="asset-sub">
                    {offline
                      ? h!.message
                      : probe
                        ? `${probe.container.split(',')[0]} · ${probe.streams.map((s) => (s.kind === 'video' ? `${s.codec} ${s.width}×${s.height}` : `${s.codec} ${s.sampleRate ?? ''}Hz`)).join(' · ')}`
                        : asset.relativePath}
                  </span>
                </span>
                <span className="asset-count">{usage.get(asset.id) ?? 0}</span>
              </button>
              {offline && (
                <div className="reconnect">
                  {reconnecting?.assetId === asset.id ? (
                    <>
                      <input
                        className="input mono"
                        aria-label="新的相对路径"
                        value={reconnecting.locator}
                        onChange={(e) => setReconnecting({ assetId: asset.id, locator: e.target.value, confirm: false })}
                      />
                      <Button size="sm" variant={reconnecting.confirm ? 'danger' : 'primary'} onClick={() => void doReconnect()}>
                        {reconnecting.confirm ? '确认替换' : '重连'}
                      </Button>
                    </>
                  ) : (
                    <Button size="sm" variant="ghost" icon="link" onClick={() => setReconnecting({ assetId: asset.id, locator: asset.relativePath, confirm: false })}>
                      重新链接
                    </Button>
                  )}
                </div>
              )}
            </div>
          );
        })}
      </div>

      <div className="list-head">
        <span>锚点与 Cue {markers.length}</span>
      </div>
      <div className="marker-list">
        {markers.map((m) => (
          <button
            key={m.id}
            type="button"
            className={`marker-row ${m.kind}`}
            title={`${m.label} · ${m.sub}`}
            onClick={() => {
              const clip = project.tracks.flatMap((t) => t.clips).find((c) => c.type === 'mg' && Number(c.startMicros) <= m.at && m.at < Number(c.startMicros) + Number(c.durationMicros));
              seek(m.at, clip?.id ?? selection ?? undefined);
            }}
          >
            <span className="marker-kind tnum">{formatSeconds(m.at)}</span>
            <span className="marker-pip" />
            <span className="asset-name">
              {m.label} <span className="text-3">· {m.sub}</span>
            </span>
          </button>
        ))}
      </div>
    </div>
  );
}
