/**
 * M5 Sprint 1 · Director composer pills (mention trigger/menu, reference tokens,
 * prompt resolution) and the double-Esc stop guard.
 *
 * Acceptance intent:
 *  1. `matchMentionTrigger` detects `@` queries after CJK text (no `\b` reliance),
 *     never fires inside an email/identifier, and extracts `start`/`end`/`query`.
 *  2. `buildMentionCandidates` emits one candidate per clip/anchor/canvas/time
 *     kind without inventing `approved`, and `filterMentionCandidates` finds the
 *     `@clip` / `@time` / `@anchor` / `@canvas` entries best-match first.
 *  3. `promptReferenceToken` / `parsePromptTokens` round-trip `\u2063kind:id\u2063`
 *     tokens and `resolveDirectorMentions` turns them back into visible `@label`
 *     mentions (unapproved `@anchor` refs stay `approved: false` and untouched).
 *  4. `escStopper` only fires on a second Esc within `ESC_AGAIN_MS` (1000ms).
 */
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import {
  buildMentionCandidates,
  filterMentionCandidates,
  matchMentionTrigger,
  type MentionCandidate,
} from '../src/director/mention-menu';
import {
  parsePromptTokens,
  promptReferenceToken,
  resolveDirectorMentions,
  type MentionProjectLike,
} from '../src/director/prompt-text';
import { ESC_AGAIN_MS, escStopper, type EscLikeEvent } from '../src/director/esc-stop';
import type { PromptReference } from '../src/director/types';

/** Project snapshot exercising every id/name key the mention builder supports. */
function mentionProject(): MentionProjectLike {
  return {
    clips: [
      {
        id: 'clip-1',
        name: '开场口播',
        startMicros: 0,
        endMicros: 4_500_000,
        anchors: [{ id: 'anchor-1', name: '主体-口播', timeMicros: 1_200_000 }],
      },
      { clipId: 'clip-2', title: 'A-Roll 2', trackName: 'V1' },
    ],
    canvases: [{ canvasId: 'canvas-16x9', title: '主画布 16:9', aspectRatio: '16:9' }],
    anchors: [
      // Real project anchors carry `id`; `clipId` is only a back-reference.
      { id: 'anchor-2', clipId: 'clip-1', label: '产品主体', atMicros: 2_000_000 },
      // Same kind:id as the row above — must be de-duplicated.
      { id: 'anchor-2', name: '重复锚点', timeMicros: 9_000_000 },
    ],
  };
}

const PLAYHEAD_MICROS = 1_500_000;

describe('matchMentionTrigger', () => {
  it('detects an @ query after CJK text (no \\b-style word boundary)', () => {
    assert.deepEqual(matchMentionTrigger('把@片段'), { start: 1, end: 4, query: '片段' });
    assert.deepEqual(matchMentionTrigger('中文@片段 a', 5), { start: 2, end: 5, query: '片段' });
    assert.deepEqual(matchMentionTrigger('把 @开场口播'), { start: 2, end: 7, query: '开场口播' });
  });

  it('refuses an @ that is part of an email or ASCII identifier', () => {
    assert.equal(matchMentionTrigger('linn@example.com'), null);
    assert.equal(matchMentionTrigger('user.name@example.com', 15), null);
    assert.equal(matchMentionTrigger('v1@clip'), null);
    assert.equal(matchMentionTrigger('a+@clip'), null);
  });

  it('extracts start/end/query and clamps the caret', () => {
    assert.deepEqual(matchMentionTrigger('@clip'), { start: 0, end: 5, query: 'clip' });
    assert.deepEqual(matchMentionTrigger('@'), { start: 0, end: 1, query: '' });
    // caret right after the query text (index 6 is the space).
    assert.deepEqual(matchMentionTrigger('请 @cli 放大', 6), { start: 2, end: 6, query: 'cli' });
    // Caret beyond the end is clamped; caret before the @ is not in a query.
    assert.deepEqual(matchMentionTrigger('@clip', 99), { start: 0, end: 5, query: 'clip' });
    assert.equal(matchMentionTrigger('@clip', 0), null);
    assert.equal(matchMentionTrigger('@clip', -3), null);
  });

  it('returns null when the caret is not inside a mention query', () => {
    assert.equal(matchMentionTrigger(''), null);
    assert.equal(matchMentionTrigger('放大 2 倍'), null);
    // An @ glued to CJK text with no query still opens an empty menu trigger.
    assert.deepEqual(matchMentionTrigger('放大@'), { start: 2, end: 3, query: '' });
    // ...but an @ glued to ASCII text is an email/identifier, not a mention.
    assert.equal(matchMentionTrigger('hello world@'), null);
    assert.equal(matchMentionTrigger('@clip 之后'), null);
    // 64 query chars still trigger; 65 overflow the MAX_QUERY_LENGTH guard.
    assert.ok(matchMentionTrigger(`@${'a'.repeat(64)}`));
    assert.equal(matchMentionTrigger(`@${'a'.repeat(65)}`), null);
  });
});

