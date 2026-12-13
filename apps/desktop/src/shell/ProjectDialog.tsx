/** Open / create a native project (boot screen and the top-bar switcher). */
import { useRef, useState } from 'react';
import { Button } from '../design-system/components';
import { Icon } from '../design-system/Icon';
import { SAFE_LOCATOR } from '../bridge/types';
import { createProjectAt, openProjectAt } from '../state/session';
import { app, useStore } from '../state/store';

export function validateTarget(projectRoot: string, locator: string): string | null {
  if (!projectRoot.startsWith('/')) return '工程目录必须是绝对路径';
  if (!locator.trim()) return '请输入工程文件名';
  if (!SAFE_LOCATOR.test(locator.trim()) || !locator.trim().endsWith('.json')) return '工程文件必须是目录内的相对 .json 路径';
  return null;
}

export function ProjectDialog({ onDone, compact }: { onDone?: () => void; compact?: boolean }) {
  const target = useStore(app, (s) => s.projectTarget);
  const file = useStore(app, (s) => s.file);
  const [root, setRoot] = useState(file?.projectRoot ?? target?.projectRoot ?? '');
  const [locator, setLocator] = useState(file?.locator ?? target?.locator ?? 'project.json');
  const [name, setName] = useState('');
  const [busy, setBusy] = useState<'open' | 'create' | null>(null);
  /**
   * Synchronous duplicate guard: `busy` is React state and only disables the
   * controls on the next render, so an Enter + click in the same tick would
   * otherwise submit two concurrent activations.
   */
  const submitting = useRef(false);
  const error = validateTarget(root, locator);
  const overwritesOpen = !!file && file.projectRoot === root.trim() && file.locator === locator.trim();

  const run = async (mode: 'open' | 'create') => {
    if (error || submitting.current) return;
    submitting.current = true;
    setBusy(mode);
    const t = { projectRoot: root.trim(), locator: locator.trim() };
    try {
      const ok = mode === 'open' ? await openProjectAt(t) : await createProjectAt(t, name);
      if (ok) onDone?.();
    } finally {
      submitting.current = false;
      setBusy(null);
    }
  };

  return (
    <form
      className={`project-dialog ${compact ? 'is-compact' : ''}`}
      onSubmit={(e) => {
        e.preventDefault();
        void run('open');
      }}
    >
      <label className="field">
        <span className="field-label">工程目录</span>
        <input className="input mono" value={root} spellCheck={false} placeholder="/Users/you/Movies/next-nle/launch" onChange={(e) => setRoot(e.target.value)} />
      </label>
      <label className="field">
        <span className="field-label">工程文件（相对路径）</span>
        <input className="input mono" value={locator} spellCheck={false} onChange={(e) => setLocator(e.target.value)} />
      </label>
      <label className="field">
        <span className="field-label">新工程名称</span>
        <input className="input" value={name} placeholder="未命名工程" onChange={(e) => setName(e.target.value)} />
      </label>
      {error && root && <div className="field-error">{error}</div>}
      <div className="project-dialog-actions">
        <Button type="submit" variant="primary" icon="folder" disabled={!!error || busy !== null}>
          {busy === 'open' ? '打开中…' : '打开'}
        </Button>
        <Button variant="secondary" icon="plus" disabled={!!error || overwritesOpen || busy !== null} title={overwritesOpen ? '新建需要一个新的工程文件名' : undefined} onClick={() => void run('create')}>
          {busy === 'create' ? '新建中…' : '新建'}
        </Button>
      </div>
      <p className="text-3 project-dialog-note">
        <Icon name="lock" size={11} /> 工程与素材只保存目录内的相对路径；切换工程前需先保存当前修改。
      </p>
    </form>
  );
}
