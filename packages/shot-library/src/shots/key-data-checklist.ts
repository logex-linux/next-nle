/**
 * key-data-checklist — 关键数据清单 (callout).
 * A stacked checklist where each row's figure counts up to its settled value and
 * its rule draws on; the carried focus becomes the row selector that steps down
 * the list, so the numbers land in reading order instead of all at once.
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
import { card, checkPath, eyebrow, kineticText, shadowDef, typeRamp } from '../design/kit';
import { ALL_ORIENTATIONS, DEFAULT_HANDOFF, STANDARD_QUALITY, type LibraryShot } from '../types';

export interface KeyDataChecklistProps {
  title: string;
  items: Array<{ value: string; label: string }>;
  footnote: string;
  palette: string;
}

const MAX_ROWS = 4;

/** Thousands separators and a fixed suffix are applied deterministically. */
function formatValue(raw: string, progress: number): string {
  const match = /^([^\d]*)([\d.]+)(.*)$/.exec(raw.trim());
  if (!match) return raw;
  const [, prefix, digits, suffix] = match as unknown as [string, string, string, string];
  const target = Number(digits);
  if (!Number.isFinite(target)) return raw;
  const decimals = (digits.split('.')[1] ?? '').length;
  const current = target * clamp(progress);
  const text = decimals ? current.toFixed(decimals) : String(Math.round(current));
  const [int, frac] = text.split('.');
  const grouped = int!.replace(/\B(?=(\d{3})+(?!\d))/g, ',');
  return `${prefix}${grouped}${frac ? `.${frac}` : ''}${suffix}`;
}

