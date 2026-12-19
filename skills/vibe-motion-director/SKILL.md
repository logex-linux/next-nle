---
name: vibe-motion-director
description: Direct deterministic Vibe Motion shot selection, continuous handoff, Web Scene admission, hybrid live-action/Web Scene composition, and evidence-based QC for next-nle.
---

> Adapted in part from OpenFilm (MIT License, Copyright (c) 2026 OpenFilm contributors); see THIRD_PARTY_NOTICES.md.

# Vibe Motion Director

Use this workflow when an external coding agent must plan, generate, compose or verify
motion graphics inside next-nle. It covers three surfaces:

1. **Shot templates** — the 13 deterministic shots in `packages/shot-library/shot-library.json`.
2. **Web Scenes** — single-file, sandboxed HTML scenes that render through the native
   admission path.
3. **Hybrid live-action (虚实)** — live footage plus motion graphics orchestrated in one
   atomic package, with depth layers, subject tracking and plate-domain QC evidence.

Everything here is deterministic by construction: the same inputs must always produce the
same bytes. Contract version `1.3.0` gates every v1.3 field (`webScene`, `overrides`,
`evidenceDomain`, `admissionId`, `waveform`, `hybrid_aroll_package`); older surfaces reject
them with `UNSUPPORTED` instead of silently ignoring or degrading them.

## Non-negotiables

1. Select a shot from `packages/shot-library/shot-library.json` before inventing a new
   composition. A Web Scene is not a template shot: it has its own adapter and its own
   admission path.
2. Treat `frame + fps + props + viewport + seed + handoff` as the complete render input.
   For a Web Scene the complete input is
   `scene bytes + canvas + fps + duration + seed + props + overrides + depthLayer + approved anchors`.
3. Never call `Math.random()`, `Date.now()`, `new Date()`, `performance.now()` or read the
   system clock during rendering — in a template or in a Web Scene.
4. Preserve continuous spatial state between shots. A handoff transfers focus, momentum,
   and relevant layer state; it never resets the stage.
5. Use the same render entry for preview, single-frame inspection, and final export.
6. Produce quality evidence before claiming completion. A claim without a hash, a receipt or
   an admission pass is not evidence.
7. `clip.depthLayer` is the single compositing authority. A template's `props.depthLayer`
   is only a composition variant of that template.
8. Anchors are approved by an explicit human review (`anchors.review`). Never auto-approve,
   never rewrite the raw observation, never treat an unapproved anchor as evidence.
9. Never bypass the Web Scene admission path (`motion.webscene.render` →
   `media.cache.ingest` with `admissionId`).
10. Do not report a result you did not observe. If a gate was not run, say so.

## Director Iron Rules & Mandatory 6-Step Workflow

These sit on top of the non-negotiables above. They bind every hybrid live-action package and
every Web Scene, and they are checked before export rather than after it.

### Five iron rules

1. **Serve the content, not the component.** Motion exists to visualise what the voice-over is
   already saying: the moment a timestamp lands, the number it names, the instant a comparison
   flips. A template that plays beautifully while the narration says something else is a
   defect, not a flourish.
2. **One visual language runs the whole film.** One typeface family, one palette, one motion
   temperament, one layout system, held from the first beat to the last. Swapping look per beat
   — a new card style, a new easing feel, a new accent colour — reads as a stitched-together
   template kit and is rejected.
3. **Depth layers serve the composition.** A `behind_subject` type layer is a full-bleed,
   oversized line with breathing room, crossing the empty wall behind the speaker's head and
   shoulders. Both ends stay completely readable: the head never eats the line into a fragment.
4. **Word-level sync between picture and sound.** Every clip in and out lands on a complete
   sentence — never half a character, never mid-word, never a hard cut inside a syllable. A
   visual element appears on the exact frame its keyword is spoken, not a beat early and not
   "around then".
5. **Respect the live footage absolutely.** Never stretch or squash real picture
   non-uniformly. When there is no actual referent object or gesture, never draw a frame around
   empty wall or thin air. Never ship English dev jargon, internal scaffolding or template
   placeholders as on-screen copy — `REAL-TIME`, `01/05`, `系统反应` are all defects.

### Mandatory 6-step workflow

Run these in order. Steps 1–3 produce the plan, steps 4–5 produce the surface, and step 6 is the
only one allowed to emit the full deliverable.

1. **Run ASR first.** Transcribe the take and keep the word-level timestamps. No timing is
   guessed, remembered or eyeballed from a waveform.
2. **Find the sentence boundaries.** Pick clip start and end on complete sentence heads and
   tails from step 1, so nothing is cut mid-word or mid-phrase.
