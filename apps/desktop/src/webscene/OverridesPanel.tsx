// Adapted from OpenFilm (MIT License, Copyright (c) 2026 OpenFilm contributors); see THIRD_PARTY_NOTICES.md.
/**
 * MG overrides panel (M4 Sprint 2A v1.3 · `clip.overrides`).
 *
 * Every mutation is exactly one `timeline.update_clip` EditorCommand that
 * replaces `/overrides` with the validated next array; nothing is written
 * locally, so the project only changes through the returned snapshot/revision
 * event. Structural rules enforced before dispatch: `template` overrides are
 * `property=value` on a declared prop key other than `depthLayer`/`tracking`/
 * `adaptive`; `scene` overrides require `clip.webScene`; `(target,key,property)`
 * is unique; values are typed and range-checked per property.
 */
import { useMemo, useState, type ReactElement } from 'react';
import type { EditorCommand, MgClip, MgOverride, Project } from '@next-nle/contracts';
import { Icon } from '../design-system/Icon';
import { dispatchV13 } from '../state/session';

/** Every property a structured override may address. */
export const OVERRIDE_PROPERTIES = ['value', 'text', 'x', 'y', 'width', 'height', 'fontSize', 'color', 'opacity', 'rotation', 'scale', 'visible'] as const;
export type OverrideProperty = (typeof OVERRIDE_PROPERTIES)[number];

/** `depthLayer`/`tracking`/`adaptive` are derived or core-owned: never a template override. */
export const TEMPLATE_FORBIDDEN_KEYS: readonly string[] = ['depthLayer', 'tracking', 'adaptive'];
export const MAX_OVERRIDE_KEY_LENGTH = 128;
export const MAX_OVERRIDES = 64;

const NUMERIC_RANGES: Partial<Record<OverrideProperty, readonly [number, number]>> = {
  opacity: [0, 1],
  scale: [0.01, 100],
  rotation: [-360, 360],
  x: [-100000, 100000],
  y: [-100000, 100000],
  width: [0.01, 100000],
  height: [0.01, 100000],
  fontSize: [1, 10000],
};

