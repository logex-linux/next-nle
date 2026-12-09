/**
 * metric-evolution-card — data growth / comparison with a micro chart (result).
 * A tabular counter runs from `from` to `to` above an accent rule (the hero,
 * carried in from the previous shot); bars grow or a line draws; the delta
 * chip lands last. Numbers use tabular figures so digits never jitter.
 */
import {
  circleNode,
  clamp,
  continuousStage,
  Easing,
  fitText,
  getPalette,
  group,
  HANDOFF_SCHEMA,
  layoutText,
  lerp,
  mixHex,
  pathNode,
  PALETTE_SCHEMA,
  rectNode,
  settledSpring,
  smoothPath,
  stageBackdrop,
  stageHandoffOut,
  textNodes,
  type Rect,
  type SceneNode,
  type ShotContext,
  type ShotModule,
} from '@next-nle/motion-engine';
import { card, chip, chipInk, eyebrow, revealLines, shadowDef, typeRamp } from '../design/kit';
import { ALL_ORIENTATIONS, DEFAULT_HANDOFF, STANDARD_QUALITY, type LibraryShot } from '../types';

export interface MetricEvolutionCardProps {
  label: string;
  caption: string;
  from: number;
  to: number;
  decimals: number;
  prefix: string;
  unit: string;
  deltaLabel: string;
  betterWhen: 'lower' | 'higher';
  series: number[];
  startLabel: string;
  endLabel: string;
  chart: 'bars' | 'line';
  palette: string;
}

export function formatMetric(value: number, decimals: number): string {
  const fixed = value.toFixed(decimals);
  const [int, frac] = fixed.split('.');
  const grouped = int!.replace(/\B(?=(\d{3})+(?!\d))/g, ',');
  return frac ? `${grouped}.${frac}` : grouped;
}