3. **Write the Beat Sheet.** One row per beat: seconds / timecode ↔ spoken keyword ↔ on-screen
   motion. Every beat names the word it is pinned to and the exact frame that word is spoken.
4. **Design one unified `window.nleScene`.** Build the whole film in a single scene under the
   single visual language of rule 2. Nothing requires you to use every built-in template —
   compose the beats the narration needs and leave the rest unused.
5. **Render 3–4 keyframe stills first.** Full-resolution composites, at the frames that matter
   most, then review them yourself for composition, depth layering and contrast against the
   plate before any export.
6. **Export the full film only after that review is clean.** A keyframe pass that was not run,
   or a defect found in it and left unfixed, blocks the export.

## Shot inventory (13 shots)

Pick by narrative role first, then tags. Every shot supports `16:9`, `9:16` and `1:1`.

| Shot ID | Role | Use it for |
| --- | --- | --- |
| `hero-kinetic-title` | hook | Opening typographic statement; carries focus forward. |
| `ui-code-spotlight` | input | Product UI / code with a spotlighted region. |
| `causal-system-flow` | action | Cause → effect chains, pipeline diagrams. |
| `continuous-timeline-compare` | response | Evolution over time, or before/after panels. |
| `split-screen-compare` | action | Two panes proving a change; old items struck through as new ones check in. |
| `metric-evolution-card` | result | A single hero metric counting to its settled value. |
| `key-data-checklist` | callout | 1–4 KPI rows; figures count up in reading order, card divides exactly. |
| `chapter-transition-band` | handoff | Section break: band grows from its leading edge, section rail, next-chapter chip. |
| `aroll-smart-callout` | callout | Annotation over live footage (alpha overlay). |
| `speaker-lower-third` | callout | Name strap + chapter progress (alpha overlay). |
| `hero-closing-frame` | result | End card; the final freeze must be complete and centered. |
| `focus-handoff-bridge` | handoff | Pure carrier between beats: focus travels, parallax drifts. |
| `kinetic-hook-card` | hook | M0 starter kept for fixture compatibility; prefer `hero-kinetic-title`. |

Three shots carry the v1.3 depth/tracking surface — `hero-kinetic-title`,
`aroll-smart-callout`, `speaker-lower-third` — through the optional props `depthLayer`
and `tracking`. Their old default props (no new fields) must keep their exact RGBA,
determinant and MgKey bytes.

## Web Scene v2 recipes (`packages/shot-library/web-scenes/`)

Four clean-room standalone Web Scene recipes complement the 13 template shots for hybrid
live-action (`虚实`) fusion. Metadata and defaults are exported from
`packages/shot-library/src/web-scene-recipes.ts` (`WEB_SCENE_RECIPES_V2`).

| Recipe ID | `graphics` | Default `depthLayer` | Recommended `motionBlur` | Use it for |
| --- | --- | --- | --- | --- |
| `kinetic-spring-depth` | `dom` | `behind_subject` | `{ enabled: true, samples: 8, shutterAngle: 180 }` | Oversized spring-driven editorial headline passing behind the speaker's head/shoulders. |
| `precision-ruler-metric` | `canvas2d` | `above_subject` | optional (`samples: 4, shutterAngle: 120`) | Frosted HUD vernier ruler, odometer metric readout, and live progress bar avoiding the speaker. |
| `spotlight-parallax-stage` | `webgl` | `behind_subject` | optional on export (`samples: 4, shutterAngle: 150`) | Volumetric Three.js spotlight cones, parallax rings, and horizon grid orbiting behind the speaker. |
| `terminal-code-callout` | `canvas2d` | `above_subject` | `null` (keep sharp for mono text) | High-contrast code terminal card with deterministic typewriter, syntax highlight, and leader line. |

## Film `colorGrade` presets (`project.colorGrade`)

Fuse live-action plates and motion graphics under one non-destructive straight-RGBA grade
(`clean_editorial`, `cine_warm`, `teal_orange`, `kodak_2383`, `noir_mono`, or `custom`):

- `clean_editorial` — neutral contrast lift (`+5`) and gentle desaturation (`-5`) for crisp HUDs and code explainers.
- `cine_warm` — warm tungsten balance (`+15` temp, `-10` highlights, `+10` grain) for creator A-roll and behind-subject headlines.
- `teal_orange` — cool/warm separation (`-10` temp, `+15` contrast, `+15` saturation, `20` vignette) for tech hooks and WebGL spotlight stages.
- `kodak_2383` — balanced film print warmth (`+8` temp, `+12` contrast, `6` fade, `18` grain) for flagship essays.
- `noir_mono` — monochrome high contrast (`-100` saturation, `+20` contrast, `25` vignette, `20` grain) for thesis statements.

