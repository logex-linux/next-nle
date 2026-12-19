# next-nle

**macOS-first AI-native nonlinear video editor & deterministic 2D/3D code-motion engine.**

![next-nle 3D Architectural Flagship — 4-Act Continuous WebGL Flythrough](docs/assets/flagship-hero.png)

`next-nle` combines a pure Rust integer-microsecond NLE kernel, Apple Vision live-action depth compositing, an offline deterministic `window.nleScene` 2D/3D graphics sandbox (DOM / Canvas 2D / SwiftShader WebGL + vendored Three.js r170), single-path non-destructive film color grading, and a built-in Tauri 2 AI Director workbench — all in a native **~18.2 MiB** Apple Silicon desktop app.

---

## Why `next-nle`

- **Pure Rust Microsecond Core (`nle-core`)** — All timeline math uses signed 64-bit integer microseconds (`I64Micros`) and exact rational frame rates. Every mutation enters through a serializable `EditorCommand` with `expectedRevision` conflict guards, atomic all-or-nothing `transaction.apply`, and deterministic `Undo`/`Redo`.
- **Apple Vision Real-Virtual Hybrid Compositing (`nle-media`)** — Packaged `nle-vision-helper` runs local person segmentation and multi-frame tracking so motion graphics sit genuinely `behind_subject` or `above_subject` with fail-closed opaque-background guards (`alpha >= 240` ≤ 45%) and human-approved semantic anchors.
- **Offline Deterministic `window.nleScene` v2 Engine** — Single-file HTML scenes render inside an allowlisted loopback headless-Chromium sandbox (`0` external network, banned wall-clock/RNG APIs, `NLEMotion.spring` closed-form physics, optional multi-sample shutter motion blur, and fail-closed SwiftShader WebGL + vendored Three.js r170). Every clip passes **double-shuffled triple-order SHA-256 admission** (`natural == orderA == orderB`).
- **Single-Path Non-Destructive Film Color Grading** — Preview, single-frame inspection, Director QC, lossless FFV1 `.mkv`, and H.264 `.mp4` export all call one `RenderEngine::render_frame` entry with built-in film presets (`clean_editorial`, `cine_warm`, `teal_orange`, `kodak_2383`, `noir_mono`, `custom`) while keeping `plate_frame` invariant for Apple Vision.
- **Built-in AI Director Workbench (`apps/desktop`)** — Dockable Tauri 2 sidebar with `@clip` / `@time` / `@anchor` / `@canvas` pill mentions, a physical **Two-Stage Gate** (Stage 1 read-only + ephemeral in-memory keyframe preview; Stage 2 single atomic `transaction.apply` preserving user `overrides`), atomic `TurnUndo`, macOS Keychain-isolated BYOK OpenAI-compatible SSE, and allowlisted local CLI agent transport (`pi` / `codex` / `claude`).

---

## Architecture

```mermaid
flowchart LR
  UI["Desktop Workbench\n(React + Tauri 2 WKWebView)\n@mentions · Inspector · Color Grade"] --> Bridge["nle-bridge\n(JSON-RPC / Tiered MCP\n+ Two-Stage Director Gate)"]
  Agent["External AI Agents\n(.claude-plugin / .codex-plugin\n+ vibe-motion-director skill)"] --> Bridge
  Bridge --> Core["nle-core\n(UI-free Rust Kernel\nI64Micros · Transactions · Undo)"]
  Bridge --> Media["nle-media\n(Single-Path RenderEngine\nWeb Scene v2 · Color Grade\nApple Vision · FFV1/H.264)"]
  Contracts["packages/contracts (v1.3.0)\nJSON Schemas · Rust · TS"] -.-> Core
  Contracts -.-> Media
  Contracts -.-> UI
```

### Repository Map

| Path | Purpose |
|---|---|
| `packages/contracts/` | Single source of truth: v1.3.0 JSON Schemas, generated TypeScript, Rust contract types, positive/negative fixtures |
| `crates/nle-core/` | UI-free, OS-free editing kernel, command bus, transactions, semantic anchors, variants |
| `crates/nle-media/` | `RenderEngine`, `color_grade`, `web_scene` v2 admission, Apple Vision matte/perception, FFmpeg/FFV1 export |
| `crates/nle-bridge/` | Local IPC, tiered MCP server (`core`/`motion`/`full`), AI Director two-stage physical gate & turn store |
| `apps/desktop/` | Tauri 2 macOS native shell (`src-tauri/`) + React workbench (`src/`) |
| `packages/motion-engine/` | Deterministic motion runtime, responsive layout, tracking interpolation, Web Scene host adapter |
| `packages/shot-library/` | 13 schema-valid parameterized shots + 4 Clean-room Web Scene v2 recipes (`web-scenes/`) + flagship 3D architectural studio |
| `skills/vibe-motion-director/` | Modular motion direction skill (Disney 12 principles, continuity pacing, v2 recipes, QC checklist) |

---

## Quickstart (macOS Apple Silicon)

### Prerequisites

- macOS on Apple Silicon (M1–M4) with Xcode Command Line Tools
- Node.js `>= 22` and npm `>= 11`
- Rust stable (`rustfmt`, `clippy`)
- `ffmpeg` / `ffprobe` and Google Chrome / Chromium (for offline Web Scene rendering)

### Install & Verify

```bash
npm install

# Full JS/TS contract, UTF-8, determinism, typecheck & unit test gates
npm run check

# Shot library schema & visual evidence gates
npm run validate:shots --workspace @next-nle/shot-library
npm run evidence:shots --workspace @next-nle/shot-library

# Rust formatting, strict Clippy & workspace test suites
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

### Build macOS `.app` & `.dmg`

```bash
npm run build --workspace @next-nle/desktop
npm run tauri --workspace @next-nle/desktop -- build --bundles app,dmg --ci --no-sign -- --locked
```

Packaged artifacts land in `target/release/bundle/macos/next-nle.app` and `target/release/bundle/dmg/`.

---

## External Agent Plugin Integration

`next-nle` ships ready-to-load plugin manifests and director skills for external coding agents:

- **Claude Code**: `.claude-plugin/plugin.json` & `.claude-plugin/marketplace.json`
- **Codex**: `.codex-plugin/plugin.json` & `.agents/plugins/marketplace.json`
- **Director Skill Suite**: `skills/vibe-motion-director/` (`SKILL.md`, `principles-disney12.md`, `pacing-continuity.md`, `recipes-v2.md`, `qc-checklist.md`)

External agents connect over the tiered MCP server (`crates/nle-bridge/src/bin/nle_mcp.rs`) with strict contract version negotiation (`1.0.0`–`1.3.0`) and fail-closed admission gates.

---

## Governance, Notices & License

- Architecture & release gates: [CONSTITUTION.md](CONSTITUTION.md), [docs/BOARD.md](docs/BOARD.md), [docs/SYNC.md](docs/SYNC.md)
- Third-party attributions (including **OpenFilm MIT** adapted concepts and vendored **Three.js r170 MIT**): [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) (also bundled inside `next-nle.app/Contents/Resources/THIRD_PARTY_NOTICES.md`).
