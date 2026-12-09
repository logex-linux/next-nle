/** Pure workbench logic: clip model, continuity diagnostics, insert planning, composition. */
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import type { Project } from '@next-nle/contracts';
import { buildDemoProject } from '../src/mock/demo-project';
import { MockBridge } from '../src/bridge/mock-bridge';
import { continuityIssues, locateClip, mgIncoming, outgoingHandoff, timingOf, type MgClip } from '../src/inspector/clip-model';
import { planInsert, seedFor } from '../src/shell/shot-insert';
import { compose, previewVariant, projectDuration } from '../src/preview/composition';
import { fieldsFor, controlFor, defaultFor } from '../src/inspector/schema-controls';

const demo = () => structuredClone(buildDemoProject());

function findMg(project: Project, shotId: string): MgClip {
  for (const track of project.tracks) for (const clip of track.clips) if (clip.type === 'mg' && clip.shotId === shotId) return clip;
  throw new Error(`missing mg ${shotId}`);
}

describe('clip model', () => {
  it('accepts every demo project revision through the mock validator', () => {
    assert.doesNotThrow(() => new MockBridge(buildDemoProject()));
  });

  it('locates clips and reports exact timing', () => {
    const project = demo();
    const clip = findMg(project, 'hero-kinetic-title');
    const loc = locateClip(project, clip.id);
    assert.ok(loc);
    assert.equal(loc.track.kind, 'mg');
    const t = timingOf(clip);
    assert.equal(t.start, 0);
    assert.equal(t.end, 3_600_000);
  });

  it('links an abutting predecessor and carries its outgoing descriptor', () => {
    const project = demo();
    const next = findMg(project, 'ui-code-spotlight');
    const incoming = mgIncoming(project, next);
    assert.ok(incoming);
    assert.equal(incoming.clip.shotId, 'hero-kinetic-title');
    assert.equal((next.handoff['outgoing'] as { shotId: string }).shotId, 'hero-kinetic-title');
    assert.deepEqual(continuityIssues(project, next).filter((i) => i.code === 'HANDOFF_OUTGOING_MISSING'), []);
  });

  it('flags a chained clip whose outgoing descriptor is missing', () => {
    const project = demo();
    const next = findMg(project, 'ui-code-spotlight');
    next.handoff = { ...next.handoff, outgoing: undefined };
    const issues = continuityIssues(project, next);
    assert.equal(issues[0]?.level, 'error');
    assert.equal(issues[0]?.code, 'HANDOFF_OUTGOING_MISSING');
  });

  it('rejects props outside the shot schema', () => {
    const project = demo();
    const hero = findMg(project, 'hero-kinetic-title');
    hero.props = { ...hero.props, title: '' };
    const issue = continuityIssues(project, hero).find((i) => i.code === 'PROPS_INVALID');
    assert.ok(issue);
    assert.equal(issue.level, 'error');
  });

  it('warns on short/empty captions and positive gain', () => {
    const project = demo();
    const caption = project.tracks.flatMap((t) => t.clips).find((c) => c.type === 'subtitle')!;
    if (caption.type !== 'subtitle') throw new Error('expected subtitle');
    caption.text = '  ';
    caption.durationMicros = '400000';
    const codes = continuityIssues(project, caption).map((i) => i.code);
    assert.ok(codes.includes('CAPTION_EMPTY'));
    assert.ok(codes.includes('CAPTION_SHORT'));

    const audio = project.tracks.flatMap((t) => t.clips).find((c) => c.type === 'audio' && c.name.includes('旁白'))!;
    if (audio.type !== 'audio') throw new Error('expected audio');
    audio.gainDb = 3;
    assert.ok(continuityIssues(project, audio).some((i) => i.code === 'GAIN_POSITIVE'));
  });

  it('computes the same outgoing handoff the render path consumes', () => {
    const project = demo();
    const hero = findMg(project, 'hero-kinetic-title');
    const out = outgoingHandoff(project, hero);
    assert.ok(out.handoff);
    assert.equal(out.handoff.outgoing?.shotId, 'hero-kinetic-title');
    assert.ok((out.handoff.momentum ?? 0) >= 0 && (out.handoff.momentum ?? 0) <= 1);
  });
});