See [pacing-continuity.md](pacing-continuity.md) for exact slider defaults and shutter blur pairings.

## Director aesthetics and rhythm

These are executable rules, not taste notes. They were adapted from the upstream skill set
named in the file header; all numbers below are the ones this repository checks.

### Composition: layers and tracks

- **Track order is stacking order.** `project.tracks` is ordered: a track earlier in the
  list composites above a later one. Composite depth is: background footage →
  `behind_subject` MG → masked subject foreground → `above_subject` MG.
- **Same kind, same track.** Titles with titles, callouts with callouts, footage with
  footage, sound with sound. A track that is free at that time and already holds clips of
  the same kind is where a new clip goes.
- **Add a track only to layer.** A new track is justified only when a clip must sit over or
  under a clip that is already there at that time. Never leave an empty track.
- **Respect the human's locks.** A `locked` track is not yours to change; a `muted` track
  contributes nothing; hidden content is not "almost there".
- **Two clips overlap only when they must both be seen.** A shot that follows another goes
  end to end on one track; a cut is each shot's way in and out on that same track.

### Typography and spacing

- **Line height**: titles ≈ `1.15` (`display` face defaults are `1.04` Latin / `1.2` CJK in
  the shared text engine; use `1.15` as the working target for mixed-script titles).
  Body copy ≈ `1.36` Latin / `1.58` CJK. Do not squeeze below those defaults to win space.
- **Letter spacing**: ≈ `.02em` for body text and CJK (`0.02`), tight tracking (`-0.022`)
  only for large display Latin. Tracking is a function of size, never a per-frame wobble.
- **Safe margins**: every text box and every focal element stays inside `safeRect` derived
  from the canvas `safeArea`. `safeRect` is also handed to a Web Scene as `ctx.safeRect`.
- **One line, one thought.** A single-line title has a character ceiling derived from its
  box width and font size; when the text does not fit, call `fitText(text, style, { maxWidth,
  maxHeight, maxLines, minSize, balance })` and let it **shrink** the size (14-step
  deterministic bisection) instead of cropping. If even `minSize` does not fit, the block
  reports `overflow: true` — that is a QC failure, not something to ship.
- **Body copy**: cap at 3 lines and never let a paragraph become the composition. More than
  3 lines means the copy is wrong, not the box.
- **Never generate visible text from `::before` / `::after`.** A Web Scene with pseudo-element
  text fails admission; text must be a real DOM node so overrides and overflow checks can see it.

### Motion curves and momentum

| Motion | Curve |
| --- | --- |
| Entrance | `cubic-bezier(.2, .8, .2, 1)` |
| Exit | `cubic-bezier(.6, 0, .8, .2)` |
| Standard / neutral easing | `cubic-bezier(.42, 0, .58, 1)` |

- An entrance settles, an exit accelerates away; never reuse the entrance curve for an exit.
- `momentum` (0–1) sets the carry length: near `1` shortens the carry to ~`0.42 s`, near
  `0` stretches it to ~`0.75 s`. High momentum suits a band or pill travelling across frame;
  low momentum suits a heavy hero settling.
- Motion is applied with `translate` / `scale` / `rotate` about the element's own box; never
  animate `transform`, `left` or `top` to fake movement.
- In a Web Scene, CSS animations and transitions are pinned to the sampled time: the host
  pauses every animation from `document.getAnimations()` and sets `currentTime = t * 1000`,
  and transitions are disabled. A CSS animation that would run on its own is not motion, it
  is a determinism bug.

### Pacing and duration

- **Default shot length** comes from the shot's `renderHints.defaultDurationMicros` (library
  values: `2.0 s` for `focus-handoff-bridge` / `kinetic-hook-card`, `3.0 s` for
  `chapter-transition-band`, `3.6 s` for `hero-kinetic-title`, up to `6.0 s` for the
  comparison and flow shots). Do not hand-write a duration outside the shot's own hint
  without recording why.
- **Cut on pauses.** Silence and pause boundaries from the audio analysis are the beat
  boundaries. A title lands on the first frame after a pause, not in the middle of a phrase.
  `hybrid_aroll_package` accepts `pauseIntervals` for exactly this: the beat map splits the
  title / callout / transition segments on pause boundaries instead of fixed percentages.
- **Cross a cut with a shared focus, not a reset.** A dissolve of ~`0.5 s` over a shared
  focus point reads as one continuous shot; a hard cut that restarts the stage reads as a
  new deck. When the second shot is on its own track, the incoming part starts where the
  dissolve begins and fades in over the outgoing shot's tail — that is a transition, not an
  overlap by accident.
