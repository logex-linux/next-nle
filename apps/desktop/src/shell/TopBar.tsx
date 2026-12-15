/** Top bar: project identity and file state, viewing format, history, connection truth and export. Doubles as the macOS overlay titlebar. */
import { useEffect, useRef, useState } from 'react';
import { Button, IconButton, Segmented, Select, StatusLamp, type StatusTone } from '../design-system/components';
import { Icon } from '../design-system/Icon';
import { nativeVariantAvailable } from '../preview/composition';
import { persistUi, useStore } from '../state/store';
import { app, type Aspect } from '../state/store';
import { redo, saveProject, startExport, undo } from '../state/session';
import { ProjectDialog } from './ProjectDialog';

export function TopBar() {
  const project = useStore(app, (s) => s.project);
  const status = useStore(app, (s) => s.status);
  const aspect = useStore(app, (s) => s.aspect);
  const variantId = useStore(app, (s) => s.variantId);
  const theme = useStore(app, (s) => s.theme);
  const snap = useStore(app, (s) => s.view.snap);
  const pending = useStore(app, (s) => s.pendingCommands);
  const file = useStore(app, (s) => s.file);
  const native = useStore(app, (s) => s.native);
  const [switcher, setSwitcher] = useState(false);
  const popRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!switcher) return;
    const close = (e: MouseEvent) => {
      if (popRef.current && !popRef.current.contains(e.target as Node)) setSwitcher(false);
    };
    const esc = (e: KeyboardEvent) => e.key === 'Escape' && setSwitcher(false);
    window.addEventListener('mousedown', close);
    window.addEventListener('keydown', esc);
    return () => {
      window.removeEventListener('mousedown', close);
      window.removeEventListener('keydown', esc);
    };
  }, [switcher]);

  let tone: StatusTone = 'idle';
  let lamp = '未连接';
  if (pending > 0) {
    tone = 'busy';
    lamp = '同步中';
  } else if (status?.state === 'connected') {
    tone = 'ok';
    lamp = status.kind === 'mock' ? 'Mock 离线' : '原生内核';
  } else if (status?.state === 'connecting' || status?.state === 'syncing') {
    tone = 'busy';
    lamp = '连接中';
  } else if (status?.state === 'error' || status?.state === 'offline') {
    tone = 'error';
    lamp = '离线';
  }

  const dirty = !!file && !!project && file.savedRevision !== project.revision;
  /** Read-only receipt of the last `nle://revision` event (identity only — no token, no command input). */
  const receipt = status?.lastRevision ?? null;
  const revisionLabel = receipt && `nle://revision ${JSON.stringify({ projectId: receipt.projectId, revision: receipt.revision, commandId: receipt.commandId, reason: receipt.reason, event: receipt.event })}`;
  const setAspect = (v: Aspect) => {
    app.set((s) => ({ ...s, aspect: v }));
    persistUi();
  };

  return (
    <header className="topbar" data-tauri-drag-region>
      <div className="topbar-left" data-tauri-drag-region>
        <span className="brand" data-tauri-drag-region>
          <span className="brand-mark">n</span>
          next-nle
        </span>
        <span className="topbar-sep" />
        <div className="project-switch" ref={popRef}>
          <button
            type="button"
            className="project-chip"
            aria-haspopup="dialog"
            aria-expanded={switcher}
            disabled={!native}
            title={file ? `${file.projectRoot}/${file.locator ?? '（未保存）'} · r${project?.revision ?? 0}` : project ? `${project.name} · Mock（不写入磁盘）` : '未加载项目'}
            onClick={() => setSwitcher((v) => !v)}
          >
            <Icon name="film" size={14} />
            <span className="project-name">{project?.name ?? '未加载项目'}</span>
            {project && <span className="rev-chip">r{project.revision}</span>}
            {dirty && <span className="unsaved-dot" title="有未保存的修改（⌘S）" />}
            {native && <Icon name="chevronDown" size={12} />}
          </button>
          {switcher && (
            <div className="popover" role="dialog" aria-label="切换工程">
              <ProjectDialog compact onDone={() => setSwitcher(false)} />
            </div>
          )}
        </div>
        {file && (
          <IconButton icon="save" label={file.locator ? `保存 ${file.locator}` : '保存'} shortcut="⌘S" disabled={!dirty || pending > 0} onClick={() => void saveProject()} />
        )}
        {receipt && (
          <span
            className="rev-chip"
            data-revision-receipt={receipt.origin}
            role="status"
            aria-label={revisionLabel ?? undefined}
            title={`nle://revision · 工程 ${receipt.projectId} · r${receipt.revision} · ${receipt.reason ?? '—'} · ${receipt.commandId ?? '无 commandId'} · ${receipt.origin === 'local' ? '本地命令' : '外部写入'}`}
          >
            nle://revision r{receipt.revision} · {receipt.origin === 'local' ? '本地' : '外部'}
          </span>
        )}
      </div>

      <div className="topbar-center" data-tauri-drag-region>
        <Segmented<Aspect>
          label="画幅"
          value={aspect}
          options={[
            { value: '16:9', label: '16:9', title: '横屏 ⌘1' },
            { value: '9:16', label: '9:16', title: '竖屏 ⌘2' },
            { value: '1:1', label: '1:1', title: '方形 ⌘3' },
          ]}
          onChange={setAspect}
        />
        <Select
          label="变体预览"
          value={variantId ?? ''}
          options={[
            { value: '', label: 'Base · 无变体' },
            ...(project?.variants ?? []).map((variant) => ({
              value: variant.id,
              label: `${variant.name}${!variant.enabled ? '（停用）' : native && variant.baseRevision !== project?.revision ? '（需 rebase）' : ''}`,
              disabled: native && !nativeVariantAvailable(variant, project!.revision),
            })),
          ]}
          onChange={(v) => app.set((s) => ({ ...s, variantId: v || null }))}
        />
      </div>

      <div className="topbar-right">
        <IconButton icon="undo" label="撤销" shortcut="⌘Z" disabled={!project || pending > 0} onClick={() => void undo()} />
        <IconButton icon="redo" label="重做" shortcut="⇧⌘Z" disabled={!project || pending > 0} onClick={() => void redo()} />
        <IconButton
          icon="magnet"
          label="吸附"
          shortcut="S"
          active={snap}
          onClick={() => {
            app.set((s) => ({ ...s, view: { ...s.view, snap: !s.view.snap } }));
            persistUi();
          }}
        />
        <span className="topbar-sep" />
        <StatusLamp tone={tone} label={lamp} />
        {/* A connected session can still be degraded (e.g. FFmpeg missing): say so instead of failing silently. */}
        {status?.state === 'connected' && status.message && (
          <span className="rev-chip" role="status" data-degraded="tool" title={status.message}>
            <Icon name="warning" size={12} /> {status.message}
          </span>
        )}
        <IconButton
          icon={theme === 'light' ? 'moon' : 'sun'}
          label={theme === 'light' ? '切换到深色' : '切换到浅色'}
          onClick={() => {
            app.set((s) => ({ ...s, theme: s.theme === 'light' ? 'studio-dark' : 'light' }));
            persistUi();
          }}
        />
        <Button variant="primary" icon="export" disabled={!project} onClick={() => void startExport(aspect)}>
          导出
        </Button>
      </div>
    </header>
  );
}