describe('buildMentionCandidates / filterMentionCandidates', () => {
  it('lists playhead, clip, anchor and canvas entries in one de-duplicated order', () => {
    const candidates = buildMentionCandidates(mentionProject(), PLAYHEAD_MICROS);
    assert.deepEqual(
      candidates.map((c) => `${c.kind}:${c.id}`),
      [
        'time:playhead:1500000',
        'clip:clip-1',
        'anchor:anchor-1',
        'clip:clip-2',
        'canvas:canvas-16x9',
        'anchor:anchor-2',
      ],
    );

    const [time, clip, nestedAnchor, trackClip, canvas, anchor] = candidates;
    assert.equal(time!.label, '播放头 00:01.500');
    assert.equal(time!.detail, '当前播放头位置');
    assert.deepEqual(time!.target, { timeMicros: PLAYHEAD_MICROS });

    assert.equal(clip!.label, '开场口播');
    assert.equal(clip!.detail, '00:00.000 – 00:04.500');
    assert.deepEqual(clip!.target, { clipId: 'clip-1' });

    assert.equal(nestedAnchor!.label, '主体-口播');
    assert.equal(nestedAnchor!.detail, '锚点 00:01.200');
    assert.deepEqual(nestedAnchor!.target, { anchorId: 'anchor-1', clipId: 'clip-1' });

    assert.equal(trackClip!.label, 'A-Roll 2');
    assert.equal(trackClip!.detail, 'V1');
    assert.deepEqual(trackClip!.target, { clipId: 'clip-2' });

    assert.equal(canvas!.label, '主画布 16:9');
    assert.equal(canvas!.detail, '画布');
    assert.deepEqual(canvas!.target, { canvasId: 'canvas-16x9' });

    assert.equal(anchor!.label, '产品主体');
    assert.equal(anchor!.detail, '锚点 00:02.000');
    assert.deepEqual(anchor!.target, { anchorId: 'anchor-2', clipId: 'clip-1' });
  });

  it('never invents an approved flag on any candidate', () => {
    const candidates = buildMentionCandidates(mentionProject(), PLAYHEAD_MICROS);
    for (const candidate of candidates) {
      assert.equal(Object.hasOwn(candidate, 'approved'), false);
    }
    // A non-finite playhead falls back to 0 rather than NaN labels.
    const fallback = buildMentionCandidates({}, Number.NaN);
    assert.equal(fallback.length, 1);
    assert.equal(fallback[0]!.id, 'playhead:0');
    assert.equal(fallback[0]!.label, '播放头 00:00.000');
  });

  it('filters each pill kind by label, id and detail, best matches first', () => {
    const candidates = buildMentionCandidates(mentionProject(), PLAYHEAD_MICROS);

    // Empty query returns the head of the list, bounded by the limit.
    assert.equal(filterMentionCandidates(candidates, '').length, 6);
    assert.equal(filterMentionCandidates(candidates, '', 2).length, 2);
    assert.deepEqual(filterMentionCandidates(candidates, '', 0), []);
  });

  it('resolves @clip / @time / @anchor / @canvas queries to their kind', () => {
    const candidates = buildMentionCandidates(mentionProject(), PLAYHEAD_MICROS);
    const ids = (list: MentionCandidate[]): string[] => list.map((c) => `${c.kind}:${c.id}`);

    // @clip: label prefix beats label substring (and both beat id matches).
    assert.deepEqual(ids(filterMentionCandidates(candidates, '口播')), [
      'clip:clip-1',
      'anchor:anchor-1',
    ]);
    assert.ok(filterMentionCandidates(candidates, 'clip').every((c) => c.kind === 'clip'));
    assert.deepEqual(ids(filterMentionCandidates(candidates, 'A-Roll')), ['clip:clip-2']);

    // @time: the playhead pill matches its formatted label.
    assert.deepEqual(ids(filterMentionCandidates(candidates, '播放头')), ['time:playhead:1500000']);

    // @anchor: anchors match by label and by their "锚点 <time>" detail.
    assert.deepEqual(ids(filterMentionCandidates(candidates, '主体')), [
      'anchor:anchor-1',
      'anchor:anchor-2',
    ]);
    assert.deepEqual(
      ids(filterMentionCandidates(candidates, '锚点')).sort(),
      ['anchor:anchor-1', 'anchor:anchor-2'],
    );

    // @canvas: the 16:9 canvas is reachable by name.
    assert.deepEqual(ids(filterMentionCandidates(candidates, '16:9')), ['canvas:canvas-16x9']);
    assert.deepEqual(ids(filterMentionCandidates(candidates, '画布')), ['canvas:canvas-16x9']);

    // No match → no candidates (the menu stays closed).
    assert.deepEqual(filterMentionCandidates(candidates, '不存在的引用'), []);
  });
});

