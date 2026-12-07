# Cross-Agent Sync Log

This log is the append-only handoff and approval record for Agents A, B, and C. Contract changes must be recorded here **before** editing `packages/contracts/`.

## Entry template

```md
## SYNC-YYYYMMDD-NNN — <short title>

- Date: YYYY-MM-DD
- Agent: A | B | C
- Type: contract | implementation | quality | release | incident
- Status: proposed | approved | rejected | merged | verified
- Worktree / branch: <path> / <branch>
- Base: <tag or SHA>
- Paths changed: <list>
- Contract version: <old> -> <new or unchanged>
- Summary: <what changed and why>
- Compatibility: additive | breaking | non-contract
- Migration: <required consumer actions or none>
- Risks / non-goals: <explicit list>
- Approval: <Agent C name/date or pending>
- Evidence:
  - `<command>` — exit <code> — <result/artifact>
- Follow-ups: <owner + action or none>
```

## Worktree registry

| Worktree | Branch | Baseline | Owner | Write set | Local service ports |
|---|---|---|---|---|---|
| `/Users/jyxc-dz-0100191/非工作用途/1207vibemontage` | `main` | `v0.1.0-contracts` | C | Governance, contracts, CI, shared tests | None |
| `/Users/jyxc-dz-0100191/非工作用途/next-nle-backend` | `feat/a-m1-core-media` | `v0.1.0-contracts` | A | `crates/nle-core`, `crates/nle-media`, `crates/nle-bridge`, `apps/desktop/src-tauri` | Bridge/MCP: `17420` |
| `/Users/jyxc-dz-0100191/非工作用途/next-nle-frontend` | `feat/b-m1-ui-motion` | `v0.1.0-contracts` | B | `apps/desktop/src`, `packages/motion-engine`, `packages/shot-library`, `skills/vibe-motion-director` | Vite: `1421` |

Ports are reservations for local development. Agents must not bind another agent's reserved port.

## SYNC-20261207-001 — v1 shared contracts and M0 baseline

- Date: 2026-12-07
- Agent: C
- Type: contract
- Status: verified
- Worktree / branch: `/Users/jyxc-dz-0100191/非工作用途/1207vibemontage` / `main`
- Base: initial commit
- Paths changed: `CONSTITUTION.md`, `packages/contracts/**`, `.github/workflows/ci.yml`, `docs/BOARD.md`, `docs/SYNC.md`, repository scaffolding
- Contract version: none -> `1.0.0`
- Summary: Establish five shared protocols, generated TypeScript, manually aligned Rust types, fixtures, ownership rules, dual-platform CI, and M1 acceptance gates.
- Compatibility: non-contract
- Migration: None; this is the initial contract baseline.
- Risks / non-goals: No codec, render, UI, or perception algorithm implementation. Local Rust gates used a temporary stable toolchain; CI provisions stable Rust.
- Approval: Agent C initial author; approved for `v0.1.0-contracts` after fresh local gates.
- Evidence:
  - `npm run contracts:validate` — exit 0 — 5 schemas compiled; 9 valid fixtures passed; 3 invalid fixtures rejected; path, tier, and motion-window semantic checks passed.
  - `npm run contracts:check` — exit 0 — all generated TypeScript files up to date.
  - `npm run typecheck` — exit 0 — all four TypeScript workspaces passed.
  - `npm test` — exit 0 — 10 Node tests passed.
  - `npm run check:utf8` — exit 0 — 94 text files checked at final baseline validation.
  - `npm run check:large-files` — exit 0 — no candidate file exceeded 10 MiB.
  - `npm run check:determinism` — exit 0 — no banned render APIs found.
  - `npm run build --workspace @next-nle/desktop` — exit 0 — Vite production build completed.
  - `cargo fmt --all -- --check` — exit 0 — Rust formatting passed.
  - `cargo test --workspace` — exit 0 — 6 Rust tests passed across contracts and core; Tauri shell compiled.
  - `cargo clippy --offline --workspace --all-targets -- -D warnings` — exit 0 — no Clippy warnings.
- Follow-ups: Agent A starts M1 in `feat/a-m1-core-media`; Agent B starts M1 in `feat/b-m1-ui-motion`; Agent C reviews both diffs and dual-platform CI before merge.
