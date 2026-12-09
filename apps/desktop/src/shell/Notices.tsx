/** Toast stack for command conflicts and session changes. */
import { Icon } from '../design-system/Icon';
import { dismissNotice, useStore } from '../state/store';
import { app } from '../state/store';

export function Notices() {
  const notices = useStore(app, (s) => s.notices);
  if (!notices.length) return null;
  return (
    <div className="notices" role="log" aria-live="polite">
      {notices.map((n) => (
        <div key={n.id} className={`notice notice-${n.tone}`}>
          <span className="notice-icon">
            <Icon name={n.tone === 'error' ? 'warning' : n.tone === 'success' ? 'check' : 'dot'} size={13} />
          </span>
          <span>{n.text}</span>
          <button type="button" className="notice-close" aria-label="关闭提示" onClick={() => dismissNotice(n.id)}>
            <Icon name="close" size={11} />
          </button>
        </div>
      ))}
    </div>
  );
}
