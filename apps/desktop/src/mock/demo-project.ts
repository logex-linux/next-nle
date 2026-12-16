/**
 * Demo and stress projects for the mock backend. Contract-valid (project.schema.json);
 * media files are not shipped — footage/audio render as clearly labelled proxies.
 * MG clips use library defaults and a real chained handoff: each clip receives the
 * previous clip's handoffOut (with `outgoing` only when the clips abut).
 */
import type { Project } from '@next-nle/contracts';
import { durationInFramesFromMicros, sha256, type Handoff } from '@next-nle/motion-engine';
import { canonicalViewport } from '@next-nle/motion-engine';
import { getLibraryShot, sampleProps, shotHandoffOut } from '@next-nle/shot-library';

export const DEMO_FPS = { numerator: 30000, denominator: 1001 } as const;

let counter = 0;
function uid(prefix: number): string {
  counter += 1;
  return `${prefix.toString(16).padStart(8, '0')}-0000-4000-8000-${counter.toString(16).padStart(12, '0')}`;
}
const s = (seconds: number) => String(Math.round(seconds * 1_000_000));
const hashOf = (name: string) => sha256(`mock-asset:${name}`);

type Track = Project['tracks'][number];
type Clip = Track['clips'][number];

interface MgPlan {
  shotId: string;
  name: string;
  track: 'mg' | 'mgOverlay';
  start: number;
  seconds?: number;
  props?: Record<string, unknown>;
}

const SCRIPT: Array<[number, number, string]> = [
  [0.2, 3.4, 'Vibe Motion：确定性动效引擎。'],
  [3.7, 6.4, '预览、单帧检查与导出调用同一个渲染函数。'],
  [6.5, 8.9, '同一输入，永远得到同一帧。'],
  [9.1, 12.0, 'Agent 下发 EditorCommand，内核校验修订号。'],
  [12.1, 14.9, '事务要么全部成功，要么全部回滚。'],
  [15.4, 19.6, '我们把剪辑决定变成可以复现的数据。'],
  [19.9, 24.8, '右上角的指示灯告诉你 Agent 是否已经同步。'],
  [25.2, 26.9, '同一个对象，在镜头之间连续接力。'],
  [27.2, 32.8, '从契约基线到双平台发布，每一步都有证据。'],
  [33.1, 37.4, '单帧渲染耗时从 184 毫秒降到 42 毫秒。'],
  [37.6, 41.4, '下一代剪辑，从这里开始。'],
];

