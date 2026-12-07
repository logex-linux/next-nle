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

## Workflow

1. Read the project revision, target orientation, safe area, narrative role, and semantic anchors.
2. Rank library shots by `narrativeRole`, `semanticTags`, orientation support, and continuity compatibility.
3. Validate props and handoff against the selected shot schemas.
4. Render representative frames, at least one motion window, a contact sheet, and the final freeze frame.
5. Run safe-area, subject-occlusion, layout-jump, continuity, determinism, and export-parity checks.
6. Write a `quality-audit.schema.json` report with artifact paths and SHA-256 hashes.
7. Stop on any failed error-severity check; do not hide failures behind warnings.

See [qc-checklist.md](qc-checklist.md).
