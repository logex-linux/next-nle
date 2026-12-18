/**
 * Non-destructive film color grading inspector panel (v1.3 `project.colorGrade`).
 *
 * Dispatches `timeline.set_color_grade` on the explicit v1.3 surface. Preset
 * defaults mirror `crates/nle-media/src/color_grade.rs` so omitted fields show
 * effective values while explicit overrides (including `0`) are strictly
 * preserved across toggles and edits. Zero clock or random APIs.
 */
import { useState, type ReactElement } from 'react';
import type { ColorGradeSpec, Project } from '@next-nle/contracts';
import type { ApplyResult } from '../bridge/types';
import { Icon } from '../design-system/Icon';
import { ScrubSlider, Toggle } from '../design-system/components';
import { dispatchV13 } from '../state/session';

export type ColorGradePresetId = ColorGradeSpec['preset'];

export type ColorGradeSliderKey =
  | 'temperature'
  | 'exposure'
  | 'contrast'
  | 'saturation'
  | 'fade'
  | 'vignette'
  | 'grain';

type AllSliderKey =
  | ColorGradeSliderKey
  | 'tint'
  | 'highlights'
  | 'shadows';

export interface ColorGradePresetOption {
  readonly id: ColorGradePresetId;
  readonly label: string;
  readonly defaults: Readonly<Record<AllSliderKey, number>>;
}

export interface ColorGradeSliderSpec {
  readonly key: ColorGradeSliderKey;
  readonly label: string;
  readonly min: number;
  readonly max: number;
  readonly step: number;
  readonly format: (value: number) => string;
}

const formatSigned = (value: number): string => {
  const rounded = Math.round(value);
  return rounded > 0 ? `+${rounded}` : `${rounded}`;
};

const formatEv = (value: number): string => {
  const fixed = value.toFixed(2);
  return value > 0 ? `+${fixed}` : fixed;
};

const formatUnsigned = (value: number): string => `${Math.round(value)}`;

/** Mirrors `preset_defaults` in `crates/nle-media/src/color_grade.rs`. */
export const COLOR_GRADE_PRESETS: readonly ColorGradePresetOption[] = [
  {
    id: 'clean_editorial',
    label: '干净纪实',
    defaults: {
      temperature: 0,
      tint: 0,
      exposure: 0,
      contrast: 5,
      saturation: -5,
      highlights: 0,
      shadows: 0,
      fade: 0,
      vignette: 0,
      grain: 0,
    },
  },
  {
    id: 'cine_warm',
    label: '电影暖调',
    defaults: {
      temperature: 15,
      tint: -5,
      exposure: 0.1,
      contrast: 10,
      saturation: 5,
      highlights: -10,
      shadows: 10,
      fade: 5,
      vignette: 15,
      grain: 10,
    },
  },
  {
    id: 'teal_orange',
    label: '青橙大片',
    defaults: {
      temperature: -10,
      tint: 5,
      exposure: 0.05,
      contrast: 15,
      saturation: 15,
      highlights: -5,
      shadows: 5,
      fade: 5,
      vignette: 20,
      grain: 12,
    },
  },
  {
    id: 'kodak_2383',
    label: '胶片 2383',
    defaults: {
      temperature: 8,
      tint: 2,
      exposure: 0.05,
      contrast: 12,
      saturation: 8,
      highlights: -8,
      shadows: 8,
      fade: 6,
      vignette: 18,
      grain: 18,
    },
  },
  {
    id: 'noir_mono',
    label: '高反差黑白',
    defaults: {
      temperature: 0,
      tint: 0,
      exposure: 0,
      contrast: 20,
      saturation: -100,
      highlights: -5,
      shadows: 5,
      fade: 8,
      vignette: 25,
      grain: 20,
    },
  },
  {
    id: 'custom',
    label: '自定义',
    defaults: {
      temperature: 0,
      tint: 0,
      exposure: 0,
      contrast: 0,
      saturation: 0,
      highlights: 0,
      shadows: 0,
      fade: 0,
      vignette: 0,
      grain: 0,
    },
  },
] as const;

