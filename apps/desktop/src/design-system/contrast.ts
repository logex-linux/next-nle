/**
 * WCAG 2.x contrast maths over the design tokens.
 *
 * One pair list read by both the M4 UI audit script (a11y receipt) and the
 * accessibility test, so the receipt and the assertion can never drift apart.
 */
import { THEMES, type ThemeName } from './tokens';

/** Relative luminance of a `#rrggbb` color (WCAG 2.x definition). */
export function relativeLuminance(hex: string): number {
  const h = hex.replace('#', '');
  const [r, g, b] = [0, 2, 4].map((i) => {
    const v = parseInt(h.slice(i, i + 2), 16) / 255;
    return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  }) as [number, number, number];
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** Contrast ratio between two `#rrggbb` colors, 1…21. */
export function contrastRatio(a: string, b: string): number {
  const [hi, lo] = [relativeLuminance(a), relativeLuminance(b)].sort((x, y) => y - x) as [number, number];
  return Math.round(((hi + 0.05) / (lo + 0.05)) * 100) / 100;
}

export interface TokenContrastPair {
  id: string;
  fg: string;
  bg: string;
  use: string;
  /** Minimum ratio: 4.5 normal text, 3 large text / non-text graphics. */
  min: number;
  kind: 'text' | 'graphic';
}

/** The pairs the workbench actually renders (≥8 text pairs + graphics, per theme). */
export function tokenContrastPairs(theme: ThemeName): TokenContrastPair[] {
  const t = THEMES[theme];
  return [
    { id: 'text1/surface1', fg: t.text1, bg: t.surface1, use: 'body text on panel', min: 4.5, kind: 'text' },
    { id: 'text2/surface1', fg: t.text2, bg: t.surface1, use: 'secondary text on panel', min: 4.5, kind: 'text' },
    { id: 'text3/surface1', fg: t.text3, bg: t.surface1, use: 'meta text (11px) on panel', min: 4.5, kind: 'text' },
    { id: 'text1/surface0', fg: t.text1, bg: t.surface0, use: 'body text on app well', min: 4.5, kind: 'text' },
    { id: 'text2/surface2', fg: t.text2, bg: t.surface2, use: 'secondary text on raised control', min: 4.5, kind: 'text' },
    { id: 'text3/surface2', fg: t.text3, bg: t.surface2, use: 'meta text on raised control', min: 4.5, kind: 'text' },
    { id: 'accent/surface1', fg: t.accent, bg: t.surface1, use: 'accent link/label text', min: 4.5, kind: 'text' },
    { id: 'accentText/accentStrong', fg: t.accentText, bg: t.accentStrong, use: 'primary button label', min: 4.5, kind: 'text' },
    { id: 'success/surface1', fg: t.success, bg: t.surface1, use: 'success state text', min: 4.5, kind: 'text' },
    { id: 'warning/surface1', fg: t.warning, bg: t.surface1, use: 'warning state text', min: 4.5, kind: 'text' },
    { id: 'danger/surface1', fg: t.danger, bg: t.surface1, use: 'error state text', min: 4.5, kind: 'text' },
    { id: 'danger/surface2', fg: t.danger, bg: t.surface2, use: 'error text on raised control', min: 4.5, kind: 'text' },
    { id: 'video.label/fill', fg: t.track.video.label, bg: t.track.video.fill, use: 'timeline clip label', min: 4.5, kind: 'text' },
    { id: 'audio.label/fill', fg: t.track.audio.label, bg: t.track.audio.fill, use: 'timeline clip label', min: 4.5, kind: 'text' },
    { id: 'subtitle.label/fill', fg: t.track.subtitle.label, bg: t.track.subtitle.fill, use: 'timeline clip label', min: 4.5, kind: 'text' },
    { id: 'mg.label/fill', fg: t.track.mg.label, bg: t.track.mg.fill, use: 'timeline clip label', min: 4.5, kind: 'text' },
    { id: 'sfx.label/fill', fg: t.track.sfx.label, bg: t.track.sfx.fill, use: 'timeline clip label', min: 4.5, kind: 'text' },
    { id: 'overlay.label/fill', fg: t.track.overlay.label, bg: t.track.overlay.fill, use: 'timeline clip label', min: 4.5, kind: 'text' },
    { id: 'video.edge/surface1', fg: t.track.video.edge, bg: t.surface1, use: 'track hue / marker pip', min: 3, kind: 'graphic' },
    { id: 'lineStrong/surface1', fg: t.lineStrong, bg: t.surface1, use: 'control hairline border', min: 3, kind: 'graphic' },
  ];
}

export interface TokenContrastRow extends TokenContrastPair {
  theme: ThemeName;
  ratio: number;
  pass: boolean;
}

/** Every declared pair for every theme with its measured ratio. */
export function auditTokenContrast(): TokenContrastRow[] {
  return (Object.keys(THEMES) as ThemeName[]).flatMap((theme) =>
    tokenContrastPairs(theme).map((pair) => {
      const ratio = contrastRatio(pair.fg, pair.bg);
      return { theme, ...pair, ratio, pass: ratio >= pair.min };
    }),
  );
}
