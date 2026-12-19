# Disney's 12 Animation Principles for Deterministic NLE Motion

This guide translates the twelve classic animation principles into pure, stateless, frame-accurate functions built on `window.NLEMotion`. Every formula depends only on clip-local time `t` (in seconds) and the frozen render context `ctx` — zero internal state, zero frame-to-frame accumulation, zero wall-clock reads, and zero randomness outside `NLEMotion.prng(ctx.seed)`.

## `window.NLEMotion` API Reference

The offline Web Scene sandbox injects a frozen global `window.NLEMotion` before any scene script executes:

| Helper | Signature | Purpose |
| --- | --- | --- |
| `prng` | `prng(seed) => () => number` | Mulberry32 deterministic PRNG returning `[0, 1)`. Seed from `ctx.seed`. |
| `spring` | `spring(t, { stiffness, damping, mass, from, to, velocity })` | Closed-form damped harmonic oscillator (underdamped, critically damped, overdamped). Defaults: `stiffness: 180, damping: 18, mass: 1, from: 0, to: 1, velocity: 0`. |
| `ease` | `{ linear, inOutCubic, outCubic, outExpo, inOutExpo, outBack, anticipate }` | Normalized `[0, 1] -> R` easing curves for choreography and exits. |
| `clamp` | `clamp(v, lo, hi)` | Bounds numeric progress or pixel offsets. |
| `lerp` | `lerp(a, b, t)` | Linear interpolation between two scalars. |
| `remap` | `remap(v, inMin, inMax, outMin, outMax, clamped = true)` | Maps a time window or metric range to an output domain. |
| `stagger` | `stagger(t, index, step)` | Shifts time by `index * step` seconds for deterministic cascades. |

Never mutate objects across frames. Always compute the full pose directly from `t` (or integer micros `ctx.frameInClip * 1e6 * ctx.fps.denominator / ctx.fps.numerator`).

---

## The 12 Principles Mapped to `window.NLEMotion`

### 1. Squash & Stretch
Preserve visual area (`scaleX * scaleY ≈ 1`) when high-energy typography, chips, or cursors accelerate or settle. Keep restraint on live-action footage plates — **never** stretch real video frames; apply only to MG elements.

```js
// Brief vertical stretch during upward impulse, soft squash on landing
const vel = (NLEMotion.spring(t + 0.008, cfg) - NLEMotion.spring(t - 0.008, cfg)) / 0.016;
const stretch = NLEMotion.clamp(Math.abs(vel) * 0.018, 0, 0.08);
const scaleY = 1 + stretch;
const scaleX = 1 / scaleY;
```

- **Editorial headlines (`behind_subject`)**: cap distortion at `<= 0.04` so letterforms stay authoritative.
- **HUD ticks / cursors (`above_subject`)**: cap at `<= 0.12` for tactile snap.

### 2. Anticipation
Insert a brief reverse wind-up (`0.08–0.16 s`) immediately before a decisive move so the viewer's eye registers the launch point on A-roll.

```js
const anticT = NLEMotion.remap(t, 0, 0.14, 0, 1);
const launchT = NLEMotion.remap(t, 0.10, 0.65, 0, 1);
const dip = -18 * Math.sin(anticT * Math.PI) * (1 - NLEMotion.ease.outCubic(launchT));
const main = NLEMotion.spring(Math.max(0, t - 0.10), { stiffness: 260, damping: 20, mass: 1 });
```

Alternatively, use `NLEMotion.ease.anticipate(NLEMotion.remap(t, start, end, 0, 1))` for concise rule extensions and callout reveals. For beat-synced entries, start the anticipation dip 3–4 frames *before* the spoken keyword so the impact peaks on the exact syllable.

### 3. Staging
Direct the viewer to **one** focal idea per beat. In hybrid live-action shots, the speaker is always the primary stage:

- Place `behind_subject` headlines across the clean upper-mid wall behind the speaker's head/shoulders, keeping both ends readable outside `ctx.subject.box`.
- Place `above_subject` panels (rulers, terminals, callouts) opposite `ctx.subject.box` within `ctx.safeRect` so they never occlude face or hands.
- Dim secondary chrome (`opacity: 0.42–0.65`) when a primary metric or active code line takes focus.

### 4. Pose-to-Pose (Stateless Keyframes)
Author explicit named poses (`enter`, `hold`, `focus`, `exit`) as pure functions of `t`. Avoid frame-by-frame iterative integration ("straight-ahead"), which breaks random-access seeking and triple-order admission (`natural == A == B`).

```js
const enter = NLEMotion.spring(t - 0.08, { stiffness: 220, damping: 22 });
const exit = NLEMotion.ease.inOutCubic(NLEMotion.remap(t, dur - 0.36, dur - 0.04, 0, 1));
const y = NLEMotion.lerp(42, 0, enter) + NLEMotion.lerp(0, -28, exit);
const opacity = NLEMotion.clamp(enter * 1.6, 0, 1) * (1 - exit);
```

### 5. Follow-Through & Overlapping Action (Overshoot)
Drive primary containers with slightly stiffer springs and trailing accents (kickers, hairline rules, sublines, callout badges) with softer damping or staggered delays so parts settle out of phase.

