/**
 * chapter-transition-band — 章节转场带 (handoff).
 * A full-width band sweeps across the continuous stage carrying the chapter
 * number, title and a tick rail; the carried focus becomes the band's leading
 * edge, so the next shot receives a moving edge instead of a settled dot.
 */
import {
  clamp,
  continuousStage,
  Easing,
  fitText,
  getPalette,
  group,
  HANDOFF_SCHEMA,
  lerp,
  PALETTE_SCHEMA,
  rectNode,
  stageBackdrop,
  stageHandoffOut,
  type Rect,
  type SceneNode,
  type ShotContext,
  type ShotModule,
} from '@next-nle/motion-engine';
import { chip, eyebrow, kineticText, revealLines, shadowDef, typeRamp } from '../design/kit';
import { ALL_ORIENTATIONS, DEFAULT_HANDOFF, STANDARD_QUALITY, type LibraryShot } from '../types';

export interface ChapterTransitionBandProps {
  chapter: string;
  title: string;
  subtitle: string;
  sections: number;
  activeSection: number;
  direction: 'left' | 'right';
  palette: string;
}

function render(ctx: ShotContext<ChapterTransitionBandProps>) {
  const p = ctx.props;
  const u = ctx.u;
  const R = typeRamp(ctx);
  const palette = getPalette(p.palette);
  const backdrop = stageBackdrop(palette);
  const s = ctx.safe;
  const nodes: SceneNode[] = [];
  const dir = p.direction === 'left' ? -1 : 1;

  // The band grows from its leading edge across the safe area. inOutQuad keeps the
  // peak edge speed at ~2× the average, so a full-width sweep stays under 10% of the
  // short side per frame (inOutCubic's 3× peak tripped the layout-jump gate).
  const sweep = Easing.inOutQuad(ctx.beat(0.03, 0.58));
  const bandH = Math.min(s.height * (ctx.isPortrait ? 0.34 : 0.42), (ctx.isPortrait ? 420 : 300) * u);
  const bandY = s.y + (s.height - bandH) / 2;
  const bandW = Math.max(2 * u, s.width * sweep);
  const band: Rect = { x: dir > 0 ? s.x : s.x + s.width - bandW, y: bandY, width: bandW, height: bandH };
  const finalBand: Rect = { x: s.x, y: bandY, width: s.width, height: bandH };
  nodes.push(...cardNodes(band, palette, u));

  const padX = (ctx.isPortrait ? 26 : 42) * u;
  // Text and rail stay inside the safe area for the whole sweep (the band grows behind them).
  const innerX = s.x + padX;
  const innerW = s.width - padX * 2;

  // Chapter index (large, semi-transparent) plus the mono label.
  const chapterStyle = { face: 'display' as const, weight: 800 as const, size: R.metric * (ctx.isPortrait ? 0.62 : 0.5) };
  const chapterBlock = fitText(p.chapter, chapterStyle, { maxWidth: innerW * 0.32, maxLines: 1, minSize: R.metric * 0.2 });
  const chapterX = innerX;
  const textX = ctx.isPortrait ? innerX : innerX + Math.min(innerW * 0.34, chapterBlock.width + 34 * u);
  const textW = innerX + innerW - textX;

  const chapterIn = Easing.outCubic(ctx.beat(0.22, 0.42));
  nodes.push(
    group(
      [
        ...textRuns(chapterBlock, chapterX, band.y + band.height * 0.5 - chapterBlock.lineHeightPx * 0.52, palette.accent, band, 'chapter'),
      ],
      { opacity: chapterIn },
    ),
  );
  nodes.push(...eyebrow(ctx, { text: p.chapter.startsWith('0') || /\d/.test(p.chapter) ? `CHAPTER ${p.chapter}` : p.chapter, x: textX, y: band.y + band.height * 0.16, maxWidth: textW, size: R.label, color: palette.inkMuted, tick: palette.accent, backdrop, id: 'kicker', progress: ctx.beat(0.26, 0.44) }).nodes);

  const title = fitText(p.title, { face: 'display', weight: 700, size: R.heading * 1.5 }, { maxWidth: textW, maxLines: ctx.isPortrait ? 2 : 1, minSize: R.heading * 0.66, balance: true });
  const titleY = band.y + band.height * 0.38;
  nodes.push(...revealLines({ block: title, x: textX, y: titleY, width: textW, fill: palette.ink, backdrop, id: 'title', progress: (i) => ctx.beat(0.3 + i * 0.06, 0.5 + i * 0.06) }).nodes);

  if (p.subtitle) {
    const sub = fitText(p.subtitle, { face: 'text', weight: 400, size: R.body * 0.86 }, { maxWidth: textW, maxLines: 1, minSize: R.body * 0.62 });
    nodes.push(...revealLines({ block: sub, x: textX, y: titleY + title.height + 12 * u, width: textW, fill: palette.inkMuted, backdrop, id: 'sub', progress: () => ctx.beat(0.44, 0.62) }).nodes);
  }

  // Section rail: one tick per section, the active one filled as the band settles.
  const total = Math.max(1, Math.min(12, Math.round(p.sections)));
  const active = Math.max(0, Math.min(total - 1, Math.round(p.activeSection)));
  const railY = band.y + band.height - 18 * u;
  const railGap = 8 * u;
  const railW = (innerW - railGap * (total - 1)) / total;
  for (let i = 0; i < total; i += 1) {
    const grow = Easing.inOutCubic(clamp(ctx.beat(0.36 + i * 0.02, 0.5 + i * 0.02)));
    const x = innerX + i * (railW + railGap);
    nodes.push(rectNode({ x, y: railY, width: railW * grow, height: 3 * u }, { rx: 1.5 * u, fill: i <= active ? palette.accent : palette.stroke, opacity: i <= active ? 1 : 0.8 }));
  }

  // Outgoing counter: the next chapter's label waits at the tail edge, so the cut reads as continuation.
  const chipIn = Easing.outCubic(ctx.beat(0.6, 0.78));
  if (chipIn > 0) {
    const label = `${String(Math.min(99, Number(p.chapter.replace(/\D/g, '') || 1) + 1)).padStart(2, '0')} · ${ctx.isPortrait ? 'NEXT' : '下一章'}`;
    const c = chip({ text: label, x: innerX + innerW, y: band.y + band.height + 20 * u, size: R.label * 0.95, fill: palette.surfaceRaised, ink: palette.ink, stroke: palette.stroke, face: 'mono', weight: 600, id: 'next', align: 'end', opacity: chipIn });
    nodes.push(...c.nodes);
  }

  const edgeW = 6 * u;
  const edgeX = dir > 0 ? band.x + band.width : band.x;
  const heroRect: Rect = { x: edgeX - edgeW / 2, y: band.y, width: edgeW, height: band.height };
  const finalRect: Rect = { x: (dir > 0 ? finalBand.x + finalBand.width : finalBand.x) - edgeW / 2, y: finalBand.y, width: edgeW, height: finalBand.height };
  const stage = continuousStage(ctx, {
    palette,
    background: 'field',
    hero: { rect: heroRect, radius: edgeW / 2, fill: palette.accent },
    carryTarget: finalRect,
    drift: { x: dir * 26, y: 0 },
    content: nodes,
    defs: [shadowDef(ctx)],
    glow: { x: (finalRect.x + edgeW) / ctx.width, y: 0.5, strength: 0.85 },
  });
  return {
    scene: stage.scene,
    heroRect: stage.heroRect,
    handoffOut: stageHandoffOut(ctx, {
      finalRect,
      finalRadius: edgeW / 2,
      momentum: 0.85,
      heading: dir > 0 ? 0 : 180,
      palette,
      label: p.title,
      drift: { x: dir * 26, y: 0 },
      glow: { x: (finalRect.x + edgeW) / ctx.width, y: 0.5, strength: 0.85 },
    }),
  };
}