describe('shot insertion', () => {
  it('inserts into a free MG lane and chains the previous handoffOut', () => {
    const project = demo();
    const result = planInsert(project, 'metric-evolution-card', 3_600_000, '11111111-1111-4111-8111-111111111111', 7);
    assert.ok(result.ok);
    assert.equal(result.plan.chainedFrom, '开场 Hook');
    assert.equal((result.plan.clip.handoff['outgoing'] as { shotId: string }).shotId, 'hero-kinetic-title');
    assert.equal(result.plan.clip.startMicros, '3600000');
  });

  it('skips a busy MG lane instead of failing when another lane is free', () => {
    const project = demo();
    // 16 s sits inside the lower-third on the overlay lane; the base MG lane is free.
    const result = planInsert(project, 'kinetic-hook-card', 16_000_000, '22222222-2222-4222-8222-222222222222', 9);
    assert.ok(result.ok);
    assert.equal(result.plan.trackId, project.tracks.find((t) => t.kind === 'mg' && t.name.includes('动效'))!.id);
  });

  it('reports an error when every MG lane is locked', () => {
    const project = demo();
    for (const track of project.tracks) if (track.kind === 'mg') track.locked = true;
    const result = planInsert(project, 'hero-closing-frame', 20_000_000, '33333333-3333-4333-8333-333333333333', 1);
    assert.equal(result.ok, false);
    assert.match(result.ok ? '' : result.error, /MG 轨道/);
  });

  it('derives a stable seed from shot id and time', () => {
    assert.equal(seedFor('hero-kinetic-title', 3_600_000), seedFor('hero-kinetic-title', 3_600_000));
    assert.notEqual(seedFor('hero-kinetic-title', 3_600_000), seedFor('hero-kinetic-title', 3_600_001));
  });
});

describe('preview composition', () => {
  it('selects the MG layer, footage and caption at a playhead time', () => {
    const project = demo();
    const comp = compose(project, 2_500_000, '16:9');
    assert.equal(comp.mg.length, 1);
    assert.equal(comp.mg[0]!.clip.shotId, 'hero-kinetic-title');
    assert.ok(comp.footage);
    assert.equal(comp.subtitle?.type, 'subtitle');
    assert.equal(comp.canvas.aspectRatio, '16:9');
  });

  it('composes portrait and square canvases without changing the layers', () => {
    const project = demo();
    const portrait = compose(project, 2_500_000, '9:16');
    assert.equal(portrait.canvas.width, 1080);
    assert.equal(portrait.canvas.height, 1920);
    assert.equal(portrait.mg.length, 1);
  });

  it('previews a variant overlay and reports base-revision drift', () => {
    const project = demo();
    const variant = project.variants[0]!;
    const preview = previewVariant(project, variant.id);
    assert.equal(preview.error, null);
    assert.equal(preview.project.canvases[1]!.safeArea.bottom, 0.2);

    const ahead = { ...project, revision: project.revision + 2 };
    assert.match(previewVariant(ahead, variant.id).error ?? '', /rebase/);
  });

  it('measures the full programme duration', () => {
    assert.equal(projectDuration(demo()), 41_500_000);
  });
});

describe('schema controls', () => {
  it('maps the hero props schema to typed controls', () => {
    const schema = { type: 'object', required: ['title'], properties: { title: { type: 'string', title: 'Headline', maxLength: 60, 'x-control': 'textarea' } } };
    const fields = fieldsFor(schema as never);
    assert.equal(fields[0]!.key, 'title');
    assert.equal(fields[0]!.control.kind, 'text');
    assert.equal((fields[0]!.control as { multiline: boolean }).multiline, true);
  });

  it('recognises rects, colour lists and bounded ranges', () => {
    const rect = controlFor({ type: 'object', properties: { x: { type: 'number' }, y: { type: 'number' }, width: { type: 'number' }, height: { type: 'number' } } });
    assert.equal(rect.kind, 'rect');
    const list = controlFor({ type: 'array', maxItems: 8, items: { type: 'string', pattern: '^#[a-fA-F0-9]{6}$' } });
    assert.equal(list.kind, 'list');
    assert.equal(list.kind === 'list' && list.item.kind, 'color');
    const range = controlFor({ type: 'number', minimum: 0, maximum: 1 });
    assert.equal(range.kind === 'number' && range.slider, true);
  });

  it('derives sensible defaults', () => {
    assert.equal(defaultFor({ type: 'string', pattern: '^#[a-fA-F0-9]{6}$' }), '#5B8CFF');
    assert.equal(defaultFor({ type: 'integer', minimum: 3 }), 3);
    assert.deepEqual(defaultFor({ type: 'array' }), []);
  });
});