export const COLOR_GRADE_SLIDERS: readonly ColorGradeSliderSpec[] = [
  { key: 'temperature', label: '色温', min: -100, max: 100, step: 1, format: formatSigned },
  { key: 'exposure', label: '曝光 EV', min: -2, max: 2, step: 0.05, format: formatEv },
  { key: 'contrast', label: '对比度', min: -100, max: 100, step: 1, format: formatSigned },
  { key: 'saturation', label: '饱和度', min: -100, max: 100, step: 1, format: formatSigned },
  { key: 'fade', label: '褪色', min: 0, max: 100, step: 1, format: formatUnsigned },
  { key: 'vignette', label: '暗角', min: 0, max: 100, step: 1, format: formatUnsigned },
  { key: 'grain', label: '胶片颗粒', min: 0, max: 100, step: 1, format: formatUnsigned },
] as const;

const ALL_SLIDER_KEYS: readonly AllSliderKey[] = [
  'temperature',
  'tint',
  'exposure',
  'contrast',
  'saturation',
  'highlights',
  'shadows',
  'fade',
  'vignette',
  'grain',
];

const PRESET_MAP: Readonly<Record<ColorGradePresetId, ColorGradePresetOption>> = {
  clean_editorial: COLOR_GRADE_PRESETS[0]!,
  cine_warm: COLOR_GRADE_PRESETS[1]!,
  teal_orange: COLOR_GRADE_PRESETS[2]!,
  kodak_2383: COLOR_GRADE_PRESETS[3]!,
  noir_mono: COLOR_GRADE_PRESETS[4]!,
  custom: COLOR_GRADE_PRESETS[5]!,
};

/** True when the spec carries an explicit finite numeric override (including `0`). */
export function hasSliderOverride(spec: ColorGradeSpec | undefined, key: AllSliderKey): boolean {
  if (!spec) return false;
  return typeof spec[key] === 'number' && Number.isFinite(spec[key]);
}

/** Resolve the displayed slider value: explicit override (preserving `0`) over preset default. */
export function resolveGradeDisplayValue(
  spec: ColorGradeSpec | undefined,
  preset: ColorGradePresetId,
  key: AllSliderKey,
): number {
  if (hasSliderOverride(spec, key)) return spec![key]!;
  return PRESET_MAP[preset].defaults[key];
}

/**
 * Copy a `ColorGradeSpec` while preserving every explicit numeric override
 * (including `0`) and applying the requested override value.
 */
export function buildColorGradePatch(
  current: ColorGradeSpec | undefined,
  key: ColorGradeSliderKey,
  value: number,
): ColorGradeSpec {
  const preset: ColorGradePresetId = current?.preset ?? 'clean_editorial';
  const next: ColorGradeSpec = { enabled: current?.enabled ?? true, preset };
  for (const field of ALL_SLIDER_KEYS) {
    if (field === key) {
      next[field] = value;
    } else if (hasSliderOverride(current, field)) {
      next[field] = current![field]!;
    }
  }
  return next;
}

/** Count how many explicit slider overrides are present on `spec`. */
function overrideCount(spec: ColorGradeSpec | undefined): number {
  if (!spec) return 0;
  let count = 0;
  for (const field of ALL_SLIDER_KEYS) {
    if (hasSliderOverride(spec, field)) count += 1;
  }
  return count;
}

export interface ColorGradePanelProps {
  project: Project;
  /** Optional command override (tests); defaults to `dispatchV13`. */
  onApply?: (colorGrade: ColorGradeSpec | null) => Promise<ApplyResult | void>;
}

