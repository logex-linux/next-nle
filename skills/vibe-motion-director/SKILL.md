---
name: vibe-motion-director
description: Direct deterministic Vibe Motion shot selection, continuous handoff, render execution, and evidence-based QC for next-nle.
---

# Vibe Motion Director

Use this workflow when an external agent must plan or generate motion graphics inside next-nle.

## Non-negotiables

1. Select a shot from `packages/shot-library/shot-library.json` before inventing a new composition.
2. Treat `frame + fps + props + viewport + seed + handoff` as the complete render input.
3. Never call `Math.random()`, `Date.now()`, `new Date()`, or read the system clock during rendering.
4. Preserve continuous spatial state between shots. A handoff transfers focus, momentum, and relevant layer state; it never resets the stage.
5. Use the same render entry for preview, single-frame inspection, and final export.
6. Produce quality evidence before claiming completion.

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

## Continuous handoff authoring

`handoffOut` of shot A becomes `handoffIn` of shot B. Never hand-author a reset.

1. **Carry the descriptor, not just the numbers.** B's `handoff.outgoing` must name A (`shotId`, A's validated `props`, `seed`, `durationInFrames`, `fps`). Without it the incoming shot cannot render A's settled frame as an exiting layer, and the cut reads as a stage reset.
2. **Relay, do not re-enter.** Each shot morphs the incoming focus rect into its own hero. Keep `focusX/focusY` inside `0..1`; a value outside that window puts the entrance focus off-screen.
3. **Momentum sets the carry length.** `momentum` near 1 shortens the carry to ~0.42 s; near 0 it stretches to ~0.75 s. High momentum suits a band or pill travelling across frame; low momentum suits a heavy hero settling.
4. **Drift accumulates.** `stageX/stageY` are responsive units added across the chain; return them to ~0 over 3–4 shots or the field walks off.
5. **Check the seam in the workbench.** Select the later MG clip and toggle **Handoff 过渡** in the viewer: it shows three frames each side of the cut rendered through the shared entry, plus a continuity verdict. Click any thumbnail to seek.

A shot that must *not* inherit (a hard chapter break into a new scene) sets `continuity.resetPolicy` explicitly and records why in the plan — the QC gate still expects a deliberate decision, not an accident.

## Workflow

1. Read the project revision, target orientation, safe area, narrative role, and semantic anchors.
2. Rank library shots by `narrativeRole`, `semanticTags`, orientation support, and continuity compatibility.
3. Validate props and handoff against the selected shot schemas.
4. Render representative frames, at least one motion window, a contact sheet, and the final freeze frame.
5. Run safe-area, subject-occlusion, layout-jump, continuity, determinism, and export-parity checks — in the workbench via the **导演质检 (Director QC)** panel, or headless via `npm run evidence:shots`.
6. Write a `quality-audit.schema.json` report with artifact paths and SHA-256 hashes.
7. Stop on any failed error-severity check; do not hide failures behind warnings.

## Determinant and cache keys

`renderDeterminant()` (motion-engine) returns the frame-independent identity of a clip and a `digest`. `mgCacheKey()` turns that plus a source hash into the exact key Agent A's backend validates (`sha256` over `{version: 3, determinants}`; `lossless` aliases to `ffv1`).

- Key on the **clip's own** `props` and `handoffIn`, never on defaults merged by the renderer: the backend compares field by field against the clip and rejects merged values as stale.
- Never let an integral number reach the determinant as a float (`1.0`): Rust serializes it differently and the key forks.
- `renderFrameRgba(..., { verify: true })` rasterizes twice and fails with `NONDETERMINISTIC_FRAME` rather than caching drifting pixels.

## QC evidence gate

Run before declaring a shot or a film done:

```bash
npm run validate:shots --workspace @next-nle/shot-library   # schema + QC matrix, 3 orientations × zh/en
npm run evidence:shots --workspace @next-nle/shot-library   # browser raster evidence, contact sheets, parity
```

Both must exit 0. `evidence:shots` writes `packages/shot-library/.tmp/qc-evidence/` (gitignored, regenerable): one directory per shot/orientation with entry, peak and freeze frames, contact sheets, and a `REPORT.md`. Attach the report hash, not a claim.

In the workbench, the Director QC panel shows the same checks for the selected MG clip:

- **Contact sheet** — entrance / action peak / final freeze, rendered through the shared entry.
- **Cover readability** — whether frame 0 has complete, legible text (a thumb-stopper needs one).
- **Findings** — safe area, subject occlusion, layout jump, continuity, determinism, export byte parity.
- Clicking a finding seeks the playhead to its `timeUs` and highlights the offending box (and the safe area when relevant).
- A finding that has an exact correction offers **修正**, which submits one `EditorCommand` through the normal revision-checked path — `⌘Z` undoes it.

See [qc-checklist.md](qc-checklist.md).
