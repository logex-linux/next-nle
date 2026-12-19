# Pacing, Continuity & Live-Action Fusion

This guide governs how motion graphics fuse into real A-roll footage across cuts, frame rates, shutter blur, and color grading in `next-nle`.

## Continuity Reveal Patterns

Never drop a motion graphic onto a frame with a generic full-opacity pop. Match the reveal mechanism to the physical geometry already in the frame:

1. **Axis Wipe (Rule-Led Reveal)** — Extend a 1 px hairline rule first (`0.14–0.22 s`), then unmask typography vertically or horizontally off that edge. Ideal for `behind_subject` headlines and chapter lower thirds.
2. **Aperture / Vernier Lock** — Expand tick marks or bracket corners from the target center toward the final box width (`outExpo`), then resolve numerals from blurred/offset roll positions to exact values. Ideal for metrics and callouts.
3. **Spotlight Lift** — Fade volumetric light intensity up (`0.25–0.40 s`) while gently drifting background rings forward in Z so depth emerges behind the speaker before text appears. Ideal for WebGL hero reveals.
4. **Typewriter with Active Rail** — Advance characters deterministically by `t` with a glowing horizontal bar tracking the active line. Hold each line long enough for human reading speed before sliding to the next.

## Anchor-Led Camera & Focus Handoff

Every cut between two MG beats must preserve spatial continuity using approved `plate` anchors and continuous handoff state:

- **Shared Focus Vector**: Carry `focusX`, `focusY` (`0..1`), and `momentum` (`0..1`) from `handoffOut` of shot A to `handoffIn` of shot B.
- **Subject-Anchored Placement**: Read `ctx.subject?.tracking?.box ?? ctx.subject?.box` (normalized `0..1` coordinates) to keep compositions responsive to real movement:
  - `behind_subject` scenes center their horizontal typographic band or WebGL spotlight origin on the speaker's upper torso/head line (`centerY ≈ box.y + box.height * 0.28–0.36`), keeping outer words clear of the silhouette so both ends remain legible.
  - `above_subject` HUD panels place themselves on the wider open margin opposite `box.x + box.width * 0.5` in `16:9`, and inside the lower safe band in `9:16` / `1:1` so face and hands stay unobstructed.
- **Graceful Fallback When `ctx.subject === null`**: Always define clean composition defaults centered inside `ctx.safeRect` (upper-third for `behind_subject`, right-side/bottom-third for `above_subject`) so scenes render cleanly both with and without approved tracking truth.
- **Respect `breakBefore`**: When interpolating external tracking samples, never bridge a discontinuity flagged with `breakBefore: true`; hold or revert to the static approved box.

## Fast-Cut A-Roll Beat Pacing (24 / 30 / 60 fps)

Align every animation envelope to integer frame counts derived from `ctx.fps` (`numerator / denominator`) rather than ad-hoc floating seconds:

| Beat Type | 24 fps | 30 fps | 60 fps | Approx. Duration |
| --- | --- | --- | --- | --- |
| Anticipation dip | 3 f | 4 f | 7–8 f | `0.125 s` |
| Snappy entrance settle | 10–14 f | 12–18 f | 24–36 f | `0.42–0.60 s` |
| Micro kicker / rule wipe | 4–6 f | 5–8 f | 10–16 f | `0.18–0.26 s` |
| Cross-cut dissolve / relay | 10–12 f | 12–15 f | 24–30 f | `0.42–0.50 s` |
| Minimum readable title hold | 30 f | 36 f | 72 f | `1.20 s` |
| Clean exit sweep | 6–9 f | 8–11 f | 16–22 f | `0.26–0.36 s` |

### Frame-Rate Integrity Rules

- **Use integer microsecond math** when slicing clip-local timelines:
  ```js
  const frameUs = (1_000_000n * BigInt(ctx.fps.denominator)) / BigInt(ctx.fps.numerator);
  ```
- **24 fps (cinematic A-roll)**: Prefer bold entrances with 180° shutter motion blur (`samples: 8`); keep stagger intervals ≥ 2 frames (`0.083 s`) so individual characters stay distinct.
- **30 fps (creator / technical explainer)**: Tightest editorial cadence for `precision-ruler-metric` and `terminal-code-callout`; hold settled data for at least 1.5 s after the odometer lands.
- **60 fps (high-clarity UI / kinetic)**: Reduce spring amplitude slightly (`damping` +10–15%) so high temporal resolution feels crisp rather than jittery.

## Word-Level Sync