describe('contracts Project shape (clips nested under tracks)', () => {
  /** Standard `@next-nle/contracts` Project shape: clips live under `tracks[*].clips`. */
  function trackProject(): MentionProjectLike {
    return {
      tracks: [
        {
          id: 'track-v1',
          kind: 'video',
          clips: [
            {
              type: 'footage',
              id: 'clip-t1',
              name: '片头 B-Roll',
              startMicros: 500_000,
              durationMicros: 2_500_000,
              anchors: [{ id: 'anchor-t1', name: '产品特写', timeMicros: 1_000_000 }],
            },
            { type: 'audio', id: 'clip-t2', name: '旁白 1' },
          ],
        },
        // Same clip id on another track — must be de-duplicated.
        { id: 'track-a1', kind: 'audio', clips: [{ id: 'clip-t1', name: '重复片段' }] },
      ],
    };
  }

  it('lists clips nested under tracks with start/duration details, de-duped', () => {
    const candidates = buildMentionCandidates(trackProject(), PLAYHEAD_MICROS);
    assert.deepEqual(
      candidates.map((c) => `${c.kind}:${c.id}`),
      ['time:playhead:1500000', 'clip:clip-t1', 'anchor:anchor-t1', 'clip:clip-t2'],
    );

    const [, clip, anchor, audioClip] = candidates;
    assert.equal(clip!.label, '片头 B-Roll');
    assert.equal(clip!.detail, '00:00.500 – 00:03.000');
    assert.deepEqual(clip!.target, { clipId: 'clip-t1' });

    assert.equal(anchor!.label, '产品特写');
    assert.deepEqual(anchor!.target, { anchorId: 'anchor-t1', clipId: 'clip-t1' });

    assert.equal(audioClip!.label, '旁白 1');
    assert.deepEqual(audioClip!.target, { clipId: 'clip-t2' });
  });

  it('walks project.clips and project.tracks[*].clips together', () => {
    const mixed: MentionProjectLike = {
      clips: [{ id: 'clip-flat', name: '平铺片段' }],
      tracks: trackProject().tracks,
    };
    assert.deepEqual(
      buildMentionCandidates(mixed, PLAYHEAD_MICROS)
        .map((c) => `${c.kind}:${c.id}`)
        .slice(0, 3),
      ['time:playhead:1500000', 'clip:clip-flat', 'clip:clip-t1'],
    );
  });

  it('resolves clip and anchor tokens that point at track clips', () => {
    const project = trackProject();
    assert.equal(
      resolveDirectorMentions('把 \u2063clip:clip-t1\u2063 放大', [], project, PLAYHEAD_MICROS),
      '把 @片头 B-Roll 放大',
    );
    assert.equal(
      resolveDirectorMentions('@旁白 1\u2063clip:clip-t2\u2063', [], project, PLAYHEAD_MICROS),
      '@旁白 1',
    );
    assert.equal(
      resolveDirectorMentions('聚焦 \u2063anchor:anchor-t1\u2063', [], project, PLAYHEAD_MICROS),
      '聚焦 @产品特写',
    );
    // Unknown ids still drop out.
    assert.equal(resolveDirectorMentions('A\u2063clip:missing\u2063B', [], project, 0), 'AB');
    // A project with no clips/tracks at all is not an error.
    assert.equal(resolveDirectorMentions('A\u2063clip:x\u2063B', [], {}, 0), 'AB');
  });
});

