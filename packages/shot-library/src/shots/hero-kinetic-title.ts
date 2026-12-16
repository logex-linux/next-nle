/**
 * hero-kinetic-title — high-tension kinetic headline (hook).
 * The incoming focus marker lands as an accent rule; headline units rise from
 * per-line masks on springs onto it; subtitle and eyebrow follow; a slow
 * push-in settles before the hold so the freeze frame is crisp.
 */
import {
  clamp,
  Easing,
  fitText,
  getPalette,
  HANDOFF_SCHEMA,
  insetRect,
  interpolateTracking,
  rectNode,
  continuousStage,
  stageBackdrop,
  stageHandoffOut,
  PALETTE_SCHEMA,
  type Rect,
  type ShotContext,
  type ShotModule,
  type TrackingSample,
} from '@next-nle/motion-engine';
import { cameraRect, charPositions, eyebrow, kineticText, revealLines, shadowDef, typeRamp } from '../design/kit';
import { ALL_ORIENTATIONS, DEFAULT_HANDOFF, DEPTH_LAYER_SCHEMA, PER_CANVAS_LAYOUT_SCHEMA, STANDARD_QUALITY, TRACKING_SCHEMA, type LibraryShot, type PerCanvasLayout } from '../types';

export interface HeroTracking {
  clipStartMicros: string;
  samples: TrackingSample[];
  fallback?: 'static' | 'hold';
}

export interface HeroKineticTitleProps {
  eyebrow: string;
  title: string;
  accentText: string;
  subtitle: string;
  align: 'start' | 'center';
  palette: string;
  intensity: number;
  accentColor?: string;
  depthLayer?: 'above_subject' | 'behind_subject';
  tracking?: HeroTracking;
  /** Per-canvas layout (M4 Sprint 2B); its tracking wins over `tracking` for the active canvas. */
  canvasLayout?: PerCanvasLayout;
}

function resolveTracking(
  tracking: HeroTracking | undefined,
  micros: string,
  fallbackRect: Rect,
): { bbox: Rect; source: 'tracking' | 'static' } {
  if (!tracking) return { bbox: fallbackRect, source: 'static' };
  try {
    const result = interpolateTracking(tracking.samples, micros);
    const fallback = tracking.fallback ?? 'static';
    if (result) {
      if (!result.lowConfidence || fallback === 'hold') return { bbox: result.bbox, source: 'tracking' };
      return { bbox: fallbackRect, source: 'static' };
    }
    if (fallback === 'hold') {
      const local = BigInt(micros);
      let nearest: TrackingSample | null = null;
      let nearestTime: bigint | null = null;
      for (const sample of tracking.samples) {
        const time = BigInt(sample.micros);
        if (time <= local && (nearestTime === null || time > nearestTime)) {
          nearest = sample;
          nearestTime = time;
        }
      }
      if (nearest) return { bbox: nearest.bbox, source: 'tracking' };
    }
    return { bbox: fallbackRect, source: 'static' };
  } catch {
    return { bbox: fallbackRect, source: 'static' };
  }
}

function localMicros(ctx: ShotContext<unknown>): string {
  return ((BigInt(ctx.frame) * 1_000_000n * BigInt(ctx.fpsRational.denominator)) / BigInt(ctx.fpsRational.numerator)).toString();
}

interface Layout {
  zoomEnd: number;
  originX: number;
  originY: number;
  bar: Rect;
  barRadius: number;
}

function findAccentRange(title: ReturnType<typeof fitText>, accent: string): { line: number; start: number; end: number } {
  const size = title.style.size;
  if (accent) {
    for (let li = 0; li < title.lines.length; li += 1) {
      const text = title.lines[li]!.text;
      const at = text.indexOf(accent);
      if (at >= 0) {
        const chars = charPositions(title, li);
        const startIndex = [...text.slice(0, at)].length;
        const len = [...accent].length;
        const first = chars[startIndex]!;
        const last = chars[Math.min(chars.length - 1, startIndex + len - 1)]!;
        return { line: li, start: first.x, end: last.x + last.advance - Math.max(0, title.lines[li]!.runs[0]?.letterSpacing ?? 0) };
      }
    }
  }
  const lastLine = title.lines.length - 1;
  return { line: lastLine, start: 0, end: Math.max(size * 1.2, title.lines[lastLine]!.width * 0.34) };
}