| Layer | `stiffness` | `damping` | `mass` | Damping Ratio `ζ` | Feel |
| --- | --- | --- | --- | --- | --- |
| Primary display title | `240` | `20` | `1.0` | `0.65` | Crisp overshoot, editorial settle |
| Heavy HUD card / panel | `190` | `22` | `1.2` | `0.73` | Weighted, minimal bounce |
| Ruler cursor / needle | `320` | `24` | `0.9` | `0.71` | Instrument precision |
| Micro kicker / leader dot | `160` | `15` | `1.0` | `0.59` | Trailing flick |
| Critically damped lock | `250` | `31.6` | `1.0` | `1.00` | Zero overshoot (final data rest) |

Always double-check that an overshoot peak stays inside `ctx.safeRect` so admission never flags `WEB_SCENE_TEXT_OVERFLOW`.

### 6. Slow In & Slow Out
Match curve polarity to narrative energy:

- **Entrance (fast launch → slow settle)**: `NLEMotion.ease.outExpo`, `NLEMotion.ease.outCubic`, or underdamped `NLEMotion.spring`.
- **Camera / value glide (slow → fast → slow)**: `NLEMotion.ease.inOutCubic`, `NLEMotion.ease.inOutExpo`.
- **Exit (slow peel → fast depart)**: `1 - NLEMotion.ease.outCubic(1 - u)` or `NLEMotion.ease.inOutCubic(u)` biased past `u = 0.35`.

Never use linear interpolation for hero typography or panel slides; reserve `NLEMotion.ease.linear` strictly for continuous time-code progress bars, scrolling grids, and typewriter character indices.

### 7. Arcs
Natural mechanical and human motion sweeps along shallow curves, not rigid L-shaped corners. Combine `x` and `y` with a sine lift or phase-shifted progress:

```js
const p = NLEMotion.ease.outExpo(NLEMotion.remap(t, 0.1, 0.8, 0, 1));
const x = NLEMotion.lerp(startX, endX, p);
const arcLift = -Math.sin(p * Math.PI) * 24;
const y = NLEMotion.lerp(startY, endY, p) + arcLift;
```

In WebGL parallax stages (`spotlight-parallax-stage`), orbit rings and light cones along spherical arcs driven strictly by `t` and `ctx.seed`.

### 8. Secondary Action
Layer subtle supportive motion that reinforces the primary beat without competing for reading bandwidth:

- A hairline rule drawing horizontally to match a spring-entering title.
- Vernier sub-ticks gliding softly behind a primary metric odometer.
- Volumetric dust motes seeded via `NLEMotion.prng(ctx.seed)` drifting slowly along spotlight beams.
- An active-line highlight bar smoothly chasing the current typewriter line in a terminal callout.

Keep secondary opacity below `0.45` and secondary amplitude `< 15%` of the primary move.

### 9. Timing & Stagger
Calibrate tempo to frame rate and spoken cadence using `NLEMotion.stagger(t, index, step)`:

| Element Group | Recommended `step` | Example Total Sweep |
| --- | --- | --- |
| Headline words (3–6 words) | `0.055–0.085 s` | `0.22–0.42 s` |
| Short Latin chars (8–14 chars) | `0.022–0.036 s` | `0.20–0.45 s` |
| CJK glyphs (4–10 chars) | `0.035–0.055 s` | `0.18–0.44 s` |
| Ruler tick markers / badges | `0.015–0.028 s` | `0.18–0.35 s` |
| Terminal lines (4–8 lines) | `0.20–0.38 s` | `1.20–2.40 s` |

Stagger steps should align to multiples of 1–2 frames (`0.033 s` / `0.067 s` at 30 fps) to avoid uneven strobing between adjacent elements.

### 10. Exaggeration
Push contrast where it serves comprehension, never into gimmickry:

- Use scale contrast between headline (`3.5×–6×` kicker size) and hairline metadata (`12–16 px` mono equivalent).
- Briefly boost cursor velocity glow or rim luminance (`0.6 -> 1.0`) at the moment a metric crosses its target value.
- Pair `motionBlur: { enabled: true, samples: 8, shutterAngle: 180 }` when exaggerating speed on horizontal kinetic whips so the motion reads as optical cinema rather than stepped strobing.

### 11. Solid Drawing (Volume, Weight & Depth)
Establish credible three-dimensional space even in DOM and Canvas 2D scenes:

- Use subtle optical separation: 1 px inner luminous rim highlights, soft low-alpha ground contact gradients, and layered parallax ratios (`far: 0.25`, `mid: 0.6`, `foreground: 1.0`).
- In `precision-ruler-metric`, render metric flip digits with foreshortened vertical compression and top/bottom shading gradients matching a physical drum.
- In `spotlight-parallax-stage` (Three.js WebGL), orient translucent spotlight cones and architectural rings relative to `ctx.subject.box` so live-action speaker depth and 3D lighting share one vanishing horizon.

### 12. Appeal
High craft comes from restraint and polish:

- Limit each screen/frame to **one dominant dark surface, one crisp ink, one muted neutral, and at most one primary + one secondary accent** (≤ 6 distinct hues per frame).
- Keep tabular figures (`font-variant-numeric: tabular-nums`) on every odometer, ruler readout, and timestamp so width never jitters frame to frame.
- Give every scene a calm, legible settled frame (`hold` state) that reads cleanly as a still thumbnail or final freeze frame.
- Maintain transparent backgrounds (`alpha === 0` outside drawn elements) for every `behind_subject` scene so live-action footage breathes through.