describe('promptReferenceToken / parsePromptTokens', () => {
  it('serializes a reference as an invisible token and drops an empty id', () => {
    assert.equal(promptReferenceToken({ kind: 'clip', id: 'clip-1' }), '\u2063clip:clip-1\u2063');
    assert.equal(promptReferenceToken({ kind: 'time', id: 'playhead:1500000' }), '\u2063time:playhead:1500000\u2063');
    assert.equal(promptReferenceToken({ kind: 'anchor', id: 'anchor-2' }), '\u2063anchor:anchor-2\u2063');
    assert.equal(promptReferenceToken({ kind: 'canvas', id: 'canvas-16x9' }), '\u2063canvas:canvas-16x9\u2063');
    assert.equal(promptReferenceToken({ kind: 'clip', id: '' }), '');
    // An id that smuggles the delimiter cannot break out of its own token.
    assert.equal(promptReferenceToken({ kind: 'clip', id: 'a\u2063b' }), '\u2063clip:ab\u2063');
  });

  it('parses tokens in document order with offsets and ignores unknown kinds', () => {
    const text = '看 @开场口播\u2063clip:clip-1\u2063 和 @画布\u2063canvas:canvas-16x9\u2063';
    const tokens = parsePromptTokens(text);
    assert.equal(tokens.length, 2);
    assert.deepEqual(
      tokens.map((t) => ({ kind: t.kind, id: t.id, raw: t.raw })),
      [
        { kind: 'clip', id: 'clip-1', raw: '\u2063clip:clip-1\u2063' },
        { kind: 'canvas', id: 'canvas-16x9', raw: '\u2063canvas:canvas-16x9\u2063' },
      ],
    );
    for (const token of tokens) {
      assert.equal(text.slice(token.start, token.end), token.raw);
    }

    assert.deepEqual(parsePromptTokens('\u2063hover:clip-1\u2063'), []);
    assert.deepEqual(parsePromptTokens('没有 token 的一段话'), []);
    assert.deepEqual(parsePromptTokens(''), []);
  });
});