function render(ctx: ShotContext<HeroKineticTitleProps>) {
  const p = ctx.props;
  const u = ctx.u;
  const palette = getPalette(p.palette);
  const accent = p.accentColor ?? palette.accent;
  const backdrop = stageBackdrop(palette);
  const R = typeRamp(ctx);
  const zoomEnd = 1 + 0.03 * p.intensity;
  const content = insetRect(ctx.safe, ctx.safe.width * 0.025, ctx.safe.height * 0.025);
  const titleMaxW = ctx.isLandscape ? content.width * 0.82 : content.width;
  const maxLines = ctx.isLandscape ? 2 : ctx.isPortrait ? 4 : 3;
  const title = fitText(p.title, { face: 'display', weight: 800, size: R.hero }, { maxWidth: titleMaxW, maxLines, minSize: R.hero * 0.42, balance: true, keep: p.accentText ? [p.accentText] : [] });
  const subtitle = p.subtitle
    ? fitText(p.subtitle, { face: 'text', weight: 500, size: R.body * 1.12 }, { maxWidth: ctx.isLandscape ? content.width * 0.62 : content.width, maxLines: 2, minSize: R.body * 0.8, balance: true })
    : null;
  const eyebrowGap = 34 * u;
  const eyebrowH = p.eyebrow ? R.label * 1.55 + eyebrowGap : 0;
  const subGap = 44 * u;
  const totalH = eyebrowH + title.height + (subtitle ? subGap + subtitle.height : 0);
  const anchor = ctx.isPortrait ? 0.4 : 0.5;
  const top = Math.max(content.y, content.y + (content.height - totalH) * anchor);
  const behind = p.depthLayer === 'behind_subject';
  const center = p.align === 'center' || behind;
  const boxX = center ? content.x + (content.width - titleMaxW) / 2 : content.x;
  const titleY = top + eyebrowH;

  const range = findAccentRange(title, p.accentText);
  let trackingDx = 0;
  let hasTracking = false;
  // Per-canvas tracking first: 16:9 and 9:16 carry their own samples, never one shared offset.
  const layoutTracking = p.canvasLayout?.[ctx.orientation]?.tracking ?? p.tracking;
  if (layoutTracking) {
    const resolved = resolveTracking(layoutTracking, localMicros(ctx), { x: 0.5, y: 0.5, width: 0.01, height: 0.01 });
    if (resolved.source !== 'static') {
      const centerX = resolved.bbox.x + resolved.bbox.width / 2;
      trackingDx = clamp((centerX - 0.5) * ctx.width, -ctx.width * 0.04, ctx.width * 0.04);
      hasTracking = true;
    }
  }
  const titleLineX = (line: number) => {
    const w = title.lines[line]!.width;
    return center ? boxX + (titleMaxW - w) / 2 : boxX;
  };
  const baseline = titleY + range.line * title.lineHeightPx + title.lineHeightPx / 2 + 0.37 * title.style.size;
  const barH = Math.max(6 * u, title.style.size * 0.075);
  const barBaseX = titleLineX(range.line) + range.start;
  const barWidth = range.end - range.start;
  const barX = hasTracking ? clamp(barBaseX + trackingDx, ctx.safe.x, Math.max(ctx.safe.x, ctx.safe.x + ctx.safe.width - barWidth)) : barBaseX;
  const bar = { x: barX, y: baseline + title.style.size * 0.17, width: barWidth, height: barH };
  const layout: Layout = { zoomEnd, originX: boxX + titleMaxW / 2, originY: titleY + title.height / 2, bar, barRadius: barH / 2 };

  const zoom = 1 + (zoomEnd - 1) * Easing.camera(ctx.beat(0, 1));
  const start = ctx.at(0.06);
  const units = title.lines.reduce((n, l) => n + l.text.replace(/\s+/g, ' ').split('').length, 0);
  const stagger = Math.max(1, Math.min(4, Math.round((ctx.at(0.36) - start) / Math.max(1, Math.min(units, 18) - 1))));
  const kinetic = kineticText({
    block: title,
    x: boxX,
    y: titleY,
    width: titleMaxW,
    align: center ? 'center' : 'start',
    fill: palette.ink,
    backdrop,
    id: 'title',
    frame: ctx.frame,
    fps: ctx.fps,
    start,
    stagger,
    config: { mass: 1, stiffness: 210, damping: 13 + (1 - p.intensity) * 14 },
    settleFrame: ctx.settleFrame,
    unitFill: (unit) => {
      if (unit.line !== range.line || !p.accentText) return palette.ink;
      const mid = unit.x + Math.min(unit.width, title.style.size) / 2;
      return mid >= range.start && mid <= range.end ? accent : palette.ink;
    },
  });

  const platePad = 18 * u;
  const plate = behind
    ? {
        x: Math.max(ctx.safe.x, boxX - platePad),
        y: Math.max(ctx.safe.y, top - platePad),
        width: Math.max(0, Math.min(ctx.safe.x + ctx.safe.width, boxX + titleMaxW + platePad) - Math.max(ctx.safe.x, boxX - platePad)),
        height: Math.max(0, Math.min(ctx.safe.y + ctx.safe.height, top + totalH + platePad) - Math.max(ctx.safe.y, top - platePad)),
      }
    : null;
  const content_nodes = [
    ...(plate
      ? [rectNode(plate, { rx: 24 * u, fill: palette.surface, stroke: palette.accent, strokeWidth: 2 * u, opacity: 0.92, filter: 'kit-shadow' })]
      : []),
    ...kinetic.nodes,
  ];
  if (p.eyebrow) {
    const probe = eyebrow(ctx, { text: p.eyebrow, x: 0, y: 0, maxWidth: titleMaxW, size: R.label, color: palette.inkMuted, tick: accent, backdrop, id: 'eyebrow' });
    const exBase = center ? boxX + (titleMaxW - probe.box.width) / 2 : boxX;
    const ex = hasTracking ? clamp(exBase + trackingDx, ctx.safe.x, Math.max(ctx.safe.x, ctx.safe.x + ctx.safe.width - probe.box.width)) : exBase;
    content_nodes.push(
      ...eyebrow(ctx, { text: p.eyebrow, x: ex, y: top, maxWidth: titleMaxW, size: R.label, color: palette.inkMuted, tick: accent, backdrop, id: 'eyebrow', progress: ctx.beat(0, 0.3) }).nodes,
    );
  }
  if (subtitle) {
    content_nodes.push(
      ...revealLines({
        block: subtitle,
        x: boxX,
        y: titleY + title.height + subGap,
        width: titleMaxW,
        align: center ? 'center' : 'start',
        fill: palette.inkMuted,
        backdrop,
        id: 'subtitle',
        progress: (i) => ctx.beat(0.5 + i * 0.06, 0.76 + i * 0.06),
      }).nodes,
    );
  }

  const heroRect = cameraRect(bar, zoom, layout.originX, layout.originY);
  const stage = continuousStage(ctx, {
    palette,
    background: 'field',
    camera: { zoom, originX: layout.originX, originY: layout.originY },
    hero: { rect: heroRect, radius: layout.barRadius * zoom, fill: accent },
    carryTarget: bar,
    drift: { x: -28, y: -6 },
    content: content_nodes,
    defs: [shadowDef(ctx)],
  });
  const finalRect = cameraRect(bar, zoomEnd, layout.originX, layout.originY);
  return {
    scene: stage.scene,
    heroRect: stage.heroRect,
    handoffOut: stageHandoffOut(ctx, {
      finalRect,
      finalRadius: layout.barRadius * zoomEnd,
      momentum: 0.35 + 0.5 * p.intensity,
      heading: 0,
      zoom: zoomEnd,
      accent,
      palette,
      label: p.accentText || undefined,
      drift: { x: -28, y: -6 },
    }),
  };
}

