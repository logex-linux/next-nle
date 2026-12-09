/**
 * hero-closing-frame — final hero freeze (result / closing).
 * The carried focus marker becomes the logo mark; concentric arcs converge,
 * the wordmark and headline rise, tagline types on, the CTA lands, and a gentle
 * pull-out settles so the final freeze is complete, centered and readable.
 */
import {
  circleNode,
  circlePath,
  clamp,
  continuousStage,
  Easing,
  fitText,
  getPalette,
  group,
  HANDOFF_SCHEMA,
  lerp,
  pathNode,
  PALETTE_SCHEMA,
  stageBackdrop,
  stageHandoffOut,
  type Rect,
  type SceneNode,
  type ShotContext,
  type ShotModule,
} from '@next-nle/motion-engine';
import { cameraRect, chip, eyebrow, kineticText, revealLines, shadowDef, typeRamp } from '../design/kit';
import { ALL_ORIENTATIONS, DEFAULT_HANDOFF, STANDARD_QUALITY, type LibraryShot } from '../types';

export interface HeroClosingFrameProps {
  wordmark: string;
  headline: string;
  tagline: string;
  cta: string;
  palette: string;
}

function render(ctx: ShotContext<HeroClosingFrameProps>) {
  const p = ctx.props;
  const u = ctx.u;
  const R = typeRamp(ctx);
  const palette = getPalette(p.palette);
  const backdrop = stageBackdrop(palette);
  const s = ctx.safe;
  const content = { x: s.x + s.width * 0.03, y: s.y + s.height * 0.03, width: s.width * 0.94, height: s.height * 0.94 };
  const cx = content.x + content.width / 2;

  const markSize = (ctx.isPortrait ? 132 : 118) * u;
  const wordmark = fitText(p.wordmark, { face: 'display', weight: 800, size: R.title * 1.05, tracking: -0.03 }, { maxWidth: content.width * 0.8, maxLines: 1, minSize: R.title * 0.5 });
  const headline = fitText(p.headline, { face: 'display', weight: 700, size: R.hero * 0.62 }, { maxWidth: content.width * (ctx.isLandscape ? 0.72 : 1), maxLines: ctx.isLandscape ? 2 : 3, minSize: R.hero * 0.3, balance: true });
  const taglineH = p.tagline ? R.label * 1.55 : 0;
  const ctaH = p.cta ? R.label * 2.1 : 0;
  const gapMark = 30 * u;
  const gapWord = 26 * u;
  const gapHead = 30 * u;
  const gapCta = 44 * u;
  const total = markSize + gapMark + wordmark.height + gapWord + headline.height + (p.tagline ? gapHead + taglineH : 0) + (p.cta ? gapCta + ctaH : 0);
  let y = content.y + (content.height - total) / 2;
  const mark: Rect = { x: cx - markSize / 2, y, width: markSize, height: markSize };
  y += markSize + gapMark;
  const wordY = y;
  y += wordmark.height + gapWord;
  const headY = y;
  y += headline.height;
  const tagY = y + gapHead;
  if (p.tagline) y = tagY + taglineH;
  const ctaY = y + gapCta;

  const zoomStart = 1.06;
  const zoom = lerp(zoomStart, 1, Easing.camera(ctx.beat(0, 1)));
  const originX = cx;
  const originY = mark.y + markSize / 2;
  const nodes: SceneNode[] = [];

  // Converging arcs (decor) around the mark.
  const arcs = Easing.inOutCubic(ctx.beat(0.05, 0.55));
  [1.55, 2.3, 3.2].forEach((k, i) => {
    const r = (markSize / 2) * k;
    nodes.push(pathNode(circlePath(originX, originY, r), { stroke: palette.stroke, strokeWidth: 1.5 * u, trim: { start: 0.08 * i, end: 0.08 * i + 0.62 * clamp(arcs * 1.3 - i * 0.15) }, opacity: 0.85 - i * 0.2, cap: 'round' }));
  });
  // Mark glyph (drawn on top of the hero rounded square).
  const glyph = Easing.inOutCubic(ctx.beat(0.18, 0.42));
  const g = markSize;
  const gx = mark.x;
  const gy = mark.y;
  nodes.push(
    pathNode(`M${gx + g * 0.3} ${gy + g * 0.7}V${gy + g * 0.3}L${gx + g * 0.7} ${gy + g * 0.7}V${gy + g * 0.3}`, { stroke: palette.accentInk, strokeWidth: g * 0.085, cap: 'round', join: 'round', trim: { start: 0, end: glyph } }),
    circleNode(gx + g * 0.7, gy + g * 0.3, g * 0.06 * Easing.outBack(ctx.beat(0.38, 0.5)), { fill: palette.accentInk }),
  );
  nodes.push(...kineticText({ block: wordmark, x: content.x, y: wordY, width: content.width, align: 'center', fill: palette.ink, backdrop, id: 'wordmark', frame: ctx.frame, fps: ctx.fps, start: ctx.at(0.22), stagger: 2, config: { mass: 1, stiffness: 220, damping: 20 }, settleFrame: ctx.settleFrame }).nodes);
  nodes.push(...revealLines({ block: headline, x: content.x, y: headY, width: content.width, align: 'center', fill: palette.ink, backdrop, id: 'headline', progress: (i) => ctx.beat(0.36 + i * 0.06, 0.6 + i * 0.06) }).nodes);
  if (p.tagline) {
    const probe = eyebrow(ctx, { text: p.tagline, x: 0, y: 0, maxWidth: content.width, size: R.label, color: palette.inkMuted, tick: palette.accent, backdrop, id: 'tagline' });
    nodes.push(...eyebrow(ctx, { text: p.tagline, x: cx - probe.box.width / 2, y: tagY, maxWidth: content.width, size: R.label, color: palette.inkMuted, tick: palette.accent, backdrop, id: 'tagline', progress: ctx.beat(0.5, 0.74) }).nodes);
  }
  if (p.cta) {
    const ctaIn = Easing.emphasized(ctx.beat(0.62, 0.8));
    nodes.push(...chip({ text: p.cta, x: cx, y: ctaY, size: R.label * 1.05, fill: palette.surfaceRaised, ink: palette.ink, stroke: palette.stroke, face: 'mono', weight: 600, id: 'cta', align: 'center', opacity: ctaIn, scale: lerp(0.94, 1, ctaIn) }).nodes);
  }

  const heroRect = cameraRect(mark, zoom, originX, originY);
  const finalRect = cameraRect(mark, 1, originX, originY);
  const glow = { x: originX / ctx.width, y: originY / ctx.height, strength: 1.2 };
  const stage = continuousStage(ctx, {
    palette,
    background: 'field',
    camera: { zoom, originX, originY },
    hero: { rect: heroRect, radius: (markSize * 0.28) * zoom, fill: palette.accent },
    drift: { x: 0, y: -20 },
    content: nodes,
    defs: [shadowDef(ctx)],
    glow,
  });
  return {
    scene: stage.scene,
    heroRect: stage.heroRect,
    handoffOut: stageHandoffOut(ctx, { finalRect, finalRadius: markSize * 0.28, momentum: 0.15, heading: -90, zoom: 1, palette, label: p.wordmark, drift: { x: 0, y: -20 }, glow }),
  };
}