const COLOR_PATTERN = /^[#(),.%\sa-zA-Z0-9-]+$/;

export class OverrideValidationError extends Error {
  readonly code = 'VALIDATION_FAILED';

  constructor(message: string) {
    super(message);
    this.name = 'OverrideValidationError';
  }
}

/** Value rule for one property; `null` when the value is acceptable. */
export function validateOverrideValue(property: OverrideProperty, value: unknown): string | null {
  if (property === 'visible') return typeof value === 'boolean' ? null : 'visible 的值必须是 boolean';
  if (property === 'text') return typeof value === 'string' ? null : 'text 的值必须是 string';
  if (property === 'color') {
    if (typeof value !== 'string' || value.length === 0 || value.length > 64 || !COLOR_PATTERN.test(value)) return 'color 只接受安全 CSS 颜色字符';
    return null;
  }
  if (property === 'value') {
    if (typeof value === 'string' || typeof value === 'number' || typeof value === 'boolean') return null;
    return 'value 的值必须是 string | number | boolean';
  }
  const range = NUMERIC_RANGES[property];
  if (typeof value !== 'number' || !Number.isFinite(value)) return `${property} 的值必须是有限数值`;
  if (range && (value < range[0] || value > range[1])) return `${property} 的值必须在 [${range[0]}, ${range[1]}] 内`;
  return null;
}

/** Structural validation for one override; `null` when acceptable. */
export function validateOverride(clip: Pick<MgClip, 'webScene'>, override: MgOverride): string | null {
  if (!override || typeof override !== 'object') return 'override 必须是对象';
  if (override.target !== 'template' && override.target !== 'scene') return 'target 必须是 template 或 scene';
  if (typeof override.key !== 'string' || override.key.trim().length === 0) return 'key 不能为空';
  if (override.key.length > MAX_OVERRIDE_KEY_LENGTH) return `key 长度不能超过 ${MAX_OVERRIDE_KEY_LENGTH}`;
  if (!OVERRIDE_PROPERTIES.includes(override.property as OverrideProperty)) return `property 不受支持：${String(override.property)}`;
  if (override.target === 'template') {
    if (TEMPLATE_FORBIDDEN_KEYS.includes(override.key)) return `template override 不允许 key=${override.key}`;
    if (override.property !== 'value') return 'template override 的 property 必须为 value';
  } else if (!clip.webScene) {
    return 'scene override 需要 clip.webScene';
  }
  return validateOverrideValue(override.property, override.value);
}

/** Replace an existing `(target,key,property)` entry or append a new one. */
export function upsertOverride(overrides: readonly MgOverride[], override: MgOverride): MgOverride[] {
  const index = overrides.findIndex((o) => o.target === override.target && o.key === override.key && o.property === override.property);
  if (index < 0) return [...overrides.map((o) => ({ ...o })), { ...override }];
  return overrides.map((o, i) => (i === index ? { ...override } : { ...o }));
}

/** Remove the entry with this structural key (no-op when absent). */
export function removeOverride(overrides: readonly MgOverride[], target: MgOverride['target'], key: string, property: OverrideProperty): MgOverride[] {
  return overrides.filter((o) => !(o.target === target && o.key === key && o.property === property)).map((o) => ({ ...o }));
}

/**
 * One `timeline.update_clip` command that writes the exact validated array to
 * `/overrides`. A clip that already carries `overrides` uses `replace`; a clip
 * without the member uses `add` (JSON Patch `replace` requires the member to
 * exist, so the first override would otherwise be rejected by the kernel).
 * Throws `OverrideValidationError` before anything is built.
 */
export function buildOverrideCommand(project: Project, clip: MgClip, overrides: readonly MgOverride[], commandId?: string): EditorCommand {
  if (!Array.isArray(overrides)) throw new OverrideValidationError('overrides 必须是数组');
  if (overrides.length > MAX_OVERRIDES) throw new OverrideValidationError(`overrides 最多 ${MAX_OVERRIDES} 条`);
  const seen = new Set<string>();
  const next: MgOverride[] = [];
  for (const [index, override] of overrides.entries()) {
    const error = validateOverride(clip, override);
    if (error) throw new OverrideValidationError(`overrides[${index}]: ${error}`);
    const id = `${override.target}:${override.key}:${override.property}`;
    if (seen.has(id)) throw new OverrideValidationError(`overrides[${index}]: 重复的 (target,key,property) = ${id}`);
    seen.add(id);
    next.push({ target: override.target, key: override.key, property: override.property, value: override.value });
  }
  const op = clip.overrides === undefined ? 'add' : 'replace';
  return {
    commandId: commandId ?? crypto.randomUUID(),
    expectedRevision: project.revision,
    body: { type: 'timeline.update_clip', clipId: clip.id, patch: { op, path: '/overrides', value: next } },
  };
}

function errorText(e: unknown): string {
  if (e && typeof e === 'object' && 'code' in e) {
    const { code, message } = e as { code?: unknown; message?: unknown };
    return `${String(code)} · ${typeof message === 'string' ? message : '提交失败'}`;
  }
  return e instanceof Error ? e.message : String(e);
}

const TARGET_LABEL: Record<MgOverride['target'], string> = { template: 'template（模板 props）', scene: 'scene（场景 data-nle-id）' };

function defaultPropertyFor(target: MgOverride['target']): OverrideProperty {
  return target === 'template' ? 'value' : 'text';
}

export function OverridesPanel({ project, clip }: { project: Project; clip: MgClip }): ReactElement {
  const overrides = useMemo<readonly MgOverride[]>(() => clip.overrides ?? [], [clip.overrides]);
  const [target, setTarget] = useState<MgOverride['target']>('template');
  const [key, setKey] = useState('');
  const [property, setProperty] = useState<OverrideProperty>('value');
  const [valueText, setValueText] = useState('');
  const [visibleValue, setVisibleValue] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [status, setStatus] = useState<string | null>(null);
  const [pending, setPending] = useState(false);

  const effectiveProperty: OverrideProperty = target === 'template' ? 'value' : property;

  const parseValue = (): unknown => {
    if (effectiveProperty === 'visible') return visibleValue;
    if (effectiveProperty === 'text' || effectiveProperty === 'color') return valueText;
    if (effectiveProperty === 'value') {
      const trimmed = valueText.trim();
      if (trimmed === 'true') return true;
      if (trimmed === 'false') return false;
      const n = Number(trimmed);
      return trimmed !== '' && Number.isFinite(n) ? n : valueText;
    }
    const n = Number(valueText);
    return valueText.trim() === '' || !Number.isFinite(n) ? Number.NaN : n;
  };

  const submit = async (next: readonly MgOverride[], verb: string) => {
    setError(null);
    setStatus(null);
    let command: EditorCommand;
    try {
      command = buildOverrideCommand(project, clip, next);
    } catch (e) {
      setError(errorText(e));
      return;
    }
    setPending(true);
    try {
      const result = await dispatchV13(command.body);
      if (result.ok) setStatus(`${verb} · r${result.revision}（⌘Z 可撤销）`);
      else setError(`${result.error.code} · ${result.error.message}`);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setPending(false);
    }
  };

  const addOrUpdate = async () => {
    const candidate: MgOverride = { target, key: key.trim(), property: effectiveProperty, value: parseValue() as MgOverride['value'] };
    const invalid = validateOverride(clip, candidate);
    if (invalid) {
      setError(invalid);
      setStatus(null);
      return;
    }
    await submit(upsertOverride(overrides, candidate), 'override 已提交');
  };

  const remove = async (o: MgOverride) => {
    await submit(removeOverride(overrides, o.target, o.key, o.property), 'override 已删除');
  };

  return (
    <section className="insp-section" aria-label="MG Overrides" data-overrides-panel data-override-count={overrides.length}>
      <div className="insp-section-head">
        <span>Overrides</span>
        <span className="section-tail">{`${overrides.length} 条 · r${project.revision}`}</span>
      </div>
      <div className="insp-fields">
        {overrides.length === 0 ? (
          <div className="insp-note">
            <Icon name="dot" size={12} />
            <span>暂无结构化 override。</span>
          </div>
        ) : (
          <ul className="insp-fields" aria-label="当前 overrides">
            {overrides.map((o) => (
              <li key={`${o.target}:${o.key}:${o.property}`} data-override-row data-override-target={o.target} data-override-key={o.key} data-override-property={o.property}>
                <span className="mono">{`${o.target} · ${o.key} · ${o.property} = ${String(o.value)}`}</span>{' '}
                <button type="button" className="btn btn-secondary btn-sm" aria-label={`删除 override ${o.target}:${o.key}:${o.property}`} disabled={pending} onClick={() => void remove(o)}>
                  删除
                </button>
              </li>
            ))}
          </ul>
        )}

        <label className="field">
          <span className="field-label">target</span>
          <span className="field-control">
            <select
              className="input"
              aria-label="override target"
              value={target}
              disabled={pending}
              onChange={(e) => {
                const next = e.target.value as MgOverride['target'];
                setTarget(next);
                setProperty(defaultPropertyFor(next));
              }}
            >
              <option value="template">{TARGET_LABEL.template}</option>
              <option value="scene" disabled={!clip.webScene}>
                {TARGET_LABEL.scene}
              </option>
            </select>
          </span>
        </label>

        <label className="field">
          <span className="field-label">key</span>
          <span className="field-control">
            <input className="input mono" aria-label="override key" value={key} maxLength={MAX_OVERRIDE_KEY_LENGTH} disabled={pending} onChange={(e) => setKey(e.target.value)} placeholder={target === 'scene' ? 'data-nle-id' : 'props key'} />
          </span>
        </label>

        <label className="field">
          <span className="field-label">property</span>
          <span className="field-control">
            <select className="input" aria-label="override property" value={effectiveProperty} disabled={pending || target === 'template'} onChange={(e) => setProperty(e.target.value as OverrideProperty)}>
              {(target === 'template' ? (['value'] as const) : OVERRIDE_PROPERTIES).map((p) => (
                <option key={p} value={p}>
                  {p}
                </option>
              ))}
            </select>
          </span>
        </label>

        <label className="field">
          <span className="field-label">value</span>
          <span className="field-control">
            {effectiveProperty === 'visible' ? (
              <select className="input" aria-label="override value" value={visibleValue ? 'true' : 'false'} disabled={pending} onChange={(e) => setVisibleValue(e.target.value === 'true')}>
                <option value="true">true</option>
                <option value="false">false</option>
              </select>
            ) : (
              <input
                className="input mono"
                aria-label="override value"
                value={valueText}
                disabled={pending}
                onChange={(e) => setValueText(e.target.value)}
                inputMode={effectiveProperty === 'value' || effectiveProperty === 'text' || effectiveProperty === 'color' ? 'text' : 'decimal'}
              />
            )}
          </span>
        </label>

        <button type="button" className="btn btn-primary btn-sm" data-overrides-submit disabled={pending} onClick={() => void addOrUpdate()}>
          {pending ? '提交中…' : '添加/更新 override'}
        </button>

        {error !== null && (
          <div className="insp-note is-error" role="alert" data-overrides-error>
            <Icon name="warning" size={12} />
            <span>{error}</span>
          </div>
        )}
        {status !== null && (
          <div className="insp-note" role="status">
            <Icon name="check" size={12} />
            <span>{status}</span>
          </div>
        )}
      </div>
    </section>
  );
}
