/** Revision-conflict recovery and external-change banner, shown above the program monitor. */
import { Button } from '../design-system/components';
import { Icon } from '../design-system/Icon';
import { dismissConflict, retryConflict } from '../state/session';
import { app, useStore } from '../state/store';

export function SyncBanner() {
  const conflict = useStore(app, (s) => s.conflict);
  const external = useStore(app, (s) => s.external);
  const revision = useStore(app, (s) => s.project?.revision ?? 0);
  const pending = useStore(app, (s) => s.pendingCommands);

  if (conflict) {
    return (
      <div className="sync-banner is-conflict" role="alert">
        <Icon name="warning" size={14} />
        <span>
          「{conflict.label}」未生效：基于 r{conflict.expected} 提交，但工程已是 r{conflict.actual}。已刷新到最新版本，未覆盖任何修改。
        </span>
        <Button size="sm" variant="primary" disabled={pending > 0} onClick={() => void retryConflict()}>
          在 r{revision} 上重新应用
        </Button>
        <Button size="sm" variant="ghost" onClick={dismissConflict}>
          放弃
        </Button>
      </div>
    );
  }
  if (external && external.revision === revision) {
    return (
      <div className="sync-banner is-external" role="status">
        <Icon name="refresh" size={14} />
        <span>外部写入方（Agent / CLI / 另一个窗口）更新了工程，已同步到 r{external.revision}。</span>
        <Button size="sm" variant="ghost" onClick={() => app.set((s) => ({ ...s, external: null }))}>
          知道了
        </Button>
      </div>
    );
  }
  return null;
}