export const heroClosingFrameModule: ShotModule<HeroClosingFrameProps> = {
  shotId: 'hero-closing-frame',
  render,
  keyMoments: (ctx) => ({ entry: ctx.at(0.2), peak: ctx.at(0.5), freeze: ctx.lastFrame }),
};

export const heroClosingFrame: LibraryShot<HeroClosingFrameProps> = {
  definition: {
    shotId: 'hero-closing-frame',
    version: '1.0.0',
    title: 'Hero Closing Frame / 结尾英雄定格',
    category: 'typography',
    narrativeRole: 'result',
    semanticTags: ['closing', 'end-card', 'logo-lockup', 'cta', 'final-freeze', 'brand', 'pull-out', 'result'],
    description:
      'End card: the carried focus marker becomes the logo mark, arcs converge, wordmark and headline rise, tagline types on, CTA lands; a gentle pull-out settles early so the final freeze frame is complete and centered.',
    propsSchema: {
      type: 'object',
      additionalProperties: false,
      required: ['wordmark', 'headline'],
      properties: {
        wordmark: { type: 'string', minLength: 1, maxLength: 24, title: 'Wordmark' },
        headline: { type: 'string', minLength: 1, maxLength: 48, title: 'Headline', 'x-control': 'textarea' },
        tagline: { type: 'string', maxLength: 48, default: '', title: 'Tagline' },
        cta: { type: 'string', maxLength: 36, default: '', title: 'Call to action' },
        palette: { ...PALETTE_SCHEMA, default: 'ink' },
      },
    },
    handoffSchema: HANDOFF_SCHEMA as LibraryShot['definition']['handoffSchema'],
    supportedOrientations: ALL_ORIENTATIONS,
    defaultProps: { wordmark: 'next-nle', headline: '下一代剪辑，从这里开始。', tagline: 'AI-NATIVE NLE × DETERMINISTIC MOTION', cta: 'github.com/next-nle', palette: 'ink' },
    defaultHandoff: { ...DEFAULT_HANDOFF },
    continuity: {
      resetPolicy: 'continuous',
      acceptsHandoff: true,
      producesHandoff: true,
      notes: 'Incoming focus marker grows into the logo mark; hands off the mark (rarely followed).',
    },
    renderHints: { defaultDurationMicros: '4000000', renderer: 'react-svg', motionStyle: 'cinematic', camera: 'pull-out', palette: ['#111522', '#F3F5FA', '#5B8CFF'] },
    qualityRequirements: { ...STANDARD_QUALITY },
  },
  module: heroClosingFrameModule,
  samples: {
    zh: {},
    en: { headline: 'The next generation of editing starts here.', tagline: 'AI-NATIVE NLE × DETERMINISTIC MOTION' },
    stress: { wordmark: 'next-nle studio', headline: '让每一个剪辑决定都可以被复现、审计与协作的下一代创作软件', tagline: '跨平台 · 确定性 · CROSS-PLATFORM BY DEFAULT', cta: 'github.com/next-nle/next-nle' },
  },
};
