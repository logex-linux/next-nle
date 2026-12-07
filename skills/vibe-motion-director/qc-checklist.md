# Vibe Motion QC Checklist

- [ ] Shot exists in the shared library and supports the target orientation.
- [ ] Props and handoff validate against the shot schemas.
- [ ] Render uses only deterministic inputs; no randomness or wall-clock reads.
- [ ] Representative frames cover opening, action, response/result, and handoff as applicable.
- [ ] At least one motion window has a contact sheet and temporal metrics.
- [ ] Final freeze frame is captured and hashed.
- [ ] Safe-area violations: 0.
- [ ] Subject occlusions: 0 unless explicitly approved with evidence.
- [ ] Layout jumps: 0 across shot boundaries.
- [ ] Handoff continuity preserves focus and momentum.
- [ ] Repeated render hashes match on the same platform.
- [ ] Preview, single-frame, and export parity receipt is attached.
- [ ] Quality audit conforms to `quality-audit.schema.json`.
