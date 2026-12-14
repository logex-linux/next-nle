/** Core controls. Every control has default / hover / focus-visible / active / disabled states in components.css. */
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { Icon, type IconName } from './Icon';

export function Button({
  children,
  variant = 'secondary',
  icon,
  onClick,
  disabled,
  title,
  type = 'button',
  size = 'md',
}: {
  children?: ReactNode;
  variant?: 'primary' | 'secondary' | 'ghost' | 'danger';
  icon?: IconName;
  onClick?: () => void;
  disabled?: boolean;
  title?: string;
  type?: 'button' | 'submit';
  size?: 'sm' | 'md';
}) {
  return (
    <button type={type} className={`btn btn-${variant} btn-${size}`} onClick={onClick} disabled={disabled} title={title}>
      {icon && <Icon name={icon} />}
      {children && <span>{children}</span>}
    </button>
  );
}

export function IconButton({
  icon,
  label,
  onClick,
  active,
  disabled,
  shortcut,
}: {
  icon: IconName;
  label: string;
  onClick?: () => void;
  active?: boolean;
  disabled?: boolean;
  shortcut?: string;
}) {
  return (
    <button
      type="button"
      className={`icon-btn${active ? ' is-active' : ''}`}
      onClick={onClick}
      disabled={disabled}
      aria-label={label}
      aria-pressed={active}
      title={shortcut ? `${label} (${shortcut})` : label}
    >
      <Icon name={icon} />
    </button>
  );
}

export interface SegmentOption<T extends string> {
  value: T;
  label: ReactNode;
  title?: string;
}

