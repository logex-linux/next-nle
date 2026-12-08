# Cross-Agent Sync Log

This log is the append-only handoff and approval record for Agents A, B, and C. Contract changes must be recorded here **before** editing `packages/contracts/`.

## Entry template

```md
## SYNC-YYYYMMDD-NNN — <short title>

- Date: YYYY-MM-DD
- Agent: A | B | C
- Type: contract | architecture | implementation | quality | release | incident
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

## SYNC-20261208-C01 — A01 arbitration and v1.1 contract approval

- Date: 2026-12-08
- Agent: C
- Type: contract
- Status: approved
- Worktree / branch: `/Users/jyxc-dz-0100191/非工作用途/1207vibemontage` / `main`
- Base: `3aca0f2`
- Contract version: `1.0.0` -> `1.1.0`
- Summary: Arbitrate `SYNC-20261207-A01`; approve the backward-compatible v1.1 surface, reject silent `CommandClip` field loss, approve canonical lockfile integration, and conditionally approve non-loopback transport.

### Decisions

1. **approved — additive v1.1 fields, commands, and public RPC methods.**
   - Project fields: `checkpoints`, clip `linkGroupId`, footage/audio `sourceOutMicros`, MG `anchorRefs`, and explicit MG `handoffIn` / `handoffOut`.
   - Command bodies: `timeline.ripple_insert`, `timeline.ripple_remove`, `timeline.ripple_trim`, `checkpoints.upsert`, `checkpoints.remove`.
   - Public RPC methods: `motion.composite.compile`, `media.probe`, `media.proxy.prepare`, `media.cache.ingest`, `media.export.start`, `media.export.status`.
   - `schemaVersion` accepts `1.0.0` and `1.1.0`; all existing v1 positive and negative fixtures remain valid.
2. **rejected — silent Rust `CommandClip` field loss; M1 rework required.**
   - Rust `CommandClip` must map 1:1 to `command.schema.json`, preserve every schema-defined field and unknown extension fields, and omit absent optional fields instead of serializing `null`.
   - The shared Rust contract on `main` now implements this requirement; Agent A must adopt it before M1 re-review.
3. **approved — canonical root `Cargo.lock` integration.**
   - Agent A may update the root `Cargo.lock` on its branch.
   - Acceptance remains `cargo test --workspace --locked`; removing `--locked` is not permitted.
4. **conditional — non-loopback transport.**
   - Default listeners are loopback, Unix Socket, or Named Pipe only.
   - Non-loopback listening requires explicit opt-in, is disabled by default, requires Token authentication, and must never default to `0.0.0.0`.

### Compatibility and evidence

- Breaking changes: none approved. Any future breaking field, command, method, or semantic change is rejected unless proposed as a new major contract version.
- `npm run contracts:validate` — exit 0 — 5 schemas compiled; 12 valid fixtures passed; 3 invalid fixtures rejected; v1.0/v1.1 MCP coverage checks passed.
- `npm run contracts:check` — exit 0 — generated TypeScript is fresh.
- `npm run typecheck` — exit 0 — all TypeScript workspaces passed.
- `npm test` — exit 0 — 11 Node tests passed.
- `cargo fmt --all -- --check` — exit 0.
- `cargo test --workspace --locked` — exit 0 — 8 Rust tests passed.
- `cargo clippy --offline --workspace --all-targets -- -D warnings` — exit 0.

### Follow-ups

- Agent A adopts contract `1.1.0`, fixes `CommandClip` fidelity, integrates the root lockfile, implements the conditional transport policy, and reruns the full M1 gate.
- Agent B may target the approved v1.1 fields and RPC methods; no frontend or motion-runtime changes are authorized by this arbitration entry.

## DECISION-MACOS-ONLY — current platform scope

- Date: 2026-12-08
- Agent: C
- Type: architecture
- Status: approved
- Worktree / branch: `/Users/jyxc-dz-0100191/非工作用途/1207vibemontage` / `main`
- Base: `ad9ebc3`
- Contract version: `1.1.0` unchanged
- Summary: The current stage is macOS-only with Apple Silicon priority. Windows support and all Windows CI/build/test/packaging gates are paused until a future explicit migration decision supported by Windows real-hardware validation.

### Binding decisions

1. **Product and CI scope**
   - The active desktop target is macOS with Tauri 2 and WKWebView.
   - GitHub Actions retains one macOS job only; `windows-latest`, Windows build/test jobs, and Windows packaging gates are removed.
   - Windows is not an acceptance target for M1–M4 in the current phase.
2. **Preserved portability seams**
   - `crates/nle-core` remains zero-UI and zero-OS-dependency.
   - `packages/contracts/` remains pure data contract material with no macOS-specific types, so a future Windows port can reuse it without a contract fork.
   - These preservation rules do not require Windows implementations, Named Pipe support, or cross-platform CI.
3. **Agent A notification**
   - Remove active Windows-specific code and dependencies from the macOS delivery, including Windows target configuration, `windows-sys`, Windows identity helpers, Named Pipe transport, Windows icons/packaging artifacts, and Windows-only tests.
   - Keep macOS local IPC, Unix Socket/loopback transport, Tauri commands, and portable core/contract code.
4. **Agent B notification**
   - Focus on macOS desktop experience and WKWebView rendering behavior.
   - Windows UI, Windows compatibility, and Windows-specific rendering work are out of scope.
5. **Historical records**
   - Earlier dual-platform and Named Pipe references in this log are preserved as history and are superseded by this decision for current work.

### Evidence

- `npm run contracts:validate` — exit 0 — 5 schemas compiled; 12 valid fixtures passed; 3 invalid fixtures rejected.
- `npm run contracts:check` — exit 0 — generated TypeScript unchanged.
- `npm run check:utf8` — exit 0 — 97 text files checked.
- `npm run check:large-files` — exit 0 — no candidate file exceeded 10 MiB.
- CI YAML parse — exit 0 — single `macos-latest` job, no matrix.
- `git diff --check` — exit 0.

### Follow-ups

- Agent A applies the Windows removal to its active branch before the next M1 review.
- Agent B continues macOS/WKWebView work without Windows compatibility tasks.
- Agent C removes Windows acceptance gates from future reviews until a new architecture decision re-enables Windows.