export function buildDemoProject(): Project {
  counter = 0;
  const projectId = '11111111-1111-4111-8111-111111111111';
  const assets: Project['assets'] = [];
  const asset = (kind: Project['assets'][number]['kind'], relativePath: string, probe?: Project['assets'][number]['probe']) => {
    const a = { id: uid(0x33333333), kind, relativePath, contentHash: hashOf(relativePath), ...(probe ? { probe } : {}) };
    assets.push(a);
    return a.id;
  };
  const interview = asset('footage', 'media/interview_a-cam.mp4', {
    container: 'mov',
    durationMicros: s(180),
    streams: [
      { index: 0, kind: 'video', codec: 'h264', width: 3840, height: 2160 },
      { index: 1, kind: 'audio', codec: 'aac', sampleRate: 48000, channels: 2 },
    ],
  });
  const broll = asset('footage', 'media/broll_screen-capture.mp4', { container: 'mov', durationMicros: s(60), streams: [{ index: 0, kind: 'video', codec: 'h264', width: 2560, height: 1440 }] });
  const vo = asset('audio', 'media/voiceover_zh.wav', { container: 'wav', durationMicros: s(45), streams: [{ index: 0, kind: 'audio', codec: 'pcm_s24le', sampleRate: 48000, channels: 1 }] });
  const music = asset('audio', 'media/music_bed.wav', { container: 'wav', durationMicros: s(90), streams: [{ index: 0, kind: 'audio', codec: 'pcm_s16le', sampleRate: 48000, channels: 2 }] });
  const whoosh = asset('audio', 'media/sfx/whoosh_soft.wav', { container: 'wav', durationMicros: s(1.2), streams: [{ index: 0, kind: 'audio', codec: 'pcm_s16le', sampleRate: 48000, channels: 2 }] });
  const impact = asset('audio', 'media/sfx/impact_low.wav', { container: 'wav', durationMicros: s(1.6), streams: [{ index: 0, kind: 'audio', codec: 'pcm_s16le', sampleRate: 48000, channels: 2 }] });
  const click = asset('audio', 'media/sfx/ui_click.wav', { container: 'wav', durationMicros: s(0.4), streams: [{ index: 0, kind: 'audio', codec: 'pcm_s16le', sampleRate: 48000, channels: 2 }] });
  asset('font', 'fonts/NLE-CJK-VF.woff2');

  const tracks: Record<string, Track> = {
    mgOverlay: { id: uid(0x44444444), kind: 'mg', name: 'MG 叠层 Overlays', muted: false, locked: false, clips: [] },
    mg: { id: uid(0x44444444), kind: 'mg', name: 'MG 动效 Motion', muted: false, locked: false, clips: [] },
    broll: { id: uid(0x44444444), kind: 'video', name: 'V2 B-roll', muted: false, locked: false, clips: [] },
    aroll: { id: uid(0x44444444), kind: 'video', name: 'V1 A-roll', muted: false, locked: false, clips: [] },
    subs: { id: uid(0x44444444), kind: 'subtitle', name: '字幕 Captions', muted: false, locked: false, clips: [] },
    vo: { id: uid(0x44444444), kind: 'audio', name: 'A1 旁白 VO', muted: false, locked: false, clips: [] },
    music: { id: uid(0x44444444), kind: 'audio', name: 'A2 音乐 Music', muted: false, locked: true, clips: [] },
    sfx: { id: uid(0x44444444), kind: 'audio', name: 'A3 音效 SFX', muted: false, locked: false, clips: [] },
  };

  // A-roll interview selects and B-roll.
  const footage = (track: Track, assetId: string, name: string, start: number, end: number, sourceIn: number) =>
    track.clips.push({ type: 'footage', id: uid(0x55555555), name, startMicros: s(start), durationMicros: s(end - start), sourceInMicros: s(sourceIn), assetId, playbackRate: { numerator: 1, denominator: 1 } } as Clip);
  footage(tracks.aroll!, interview, '采访 · 开场', 0, 9, 12);
  footage(tracks.aroll!, interview, '采访 · 问题', 9, 15, 48);
  footage(tracks.aroll!, interview, '采访 · 演示', 15, 25, 71.5);
  footage(tracks.aroll!, interview, '采访 · 结果', 25, 41.5, 96);
  footage(tracks.broll!, broll, '屏幕录制 · 时间线', 3.6, 9, 4);
  footage(tracks.broll!, broll, '屏幕录制 · 导出', 33, 37.5, 22);

  // Chained MG plan.
  const plans: MgPlan[] = [
    { shotId: 'hero-kinetic-title', name: '开场 Hook', track: 'mg', start: 0 },
    { shotId: 'ui-code-spotlight', name: '输入 · 代码聚焦', track: 'mg', start: 3.6 },
    { shotId: 'causal-system-flow', name: '动作 · 因果链', track: 'mg', start: 9 },
    { shotId: 'speaker-lower-third', name: '人名条 · 林知远', track: 'mgOverlay', start: 15.4 },
    { shotId: 'aroll-smart-callout', name: '实拍标注 · 指示灯', track: 'mgOverlay', start: 19.8, seconds: 5.2 },
    { shotId: 'focus-handoff-bridge', name: '接力 · 焦点过渡', track: 'mg', start: 25 },
    { shotId: 'continuous-timeline-compare', name: '反应 · 版本演进', track: 'mg', start: 27 },
    { shotId: 'metric-evolution-card', name: '结果 · 渲染耗时', track: 'mg', start: 33 },
    { shotId: 'hero-closing-frame', name: '结尾定格', track: 'mg', start: 37.5 },
  ];
  const viewport = canonicalViewport('16:9');
  let prev: { end: number; handoff: Handoff } | null = null;
  const anchors: Project['semanticAnchors'] = [];
  plans.forEach((plan, i) => {
    const def = getLibraryShot(plan.shotId)!.definition;
    const seconds = plan.seconds ?? Number(def.renderHints.defaultDurationMicros) / 1e6;
    const durationMicros = s(seconds);
    const durationInFrames = durationInFramesFromMicros(durationMicros, DEMO_FPS.numerator, DEMO_FPS.denominator);
    const props = { ...sampleProps(plan.shotId, 'zh'), ...(plan.props ?? {}) };
    let handoff: Handoff = { ...(def.defaultHandoff as Handoff) };
    if (prev) {
      const abut = Math.abs(prev.end - plan.start) < 1e-6;
      const { outgoing, ...rest } = prev.handoff;
      handoff = abut ? prev.handoff : (rest as Handoff);
      void outgoing;
    }
    const seed = 1000 + i * 17;
    tracks[plan.track]!.clips.push({ type: 'mg', id: uid(0x55555555), name: plan.name, startMicros: s(plan.start), durationMicros, shotId: plan.shotId, seed, props, handoff } as Clip);
    const out = shotHandoffOut({ shotId: plan.shotId, fpsNumerator: DEMO_FPS.numerator, fpsDenominator: DEMO_FPS.denominator, durationInFrames, props, viewport, seed, handoff });
    prev = { end: plan.start + seconds, handoff: out };
    anchors.push({ id: uid(0x66666666), kind: 'beat', label: plan.name, startMicros: s(plan.start), endMicros: s(plan.start + 0.5), confidence: 1 });
  });

  SCRIPT.forEach(([a, b, text], i) => {
    tracks.subs!.clips.push({ type: 'subtitle', id: uid(0x55555555), name: `字幕 ${String(i + 1).padStart(2, '0')}`, startMicros: s(a), durationMicros: s(b - a), text, language: 'zh-CN', styleRef: 'caption.default' } as Clip);
    anchors.push({ id: uid(0x66666666), kind: 'transcript', label: text.slice(0, 12), startMicros: s(a), endMicros: s(b), confidence: 0.94 });
  });
  anchors.push({ id: uid(0x66666666), kind: 'subject', label: 'speaker', startMicros: s(15), endMicros: s(25), bbox: { x: 0.18, y: 0.22, width: 0.24, height: 0.5 }, confidence: 0.96 });

  tracks.vo!.clips.push({ type: 'audio', id: uid(0x55555555), name: '旁白 · 全片', startMicros: s(0.1), durationMicros: s(41.3), sourceInMicros: '0', assetId: vo, gainDb: 0 } as Clip);
  tracks.music!.clips.push({ type: 'audio', id: uid(0x55555555), name: '音乐床 · Pulse', startMicros: '0', durationMicros: s(41.5), sourceInMicros: s(8), assetId: music, gainDb: -14 } as Clip);

  const cues: Project['cueToSfx'] = [];
  const sfxAt: Array<[number, string, number]> = [
    [0, impact, 1.6],
    [3.6, whoosh, 1.2],
    [4.85, click, 0.4],
    [9, whoosh, 1.2],
    [25, whoosh, 1.2],
    [27, whoosh, 1.2],
    [33, click, 0.4],
    [37.5, impact, 1.6],
  ];
  sfxAt.forEach(([t, assetId, len], i) => {
    const name = assetId === whoosh ? 'Whoosh' : assetId === impact ? 'Impact' : 'Click';
    tracks.sfx!.clips.push({ type: 'audio', id: uid(0x55555555), name: `${name} ${i + 1}`, startMicros: s(t), durationMicros: s(len), sourceInMicros: '0', assetId, gainDb: -6 } as Clip);
    cues.push({ id: uid(0x77777777), cueId: `beat-${i + 1}`, atMicros: s(t), sfxAssetId: assetId, gainDb: -6, reason: 'Aligned to MG beat anchor' });
  });

  const variants: Project['variants'] = [
    { id: '88888888-8888-4888-8888-888888888888', name: '竖屏安全区 Vertical safe-area', baseRevision: 0, enabled: true, overrides: [{ op: 'replace', path: '/canvases/1/safeArea/bottom', value: 0.2 }] },
    { id: '88888888-8888-4888-8888-888888888889', name: '15 秒短版 15s cut', baseRevision: 0, enabled: false, overrides: [{ op: 'replace', path: '/name', value: 'next-nle 发布短片 · 15s' }] },
  ];

  return {
    schemaVersion: '1.1.0',
    id: projectId,
    name: 'next-nle 发布短片',
    revision: 0,
    createdAt: '2026-12-07T00:00:00Z',
    updatedAt: '2026-12-07T00:00:00Z',
    timebase: { unit: 'microsecond', fps: { ...DEMO_FPS } },
    canvases: [
      { id: '22222222-2222-4222-8222-222222222222', aspectRatio: '16:9', width: 1920, height: 1080, safeArea: { top: 0.05, right: 0.05, bottom: 0.05, left: 0.05 } },
      { id: '22222222-2222-4222-8222-222222222223', aspectRatio: '9:16', width: 1080, height: 1920, safeArea: { top: 0.12, right: 0.08, bottom: 0.16, left: 0.08 } },
      { id: '22222222-2222-4222-8222-222222222224', aspectRatio: '1:1', width: 1080, height: 1080, safeArea: { top: 0.08, right: 0.08, bottom: 0.08, left: 0.08 } },
    ],
    assets,
    tracks: [tracks.mgOverlay!, tracks.mg!, tracks.broll!, tracks.aroll!, tracks.subs!, tracks.vo!, tracks.music!, tracks.sfx!],
    semanticAnchors: anchors,
    cueToSfx: cues,
    variants,
  };
}

