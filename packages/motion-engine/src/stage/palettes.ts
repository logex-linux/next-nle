/**
 * Motion palettes — the default MG visual tokens. Each palette is a coordinated
 * set (surfaces, ink levels, accents, semantic colors) whose text pairs are
 * verified against WCAG ratios in tests. Deliberately avoids the
 * "dark background + yellow text" cliché: accents are cobalt, mint, vermilion, coral.
 */

export interface MotionPalette {
  id: PaletteId;
  name: string;
  mode: 'dark' | 'light';
  /** Stage background, center and edge of the radial field. */
  bg0: string;
  bg1: string;
  /** Background micro-pattern color (used at low opacity). */
  grid: string;
  surface: string;
  surfaceRaised: string;
  stroke: string;
  ink: string;
  inkMuted: string;
  inkSubtle: string;
  accent: string;
  /** Text color on top of `accent`. */
  accentInk: string;
  accent2: string;
  positive: string;
  negative: string;
}

export type PaletteId = 'ink' | 'paper' | 'aurora' | 'ember';
export const PALETTE_IDS: readonly PaletteId[] = ['ink', 'paper', 'aurora', 'ember'];

export const PALETTES: Record<PaletteId, MotionPalette> = {
  ink: {
    id: 'ink',
    name: 'Ink / Cobalt',
    mode: 'dark',
    bg0: '#111522',
    bg1: '#080A10',
    grid: '#8EA2D6',
    surface: '#161C2B',
    surfaceRaised: '#1D2537',
    stroke: '#2C3650',
    ink: '#F3F5FA',
    inkMuted: '#AAB3C7',
    inkSubtle: '#8790A6',
    accent: '#5B8CFF',
    accentInk: '#06102B',
    accent2: '#9A8CFF',
    positive: '#43D69B',
    negative: '#FF7272',
  },
  paper: {
    id: 'paper',
    name: 'Paper / Vermilion',
    mode: 'light',
    bg0: '#F6F3EC',
    bg1: '#E8E2D5',
    grid: '#8C826F',
    surface: '#FFFDF8',
    surfaceRaised: '#FFFFFF',
    stroke: '#D8D0BF',
    ink: '#14161B',
    inkMuted: '#4A4F5C',
    inkSubtle: '#535864',
    accent: '#C93D22',
    accentInk: '#FFFFFF',
    accent2: '#2450D6',
    positive: '#17794F',
    negative: '#B8321F',
  },
  aurora: {
    id: 'aurora',
    name: 'Aurora / Mint',
    mode: 'dark',
    bg0: '#0C1D23',
    bg1: '#050D10',
    grid: '#7FD1C0',
    surface: '#0F242B',
    surfaceRaised: '#143039',
    stroke: '#21454F',
    ink: '#ECF8F5',
    inkMuted: '#A3C7BF',
    inkSubtle: '#88ADA6',
    accent: '#3DDBB4',
    accentInk: '#03211A',
    accent2: '#8C9BFF',
    positive: '#3DDBB4',
    negative: '#FF808A',
  },
  ember: {
    id: 'ember',
    name: 'Graphite / Coral',
    mode: 'dark',
    bg0: '#1A1A1F',
    bg1: '#0E0E10',
    grid: '#C9B8A8',
    surface: '#1D1D22',
    surfaceRaised: '#26262D',
    stroke: '#3A3A44',
    ink: '#F7F5F2',
    inkMuted: '#B8B3AC',
    inkSubtle: '#A09C96',
    accent: '#FF6A3D',
    accentInk: '#1C0A03',
    accent2: '#7FB2FF',
    positive: '#4FD69C',
    negative: '#FF6464',
  },
};

export function getPalette(id: unknown): MotionPalette {
  return typeof id === 'string' && id in PALETTES ? PALETTES[id as PaletteId] : PALETTES.ink;
}

export const PALETTE_SCHEMA: { type: 'string'; enum: string[]; title: string; description: string } = {
  type: 'string',
  enum: [...PALETTE_IDS],
  title: 'Palette',
  description: 'Coordinated MG color theme',
};