export function Segmented<T extends string>({ value, options, onChange, label }: { value: T; options: SegmentOption<T>[]; onChange: (v: T) => void; label: string }) {
  return (
    <div className="segmented" role="radiogroup" aria-label={label}>
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={o.value === value}
          className={o.value === value ? 'is-on' : ''}
          title={o.title}
          onClick={() => onChange(o.value)}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

export function Toggle({ checked, onChange, label }: { checked: boolean; onChange: (v: boolean) => void; label: string }) {
  return (
    <button type="button" role="switch" aria-checked={checked} aria-label={label} className={`toggle${checked ? ' is-on' : ''}`} onClick={() => onChange(!checked)}>
      <span className="toggle-knob" />
    </button>
  );
}

export function Field({ label, hint, error, children, inline }: { label: string; hint?: string; error?: string; children: ReactNode; inline?: boolean }) {
  return (
    <label className={`field${inline ? ' field-inline' : ''}${error ? ' has-error' : ''}`}>
      <span className="field-label">{label}</span>
      <span className="field-control">{children}</span>
      {error ? <span className="field-error">{error}</span> : hint ? <span className="field-hint">{hint}</span> : null}
    </label>
  );
}

/**
 * Slider with a scrubbable numeric readout. Emits `onInput` continuously (live
 * preview) and `onCommit` once on release — mirroring the timeline's
 * drag-preview / single-EditorCommand rule.
 */
export function ScrubSlider({
  value,
  min,
  max,
  step,
  onInput,
  onCommit,
  format,
  label,
}: {
  value: number;
  min: number;
  max: number;
  step: number;
  onInput: (v: number) => void;
  onCommit: (v: number) => void;
  format?: (v: number) => string;
  label: string;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const latest = useRef(value);
  latest.current = value;
  const clampStep = useCallback(
    (v: number) => {
      const s = Math.round((v - min) / step) * step + min;
      return Math.min(max, Math.max(min, Number(s.toFixed(6))));
    },
    [min, max, step],
  );
  const pct = max > min ? ((value - min) / (max - min)) * 100 : 0;
  return (
    <div className="scrub">
      <input
        type="range"
        aria-label={label}
        min={min}
        max={max}
        step={step}
        value={value}
        style={{ ['--pct' as string]: `${pct}%` }}
        onChange={(e) => onInput(clampStep(Number(e.target.value)))}
        onPointerUp={() => onCommit(latest.current)}
        onKeyUp={() => onCommit(latest.current)}
      />
      <input
        className="scrub-value tnum"
        aria-label={`${label} value`}
        value={draft ?? (format ? format(value) : String(value))}
        onChange={(e) => setDraft(e.target.value)}
        onFocus={(e) => {
          setDraft(String(value));
          e.target.select();
        }}
        onBlur={() => {
          if (draft !== null) {
            const n = Number(draft);
            if (Number.isFinite(n)) onCommit(clampStep(n));
          }
          setDraft(null);
        }}
        onKeyDown={(e) => {
          if (e.key === 'Enter') (e.target as HTMLInputElement).blur();
          if (e.key === 'Escape') {
            setDraft(null);
            (e.target as HTMLInputElement).blur();
          }
        }}
      />
    </div>
  );
}

/** Text input that commits on blur / Enter (Cmd+Enter for multiline). */
export function CommitText({
  value,
  committed,
  onInput,
  onCommit,
  multiline,
  maxLength,
  label,
  mono,
  invalid,
}: {
  value: string;
  /** Value in the project; `value` may be a live draft. Defaults to `value`. */
  committed?: string;
  onInput?: (v: string) => void;
  onCommit: (v: string) => void;
  multiline?: boolean;
  maxLength?: number;
  label: string;
  mono?: boolean;
  invalid?: boolean;
}) {
  const [draft, setDraft] = useState(value);
  const editing = useRef(false);
  useEffect(() => {
    if (!editing.current) setDraft(value);
  }, [value]);
  const common = {
    'aria-label': label,
    'aria-invalid': invalid || undefined,
    className: `input${mono ? ' mono' : ''}${invalid ? ' is-invalid' : ''}`,
    value: draft,
    maxLength,
    onFocus: () => (editing.current = true),
    onBlur: () => {
      editing.current = false;
      if (draft !== (committed ?? value)) onCommit(draft);
    },
  };
  if (multiline) {
    return (
      <textarea
        {...common}
        rows={Math.min(8, Math.max(2, draft.split('\n').length))}
        onChange={(e) => {
          setDraft(e.target.value);
          onInput?.(e.target.value);
        }}
        onKeyDown={(e) => {
          if (e.key === 'Enter' && e.metaKey) (e.target as HTMLTextAreaElement).blur();
        }}
      />
    );
  }
  return (
    <input
      {...common}
      onChange={(e) => {
        setDraft(e.target.value);
        onInput?.(e.target.value);
      }}
      onKeyDown={(e) => {
        if (e.key === 'Enter') (e.target as HTMLInputElement).blur();
      }}
    />
  );
}

export function Select<T extends string>({ value, options, onChange, label }: { value: T; options: Array<{ value: T; label: string; disabled?: boolean }>; onChange: (v: T) => void; label: string }) {
  return (
    <span className="select">
      <select aria-label={label} value={value} onChange={(e) => onChange(e.target.value as T)}>
        {options.map((o) => (
          <option key={o.value} value={o.value} disabled={o.disabled}>
            {o.label}
          </option>
        ))}
      </select>
      <Icon name="chevronDown" />
    </span>
  );
}

export function ColorInput({ value, onCommit, label }: { value: string; onCommit: (v: string) => void; label: string }) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  const valid = /^#[0-9a-fA-F]{6}$/.test(draft);
  return (
    <span className={`color-input${valid ? '' : ' is-invalid'}`}>
      <input type="color" aria-label={`${label} picker`} value={valid ? draft : '#000000'} onChange={(e) => onCommit(e.target.value.toUpperCase())} />
      <input
        className="input mono"
        aria-label={label}
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={() => valid && draft !== value && onCommit(draft.toUpperCase())}
        onKeyDown={(e) => e.key === 'Enter' && (e.target as HTMLInputElement).blur()}
      />
    </span>
  );
}

export function Tabs<T extends string>({ value, tabs, onChange }: { value: T; tabs: Array<{ value: T; label: string; count?: number }>; onChange: (v: T) => void }) {
  return (
    <div className="tabs" role="tablist">
      {tabs.map((t) => (
        <button key={t.value} type="button" role="tab" aria-selected={t.value === value} className={t.value === value ? 'is-on' : ''} onClick={() => onChange(t.value)}>
          {t.label}
          {t.count !== undefined && <span className="tab-count tnum">{t.count}</span>}
        </button>
      ))}
    </div>
  );
}

export type StatusTone = 'ok' | 'busy' | 'warn' | 'error' | 'idle';

/** Functional status lamp: encodes connection / job state, always paired with text. */
export function StatusLamp({ tone, label }: { tone: StatusTone; label: string }) {
  return (
    <span className={`lamp lamp-${tone}`} role="status">
      <span className="lamp-dot" aria-hidden="true" />
      <span>{label}</span>
    </span>
  );
}

export function Progress({ value, tone = 'accent', label }: { value: number; tone?: 'accent' | 'success' | 'danger'; label: string }) {
  const pct = Math.round(Math.min(1, Math.max(0, value)) * 100);
  return (
    <div className={`progress progress-${tone}`} role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct}>
      <div className="progress-bar" style={{ width: `${pct}%` }} />
    </div>
  );
}

export function EmptyState({ icon, title, children, action }: { icon: IconName; title: string; children?: ReactNode; action?: ReactNode }) {
  return (
    <div className="empty">
      <span className="empty-icon">
        <Icon name={icon} size={20} />
      </span>
      <div className="empty-title">{title}</div>
      {children && <div className="empty-body">{children}</div>}
      {action}
    </div>
  );
}

export function Kbd({ children }: { children: ReactNode }) {
  return <kbd className="kbd">{children}</kbd>;
}