function render(ctx: ShotContext<KeyDataChecklistProps>) {
  const p = ctx.props;
  const u = ctx.u;
  const R = typeRamp(ctx);
  const palette = getPalette(p.palette);
  const backdrop = stageBackdrop(palette);
  const s = ctx.safe;
  const nodes: SceneNode[] = [];
  const items = p.items.slice(0, MAX_ROWS);

  const title = p.title
    ? fitText(p.title, { face: 'display', weight: 700, size: R.title * 0.82 }, { maxWidth: s.width, maxLines: ctx.isPortrait ? 2 : 1, minSize: R.title * 0.48, balance: true })
    : null;
  const titleH = title ? title.height + 30 * u : 0;
  if (title) {
    nodes.push(...kineticText({ block: title, x: s.x, y: s.y, width: s.width, align: 'start', fill: palette.ink, backdrop, id: 'title', frame: ctx.frame, fps: ctx.fps, start: ctx.at(0.02), stagger: 1, config: { mass: 1, stiffness: 220, damping: 22 }, settleFrame: ctx.settleFrame }).nodes);
  }

  const listTop = s.y + titleH;
  const listH = s.y + s.height - listTop - (p.footnote ? R.label * 2.4 : 0);
  // Rows divide the card exactly: a capped row height left an empty band at the bottom,
  // and the figure size below is derived from this value, so nothing can overflow.
  const rowH = listH / Math.max(1, items.length);
  const plate: Rect = { x: s.x, y: listTop, width: s.width, height: listH };
  nodes.push(...card(plate, { fill: palette.surface, stroke: palette.stroke, radius: 18 * u, u, shadow: true, shadowOpacity: 0.24 }));

  const padX = ctx.isPortrait ? 20 * u : 28 * u;
  const valueW = ctx.isPortrait ? plate.width * 0.36 : plate.width * 0.26;
  const valueX = plate.x + padX;
  const labelX = valueX + valueW + 12 * u;
  const labelW = plate.x + plate.width - padX - labelX - 34 * u;
  const checkX = plate.x + plate.width - padX - 10 * u;

  items.forEach((item, i) => {
    const start = 0.14 + i * 0.11;
    const countProgress = Easing.outQuart(ctx.beat(start, start + 0.26));
    const ruleDraw = Easing.inOutCubic(ctx.beat(start + 0.04, start + 0.24));
    const checkPop = Easing.outBack(ctx.beat(start + 0.2, start + 0.32));
    const rowY = listTop + rowH * i;
    const baseline = rowY + rowH * (ctx.isPortrait ? 0.5 : 0.52);

    const metricSize = Math.min(R.metric * 0.5, rowH * 0.5);
    const style = { face: 'display' as const, weight: 700 as const, size: metricSize };
    const valueText = formatValue(item.value, countProgress);
    const valueBlock = fitText(valueText, style, { maxWidth: valueW, maxLines: 1, minSize: metricSize * 0.5 });
    const valueShift = (1 - Easing.outCubic(clamp(countProgress * 2))) * 10 * u;
    nodes.push(
      ...textValue(valueBlock, valueX, baseline - valueBlock.lineHeightPx * 0.72 + valueShift, palette.ink, plate, `v${i}`, clamp(countProgress * 3)),
    );

    const labelBlock = fitText(item.label, { face: 'text', weight: 500, size: Math.min(R.body * 0.98, rowH * 0.26) }, { maxWidth: labelW, maxLines: ctx.isPortrait ? 2 : 1, minSize: R.body * 0.6 });
    const labelOpacity = Easing.outCubic(ctx.beat(start + 0.06, start + 0.24));
    nodes.push(...textValue(labelBlock, labelX, baseline - labelBlock.lineHeightPx * 0.52, palette.inkMuted, plate, `l${i}`, labelOpacity));

    nodes.push(rectNode({ x: labelX, y: rowY + rowH - 1, width: (checkX - labelX + 18 * u) * ruleDraw, height: 1 }, { fill: palette.stroke, opacity: 0.7 }));

    if (checkPop > 0) {
      const cy = baseline - labelBlock.lineHeightPx * 0.1;
      const scale = lerp(0.5, 1, clamp(checkPop));
      nodes.push(
        group([rectNode({ x: checkX - 9 * u, y: cy - 9 * u, width: 18 * u, height: 18 * u }, { rx: 9 * u, fill: palette.accent }), rawPath(checkPath(checkX, cy, 5.6 * u), palette.accentInk, 2.1 * u)], {
          transform: { scale, originX: checkX, originY: cy },
          opacity: clamp(checkPop * 1.8),
        }),
      );
    }
  });

  if (p.footnote) {
    nodes.push(
      ...eyebrow(ctx, { text: p.footnote, x: plate.x, y: plate.y + plate.height + 14 * u, maxWidth: plate.width, size: R.label * 0.92, color: palette.inkSubtle, tick: palette.stroke, backdrop, id: 'foot', progress: ctx.beat(0.62, 0.82) }).nodes,
    );
  }

  // Row selector: the carried focus steps down the list, one row per beat.
  const steps = Math.max(1, items.length);
  const stepPos = clamp((ctx.frame / Math.max(1, ctx.settleFrame) - 0.12) / 0.68) * (steps - 1);
  const selW = 4 * u;
  const selRect: Rect = {
    x: plate.x + 1 * u,
    y: listTop + rowH * Easing.inOutCubic(clamp(stepPos / Math.max(1, steps - 1))) * (steps - 1) + rowH * 0.22,
    width: selW,
    height: rowH * 0.56,
  };
  const finalRect: Rect = { ...selRect, y: listTop + rowH * (steps - 1) + rowH * 0.22 };

  const stage = continuousStage(ctx, {
    palette,
    background: 'field',
    hero: { rect: selRect, radius: selW / 2, fill: palette.accent },
    carryTarget: finalRect,
    drift: { x: -8, y: 10 },
    content: nodes,
    defs: [shadowDef(ctx)],
    glow: { x: (plate.x + padX) / ctx.width, y: (listTop + listH / 2) / ctx.height, strength: 0.7 },
  });
  return {
    scene: stage.scene,
    heroRect: stage.heroRect,
    handoffOut: stageHandoffOut(ctx, {
      finalRect,
      finalRadius: selW / 2,
      momentum: 0.35,
      heading: 90,
      palette,
      label: p.title,
      drift: { x: -8, y: 10 },
      glow: { x: (plate.x + padX) / ctx.width, y: (listTop + listH / 2) / ctx.height, strength: 0.7 },
    }),
  };
}

function rawPath(d: string, stroke: string, width: number): SceneNode {
  return { kind: 'path', d, stroke, strokeWidth: width, cap: 'round', join: 'round' } as SceneNode;
}

function textValue(
  block: ReturnType<typeof fitText>,
  x: number,
  y: number,
  fill: string,
  backdrop: Rect,
  id: string,
  opacity: number,
): SceneNode[] {
  return [
    {
      kind: 'group',
      children: [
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
      ],
      opacity,
    },
  ] as SceneNode[];
}