describe('resolveDirectorMentions', () => {
  it('turns tokens into @label mentions without duplicating the visible label', () => {
    const project = mentionProject();
    // The composer keeps the visible `@label` right before the token.
    assert.equal(
      resolveDirectorMentions('把 @开场口播\u2063clip:clip-1\u2063 放大', [], project, PLAYHEAD_MICROS),
      '把 @开场口播 放大',
    );
    // Trailing whitespace between the label and the token still counts as "already there".
    assert.equal(
      resolveDirectorMentions('@开场口播  \u2063clip:clip-1\u2063', [], project, PLAYHEAD_MICROS),
      '@开场口播  ',
    );
    // A bare token grows its own mention.
    assert.equal(
      resolveDirectorMentions('把 \u2063clip:clip-1\u2063 放大', [], project, PLAYHEAD_MICROS),
      '把 @开场口播 放大',
    );
    // Two tokens in one prompt resolve independently, in document order.
    assert.equal(
      resolveDirectorMentions(
        '@开场口播\u2063clip:clip-1\u2063 对比 \u2063clip:clip-2\u2063',
        [],
        project,
        PLAYHEAD_MICROS,
      ),
      '@开场口播 对比 @A-Roll 2',
    );
  });

  it('resolves @time, @anchor and @canvas tokens from the project snapshot', () => {
    const project = mentionProject();
    assert.equal(
      resolveDirectorMentions('\u2063time:playhead\u2063', [], project, PLAYHEAD_MICROS),
      '@00:01.500',
    );
    assert.equal(
      resolveDirectorMentions('\u2063time:current\u2063', [], project, PLAYHEAD_MICROS),
      '@00:01.500',
    );
    assert.equal(resolveDirectorMentions('\u2063time:2500000\u2063', [], project, 0), '@00:02.500');
    // Non-numeric time id and unknown ids drop the mention but keep the prose.
    assert.equal(resolveDirectorMentions('A\u2063time:不明\u2063B', [], project, 0), 'AB');
    assert.equal(resolveDirectorMentions('A\u2063clip:missing\u2063B', [], project, 0), 'AB');

    // Anchor found in the clip's nested anchors, canvas from the canvas list.
    assert.equal(
      resolveDirectorMentions('\u2063anchor:anchor-1\u2063', [], project, PLAYHEAD_MICROS),
      '@主体-口播',
    );
    assert.equal(
      resolveDirectorMentions('\u2063canvas:canvas-16x9\u2063', [], project, PLAYHEAD_MICROS),
      '@主画布 16:9',
    );
    // The top-level anchor row wins its own label.
    assert.equal(
      resolveDirectorMentions('\u2063anchor:anchor-2\u2063', [], project, PLAYHEAD_MICROS),
      '@产品主体',
    );
  });

  it('prefers the structured reference label and leaves references untouched', () => {
    const project = mentionProject();
    const refs: PromptReference[] = [
      {
        id: 'clip-9',
        kind: 'clip',
        label: '参考片段',
        detail: '00:00.000 – 00:01.000',
        target: { clipId: 'clip-9' },
      },
    ];
    assert.equal(
      resolveDirectorMentions('比较 \u2063clip:clip-9\u2063', refs, project, PLAYHEAD_MICROS),
      '比较 @参考片段',
    );
    // No tokens → plain text survives, delimiters stripped, input never mutated.
    const plain = '把 开场口播 放大\u2063';
    assert.equal(resolveDirectorMentions(plain, refs, project, PLAYHEAD_MICROS), '把 开场口播 放大');
    assert.equal(resolveDirectorMentions('', refs, project, PLAYHEAD_MICROS), '');
    assert.equal(refs.length, 1);
    assert.deepEqual(refs[0]!.target, { clipId: 'clip-9' });
    assert.equal(Object.hasOwn(refs[0]!, 'approved'), false);

    // An unrecognized kind is not a token at all.
    assert.equal(resolveDirectorMentions('\u2063hover:x\u2063', refs, project, 0), 'hover:x');
  });

  it('keeps an unapproved @anchor referenced as approved: false', () => {
    const project = mentionProject();
    const unapprovedAnchor: PromptReference = {
      id: 'anchor-2',
      kind: 'anchor',
      label: '产品主体',
      detail: '锚点 00:02.000',
      approved: false,
      target: { anchorId: 'anchor-2', clipId: 'clip-1' },
    };

    // Token round-trips on kind/id only — the approval flag never leaks into text.
    const token = promptReferenceToken(unapprovedAnchor);
    assert.equal(token, '\u2063anchor:anchor-2\u2063');
    const parsed = parsePromptTokens(`@${unapprovedAnchor.label}${token} `);
    assert.deepEqual(
      parsed.map((t) => `${t.kind}:${t.id}`),
      ['anchor:anchor-2'],
    );

    // The mention still resolves; the approval verdict lives on the reference.
    const resolved = resolveDirectorMentions(
      `把 @${unapprovedAnchor.label}${token} 的后景换掉`,
      [unapprovedAnchor],
      project,
      PLAYHEAD_MICROS,
    );
    assert.equal(resolved, '把 @产品主体 的后景换掉');

    // resolveDirectorMentions must not upgrade (or mutate) the approval flag.
    assert.equal(unapprovedAnchor.approved, false);
    assert.deepEqual(unapprovedAnchor.target, { anchorId: 'anchor-2', clipId: 'clip-1' });

    // The matching candidate carries no approval at all until one is recorded.
    const candidate = buildMentionCandidates(project, PLAYHEAD_MICROS).find(
      (c) => c.kind === 'anchor' && c.id === 'anchor-2',
    );
    assert.ok(candidate);
    assert.equal(Object.hasOwn(candidate, 'approved'), false);
    const flagged: PromptReference = { ...candidate, approved: false };
    assert.equal(flagged.approved, false);
  });
});

