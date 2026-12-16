/**
 * Studio design tokens — the single source of truth for CSS variables (DOM) and
 * the Canvas timeline (which cannot read CSS cheaply per frame).
 *
 * Direction: graphite, low-glare console; the preview frame is the only vivid
 * area. One accent (cobalt) for selection, playhead, primary action and live
 * state. Track hues are data encodings, desaturated so clips never out-shout
 * the picture. Rejected: purple/indigo glow, gradient chrome, glassmorphism.
 */

export type ThemeName = 'studio-dark' | 'light';
export type ThemePreference = ThemeName | 'system';

export interface ThemeTokens {
  name: ThemeName;
  colorScheme: 'dark' | 'light';
  /** Four elevation surfaces: app well → panel → raised control → hover/popover. */
  surface0: string;
  surface1: string;
  surface2: string;
  surface3: string;
  /** Hairlines (1px). */
  line: string;
  lineStrong: string;
  text1: string;
  text2: string;
  text3: string;
  textDisabled: string;
  accent: string;
  /** Filled primary button background (white text ≥ 4.5:1). */
  accentStrong: string;
  accentText: string;
  /** 14% accent wash for selected rows/regions. */
  accentWash: string;
  success: string;
  warning: string;
  danger: string;
  /** Preview well behind the frame. */
  viewerWell: string;
  track: Record<TrackCategory, TrackColor>;
  shadowPopover: string;
}

export type TrackCategory = 'video' | 'audio' | 'subtitle' | 'mg' | 'sfx' | 'overlay';

export interface TrackColor {
  /** Clip body fill. */
  fill: string;
  /** Clip body fill when selected. */
  fillSelected: string;
  /** Edge / waveform / glyph color. */
  edge: string;
  /** Label text on the clip body. */
  label: string;
}

export const THEMES: Record<ThemeName, ThemeTokens> = {
  'studio-dark': {
    name: 'studio-dark',
    colorScheme: 'dark',
    surface0: '#0D0E11',
    surface1: '#14161A',
    surface2: '#1B1E23',
    surface3: '#24282E',
    line: '#24272D',
    lineStrong: '#33373F',
    text1: '#E8EAEE',
    text2: '#A9AFBA',
    text3: '#8A919D',
    textDisabled: '#5A606B',
    accent: '#5B87FF',
    accentStrong: '#3563E9',
    accentText: '#FFFFFF',
    accentWash: 'rgba(91, 135, 255, 0.14)',
    success: '#3FB27F',
    warning: '#E0A43A',
    danger: '#EC5B52',
    viewerWell: '#08090B',
    track: {
      video: { fill: '#22364F', fillSelected: '#2C4A6E', edge: '#5E9BE0', label: '#D7E6F8' },
      audio: { fill: '#1E3A31', fillSelected: '#275045', edge: '#4FB98E', label: '#D3EFE3' },
      subtitle: { fill: '#3B3420', fillSelected: '#51472A', edge: '#D2AE4A', label: '#F3E8C8' },
      mg: { fill: '#43271F', fillSelected: '#5C3529', edge: '#E8754E', label: '#F8DDD3' },
      sfx: { fill: '#173A3D', fillSelected: '#1F5055', edge: '#3EBFC2', label: '#CFF0F1' },
      overlay: { fill: '#2C2D36', fillSelected: '#3A3C48', edge: '#9A9CB0', label: '#E2E3EA' },
    },
    shadowPopover: '0 8px 16px rgba(0, 0, 0, 0.45)',
  },
  light: {
    name: 'light',
    colorScheme: 'light',
    surface0: '#E9EBEF',
    surface1: '#F5F6F8',
    surface2: '#FFFFFF',
    surface3: '#E3E6EB',
    line: '#DADDE3',
    lineStrong: '#C6CAD2',
    text1: '#15171C',
    text2: '#454B57',
    text3: '#5E6573',
    textDisabled: '#9AA0AB',
    accent: '#2F5FE0',
    accentStrong: '#2F5FE0',
    accentText: '#FFFFFF',
    accentWash: 'rgba(47, 95, 224, 0.12)',
    // WCAG 1.4.3: success/warning are also rendered as text (job state, notices)
    // on surface-1/surface-2, so both are dark enough for ≥4.5:1 there.
    success: '#177048',
    warning: '#8E5808',
    danger: '#C93A31',
    viewerWell: '#1A1C21',
    track: {
      video: { fill: '#CFE0F5', fillSelected: '#B3CDEE', edge: '#2F6DB5', label: '#13324F' },
      audio: { fill: '#CDEBDF', fillSelected: '#ABDCC8', edge: '#24845E', label: '#0F3A2A' },
      subtitle: { fill: '#F1E6C6', fillSelected: '#E8D69F', edge: '#9A7514', label: '#3D2F06' },
      mg: { fill: '#F6D9CE', fillSelected: '#F0BFAD', edge: '#C24E26', label: '#4A1A0A' },
      sfx: { fill: '#C9ECEC', fillSelected: '#A5DEDF', edge: '#1D8A8D', label: '#0C3536' },
      overlay: { fill: '#E1E2EA', fillSelected: '#CCCEDA', edge: '#6A6D82', label: '#262838' },
    },
    shadowPopover: '0 8px 16px rgba(20, 24, 33, 0.16)',
  },
};