export const heroKineticTitleModule: ShotModule<HeroKineticTitleProps> = {
  shotId: 'hero-kinetic-title',
  render,
  keyMoments: (ctx) => ({ entry: ctx.at(0.16), peak: ctx.at(0.5), freeze: ctx.lastFrame }),
};

export const heroKineticTitle: LibraryShot<HeroKineticTitleProps> = {
  definition: {
    shotId: 'hero-kinetic-title',
    version: '1.0.0',
    title: 'Hero Kinetic Title / 高张力动能主标题',
    category: 'typography',
    narrativeRole: 'hook',
    semanticTags: ['hook', 'kinetic-type', 'headline', 'opening', 'product-launch', 'mask-reveal', 'bilingual', 'push-in'],
    description:
      'Opening hook: the incoming focus marker lands as an accent rule while headline units rise from per-line masks on springs; eyebrow types on, subtitle follows, slow push-in settles before a crisp hold.',
    propsSchema: {
      type: 'object',
      additionalProperties: false,
      required: ['title'],
      properties: {
        eyebrow: { type: 'string', maxLength: 40, default: 'NEXT-NLE · VIBE MOTION', title: 'Eyebrow' },
        title: { type: 'string', minLength: 1, maxLength: 60, title: 'Headline', 'x-control': 'textarea' },
        accentText: { type: 'string', maxLength: 24, default: '', title: 'Accent words', description: 'Substring of the headline to underline and tint' },
        subtitle: { type: 'string', maxLength: 90, default: '', title: 'Subtitle', 'x-control': 'textarea' },
        align: { type: 'string', enum: ['start', 'center'], default: 'start', title: 'Alignment' },
        palette: { ...PALETTE_SCHEMA, default: 'ink' },
        intensity: { type: 'number', minimum: 0, maximum: 1, default: 0.7, title: 'Kinetic intensity' },
        accentColor: { type: 'string', pattern: '^#[a-fA-F0-9]{6}$', title: 'Accent override' },
        depthLayer: DEPTH_LAYER_SCHEMA,
        tracking: TRACKING_SCHEMA,
        canvasLayout: PER_CANVAS_LAYOUT_SCHEMA,
      },
    },
    handoffSchema: HANDOFF_SCHEMA as LibraryShot['definition']['handoffSchema'],
    supportedOrientations: ALL_ORIENTATIONS,
    defaultProps: {
      eyebrow: 'NEXT-NLE · VIBE MOTION',
      title: '从素材到成片，一条命令。',
      accentText: '一条命令',
      subtitle: 'AI 原生剪辑与确定性动效引擎，同一帧永远同一画面。',
      align: 'start',
      palette: 'ink',
      intensity: 0.7,
    },
    defaultHandoff: { ...DEFAULT_HANDOFF },
    continuity: {
      resetPolicy: 'continuous',
      acceptsHandoff: true,
      producesHandoff: true,
      notes: 'Incoming focus marker morphs into the accent rule under the accent words; hands off that rule with heading 0 and the carried push-in zoom.',
    },
    renderHints: {
      defaultDurationMicros: '3600000',
      renderer: 'react-svg',
      motionStyle: 'kinetic',
      camera: 'push-in',
      palette: ['#111522', '#F3F5FA', '#5B8CFF'],
    },
    qualityRequirements: { ...STANDARD_QUALITY },
  },
  module: heroKineticTitleModule,
  samples: {
    zh: {},
    en: {
      eyebrow: 'NEXT-NLE · VIBE MOTION',
      title: 'From footage to final cut in one command.',
      accentText: 'one command',
      subtitle: 'An AI-native editor with a deterministic motion engine.',
    },
    stress: {
      eyebrow: 'CHAPTER 01 · 开场 HOOK · EXTENDED LABEL',
      title: '把三十分钟的访谈素材剪成九十秒的发布短片只需要一条命令',
      accentText: '一条命令',
      subtitle: 'Long-form copy stress case: 中英混排的副标题需要在所有画幅中完整显示且不溢出安全区。',
    },
  },
};