function cardNodes(r: Rect, palette: ReturnType<typeof getPalette>, u: number): SceneNode[] {
  return [
    rectNode({ x: r.x + 8 * u, y: r.y + 16 * u, width: r.width, height: r.height }, { rx: 20 * u, fill: '#000000', opacity: 0.28, filter: 'kit-shadow' }),
    rectNode(r, { rx: 20 * u, fill: palette.surface, stroke: palette.accent, strokeWidth: 1.25 * u }),
    rectNode({ x: r.x, y: r.y, width: 3 * u, height: r.height }, { rx: 1.5 * u, fill: palette.accent }),
  ];
}

function textRuns(block: ReturnType<typeof fitText>, x: number, y: number, fill: string, backdrop: Rect, id: string): SceneNode[] {
  return [
    {
      kind: 'text',
      x,
      y: y + block.lineHeightPx * 0.72,
      size: block.style.size,
      fill,
      runs: block.lines[0]?.runs ?? [],
      qc: {
        id,
        role: 'text',
        critical: true,
        box: { x, y, width: block.width, height: block.height },
        text: block.lines[0]?.runs.map((r) => r.text).join('') ?? '',
        fontSize: block.style.size,
        fill,
        backdrop: '#0B0D12',
        overflow: block.overflow,
        missingGlyphs: block.missingGlyphs,
        slack: 0,
      },
    },
  ] as SceneNode[];
}