/** Type ramp (px / line-height px). Tool UI is dense: 12px default, 11px meta. */
export const TYPE = {
  micro: { size: 11, line: 16 },
  ui: { size: 12, line: 16 },
  body: { size: 13, line: 20 },
  title: { size: 15, line: 20 },
  display: { size: 20, line: 24 },
  timecode: { size: 22, line: 28 },
} as const;

export const SPACE = { 1: 4, 2: 8, 3: 12, 4: 16, 5: 24, 6: 32 } as const;
export const RADIUS = { control: 4, panel: 6, dialog: 8 } as const;
export const MOTION = { fast: 120, base: 180, curve: 'cubic-bezier(0.2, 0, 0, 1)' } as const;

/**
 * macOS-only (DECISION-MACOS-ONLY). The bundled NLE faces lead so motion text
 * and UI text share metrics; Apple system faces are the only fallback.
 */
export const FONT_STACK = {
  ui: '"NLE Text", "NLE CJK", system-ui, -apple-system, "SF Pro Text", "PingFang SC", "Hiragino Sans GB", sans-serif',
  display: '"NLE Display", "NLE CJK", system-ui, -apple-system, "SF Pro Display", "PingFang SC", sans-serif',
  mono: '"NLE Mono", "NLE CJK", ui-monospace, "SF Mono", Menlo, monospace',
} as const;

function cssVars(t: ThemeTokens): string {
  const lines = [
    `color-scheme:${t.colorScheme}`,
    `--surface-0:${t.surface0}`,
    `--surface-1:${t.surface1}`,
    `--surface-2:${t.surface2}`,
    `--surface-3:${t.surface3}`,
    `--line:${t.line}`,
    `--line-strong:${t.lineStrong}`,
    `--text-1:${t.text1}`,
    `--text-2:${t.text2}`,
    `--text-3:${t.text3}`,
    `--text-disabled:${t.textDisabled}`,
    `--accent:${t.accent}`,
    `--accent-strong:${t.accentStrong}`,
    `--accent-text:${t.accentText}`,
    `--accent-wash:${t.accentWash}`,
    `--success:${t.success}`,
    `--warning:${t.warning}`,
    `--danger:${t.danger}`,
    `--viewer-well:${t.viewerWell}`,
    `--shadow-popover:${t.shadowPopover}`,
  ];
  for (const [k, v] of Object.entries(t.track)) {
    lines.push(`--track-${k}:${v.edge}`, `--track-${k}-fill:${v.fill}`);
  }
  return lines.join(';');
}

/** CSS text declaring both themes plus the static scales. */
export function themeStylesheet(): string {
  const scales = [
    `--font-ui:${FONT_STACK.ui}`,
    `--font-display:${FONT_STACK.display}`,
    `--font-mono:${FONT_STACK.mono}`,
    ...Object.entries(TYPE).flatMap(([k, v]) => [`--fs-${k}:${v.size}px`, `--lh-${k}:${v.line}px`]),
    ...Object.entries(SPACE).map(([k, v]) => `--sp-${k}:${v}px`),
    `--r-control:${RADIUS.control}px`,
    `--r-panel:${RADIUS.panel}px`,
    `--r-dialog:${RADIUS.dialog}px`,
    `--dur-fast:${MOTION.fast}ms`,
    `--dur-base:${MOTION.base}ms`,
    `--ease:${MOTION.curve}`,
  ].join(';');
  return (
    `:root{${scales}}` +
    `:root,[data-theme="studio-dark"]{${cssVars(THEMES['studio-dark'])}}` +
    `[data-theme="light"]{${cssVars(THEMES.light)}}` +
    `@media (prefers-reduced-motion: reduce){:root{--dur-fast:0ms;--dur-base:0ms}}`
  );
}

export function resolveTheme(pref: ThemePreference, prefersDark: boolean): ThemeName {
  if (pref === 'system') return prefersDark ? 'studio-dark' : 'light';
  return pref;
}

/** Map a contract track (kind + name) to a visual category; SFX is an audio track by name. */
export function trackCategory(kind: string, name: string): TrackCategory {
  if (kind === 'audio' && /sfx|音效|foley/i.test(name)) return 'sfx';
  if (kind === 'video') return 'video';
  if (kind === 'audio' || kind === 'subtitle' || kind === 'mg' || kind === 'overlay') return kind;
  return 'overlay';
}
