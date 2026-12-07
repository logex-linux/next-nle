# next-nle

Cross-platform AI-native nonlinear editing and code-motion engine. The repository is a physically isolated monorepo: the Rust editing core, media pipeline, bridge, Tauri shell, motion runtime, and shot library evolve in parallel without sharing write ownership.

## Status

- **M0 / v0.1.0-contracts**: repository governance, shared JSON Schemas, generated TypeScript contracts, Rust contract skeleton, dual-platform CI, milestone board, and isolated worktrees.
- See [docs/BOARD.md](docs/BOARD.md) for milestone gates.
- See [docs/SYNC.md](docs/SYNC.md) for cross-agent handoffs and contract approvals.

## Repository map

| Path | Owner | Purpose |
|---|---|---|
| `packages/contracts/` | C | Single source of truth: JSON Schemas, generated TS types, Rust types, fixtures |
| `crates/nle-core/` | A | UI-free editing kernel, semantic anchors, variants, command bus |
| `crates/nle-media/` | A | Probe, transcode/proxy, playback composition, MG cache, perception |
| `crates/nle-bridge/` | A | IPC, secure transfer, CLI, tiered MCP server |
| `apps/desktop/src-tauri/` | A | Tauri 2 native shell and commands |
| `apps/desktop/src/` | B | Desktop UI and interaction |
| `packages/motion-engine/` | B | Deterministic React/SVG/Canvas motion runtime |
| `packages/shot-library/` | B | Parameterized shot library and responsive templates |
| `skills/vibe-motion-director/` | B, C review | External-agent director workflow and QC |
| `tests/benchmarks/` | A + C | Performance baselines |
| `tests/golden/` | A + C | Cross-platform pixel and parity regression |

## Prerequisites

- Node.js 22+ and npm 11+
- Rust stable with `rustfmt` and `clippy`
- Tauri 2 platform prerequisites for the target OS

## Initial validation

```bash
npm ci
npm run check
cargo fmt --all -- --check
cargo test --workspace
```

`npm run check` verifies generated contract freshness, JSON Schema fixtures, UTF-8, large-file policy, TypeScript types, and Node tests. CI runs the same checks on macOS and Windows.

## Contract change rule

No agent may change `packages/contracts/` without first recording the proposed change in [docs/SYNC.md](docs/SYNC.md), obtaining Agent C approval, bumping the contract version, regenerating TypeScript, updating Rust types/fixtures, and passing the full gate.

## Media and large files

Runtime media caches are ignored. Git cannot express a size predicate in `.gitignore`, so media extensions are ignored **and** `npm run check:large-files` rejects any tracked or unignored file larger than 10 MiB.