export const chapterTransitionBandModule: ShotModule<ChapterTransitionBandProps> = {
  shotId: 'chapter-transition-band',
  render,
  keyMoments: (ctx) => ({ entry: ctx.at(0.16), peak: ctx.at(0.4), freeze: ctx.lastFrame }),
};

export const chapterTransitionBand: LibraryShot<ChapterTransitionBandProps> = {
  definition: {
    shotId: 'chapter-transition-band',
    version: '1.0.0',
    title: 'Chapter Transition Band / 章节转场带',
    category: 'transition',
    narrativeRole: 'handoff',
    semanticTags: ['chapter', 'section-break', 'band', 'progress-rail', 'continuity', 'wayfinding'],
    description:
      'A band sweeps across the continuous stage carrying the chapter index, title and a section rail; its leading edge is the handed-off focus, so the next shot continues the motion instead of starting over.',
    propsSchema: {
      type: 'object',
      additionalProperties: false,
      required: ['chapter', 'title'],
      properties: {
        chapter: { type: 'string', minLength: 1, maxLength: 6, title: 'Chapter index' },
        title: { type: 'string', minLength: 1, maxLength: 36, title: 'Title' },
        subtitle: { type: 'string', maxLength: 48, default: '', title: 'Subtitle' },
        sections: { type: 'number', minimum: 1, maximum: 12, default: 4, title: 'Sections' },
        activeSection: { type: 'number', minimum: 0, maximum: 11, default: 0, title: 'Active section' },
        direction: { type: 'string', enum: ['left', 'right'], default: 'right', title: 'Travel direction' },
        palette: { ...PALETTE_SCHEMA, default: 'ink' },
      },
    },
    handoffSchema: HANDOFF_SCHEMA as LibraryShot['definition']['handoffSchema'],
    supportedOrientations: ALL_ORIENTATIONS,
    defaultProps: { chapter: '02', title: '把剪辑决定变成可回放的命令', subtitle: 'COMMANDS · 每一次修改都有来源', sections: 4, activeSection: 1, direction: 'right', palette: 'ink' },
    defaultHandoff: { ...DEFAULT_HANDOFF, focusX: 0.06, momentum: 0.8, heading: 0 },
    continuity: {
      resetPolicy: 'continuous',
      acceptsHandoff: true,
      producesHandoff: true,
      notes: 'High momentum along the travel heading; the band edge is the focus the next shot picks up.',
    },
    renderHints: { defaultDurationMicros: '3000000', renderer: 'react-svg', motionStyle: 'kinetic', camera: 'pan', palette: ['#111522', '#F3F5FA', '#5B8CFF'] },
    qualityRequirements: { ...STANDARD_QUALITY },
  },
  module: chapterTransitionBandModule,
  samples: {
    zh: {},
    en: { title: 'Every cut is a replayable command', subtitle: 'COMMANDS · every change has a source' },
    stress: { chapter: '07', title: '跨平台交付、审计与团队协作的完整工作流', subtitle: 'WORKFLOW · 从素材到母版，每一步都可追溯', sections: 6, activeSection: 4 },
  },
};