- **Energy levels.** Entrance and hook shots carry the highest energy (fast, high momentum);
  proof and data shots slow down (longer hold, low momentum); a handoff shot is a carrier
  and must not introduce a new focal idea.
- **Loops.** A looping background or a repeated element must be periodic over the clip's own
  duration: the last frame of the loop and the first frame must agree, or the loop jumps.

### Review pass (before claiming a shot is done)

Look at the actual rendered frames and check, in order:

- **Black frames / white flashes** — a frame that is entirely background, or a brightness spike
  between two adjacent frames.
- **Still frames / skipped frames** — a stretch with no visual change where motion was
  intended, or a jump that skips an intended key position.
- **Text truncation** — any `fitText` block with `overflow: true`, any clipped line, any
  ellipsis where the full text was meant to be read.
- **Safe area** — anything (text, accent, callout, tracked box) outside `safeRect`.
- **Beat alignment (卡点)** — a title, a number or a transition that lands off the pause
  boundary it was cut to.
- **Continuity** — the cut reads as one move, not as two.

## Continuous handoff authoring

`handoffOut` of shot A becomes `handoffIn` of shot B. Never hand-author a reset.

1. **Carry the descriptor, not just the numbers.** B's `handoff.outgoing` must name A
   (`shotId`, A's validated `props`, `seed`, `durationInFrames`, `fps`). Without it the
   incoming shot cannot render A's settled frame as an exiting layer, and the cut reads as a
   stage reset.
2. **Relay, do not re-enter.** Each shot morphs the incoming focus rect into its own hero.
   Keep `focusX/focusY` inside `0..1`; a value outside that window puts the entrance focus
   off-screen.
3. **Momentum sets the carry length.** `momentum` near 1 shortens the carry to ~0.42 s; near
   0 it stretches to ~0.75 s.
4. **Drift accumulates.** `stageX/stageY` are responsive units added across the chain; return
   them to ~0 over 3–4 shots or the field walks off.
5. **Check the seam in the workbench.** Select the later MG clip and toggle **Handoff 过渡**
   in the viewer: it shows three frames each side of the cut rendered through the shared
   entry, plus a continuity verdict. Click any thumbnail to seek.

A shot that must *not* inherit (a hard chapter break into a new scene) sets
`continuity.resetPolicy` explicitly and records why in the plan — the QC gate still expects a
deliberate decision, not an accident.

## Web Scene specification

A Web Scene is **one self-contained HTML file** that draws the whole picture from `t`.

```html
<script>
window.nleScene = {
  frame(t, ctx) { /* draw the whole picture at t (clip-local seconds) */ },
  ready: loadEverything(),   // optional Promise: drawing starts after it settles
  durationSeconds: 6,        // optional: the scene's own length, in seconds
};
</script>
```

**The one rule: the picture depends only on `t` (and the frozen context).** The same `t`
always draws the same bytes, whatever was drawn before and in whatever order.

### `ctx` — frozen, read-only

`frame(t, ctx)` receives a deep-frozen context; writing to it is an error, not an option.
Fields: `width`, `height`, `fps` (`{numerator, denominator}`), `orientation`, `frameInClip`,
`timeMicros` (clip-local integer microseconds), `timeSeconds`, `durationMicros`,
`safeArea` (`{top, right, bottom, left}` normalized), `safeRect` (`{x, y, width, height}` in
scene pixels), `seed`, `props`, `overrides`, `depthLayer`, `subject`. The context also
carries `tracking`, `approvedAnchors`, `clipStartMicros` and `sceneSha256` for scenes that
follow the subject.

### Content and sandbox rules

- **Graphics modes (`webScene.graphics`).** Default `"dom"` permits DOM and SVG only and
  rejects `canvas`, `video`, `audio`, `iframe`, `object`, `embed` with
  `WEB_SCENE_UNSUPPORTED_CONTENT`. `"canvas2d"` permits 2D `<canvas>`. `"webgl"` permits
  software-rasterized WebGL (SwiftShader/llvmpipe) and serves the vendored offline Three.js
  r170 bundle at `/__nle/vendor/three.js`. Deterministic sub-frame shutter blur is enabled
  per clip via `webScene.motionBlur` (`samples: 2..16`, `shutterAngle: 0..360`).
- **No external references.** No remote script, stylesheet, font, image or `@import` (the
  sole allowed non-inline script is `/__nle/vendor/three.js` when `graphics: "webgl"`).
  Images and fonts are inline `data:` URIs (or `blob:` for images generated in-document).
  A scene is one file; if it needs a second file it is not a Web Scene.
- **No generated text.** `::before` / `::after` may draw shapes, never text.
- **Serving**: the renderer reads the file through the confined project-relative `.html`
  path, hands the bytes to the helper over stdin, and the helper serves exactly that one
  document from a `127.0.0.1` random port (everything else is 404 and recorded). Chrome runs
  with a throwaway profile, a cleaned environment, `--host-resolver-rules="MAP * ~NOTFOUND,
  EXCLUDE 127.0.0.1"`, a black-holed proxy and `--disable-background-networking
  --no-first-run --disable-extensions`.
- **CSP**: `default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline';
  img-src data: blob:; font-src data:; connect-src 'none'; media-src 'none'; frame-src
  'none'; object-src 'none'; base-uri 'none'; form-action 'none'`.
- **Every request is intercepted.** CDP `Fetch` aborts anything that is not the single
  document URL and records it in `blockedRequests`; a non-empty list fails admission with
  `WEB_SCENE_NETWORK_BLOCKED`.
- **Limits** (checked before launch): single frame ≤ `3840×2160`, frame count ≤ `600`,
  `width * height * 4 * frameCount ≤ 1 GiB`, helper timeout `120 s`, stdout ≤ 2 MiB, stderr
  ≤ 256 KiB. Over the limit is a failure, not a slow render.

### Forbidden APIs

The harness is injected before any page script runs. Calling any of these records a
violation and fails admission with `WEB_SCENE_NONDETERMINISTIC`:

`Date.now`, `new Date()`, `performance.now`, `Math.random`, `crypto.getRandomValues`,
`requestAnimationFrame`, `setTimeout` / `setInterval` / `setImmediate`, `queueMicrotask`,
`fetch` / `XMLHttpRequest` / `WebSocket` / `EventSource` / `navigator.sendBeacon`,
`Worker` / `SharedWorker`, `window.open`, `localStorage` / `sessionStorage`.

Randomness comes from `ctx.seed`; time comes from `t`, `ctx.frameInClip` or
`ctx.timeMicros`. Compute microseconds as an exact integer
(`ctx.frameInClip * 1e6 * denominator / numerator`), never `Math.floor(ctx.timeSeconds * 1e6)`.

CSS animations and transitions are clamped to `t`: after `frame(t, ctx)` returns, every
`document.getAnimations()` entry is paused and its `currentTime` set to `t * 1000`;
transitions are disabled.

### Overrides

`overrides` is the human's edit surface that does not touch the scene file.

- `target: "scene"` addresses exactly one node by its `data-nle-id`. The id must be unique
  in the document; a missing or duplicated node fails admission with
  `WEB_SCENE_OVERRIDE_INVALID`.
- Allowed properties: `value`, `text`, `x`, `y`, `width`, `height`, `fontSize`, `color`,
  `opacity`, `rotation`, `scale`, `visible`. `color` is restricted to safe CSS color
  characters (≤ 64 chars); `text` is written as `textContent` only — never as markup.
- Entries apply in array order. Uniqueness of `(target, key, property)` is enforced.
- `target: "template"` may patch a declared top-level shot prop, but never `depthLayer`,
  `tracking` or `adaptive` — those are structural. The merged props must still pass the
  shot's `propsSchema`.
- Overrides persist on the clip. Re-orchestration updates managed props and never touches
  `/overrides`.

### Admission: the four checks

`motion.webscene.render` renders every frame in natural order into staging (recording each
frame's RGBA SHA-256), then re-renders up to 6 evenly sampled times (first/middle/last
always included) in two guaranteed-different deterministic orders (A: rotated, B: reversed;
1–2 frame scenes repeat both rounds) and requires `natural == A == B` byte-for-byte at every
sample. In addition:

| Check | Fails with |
| --- | --- |
| Natural order + A + B triple byte-identical | `WEB_SCENE_NONDETERMINISTIC` |
| Zero console / script / resource errors | `WEB_SCENE_CONSOLE_ERROR`, `WEB_SCENE_RESOURCE_MISSING` |
| Every `@font-face` loaded and every image decoded | `WEB_SCENE_RESOURCE_MISSING` |
| No text overflow / boundary clipping (any visible text node outside the viewport or its overflow-hidden ancestor, or element scroll overflow) | `WEB_SCENE_TEXT_OVERFLOW` |

Other codes you will meet: `WEB_SCENE_NETWORK_BLOCKED`, `WEB_SCENE_UNSUPPORTED_CONTENT`,
`WEB_SCENE_PATH_DENIED`, `WEB_SCENE_OVERRIDE_INVALID`, `WEB_SCENE_INVALID`,
`WEB_SCENE_INVALID_INPUT`, `WEB_SCENE_INVALID_TIME`, `WEB_SCENE_ORIENTATION_UNSUPPORTED`,
`WEB_SCENE_ANCHOR_INVALID`, `WEB_SCENE_TIMEOUT`, `WEB_SCENE_UNAVAILABLE`,
`WEB_SCENE_ADMISSION_REQUIRED`, `WEB_SCENE_ADMISSION_STALE`.

What admission proves, and what it does not: it proves the sampled times are byte-identical
across render orders, that forbidden APIs were never called, that live animation is off, and
that every frame passed the resource / overflow / font checks. It does **not** claim a
mathematical proof over unsampled times. Never describe it as more than that.

### Render → cache binding

A Web Scene clip may not be ingested directly. The only path is:

```
motion.webscene.render  (v1.3)
  → opaque one-time admissionId (bound to service instance, projectId, revision, clipId,
    canvasId, variantId, scene path + sha256, contextHash, overridesHash, MgKey, locator,
    sourceHash, frameCount and every frame's RGBA hash)
media.cache.ingest  (with admissionId)
  → verifies every bound field, consumes the id once, bakes frames
```

A missing or expired id is `WEB_SCENE_ADMISSION_REQUIRED`; a mismatched field (revision
moved, scene edited, overrides changed, wrong canvas) is `WEB_SCENE_ADMISSION_STALE`.
`MgKey` carries `webScene: { path, sha256, contextHash, overridesHash }`; `contextHash`
covers canvas/fps/duration/seed/props/overrides/depthLayer, the approved subject anchor set
(id/bbox/interval/source, or null when nothing is approved) and the derived tracking.
`snapshot_variant` recomputes all three hashes and returns `MG_CACHE_STALE` on mismatch
rather than rendering old truth.

`clip.depthLayer` is the compositing authority (`above_subject` by default,
`behind_subject` composites before the subject matte and is excluded from subject-occlusion
QC); a template's `props.depthLayer` only selects a composition variant inside that template.

Director QC and audit treat a `webScene` clip as its own adapter: they consume the native
admission / bake evidence and show blocked / unsupported while a canvas is not ready. They
never render a Web Scene through the template path and never report a pass they did not
measure.

## Hybrid live-action director (虚实导演)

### 1. Plate evidence domain

Approval for live-action work is taken on the **plate** — the footage without motion
graphics:

- Run `perception.runs.analyze` with `evidenceDomain: "plate"`. The run's
  `inputFingerprint` binds to the plate identity (assets, timebase, canvas, variant, non-MG
  tracks and their rendered frame hashes) and renders through the same base composite as
  `render_depth_layers`.
- Each target canvas gets its own run and its own anchor: 16:9 and 9:16 never share an
  anchor id. `evidenceDomain` defaults to `"picture"`; old runs keep their exact semantics
  and fingerprints.
- Because approval is bound to the plate, adding a `behind_subject` title afterwards does not
  invalidate it — while any change to the plate bytes, canvas or variant, or an anchor from
  another canvas, fails closed.

### 2. Explicit approval

`anchors.review` (`{ anchorId, status: "approved" | "rejected", actor, rationale? }`) is the
only way an anchor becomes approved. It is a human act:

- Never auto-approve, never approve on the human's behalf, never write raw observations.
- `anchors.override` only forwards reviewable fields (`label`, `startMicros`, …) and still
  goes through the review path.
- If nothing is approved for a canvas, say so and stop; do not substitute a guess.

### 3. One-key orchestration: `hybrid_aroll_package`

`motion.composite.compile` with `recipe.type = "hybrid_aroll_package"`:

```json
{
  "type": "hybrid_aroll_package",
  "packageId": "…",
  "footageClipId": "…",
  "startMicros": "…",
  "durationMicros": "…",
  "title": "…",
  "callout": { "label": "…", "detail": "…" },
  "approvedAnchors": [
    { "canvasId": "<16:9 canvas>", "anchorId": "…" },
    { "canvasId": "<9:16 canvas>", "anchorId": "…" }
  ],
  "pauseIntervals": [{ "startMicros": "…", "endMicros": "…" }],
  "webScenePath": "scenes/hook.html",
  "webSceneDepthLayer": "behind_subject",
  "speaker": { "name": "…", "role": "…" }
}
```

Requirements and behaviour:

- `packageId` is a stable identity. Clip ids derive from `packageId` + role, so re-running the
  package updates the existing clips (`timeline.update_clip` on managed props only) and
  **never patches `/overrides`** — the human's refinements survive re-orchestration.
- `approvedAnchors` must cover both the 16:9 and the 9:16 canvas; each anchor must be
  approved, sourced, semantic, a subject, interval-intersecting, and from a run with
  `evidenceDomain: "plate"`. Otherwise: `ANCHOR_NOT_APPROVED`, `ANCHOR_EVIDENCE_NOT_PLATE`,
  `CANVAS_NOT_FOUND`.
- `[startMicros, startMicros + durationMicros)` must be fully covered by the named footage
  clip on an active, unmuted video track, and the window must be positive and ≤ 300 s;
  otherwise `FOOTAGE_RANGE_REQUIRED`. A stale revision is `REVISION_CONFLICT`.
- The beat map is deterministic: `hero-kinetic-title` (`behind_subject`, 0–40 %),
  `aroll-smart-callout` (`above_subject` + tracking, 40–75 %), `focus-handoff-bridge`
  (`above_subject`, 75–100 %); with `pauseIntervals`, those boundaries snap to pause edges.
  `webScenePath` adds a parallel mg track across the whole window (default
  `behind_subject`); `speaker` adds an overlay track with `speaker-lower-third`.
- Every shot's props are validated against its `propsSchema`; the handoff uses the library
  `defaultHandoff` (deterministic) and does not claim to generate an outgoing descriptor.
- The whole package is **one atomic `EditorCommand`** (`transaction.apply`, mode
  `all_or_nothing`): it either applies completely or leaves zero side effects, and a single
  `⌘Z` undoes it.

### 4. Tracking samples

`props.tracking = { clipStartMicros, samples: [{ micros, bbox, confidence, breakBefore? }], fallback: "static" | "hold" }`.

- `micros` are **clip-local canonical microseconds**, bound to `clip.startMicros` via
  `clipStartMicros`; core validates `clipStartMicros == clip.startMicros`, samples strictly
  increasing, and `0 <= micros <= durationMicros`.
- Samples come from approved sourced anchors of the **same run** for the selected subject.
  Gaps and discontinuities are marked `breakBefore: true`; **never interpolate across a
  `breakBefore`**.
- `fallback: "hold"` holds the nearest sample before the current local micros (static if
  there is none); `"static"` holds the anchor's static box. Low-confidence samples fall back.
- Moving, trimming or splitting the clip invalidates the binding: the next render or command
  fails with `TRACKING_RECOMPILE_REQUIRED`. Re-run the package to regenerate
  `samples`/`clipStartMicros` — do not hand-patch the numbers.
- Integer micros only: `ctx.frameInClip * 1e6 * denominator / numerator`, never float time.

### 5. Two-phase completion

Orchestration finishes in two clearly separated phases; never blur them:

1. **Edit committed** — the single atomic command applied. Failure means zero side effects.
   Undo/Redo is available and lands here.
2. **Per-canvas ready** — each canvas is prepared independently: templates through the
   existing bake flow, Web Scenes through `motion.webscene.render` → `media.cache.ingest`
   with its `admissionId`, producing a **new pin per canvas**.

The workbench must show 编辑已提交 / 画幅就绪 / 失败（含哪个画幅、可重试）as distinct states.
A canvas without its pin is not previewable and not exportable — never claim otherwise. After
Undo/Redo, preparation must be re-triggered.

### 6. Final QC and dual-canvas delivery

- Final QC uses the `plate` evidence domain with the approved anchors: `resolve_approved_subject`
  recomputes the fingerprint on the plate identity, so "approve on the plate → add
  `behind_subject` MG → final QC" passes while plate bytes, canvas and variant are unchanged,
  and fails closed on any plate change or unapproved / cross-canvas anchor.
- Delivery for two canvases is **the same timeline rendered into two canvases**, each with
  its own scoped cache entries: render → ingest → pin per canvas, then compare decoded RGBA
  against the pinned frames. One canvas passing says nothing about the other.

## Waveform contact sheet

`CaptureOptions.waveform` is opt-in and off by default:

- Omitted or `false`: the capture hash, the PNG bytes and the sheet dimensions are
  byte-identical to before (the field is skipped when false).
- `true`: the contact sheet gains a bottom waveform strip with time ticks and sample markers,
  and `motionWindows[].waveform` records the strip path, sha, `hasAudio`, `silence`, `peak`
  and `sampleCount`. "No audio track" (`silence: true`, `hasAudio: false`) is reported
  differently from "audio track that is silent" — never conflate the two.
- The capture receipt validates the new references and hashes; receipts without the field
  still validate as before.

## Workflow

1. Read the project revision, target orientation, safe area, narrative role, and semantic
   anchors.
2. Rank library shots by `narrativeRole`, `semanticTags`, orientation support, and
   continuity compatibility — or, for a Web Scene, write the single-file scene and give its
   nodes `data-nle-id`s for anything the human may edit.
3. Validate props and handoff against the selected shot schemas (or the Web Scene context
   and override whitelist).
4. Render representative frames, at least one motion window, a contact sheet, and the final
   freeze frame — a Web Scene only through `motion.webscene.render` → `media.cache.ingest`.
5. Run safe-area, subject-occlusion, layout-jump, continuity, determinism, and export-parity
   checks — in the workbench via the **导演质检 (Director QC)** panel, or headless via
   `npm run evidence:shots`.
6. Write a `quality-audit.schema.json` report with artifact paths and SHA-256 hashes.
7. Stop on any failed error-severity check; do not hide failures behind warnings.

## Determinant and cache keys

`renderDeterminant()` (motion-engine) returns the frame-independent identity of a clip and a
`digest`. `mgCacheKey()` turns that plus a source hash into the exact key Agent A's backend
validates (`sha256` over `{version: 3, determinants}`; `lossless` aliases to `ffv1`).

- Key on the **clip's own** `props` and `handoffIn`, never on defaults merged by the
  renderer: the backend compares field by field against the clip and rejects merged values as
  stale.
- Never let an integral number reach the determinant as a float (`1.0`): Rust serializes it
  differently and the key forks.
- `renderFrameRgba(..., { verify: true })` rasterizes twice and fails with
  `NONDETERMINISTIC_FRAME` rather than caching drifting pixels.
- For a Web Scene the key also carries `webScene: { path, sha256, contextHash, overridesHash }`;
  a scene edit, an approval change, a clip move or a variant override invalidates it
  (`MG_CACHE_STALE`) instead of silently serving the old truth. Old pins keep their captured
  bindings.

## QC evidence gate

Run before declaring a shot, a scene or a film done:

```bash
npm run validate:shots --workspace @next-nle/shot-library   # schema + QC matrix, 3 orientations × zh/en
npm run evidence:shots --workspace @next-nle/shot-library   # browser raster evidence, contact sheets, parity
```

Both must exit 0. `evidence:shots` writes `packages/shot-library/.tmp/qc-evidence/`
(gitignored, regenerable): one directory per shot/orientation with entry, peak and freeze
frames, contact sheets, and a `REPORT.md`. Attach the report hash, not a claim.

In the workbench, the Director QC panel shows the same checks for the selected MG clip:

- **Contact sheet** — entrance / action peak / final freeze, rendered through the shared entry.
- **Cover readability** — whether frame 0 has complete, legible text (a thumb-stopper needs one).
- **Findings** — safe area, subject occlusion, layout jump, continuity, determinism, export byte parity.
- Clicking a finding seeks the playhead to its `timeUs` and highlights the offending box
  (and the safe area when relevant).
- A finding that has an exact correction offers **修正**, which submits one `EditorCommand`
  through the normal revision-checked path — `⌘Z` undoes it.

For a `webScene` clip the panel shows the admission / bake evidence instead: blocked until
the canvas is ready, and a failure code with its frame number when admission failed.

## External agent entry

next-nle publishes this skill to coding agents through plugin declarations at the repository
root. All of them are next-nle's own: names, descriptions and keywords only — no upstream
brand, domain, logo or asset is referenced.

| Host | Declaration | Notes |
| --- | --- | --- |
| Claude Code | `.claude-plugin/plugin.json`, `.claude-plugin/marketplace.json` | plugin `next-nle`, source `./` |
| Codex | `.codex-plugin/plugin.json` | `skills: ["./skills/"]` → `skills/vibe-motion-director/SKILL.md` |
| Agent marketplaces | `.agents/plugins/marketplace.json` | local source `./`, category `Coding` |

How an agent starts:

1. In Claude Code: `/vibe-motion-director`. In any other host: read
   `skills/vibe-motion-director/SKILL.md` and follow it.
2. Read `skills/vibe-motion-director/qc-checklist.md` before claiming completion; it is the
   gate list, not a suggestion.
3. Attribution: this skill and the manifests adapt design rules and declaration structure
   from the project credited in `THIRD_PARTY_NOTICES.md`; the full MIT notice ships with the
   macOS application resources and must stay with any redistribution of the adapted parts.

See [qc-checklist.md](qc-checklist.md), [principles-disney12.md](principles-disney12.md),
[pacing-continuity.md](pacing-continuity.md), and [recipes-v2.md](recipes-v2.md).