/**
 * 180+ clips across 10 tracks for timeline performance checks (`?project=stress`).
 * `clipsPerTrack` scales the four extra stress rows deterministically: the default
 * 40 keeps the 196-clip `stress` project unchanged, 50 gives the 236-clip
 * `?project=stress220` project used by the M4 UI perf receipts (200+ clips).
 */
export function buildStressProject(options: { clipsPerTrack?: number; name?: string } = {}): Project {
  const clipsPerTrack = options.clipsPerTrack ?? 40;
  const p = buildDemoProject();
  const footageAsset = p.assets.find((a) => a.kind === 'footage')!.id;
  const audioAsset = p.assets.find((a) => a.kind === 'audio')!.id;
  const extra: Track[] = [];
  for (let t = 0; t < 4; t += 1) {
    const video = t % 2 === 0;
    const track: Track = { id: uid(0x44444444), kind: video ? 'video' : 'audio', name: video ? `V${t + 3} Stress` : `A${t + 4} Stress`, muted: false, locked: false, clips: [] };
    for (let i = 0; i < clipsPerTrack; i += 1) {
      const start = i * 1.05;
      track.clips.push(
        video
          ? ({ type: 'footage', id: uid(0x55555555), name: `Shot ${t}-${i}`, startMicros: s(start), durationMicros: s(1), sourceInMicros: s(i), assetId: footageAsset, playbackRate: { numerator: 1, denominator: 1 } } as Clip)
          : ({ type: 'audio', id: uid(0x55555555), name: `Take ${t}-${i}`, startMicros: s(start), durationMicros: s(1), sourceInMicros: s(i % 20), assetId: audioAsset, gainDb: -3 } as Clip),
      );
    }
    extra.push(track);
  }
  return { ...p, name: options.name ?? 'Stress · 180+ clips', tracks: [...p.tracks, ...extra] };
}

