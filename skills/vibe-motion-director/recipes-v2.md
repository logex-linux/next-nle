# Web Scene Recipes v2 Reference

`packages/shot-library/web-scenes/` ships four standalone, deterministic Web Scene v2 recipes designed specifically for hybrid live-action (`虚实`) compositing. Each recipe is exported with typed metadata in `packages/shot-library/src/web-scene-recipes.ts` (`WEB_SCENE_RECIPES_V2`).

All four recipes satisfy:
- Single self-contained HTML file exposing `window.nleScene = { frame(t, ctx) }`.
- Zero external URLs, remote fonts, or CDN references (WebGL loads only the sandbox-vendored `/__nle/vendor/three.js`).
- Zero banned APIs (`Math.random`, `Date.now`, `new Date`, `performance.now`, `requestAnimationFrame`, timers, storage, network).
- Full responsive layout inside `ctx.safeRect` across `16:9`, `9:16`, and `1:1` with zero text overflow (`scrollWidth <= clientWidth`, `scrollHeight <= clientHeight`).
- Structured `[data-nle-id="..."]` override support (`text`, `color`, `opacity`, `scale`, `visible`, `x`, `y`, `fontSize`).

## Overview Matrix

| Recipe ID | File | `graphics` | Default `depthLayer` | Recommended `motionBlur` | `overrideKeys` |
| --- | --- | --- | --- | --- | --- |
| `kinetic-spring-depth` | `kinetic-spring-depth.html` | `dom` | `behind_subject` | `{ enabled: true, samples: 8, shutterAngle: 180 }` | `kicker`, `headline`, `subline` |
| `precision-ruler-metric` | `precision-ruler-metric.html` | `canvas2d` | `above_subject` | `null` (or `{ enabled: true, samples: 4, shutterAngle: 120 }`) | `label`, `value`, `unit`, `delta` |
| `spotlight-parallax-stage` | `spotlight-parallax-stage.html` | `webgl` | `behind_subject` | `null` (or `{ enabled: true, samples: 4, shutterAngle: 150 }` for export) | `caption`, `accent` |
| `terminal-code-callout` | `terminal-code-callout.html` | `canvas2d` | `above_subject` | `null` (keep sharp for small mono text) | `filename`, `code`, `callout` |

---

## 1. `kinetic-spring-depth`

**File**: `packages/shot-library/web-scenes/kinetic-spring-depth.html`
**Graphics**: `dom` | **Depth Layer**: `behind_subject` | **Motion Blur**: `{ enabled: true, samples: 8, shutterAngle: 180 }`

Oversized editorial kinetic headline spanning horizontally behind the speaker's head and shoulders. Uses `NLEMotion.spring` with a brief anticipation dip followed by a snappy underdamped overshoot settle, staggered word/character reveals, hairline editorial rule, kicker tag, and concise subline.

- **Alpha budget**: Strictly transparent canvas (`html, body { background: transparent }`); high-opacity pixels (`alpha >= 240`) stay well below `25%` of the frame.
- **Subject tracking**: Positions the horizontal band vertically across the upper-mid wall aligned to `ctx.subject.tracking.box` or `ctx.subject.box` (`centerY ≈ box.y + box.height * 0.30`). Falls back to a balanced upper-mid safe band when `ctx.subject === null`.
- **Orientation layout rules**:
  - `16:9`: Full-width horizontal band spanning `safeRect.width * 0.96`, single oversized headline line with wide breathing margin on both ends.
  - `9:16`: Slightly tighter letter-spacing and capped font size so headline fills `safeRect.width` cleanly above shoulders (allows controlled 2-line break on long copy without overflow).
  - `1:1`: Balanced centered upper-third band with proportional rule width and scaled kicker/subline hierarchy.
- **Props**: `{ kicker, headline, subline, accentColor, inkColor }`.
- **Override keys (`data-nle-id`)**: `kicker`, `headline`, `subline`.
- **Pair with `colorGrade`**: `cine_warm`, `kodak_2383`, or `noir_mono`.

---

## 2. `precision-ruler-metric`

**File**: `packages/shot-library/web-scenes/precision-ruler-metric.html`
**Graphics**: `canvas2d` | **Depth Layer**: `above_subject` | **Motion Blur**: optional `{ enabled: true, samples: 4, shutterAngle: 120 }`

High-DPI `<canvas>` precision vernier ruler instrument with animated sliding cursor, micro/major calibrated ticks, perspective flip/odometer metric digits, and live evolution progress bar inside a dark translucent frosted HUD panel (`rgba(11, 15, 22, 0.78)` with subtle luminous rim).

- **Subject avoidance**: Automatically places the panel in the clearest open region inside `ctx.safeRect`:
  - `16:9`: Opposite side of `ctx.subject.box` (left panel when speaker sits right of center, right panel otherwise).
  - `9:16`: Lower safe band spanning full `safeRect.width` below torso/gesture zone.
  - `1:1`: Lower-right or full lower safe band sized conservatively to protect speaker silhouette.