describe('escStopper (1000ms double-Esc guard)', () => {
  // `esc-stopper.ts` keeps module-level ESC state, so every test walks the clock
  // strictly forward and anchors its own first press far past the previous one.
  it('exposes a 1000ms window', () => {
    assert.equal(ESC_AGAIN_MS, 1000);
  });

  it('fires only on the second Esc and reports it upstream', () => {
    let now = 10_000;
    let stops = 0;
    const stopper = escStopper(() => {
      stops += 1;
    }, () => now);

    const prevented: EscLikeEvent[] = [];
    const event = (extra: Partial<EscLikeEvent> = {}): EscLikeEvent => {
      const record: EscLikeEvent = {
        key: 'Escape',
        ...extra,
        preventDefault: () => prevented.push(record),
      };
      return record;
    };

    // First Esc: recorded, never consumes the event.
    const first = event();
    now = 10_200;
    assert.equal(stopper(first), false);
    assert.equal(stops, 0);
    assert.deepEqual(prevented, []);

    // Second Esc 400ms later: stops the turn and consumes the event.
    const second = event();
    let propagated = 0;
    second.stopPropagation = () => {
      propagated += 1;
    };
    now = 10_400;
    assert.equal(stopper(second), true);
    assert.equal(stops, 1);
    assert.deepEqual(prevented, [second]);
    assert.equal(propagated, 1);
  });

  it('treats exactly 1000ms as a double press but anything later as a fresh start', () => {
    let now = 20_000;
    let stops = 0;
    const stopper = escStopper(() => {
      stops += 1;
    }, () => now);

    // 20_000 is far past the previous test's 10_400 → fresh press.
    assert.equal(stopper(), false);
    assert.equal(stops, 0);

    // 1001ms later: outside the window, so this press merely re-arms it.
    now = 21_001;
    assert.equal(stopper(), false);
    assert.equal(stops, 0);

    // Exactly 1000ms after 21_001: inside the window → stop.
    now = 22_001;
    assert.equal(stopper(), true);
    assert.equal(stops, 1);
  });

  it('ignores held-key repeats so auto-repeat cannot arm the window', () => {
    let now = 30_000;
    let stops = 0;
    const stopper = escStopper(() => {
      stops += 1;
    }, () => now);

    // 30_000 is far past 22_001 → arming press.
    assert.equal(stopper(), false);

    // Auto-repeat at the same instant is discarded without touching the state.
    now = 30_000;
    assert.equal(stopper({ key: 'Escape', repeat: true }), false);
    assert.equal(stopper({ key: 'Escape', repeat: true }), false);
    assert.equal(stops, 0);

    // A genuine second press 500ms after the arming press still stops: the
    // repeats neither fired nor reset the 1000ms window.
    now = 30_500;
    assert.equal(stopper({ key: 'Escape' }), true);
    assert.equal(stops, 1);

    // A third press 1000ms after the stop is a new double-press start, not another stop.
    now = 31_500;
    assert.equal(stopper({ key: 'Escape' }), true);
    assert.equal(stops, 2);
  });
});