/**
 * A new, empty v1.1 project with the three launch canvases and the standard
 * track stack. Ids and timestamps are supplied by the caller, so this stays a
 * pure function.
 */
export function buildEmptyProject(options: { id: string; name: string; now: string; canvasIds: [string, string, string]; trackIds?: string[] }): Project {
  const trackIds = options.trackIds ?? [];
  const track = (i: number, kind: Project['tracks'][number]['kind'], name: string) => ({ id: trackIds[i] ?? `${options.id.slice(0, 24)}${(0x100 + i).toString(16).padStart(12, '0')}`, kind, name, muted: false, locked: false, clips: [] });
  return {
    schemaVersion: '1.1.0',
    id: options.id,
    name: options.name,
    revision: 0,
    createdAt: options.now,
    updatedAt: options.now,
    timebase: { unit: 'microsecond', fps: { ...DEMO_FPS } },
    canvases: [
      { id: options.canvasIds[0], aspectRatio: '16:9', width: 1920, height: 1080, safeArea: { top: 0.05, right: 0.05, bottom: 0.05, left: 0.05 } },
      { id: options.canvasIds[1], aspectRatio: '9:16', width: 1080, height: 1920, safeArea: { top: 0.12, right: 0.08, bottom: 0.16, left: 0.08 } },
      { id: options.canvasIds[2], aspectRatio: '1:1', width: 1080, height: 1080, safeArea: { top: 0.08, right: 0.08, bottom: 0.08, left: 0.08 } },
    ],
    assets: [],
    tracks: [track(0, 'mg', 'MG 动效 Motion'), track(1, 'video', 'V1 A-roll'), track(2, 'subtitle', '字幕 Captions'), track(3, 'audio', 'A1 旁白 VO'), track(4, 'audio', 'A2 音乐 Music')],
    semanticAnchors: [],
    cueToSfx: [],
    variants: [],
  };
}