- **Visual architecture**: Canvas 2D draws the frosted card backing, vernier scale, major/minor ticks, luminous sliding needle, subtle specular rim, and segmented progress bar; real crisp DOM nodes render `label`, `value`, `unit`, and `delta` with tabular numerals so overrides apply natively and typography stays razor sharp.
- **Props**: `{ label, value, targetValue, startValue, unit, delta, min, max, accentColor }`.
- **Override keys (`data-nle-id`)**: `label`, `value`, `unit`, `delta`.
- **Pair with `colorGrade`**: `clean_editorial` or `teal_orange`.

---

## 3. `spotlight-parallax-stage`

**File**: `packages/shot-library/web-scenes/spotlight-parallax-stage.html`
**Graphics**: `webgl` | **Depth Layer**: `behind_subject` | **Motion Blur**: `null` for fast review; optional `{ enabled: true, samples: 4, shutterAngle: 150 }` for export

Volumetric Three.js r170 lighting stage loaded from the offline sandbox bundle (`/__nle/vendor/three.js`). Renders additive translucent volumetric spotlight cones, parallax floating architectural rings, subtle dust particles seeded by `NLEMotion.prng(ctx.seed)`, and a gentle perspective horizon grid orbiting behind the speaker center.

- **WebGL determinism & fallback**: Uses `new THREE.WebGLRenderer({ canvas, alpha: true, antialias: true, preserveDrawingBuffer: true })` with `renderer.setClearColor(0x000000, 0)` whenever `window.THREE` is present (software SwiftShader inside the sandbox). Includes a clean Canvas 2D fallback **only** when `typeof window.THREE === 'undefined'` for standalone preview outside the sandbox.
- **Alpha budget**: Transparent clear color + additive soft-falloff cones keep `alpha >= 240` pixels strictly `< 20%` of frame so live footage and masked speaker blend seamlessly.
- **Subject tracking**: Orbits spotlight apexes and architectural rings around `ctx.subject.tracking.box` / `ctx.subject.box` horizontal center, gently drifting vertically with `t`.
- **Orientation layout rules**:
  - `16:9`: Wide twin volumetric cones sweeping across frame, elliptical architectural rings, lower caption/accent rail inside `safeRect`.
  - `9:16`: Narrower vertical spotlight shafts framed behind upper torso, steeper camera FOV compensation so rings stay clear of side edges.
  - `1:1`: Centered symmetrical cone pair and tight radial ring stack aligned with square viewport aspect.
- **Props**: `{ caption, accent, primaryColor, secondaryColor, intensity }`.
- **Override keys (`data-nle-id`)**: `caption`, `accent`.
- **Pair with `colorGrade`**: `teal_orange`, `cine_warm`, or `kodak_2383`.

---

## 4. `terminal-code-callout`

**File**: `packages/shot-library/web-scenes/terminal-code-callout.html`
**Graphics**: `canvas2d` | **Depth Layer**: `above_subject` | **Motion Blur**: `null` (disable blur to keep monospace characters razor sharp)

High-contrast dark editorial terminal card rendered via high-DPI `<canvas>` with deterministic character-by-character typewriter reveal, clean syntax highlighting (keywords, strings, comments, numbers, punctuation), animated active-line focus bar, blinking deterministic cursor, and a crisp leader line anchoring toward `ctx.subject.box` / `ctx.subject.tracking.box` when present.

- **Subject avoidance & leader geometry**:
  - `16:9`: Anchors on the opposite margin from `ctx.subject.box` inside `ctx.safeRect` and routes an orthogonal elbow leader line with a pulsing anchor dot toward the speaker's pointing edge.
  - `9:16`: Anchors across the lower safe band with a subtle vertical leader tick pointing upward toward the subject center.
  - `1:1`: Compact lower safe card with tight line count and crisp header chrome.
- **Override synchronization**: Reads `ctx.overrides` for `filename`, `code`, and `callout` (supporting `text`, `color`, `opacity`, `scale`, `visible`, `x`, `y`, `fontSize`) while maintaining unique `[data-nle-id]` DOM nodes so both host admission and visual Canvas 2D rendering stay completely aligned.
- **Props**: `{ filename, code, callout, activeLine, accentColor, language }`.
- **Override keys (`data-nle-id`)**: `filename`, `code`, `callout`.
- **Pair with `colorGrade`**: `clean_editorial` or `teal_orange`.

---

## Admission Checklist for v2 Recipes

When staging a Web Scene v2 clip via `motion.webscene.render` → `media.cache.ingest`:

1. Set `clip.webScene.graphics` to match the recipe (`dom`, `canvas2d`, or `webgl`).
2. Set `clip.depthLayer` explicitly (`behind_subject` for `kinetic-spring-depth` and `spotlight-parallax-stage`; `above_subject` for `precision-ruler-metric` and `terminal-code-callout`).
3. Pass `clip.webScene.motionBlur` only when desired (integer `samples` in `2..16`, finite `shutterAngle` in `0..360`).
4. Verify zero `WEB_SCENE_NONDETERMINISTIC`, `WEB_SCENE_NETWORK_BLOCKED`, `WEB_SCENE_CONSOLE_ERROR`, `WEB_SCENE_TEXT_OVERFLOW`, and (for `behind_subject`) zero `BEHIND_SUBJECT_OPAQUE_BACKGROUND` failures across every target canvas (`16:9`, `9:16`, `1:1`).
