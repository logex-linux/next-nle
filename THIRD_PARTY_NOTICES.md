# Third-party notices

next-nle incorporates design ideas and adapted code from the following open-source project.
The original license text is reproduced verbatim below.

## OpenFilm

- Project: OpenFilm (reference repository used read-only for design study; no upstream files are vendored verbatim)
- License: MIT License
- Copyright: Copyright (c) 2026 OpenFilm contributors

```
MIT License

Copyright (c) 2026 OpenFilm contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

OpenFilm is not affiliated with next-nle. No OpenFilm trademark, logo, domain name,
marketplace listing or brand asset is included in this repository. Files below are
independently written for next-nle and adapt only concepts, protocols and quality-check
strategies from OpenFilm.

### Adapted / derived files in next-nle (M4 Sprint 2A)

| File | Adaptation |
|---|---|
| `scripts/web-scene-render.mjs` | Offline headless-browser Web Scene host, deterministic clock/random harness, CSS animation pinning, double-shuffled admission, console/font/text-overflow checks (adapted from OpenFilm's scene host and `look` checks; extended with next-nle's allowlist-only single-document server and byte-exact triple frame comparison). |
| `crates/nle-media/src/web_scene.rs` | Web Scene admission bridge, limits, and receipt validation for next-nle's media engine. |
| `packages/motion-engine/src/web-scene.ts` | `window.nleScene.frame(t, ctx)` context builder, override application and deterministic runtime adapter. |
| `apps/desktop/src/webscene/` | Workbench Web Scene preview adapter and structured override panel. |
| `apps/desktop/src/director/` | One-key hybrid director panel and recipe preparation helpers. |
| `apps/desktop/src/qc/WebSceneQcBlocked.tsx` | Fail-closed QC display for Web Scene clips (native admission evidence required). |
| `crates/nle-media/src/capture.rs` (waveform contact sheet extension) | Audio waveform strip in contact sheets inspired by OpenFilm's `look` waveform contact sheet. |
| `crates/nle-bridge/src/composite.rs` (`hybrid_aroll_package`) | One-key hybrid director compile flow inspired by OpenFilm's studio override workflow. |
| `skills/vibe-motion-director/SKILL.md`, `skills/vibe-motion-director/qc-checklist.md` | Motion direction, composition/spacing/momentum rules and QC items adapted from OpenFilm's film/cut/text skills for next-nle's depth/tracking hybrid workflow. |
| `.claude-plugin/plugin.json`, `.claude-plugin/marketplace.json`, `.codex-plugin/plugin.json`, `.agents/plugins/marketplace.json` | Agent plugin manifest structure adapted from OpenFilm's plugin declarations, with all names/descriptions/URLs replaced by next-nle. |

### Adapted / derived files in next-nle (M5 Sprint 1)

| File | Adaptation |
|---|---|
| `apps/desktop/src/director/PromptEditor.tsx`, `MentionMenuPlugin.tsx`, `PromptPill.tsx`, `mention-menu.ts`, `prompt-text.ts` | Dockable `@` mention prompt composer, `\u2063kind:id\u2063` pill serialization, keyboard typeahead navigation, and pill reveal/hover interaction adapted from OpenFilm's `chat/src/components/prompt-editor/` for next-nle's `@clip`/`@time`/`@anchor`/`@canvas` domain. |
| `apps/desktop/src/director/esc-stop.ts` | Double-Esc (`1000ms`) turn interruption guard adapted from OpenFilm's `chat/src/lib/esc-stop.ts`. |
| `apps/desktop/src/director/DirectorSidebar.tsx`, `TurnProposalCard.tsx`, `TurnLogDialog.tsx` | Turn event log, inline keyframe preview lightbox, two-stage approval gate card, and `TurnUndo` UI adapted from OpenFilm's `TurnLog.tsx`, `AttachmentPreview.tsx`, and `AgentPermissionCard.tsx`. |
| `crates/nle-bridge/src/director.rs`, `director_store.rs`, `director_preview.rs`, `apps/desktop/src-tauri/src/director_secrets.rs`, `director_openai.rs`, `director_cli.rs`, `director_commands.rs` | Dual-channel `DirectorTransport`, process-group Esc-stop reaping, Keychain/0o600 secret isolation, two-stage gate, and atomic `TurnUndo` invariants inspired by OpenFilm's `pi-agent.mjs`, `studio-secrets.mjs`, and `turn-undo.test.mjs`. |

### Adapted / derived files in next-nle (M5 Sprint 2)

| File | Adaptation |
|---|---|
| `scripts/web-scene-render.mjs`, `crates/nle-media/src/web_scene.rs` | Deterministic sub-frame shutter motion blur accumulation (`samples`, `shutterAngle`) inspired by OpenFilm's `render --blur` sub-frame sampling concept; extended with BigInt microsecond shutter math, linearized premultiplied RGBA accumulation, and fail-closed SwiftShader WebGL verification. |
| `crates/nle-media/src/color_grade.rs` | Non-destructive single-path film color grading node (`temperature`, `tint`, `exposure`, `contrast`, `saturation`, `highlights`, `shadows`, `fade`, `vignette`, deterministic `grain`) inspired by OpenFilm's `adjust.mjs` / `page-grade-film` concepts, independently implemented in Rust straight-RGBA8 math shared by preview, capture, QC, and export. |

### Adapted / derived files in next-nle (Swift Fusion App — `apps/swift-studio/`)

| File | Adaptation |
|---|---|
| `apps/swift-studio/Sources/DirectorKit/` | Swift 6 implementation of OpenFilm-inspired Stage 1 zero-write Beat Sheet & preview gate, Stage 2 authorized execution, `\u2063kind:id\u2063` context capsules (`@clip`/`@time`/`@anchor`/`@canvas`), 1000ms double-Esc interruption guard, dual-channel BYOK + local `pi` CLI transport, Keychain/0o600 secret isolation, `nleScene` v2 override catalog, and `TurnUndo` revision guard. |
| `apps/swift-studio/Sources/StudioApp/` | Native SwiftUI AI Director sidebar, Beat Sheet proposal card, and film color-grading inspector controls adapted conceptually from OpenFilm's studio UX for macOS 14+. |

## Three.js

- Project: three.js (`three@0.170.0`, vendored single-file offline bundle at `scripts/vendor/three.min.js`)
- License: MIT License
- Copyright: Copyright © 2010-2024 three.js authors

```
The MIT License

Copyright © 2010-2024 three.js authors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
```

### Distribution note

The complete OpenFilm and Three.js MIT notices above are bundled with the macOS application resources
(`Contents/Resources/THIRD_PARTY_NOTICES.md`) and are referenced by the agent plugin declarations, so
every distributed copy of the adapted or vendored portions carries the required copyright and permission
notice.