1. Pin every beat start to an exact ASR word boundary or `pauseIntervals` edge — never cut mid-syllable.
2. Time anticipation to begin `~0.10–0.14 s` before the keyword, so peak velocity or visual lock hits frame-accurately on the stressed vowel.
3. For numeric metrics (`precision-ruler-metric`), finish the odometer/vernier lock on the final syllable of the spoken number, not after the speaker moves on.
4. For code callouts (`terminal-code-callout`), highlight the line being discussed as soon as the speaker names that symbol or concept.
5. Exit cleanly during the trailing breath pause (`0.25–0.36 s` before the cut) or hand focus directly to the next shot.

## When to Enable Deterministic `motionBlur`

The offline Web Scene renderer supports deterministic sub-frame shutter accumulation (`webScene.motionBlur`):

```json
{
  "enabled": true,
  "samples": 8,
  "shutterAngle": 180
}
```

- **Valid bounds**: `samples` is an integer in `[2, 16]`; `shutterAngle` is a finite number in `[0, 360]`.
- **Enable (`samples: 8, shutterAngle: 180`) when**:
  - Fast spring-driven typography (`kinetic-spring-depth`) whips horizontally or vertically > 40 px per frame.
  - High-speed ruler needles, odometer reels, or parallax sweeps cross frame at 24 fps or 30 fps.
  - You want MG motion texture to match live-action camera shutter cadence (standard 180° cinema shutter).
- **Reduce (`samples: 4, shutterAngle: 120`) or disable (`enabled: false`) when**:
  - Frame contains dense small monospace code (`terminal-code-callout`) where sub-frame blending degrades legibility during fast scroll.
  - Rendering long 60 fps clips with slow camera drift where individual frames are already temporally smooth and render budget matters.
  - Rendering heavy WebGL shaders (`spotlight-parallax-stage`) during rapid draft iterations — verify keyframes with blur off, then enable for final export pass.

Note that sub-frame sampling evaluates `window.nleScene.frame(subTimeSeconds, ctx)` at deterministic microsecond offsets centered on each frame, so scene code MUST stay 100% pure in `t` with zero stateful frame counters.

## Fusing MG with Footage via `colorGrade` Presets

`project.colorGrade` applies non-destructive straight-RGBA film grading across the composited image so live-action plates and Web Scene graphics share unified highlight roll-off, contrast, black floor, and subtle film grain.

| Preset | Temp | Tint | Exp | Contrast | Sat | Highlights | Shadows | Fade | Vignette | Grain | Best Paired With |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| `clean_editorial` | `0` | `0` | `0.00` | `+5` | `-5` | `0` | `0` | `0` | `0` | `0` | crisp creator explainers, `precision-ruler-metric`, `terminal-code-callout` |
| `cine_warm` | `+15` | `-5` | `+0.10` | `+10` | `+5` | `-10` | `+10` | `5` | `15` | `10` | human storytelling, `kinetic-spring-depth` over daylight/tungsten rooms |
| `teal_orange` | `-10` | `+5` | `+0.05` | `+15` | `+15` | `-5` | `+5` | `5` | `20` | `12` | dynamic tech hooks, `spotlight-parallax-stage` with cool volumetric cones |
| `kodak_2383` | `+8` | `+2` | `+0.05` | `+12` | `+8` | `-8` | `+8` | `6` | `18` | `18` | flagship essays, documentary depth blends, warm ivory typography |
| `noir_mono` | `0` | `0` | `0.00` | `+20` | `-100` | `-5` | `+5` | `8` | `25` | `20` | high-contrast monochrome statements, typographic thesis openers |

> A `custom` preset starts from all-zero neutral sliders (`temperature: 0 … grain: 0`) so agents can specify exact values within schema bounds (`temperature`/`tint`/`contrast`/`saturation`/`highlights`/`shadows`: `-100..100`, `exposure`: `-2..2`, `fade`/`vignette`/`grain`: `0..100`).

### Fusion Hygiene Rules

- **Never bake heavy grain or vignette into a Web Scene itself** when `project.colorGrade` is active — let the single film grade pass fuse footage and graphics together cleanly.
- **Avoid pure `#FFFFFF` or pure `#000000` solids** inside scenes; use warm off-white (`#F4F1EA` / `#EDF1F5`) and deep charcoal translucent surfaces (`rgba(11, 15, 22, 0.78)`) so highlight roll-off and `fade` stay cohesive.
- **Check `behind_subject` opacity budget**: `crates/nle-media` rejects frames where `alpha >= 240` exceeds 45% of pixels (`BEHIND_SUBJECT_OPAQUE_BACKGROUND`). Target `< 25%` for DOM headlines and `< 20%` for WebGL parallax stages so the speaker plate dominates cleanly.