function render(ctx: ShotContext<MetricEvolutionCardProps>) {
  const p = ctx.props;
  const u = ctx.u;
  const palette = getPalette(p.palette);
  const backdrop = stageBackdrop(palette);
  const R = typeRamp(ctx);
  const s = ctx.safe;

  // Card + internal grid.
  const cardRect: Rect = ctx.isLandscape
    ? { x: s.x + s.width * 0.04, y: s.y + s.height * 0.1, width: s.width * 0.92, height: s.height * 0.8 }
    : ctx.isPortrait
      ? { x: s.x, y: s.y + s.height * 0.08, width: s.width, height: s.height * 0.84 }
      : { x: s.x, y: s.y, width: s.width, height: s.height };
  const pad = (ctx.isLandscape ? 64 : 52) * u;
  const inner = { x: cardRect.x + pad, y: cardRect.y + pad, width: cardRect.width - pad * 2, height: cardRect.height - pad * 2 };
  const textCol: Rect = ctx.isLandscape ? { x: inner.x, y: inner.y, width: inner.width * 0.44, height: inner.height } : { x: inner.x, y: inner.y, width: inner.width, height: inner.height * 0.5 };
  const chartRect: Rect = ctx.isLandscape
    ? { x: inner.x + inner.width * 0.52, y: inner.y + inner.height * 0.12, width: inner.width * 0.48, height: inner.height * 0.76 }
    : { x: inner.x, y: inner.y + inner.height * 0.56, width: inner.width, height: inner.height * 0.44 };

  const surface = palette.surface;
  const enter = Easing.emphasized(ctx.beat(0, 0.18));
  const nodes: SceneNode[] = [];
  const underlay: SceneNode[] = [group(card(cardRect, { fill: surface, stroke: palette.stroke, radius: 28 * u, u, sheen: palette.mode === 'dark' ? '#FFFFFF' : undefined, shadowOpacity: palette.mode === 'dark' ? 0.42 : 0.14 }), { opacity: enter, transform: { scale: lerp(0.96, 1, enter), originX: cardRect.x + cardRect.width / 2, originY: cardRect.y + cardRect.height / 2 } })];

  // Label (eyebrow) + number + unit.
  const eb = eyebrow(ctx, { text: p.label, x: textCol.x, y: textCol.y, maxWidth: textCol.width, size: R.label, color: palette.inkMuted, tick: palette.accent, backdrop: surface, id: 'label', progress: ctx.beat(0.06, 0.3) });
  nodes.push(...eb.nodes);
  const count = Easing.outExpo(ctx.beat(0.14, 0.62));
  const value = ctx.frame >= ctx.settleFrame ? p.to : lerp(p.from, p.to, count);
  const widest = [formatMetric(p.from, p.decimals), formatMetric(p.to, p.decimals)].sort((a, b) => b.length - a.length)[0]!;
  const unitSize = R.metric * 0.32;
  const unitW = p.unit ? layoutText(p.unit, { face: 'display', weight: 700, size: unitSize }, { maxWidth: 10000, maxLines: 1 }).width + 18 * u : 0;
  const numberStyle = { face: 'display' as const, weight: 800, size: R.metric, tabular: true, tracking: -0.03 };
  const sizing = fitText(`${p.prefix}${widest}`, numberStyle, { maxWidth: textCol.width - unitW, maxLines: 1, minSize: R.metric * 0.45 });
  const numSize = sizing.style.size;
  const numberBlock = layoutText(`${p.prefix}${formatMetric(value, p.decimals)}`, { ...numberStyle, size: numSize }, { maxWidth: 100000, maxLines: 1 });
  const numberTop = eb.box.y + eb.height + 18 * u;
  const numberRight = textCol.x + sizing.width;
  nodes.push(...textNodes(numberBlock, { x: numberRight - numberBlock.width, y: numberTop, fill: palette.ink, backdrop: surface, id: 'value', opacity: clamp(ctx.beat(0.1, 0.2) * 1) }));
  const baseline = numberTop + numberBlock.lineHeightPx / 2 + 0.37 * numSize;
  if (p.unit) {
    const unitBlock = layoutText(p.unit, { face: 'display', weight: 700, size: unitSize * (numSize / R.metric) }, { maxWidth: 10000, maxLines: 1 });
    nodes.push(...textNodes(unitBlock, { x: numberRight + 14 * u, y: baseline - unitBlock.lineHeightPx / 2 - 0.37 * unitBlock.style.size, fill: palette.inkMuted, backdrop: surface, id: 'unit', opacity: ctx.beat(0.16, 0.3) }));
  }
  // Hero rule under the number.
  const rule: Rect = { x: textCol.x, y: baseline + numSize * 0.2, width: Math.min(textCol.width, sizing.width + unitW), height: Math.max(5 * u, numSize * 0.035) };
  // Delta chip + caption.
  const chipY = rule.y + rule.height + 30 * u;
  const deltaIn = settledSpring({ frame: ctx.frame, fps: ctx.fps, delay: ctx.at(0.6), endFrame: ctx.settleFrame, config: { mass: 1, stiffness: 240, damping: 16 } });
  let captionTop = chipY;
  if (p.deltaLabel) {
    const good = p.betterWhen === 'lower' ? p.to <= p.from : p.to >= p.from;
    const tone = good ? palette.positive : palette.negative;
    const arrow = p.to < p.from ? '↓ ' : '↑ ';
    const c = chip({ text: `${arrow}${p.deltaLabel}`, x: textCol.x, y: chipY, size: R.label * 1.05, fill: tone, ink: chipInk(palette), face: 'mono', weight: 700, id: 'delta', opacity: clamp(deltaIn * 3), scale: lerp(0.7, 1, deltaIn) });
    nodes.push(...c.nodes);
    captionTop = c.rect.y + c.rect.height + 24 * u;
  }
  if (p.caption) {
    const capBlock = fitText(p.caption, { face: 'text', weight: 400, size: R.caption }, { maxWidth: textCol.width, maxLines: 2, minSize: R.caption * 0.75, maxHeight: Math.max(R.caption * 1.6, textCol.y + textCol.height - captionTop) });
    nodes.push(...revealLines({ block: capBlock, x: textCol.x, y: captionTop, fill: palette.inkMuted, backdrop: surface, id: 'caption', progress: (i) => ctx.beat(0.66 + i * 0.05, 0.86), container: cardRect }).nodes);
  }

  // Chart.
  const series = p.series.length >= 2 ? p.series : [p.from, p.to];
  const maxV = Math.max(...series) * 1.08;
  const axisY = chartRect.y + chartRect.height - 40 * u;
  const plotTop = chartRect.y + 34 * u;
  const plotH = axisY - plotTop;
  const n = series.length;
  const chartNodes: SceneNode[] = [];
  chartNodes.push(rectNode({ x: chartRect.x, y: axisY, width: chartRect.width * Easing.inOutCubic(ctx.beat(0.08, 0.3)), height: 1.5 * u }, { fill: palette.stroke }));
  for (let g = 1; g <= 3; g += 1) {
    const gy = axisY - (plotH * g) / 3;
    chartNodes.push(pathNode(`M${chartRect.x} ${gy}H${chartRect.x + chartRect.width}`, { stroke: palette.stroke, strokeWidth: 1 * u, dash: [3 * u, 7 * u], opacity: 0.7 * ctx.beat(0.1, 0.3) }));
  }
  const step = chartRect.width / n;
  const points = series.map((v, i) => ({ x: chartRect.x + step * (i + 0.5), y: axisY - (v / maxV) * plotH }));
  if (p.chart === 'bars') {
    const bw = step * 0.56;
    series.forEach((v, i) => {
      const grow = settledSpring({ frame: ctx.frame, fps: ctx.fps, delay: ctx.at(0.18) + i * Math.max(1, Math.round(ctx.at(0.3) / n)), endFrame: ctx.settleFrame, config: { mass: 1, stiffness: 170, damping: 17 } });
      const h = (v / maxV) * plotH * grow;
      const last = i === n - 1;
      chartNodes.push(rectNode({ x: points[i]!.x - bw / 2, y: axisY - h, width: bw, height: h }, { rx: Math.min(8 * u, bw / 2), fill: last ? palette.accent : mixHex(surface, palette.inkMuted, 0.28) }));
    });
  } else {
    const draw = Easing.inOutCubic(ctx.beat(0.18, 0.62));
    const d = smoothPath(points);
    chartNodes.push(pathNode(`${d}L${points[n - 1]!.x} ${axisY}L${points[0]!.x} ${axisY}Z`, { fill: palette.accent, opacity: 0.12 * ctx.beat(0.5, 0.75) }));
    chartNodes.push(pathNode(d, { stroke: palette.accent, strokeWidth: 4 * u, cap: 'round', join: 'round', trim: { start: 0, end: draw } }));
    const lastPt = points[n - 1]!;
    const pop = settledSpring({ frame: ctx.frame, fps: ctx.fps, delay: ctx.at(0.6), endFrame: ctx.settleFrame, config: { mass: 1, stiffness: 260, damping: 14 } });
    chartNodes.push(circleNode(lastPt.x, lastPt.y, 16 * u * pop, { fill: palette.accent, opacity: 0.22 }), circleNode(lastPt.x, lastPt.y, 7 * u * pop, { fill: palette.accent }));
  }
  const axisLabelSize = R.label * 0.9;
  const startL = layoutText(p.startLabel, { face: 'mono', weight: 500, size: axisLabelSize }, { maxWidth: chartRect.width / 2, maxLines: 1 });
  const endL = layoutText(p.endLabel, { face: 'mono', weight: 600, size: axisLabelSize }, { maxWidth: chartRect.width / 2, maxLines: 1 });
  const labelsIn = ctx.beat(0.3, 0.45);
  chartNodes.push(...textNodes(startL, { x: chartRect.x, y: axisY + 10 * u, fill: palette.inkMuted, backdrop: surface, id: 'axis-start', opacity: labelsIn }));
  chartNodes.push(...textNodes(endL, { x: chartRect.x + chartRect.width - endL.width, y: axisY + 10 * u, fill: palette.ink, backdrop: surface, id: 'axis-end', opacity: labelsIn }));
  nodes.push(group(chartNodes));

  const glow = { x: (cardRect.x + cardRect.width * 0.3) / ctx.width, y: (cardRect.y + cardRect.height * 0.3) / ctx.height };
  const stage = continuousStage(ctx, {
    palette,
    background: 'field',
    hero: { rect: rule, radius: rule.height / 2, fill: palette.accent },
    underlay,
    drift: { x: 22, y: -14 },
    content: nodes,
    defs: [shadowDef(ctx)],
    glow,
  });
  void backdrop;
  return {
    scene: stage.scene,
    heroRect: stage.heroRect,
    handoffOut: stageHandoffOut(ctx, { finalRect: rule, finalRadius: rule.height / 2, momentum: 0.4, heading: 0, palette, label: p.label, drift: { x: 22, y: -14 }, glow }),
  };
}