export const keyDataChecklistModule: ShotModule<KeyDataChecklistProps> = {
  shotId: 'key-data-checklist',
  render,
  keyMoments: (ctx) => ({ entry: ctx.at(0.2), peak: ctx.at(0.55), freeze: ctx.lastFrame }),
};

export const keyDataChecklist: LibraryShot<KeyDataChecklistProps> = {
  definition: {
    shotId: 'key-data-checklist',
    version: '1.0.0',
    title: 'Key Data Checklist / 关键数据清单',
    category: 'data',
    narrativeRole: 'callout',
    semanticTags: ['checklist', 'metrics', 'kpi', 'proof-points', 'count-up', 'readable-freeze'],
    description:
      'A stacked KPI checklist: each figure counts up to its settled value in reading order while its rule draws on and a check lands, so the final freeze is a complete, legible list.',
    propsSchema: {
      type: 'object',
      additionalProperties: false,
      required: ['items'],
      properties: {
        title: { type: 'string', maxLength: 44, default: '', title: 'Title' },
        items: {
          type: 'array',
          minItems: 1,
          maxItems: MAX_ROWS,
          title: 'Rows',
          items: {
            type: 'object',
            additionalProperties: false,
            required: ['value', 'label'],
            properties: { value: { type: 'string', minLength: 1, maxLength: 14 }, label: { type: 'string', minLength: 1, maxLength: 34 } },
          },
        },
        footnote: { type: 'string', maxLength: 60, default: '', title: 'Footnote' },
        palette: { ...PALETTE_SCHEMA, default: 'ink' },
      },
    },
    handoffSchema: HANDOFF_SCHEMA as LibraryShot['definition']['handoffSchema'],
    supportedOrientations: ALL_ORIENTATIONS,
    defaultProps: {
      title: '这次发布，确定性带来的四个硬指标',
      items: [
        { value: '60', label: '镜头 × 画幅 × 语言配置全部通过质量门禁' },
        { value: '0.000%', label: '预览与导出逐帧差异（超 16 级灰阶像素占比）' },
        { value: '16.7 ms', label: '196 片段时间线拖拽帧时间 p95' },
        { value: '4×', label: '同一工程在四台机器上渲染结果完全一致' },
      ],
      footnote: 'EVIDENCE · 全部由 npm run evidence:shots 生成，可复现',
      palette: 'ink',
    },
    defaultHandoff: { ...DEFAULT_HANDOFF, focusX: 0.08, focusY: 0.3, momentum: 0.35 },
    continuity: {
      resetPolicy: 'continuous',
      acceptsHandoff: true,
      producesHandoff: true,
      notes: 'The incoming focus becomes the row selector, stepping down the list; momentum stays low so the numbers stay readable.',
    },
    renderHints: { defaultDurationMicros: '5200000', renderer: 'react-svg', motionStyle: 'spring', camera: 'static', palette: ['#111522', '#F3F5FA', '#5B8CFF'] },
    qualityRequirements: { ...STANDARD_QUALITY },
  },
  module: keyDataChecklistModule,
  samples: {
    zh: {},
    en: {
      title: 'Four hard numbers behind the release',
      items: [
        { value: '60', label: 'Shot × format × locale pass' },
        { value: '0.000%', label: 'Preview vs export pixel delta' },
        { value: '16.7 ms', label: 'Timeline drag p95 · 196 clips' },
        { value: '4×', label: 'Identical render on four machines' },
      ],
      footnote: 'EVIDENCE · regenerated by npm run evidence:shots',
    },
    stress: {
      title: '在真实交付压力下，这套流水线依然保持可复核的确定性',
      items: [
        { value: '12,480', label: '分钟素材在同一工程中完成代理、转码与可回溯的逐帧审计' },
        { value: '0.000%', label: '预览、联系表与母版导出三者之间的逐帧像素差异' },
        { value: '99.98%', label: '连续 72 小时渲染任务的成功率，失败即定位到帧并可重放' },
        { value: '3.2×', label: '相对于传统逐段导出的整体交付速度提升' },
      ],
      footnote: 'LONG-FORM · 连续 72 小时稳定性与长片导出证据见 docs/SYNC.md',
    },
  },
};
