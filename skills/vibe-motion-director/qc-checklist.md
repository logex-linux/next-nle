# Vibe Motion QC Checklist

Run with the Director QC panel (`导演质检`) in the workbench, or headless before hand-off.

## Per shot

- [ ] Shot exists in the shared library and supports the target orientation.
- [ ] Props and handoff validate against the shot schemas (an unrenderable clip is a failure, not a skip).
- [ ] Render uses only deterministic inputs; no randomness or wall-clock reads.
- [ ] Representative frames cover opening, action peak, and final freeze; the contact sheet shows all three.
- [ ] Opening frame has complete, legible text (cover readability).
- [ ] At least one motion window has a contact sheet and temporal metrics.
- [ ] Final freeze frame is captured, complete, and hashed.
- [ ] Safe-area violations: 0.
- [ ] Subject occlusions: 0 unless explicitly approved with evidence. An element counts as occluding when >18% of *its own* area sits on a subject box.
- [ ] Layout jumps: 0 within the shot and across its boundaries.
- [ ] Handoff continuity preserves focus and momentum (`focusX/focusY` inside 0–1; `momentum` inside 0–1).
- [ ] Handoff carries `outgoing` naming the previous shot, so the cut relays instead of resetting.
- [ ] Repeated render hashes match (`renderDeterminant().digest`, key-frame SVG digests).
- [ ] Preview, single-frame, and export parity receipt is attached (identical SVG bytes; for alpha frames the backend bake measures raster parity).
- [ ] Quality audit conforms to `quality-audit.schema.json` (validated with Ajv in `apps/desktop/tests/director-qc.test.ts`).

## Sequence

- [ ] Every cut was inspected in the **Handoff 过渡** strip (or `boundaryVerdict`) and reads as continuous.
- [ ] Chapter breaks that intentionally reset are recorded as decisions, not left implicit.
- [ ] Stage drift (`stageX/stageY`) has not accumulated without bound.

## Gates

- [ ] `npm run validate:shots --workspace @next-nle/shot-library` exits 0.
- [ ] `npm run evidence:shots --workspace @next-nle/shot-library` reports every configuration PASS.
- [ ] `npm run check` exits 0.