export const metricEvolutionCardModule: ShotModule<MetricEvolutionCardProps> = {
  shotId: 'metric-evolution-card',
  render,
  keyMoments: (ctx) => ({ entry: ctx.at(0.2), peak: ctx.at(0.48), freeze: ctx.lastFrame }),
};

export const metricEvolutionCard: LibraryShot<MetricEvolutionCardProps> = {
  definition: {
    shotId: 'metric-evolution-card',
    version: '1.0.0',
    title: 'Metric Evolution Card / 数据演进卡',
    category: 'data',
    narrativeRole: 'result',
    semanticTags: ['result', 'metric', 'counter', 'kpi', 'bar-chart', 'line-chart', 'comparison', 'tabular-numbers'],
    description:
      'Shows a measurable result: a tabular counter runs from the old value to the new one above a carried accent rule, a micro bar/line chart grows, and a semantic delta chip lands last.',
    propsSchema: {
      type: 'object',
      additionalProperties: false,
      required: ['label', 'from', 'to'],
      properties: {
        label: { type: 'string', minLength: 1, maxLength: 32, title: 'Metric label' },
        caption: { type: 'string', maxLength: 64, default: '', title: 'Caption' },
        from: { type: 'number', minimum: -1e9, maximum: 1e9, title: 'From value' },
        to: { type: 'number', minimum: -1e9, maximum: 1e9, title: 'To value' },
        decimals: { type: 'integer', minimum: 0, maximum: 2, default: 0, title: 'Decimals' },
        prefix: { type: 'string', maxLength: 3, default: '', title: 'Prefix' },
        unit: { type: 'string', maxLength: 6, default: '', title: 'Unit' },
        deltaLabel: { type: 'string', maxLength: 16, default: '', title: 'Delta label' },
        betterWhen: { type: 'string', enum: ['lower', 'higher'], default: 'higher', title: 'Better when' },
        series: { type: 'array', minItems: 2, maxItems: 16, items: { type: 'number', minimum: 0, maximum: 1e9 }, title: 'Series' },
        startLabel: { type: 'string', maxLength: 12, default: '', title: 'Axis start label' },
        endLabel: { type: 'string', maxLength: 12, default: '', title: 'Axis end label' },
        chart: { type: 'string', enum: ['bars', 'line'], default: 'bars', title: 'Chart' },
        palette: { ...PALETTE_SCHEMA, default: 'ink' },
      },
    },
    handoffSchema: HANDOFF_SCHEMA as LibraryShot['definition']['handoffSchema'],
    supportedOrientations: ALL_ORIENTATIONS,
    defaultProps: {
      label: '单帧渲染耗时',
      caption: '确定性 MG 引擎 · 1080p 单帧直出',
      from: 184,
      to: 42,
      decimals: 0,
      prefix: '',
      unit: 'ms',
      deltaLabel: '77%',
      betterWhen: 'lower',
      series: [184, 171, 150, 138, 119, 96, 80, 64, 51, 42],
      startLabel: 'v0.1',
      endLabel: 'v0.4',
      chart: 'bars',
      palette: 'ink',
    },
    defaultHandoff: { ...DEFAULT_HANDOFF },
    continuity: {
      resetPolicy: 'continuous',
      acceptsHandoff: true,
      producesHandoff: true,
      notes: 'Incoming focus marker becomes the accent rule under the counter; hands off that rule.',
    },
    renderHints: { defaultDurationMicros: '4500000', renderer: 'react-svg', motionStyle: 'spring', camera: 'static', palette: ['#111522', '#161C2B', '#5B8CFF', '#43D69B'] },
    qualityRequirements: { ...STANDARD_QUALITY },
  },
  module: metricEvolutionCardModule,
  samples: {
    zh: {},
    en: { label: 'Frame render time', caption: 'Deterministic MG engine · 1080p single-frame', deltaLabel: '77%' },
    stress: {
      label: '每月活跃创作者 Monthly Creators',
      caption: '统计口径：至少完成一次导出的独立账号，含 macOS 桌面端与网页预览',
      from: 12480.5,
      to: 1284096.25,
      decimals: 2,
      prefix: '',
      unit: '人',
      deltaLabel: '+10189%',
      betterWhen: 'higher',
      series: [12, 30, 52, 90, 160, 240, 380, 520, 700, 880, 1010, 1284],
      startLabel: '2025.01',
      endLabel: '2026.12',
      chart: 'line',
    },
  },
};