export function ColorGradePanel({ project, onApply }: ColorGradePanelProps): ReactElement {
  const current = project.colorGrade;
  const enabled = current?.enabled === true;
  const preset: ColorGradePresetId = current?.preset ?? 'clean_editorial';
  const overrides = overrideCount(current);

  const [expanded, setExpanded] = useState(preset === 'custom');
  const [drafts, setDrafts] = useState<Partial<Record<ColorGradeSliderKey, number>>>({});
  const [busy, setBusy] = useState(false);

  const applyGrade = async (colorGrade: ColorGradeSpec | null) => {
    setBusy(true);
    try {
      if (onApply) {
        await onApply(colorGrade);
      } else {
        await dispatchV13({ type: 'timeline.set_color_grade', colorGrade });
      }
    } finally {
      setBusy(false);
    }
  };

  const handleToggle = (nextEnabled: boolean) => {
    setDrafts({});
    if (nextEnabled) {
      const base: ColorGradeSpec = current ? { ...current, enabled: true } : { enabled: true, preset: 'clean_editorial' };
      void applyGrade(base);
    } else {
      const next: ColorGradeSpec | null = current ? { ...current, enabled: false } : null;
      void applyGrade(next);
    }
  };

  const handleSelectPreset = (nextPreset: ColorGradePresetId) => {
    setDrafts({});
    if (nextPreset === 'custom') setExpanded(true);
    void applyGrade({ enabled: true, preset: nextPreset });
  };

  const handleResetPreset = () => {
    setDrafts({});
    void applyGrade({ enabled, preset });
  };

  const handleSliderInput = (key: ColorGradeSliderKey, value: number) => {
    setDrafts((prev) => ({ ...prev, [key]: value }));
  };

  const handleSliderCommit = (key: ColorGradeSliderKey, value: number) => {
    setDrafts((prev) => {
      if (!(key in prev)) return prev;
      const next = { ...prev };
      delete next[key];
      return next;
    });
    const next = buildColorGradePatch(current, key, value);
    void applyGrade(next);
  };

  const activePresetLabel = PRESET_MAP[preset].label;

  return (
    <section
      className={`color-grade-panel${enabled ? ' is-enabled' : ''}`}
      aria-label="电影调色 (Color Grade)"
      data-color-grade-panel
      data-enabled={enabled ? 'true' : 'false'}
      data-preset={preset}
    >
      <div className="color-grade-head">
        <span className="color-grade-title">电影调色 (Color Grade)</span>
        <span className="section-tail">{enabled ? activePresetLabel : '已关闭'}</span>
        <Toggle checked={enabled} onChange={handleToggle} label="启用电影调色" />
      </div>

      <div className="color-grade-body">
        <div className="color-grade-presets" role="group" aria-label="调色预设">
          {COLOR_GRADE_PRESETS.map((option) => {
            const active = preset === option.id && enabled;
            const selected = preset === option.id;
            return (
              <button
                key={option.id}
                type="button"
                className={`color-grade-pill${active ? ' is-on' : selected ? ' is-selected' : ''}`}
                data-color-grade-preset={option.id}
                aria-pressed={active}
                disabled={busy}
                onClick={() => handleSelectPreset(option.id)}
              >
                {option.label}
              </button>
            );
          })}
        </div>

        <div className="color-grade-toolbar">
          <button
            type="button"
            className="color-grade-toggle-btn"
            aria-expanded={expanded}
            data-color-grade-expand
            onClick={() => setExpanded((open) => !open)}
          >
            <Icon name={expanded ? 'chevronDown' : 'chevronRight'} size={12} />
            <span>{overrides > 0 ? `微调参数 (${overrides})` : '微调参数'}</span>
          </button>
          <button
            type="button"
            className="btn btn-ghost btn-sm color-grade-reset"
            data-color-grade-reset
            disabled={busy || (!current && overrides === 0)}
            title="清除微调覆盖并恢复当前预设默认值"
            onClick={handleResetPreset}
          >
            重置预设
          </button>
        </div>

        {expanded && (
          <div className="color-grade-sliders" data-color-grade-sliders>
            {COLOR_GRADE_SLIDERS.map((slider) => {
              const overridden = hasSliderOverride(current, slider.key);
              const draft = drafts[slider.key];
              const value = draft !== undefined ? draft : resolveGradeDisplayValue(current, preset, slider.key);
              return (
                <div
                  key={slider.key}
                  className={`color-grade-slider-row${overridden ? ' is-overridden' : ''}`}
                  data-color-grade-field={slider.key}
                  data-overridden={overridden ? 'true' : 'false'}
                >
                  <div className="color-grade-slider-label">
                    <span>{slider.label}</span>
                    {overridden && <span className="color-grade-override-dot" title="已显式覆盖（保留 0 值）" />}
                  </div>
                  <ScrubSlider
                    label={slider.label}
                    value={value}
                    min={slider.min}
                    max={slider.max}
                    step={slider.step}
                    format={slider.format}
                    onInput={(v) => handleSliderInput(slider.key, v)}
                    onCommit={(v) => handleSliderCommit(slider.key, v)}
                  />
                </div>
              );
            })}
          </div>
        )}
      </div>
    </section>
  );
}
