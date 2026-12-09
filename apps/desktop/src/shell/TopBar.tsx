/** Top bar: project identity, viewing format, history, connection truth and export. */
import { Button, IconButton, Segmented, Select, StatusLamp, type StatusTone } from '../design-system/components';
import { Icon } from '../design-system/Icon';
import { persistUi, useStore } from '../state/store';
import { app, type Aspect } from '../state/store';
import { redo, startExport, undo } from '../state/session';

export function TopBar() {
  const project = useStore(app, (s) => s.project);
  const status = useStore(app, (s) => s.status);
  const aspect = useStore(app, (s) => s.aspect);
  const variantId = useStore(app, (s) => s.variantId);
  const theme = useStore(app, (s) => s.theme);
  const snap = useStore(app, (s) => s.view.snap);
  const pending = useStore(app, (s) => s.pendingCommands);

  let tone: StatusTone = 'idle';
  let lamp = '未连接';
  if (pending > 0) {
    tone = 'busy';
    lamp = '同步中';
  } else if (status?.state === 'connected') {
    tone = 'ok';
    lamp = status.kind === 'mock' ? 'Mock 后端' : '已连接';
  } else if (status?.state === 'connecting' || status?.state === 'syncing') {
    tone = 'busy';
    lamp = '连接中';
  } else if (status?.state === 'error' || status?.state === 'offline') {
    tone = 'error';
    lamp = '离线';
  }

  const setAspect = (v: Aspect) => {
    app.set((s) => ({ ...s, aspect: v }));
    persistUi();
  };

  return (
    <header className="topbar" data-tauri-drag-region>
      <div className="topbar-left">
        <span className="brand">
          <span className="brand-mark">n</span>
          next-nle
        </span>
        <span className="topbar-sep" />
        <div className="project-chip" title={project ? `${project.name} · revision ${project.revision}` : '未加载项目'}>
          <Icon name="film" size={14} />
          <span className="project-name">{project?.name ?? '未加载项目'}</span>
          {project && <span className="rev-chip">r{project.revision}</span>}
          {pending > 0 && <span className="unsaved-dot" title="命令在途" />}
        </div>
      </div>

      <div className="topbar-center">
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
          options={[{ value: '', label: 'Base · 无变体' }, ...(project?.variants ?? []).map((v) => ({ value: v.id, label: `${v.name}${v.enabled ? '' : '（停用）'}` }))]}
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
        <IconButton
          icon={theme === 'light' ? 'moon' : 'sun'}
          label={theme === 'light' ? '切换到深色' : '切换到浅色'}
          onClick={() => {
            app.set((s) => ({ ...s, theme: s.theme === 'light' ? 'studio-dark' : 'light' }));
            persistUi();
          }}
        />
        <Button variant="primary" icon="export" disabled={!project} onClick={() => startExport(aspect)}>
          导出
        </Button>
      </div>
    </header>
  );
}
