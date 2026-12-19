# next-nle Milestone Board

Status values: `planned`, `in_progress`, `blocked`, `ready_for_review`, `done`. A milestone is `done` only when every exit gate has fresh evidence.

## Milestone overview

| Milestone | Outcome | Agent A | Agent B | Agent C acceptance |
|---|---|---|---|---|
| M0 | Repository, contracts, CI, isolation | Crate boundaries and Rust contract consumers | Package boundaries and deterministic input model | Governance, five schemas, generated types, fixtures, macOS CI, tagged baseline, worktrees |
| M1 | Minimal live-action + MG closed loop | Project load/save, command bus, probe/proxy, RPC, Tauri commands | Desktop shell, timeline preview, deterministic frame render, starter shots | Contract fidelity, atomicity, parity, determinism, macOS green, quality audit |
| M2 | Vibe Motion engine and shot library | Render cache and export integration | Full motion runtime, responsive templates, library coverage, director skill | No randomness/clock reads, continuous handoff, library-first, evidence completeness |
| M3 | Perception, anchors, variants | Perception pipeline, anchor storage, variant evaluation/rebase | Anchor-aware UI, variant controls, adaptive motion | Confidence/bounds validity, conflict handling, deterministic variant output |
| M4 | Performance and macOS release | Codec/render optimization, benchmark harness, packaging | UI performance, startup, large-project behavior | p95 budgets, golden parity, macOS release candidate, security and rollback review |

## M0 — Foundation

**Status:** `done`

### Agent A deliverables

- [ ] UI-free `nle-core`, `nle-media`, and `nle-bridge` crate boundaries.
- [ ] Rust contract types and fixture smoke tests.
- [ ] Tauri 2 native shell skeleton under `apps/desktop/src-tauri/`.

### Agent B deliverables

- [ ] `motion-engine` deterministic input/key model.
- [ ] Schema-valid starter shot library.
- [ ] Desktop frontend shell under `apps/desktop/src/`.

### Agent C deliverables

- [x] Monorepo skeleton and `.gitignore`.
- [x] `CONSTITUTION.md` and ownership matrix.
- [x] Five v1 JSON Schemas with positive/negative fixtures.
- [x] Generated TypeScript and manually aligned Rust types.
- [x] macOS CI template.
- [x] `docs/BOARD.md` and `docs/SYNC.md`.
- [x] Baseline validation, commit, tag, and worktrees.

### Exit gate

- `npm run check` passes.
- `cargo fmt --all -- --check` and `cargo test --workspace --locked` pass on macOS.
- Baseline commit is tagged `v0.1.0-contracts`.
- Both M1 worktrees exist, are clean, and point at the tagged baseline.

## M1 — Minimal closed loop

**Status:** `completed`

### Agent C initial acceptance review — 2026-12-08

**Historical verdict:** rejected for merge at that time. This review is superseded by the re-acceptance review below.

#### Passed checks

- Boundary check: 0 changes under `apps/desktop/src/`, `packages/motion-engine/`, or `packages/shot-library/`.
- `npm run contracts:validate` — exit 0 — 5 schemas compiled; 9 valid fixtures passed; 3 invalid fixtures rejected; path/tier/motion-window semantic checks passed.
- Isolated `cargo test --workspace --exclude nle-bridge --offline` — exit 0 — 23 Rust tests passed across contracts, core, and media.
- `cargo test -p nle-bridge --lib --offline` — exit 0 — bridge library compiled; 0 unit tests.
- `cargo bench -p nle-core --bench core_perf --offline` — exit 0 — macOS aarch64 release, 200 samples: p50 `4.650958 ms`, p95 `4.985167 ms`, p99 `5.139292 ms`, max `5.337542 ms` for 100-command transaction batches.

#### Blocking findings

1. **Delivery is not committed or clean.**
   - `git status --short --branch` — 36 dirty/untracked entries in `../next-nle-backend`.
   - `git rev-list --count main..feat/a-m1-core-media` — `0`; the branch has no commits ahead of `main`.
   - `git diff main...feat/a-m1-core-media --stat` — empty; there is no reviewable branch diff to merge.
2. **Canonical Rust gate fails on lockfile drift.**
   - `cargo test --workspace --locked` — exit 101 — Cargo cannot update `Cargo.lock` because manifests changed and the canonical lockfile is stale.
   - Agent A supplied `tests/benchmarks/Cargo.lock`, but it is untracked and not integrated into the root lockfile.
3. **Full workspace does not compile.**
   - Isolated `cargo test --workspace` — exit 101.
   - `tests/benchmarks/bench_perf.rs:25` — `MgCache` has no field `rgba_relative_path`.
   - `crates/nle-bridge/src/bin/nle_ctl.rs:17` — `analyze_audio` called with 2 arguments; signature requires 4.
4. **Required benchmark cannot run.**
   - `cargo run --release -p nle-bridge --bin bench_perf --offline -- /tmp/next-nle-bench-perf-output` — exit 101 at the same `rgba_relative_path` compile error.
   - No `bench_perf` performance report was produced; only the separate `core_perf` result above is available.
5. **Formatting / diff hygiene fails.**
   - `cargo fmt --all -- --check` — exit 1 — formatting diffs in `crates/nle-media/src/stream.rs`, `crates/nle-media/tests/e2e.rs`, `tests/benchmarks/fixtures.rs`, `tests/benchmarks/bench_perf.rs`, and related benchmark files.
   - `git diff --check` — exit 2 — new blank line at EOF in `crates/nle-bridge/Cargo.toml`, `crates/nle-core/Cargo.toml`, `crates/nle-media/Cargo.toml`, and `docs/SYNC.md`.
6. **Tauri M1 deliverable is absent.**
   - `git status --short -- apps/desktop/src-tauri` — 0 changes; no Tauri Command/IPC implementation was delivered.
7. **Contract arbitration remains open.**
   - `packages/contracts/` is unchanged, but Agent A's `docs/SYNC.md` entry `SYNC-20261207-A01` is `proposed` with C approval pending.
   - Open items: v1.1 fields/bodies, Rust `CommandClip` field preservation, new public RPC methods, root lockfile integration, and non-loopback transport policy.

#### Required before re-review

- Commit the complete M1 change set on `feat/a-m1-core-media` with a clean worktree.
- Integrate a canonical root `Cargo.lock` and pass `cargo test --workspace --locked`.
- Fix all compile, formatting, and diff-check failures.
- Make `bench_perf` compile and produce a fresh performance report.
- Deliver the Tauri Command/IPC changes required by M1.
- Resolve or explicitly defer each `SYNC-20261207-A01` arbitration item with Agent C approval.

### Agent C re-acceptance review — 2026-12-08 (`68a460b`)

**Verdict:** blocked; not merged. `main` remains at `6b2f828`; no `v0.2.0-m1-backend` tag and no M2 backend branch were created.

#### Passed checks

- Branch hygiene: `feat/a-m1-core-media` is clean, 1 commit ahead of `main`, 0 behind; parent is `6b2f828`.
- Boundary check: 0 changes under `apps/desktop/src/`, `packages/motion-engine/`, or `packages/shot-library/`; 0 shared-contract edits.
- `git diff --check main...HEAD` — exit 0.
- `npm run contracts:check` — exit 0; generated TypeScript unchanged.
- `npm run contracts:validate` — exit 0 — 5 schemas, 12 valid fixtures, 3 invalid fixtures rejected.
- `npm run typecheck` / `npm test` — exit 0 — 11 Node tests passed.
- `cargo fmt --all -- --check` — exit 0.
- `cargo test --workspace --locked` — exit 0 — 48 default Rust tests passed.
- `cargo test --workspace --locked --features nle-media/external-tools,nle-bridge/external-tools,next-nle-desktop/external-tools -- --test-threads=1` — exit 0 — 53 Rust tests passed, including real FFmpeg probe/proxy/cache/export parity and Tauri native command tests.
- `cargo build --release --workspace --locked` — exit 0.
- Fresh `bench_perf` run — exit 0 on macOS aarch64 release:
  - core batch100 p50 `5.069375 ms`, p95 `5.347208 ms`, p99 `5.417583 ms`;
  - resident RPC p95 `0.075875 ms`; IPC batch100 p95 `7.117791 ms`;
  - 1080p60 MG frame p95 `11.836125 ms`, p99 `12.580541 ms`;
  - 60-frame 1080p FFV1 bake `3115.216292 ms`, raw/encoded `7.901922×`;
  - export `3.892402417 s` / `15.414645 fps`, `60/60` decoded hashes equal;
  - parent peak RSS `141,000,704 B`, sampled FD peak `12`.
- Tauri Command/IPC surface is present and documented in `SYNC-20261208-A02`: project create/open/save/snapshot, dispatch/batch/undo/redo, media probe/import, render frame, export start/status, plus `nle://revision` and `nle://job-progress` events.

#### Blocking finding

1. **Required Clippy gate fails.**
   - `cargo clippy --workspace --all-targets --locked -- -D warnings` — exit 101.
   - `crates/nle-media/src/analysis.rs:323` — `double_ended_iterator_last` (`.last()` on `DoubleEndedIterator`).
   - `crates/nle-media/src/analysis.rs:379` — `needless_range_loop`.
   - `crates/nle-media/src/ffmpeg.rs:595` — `trim_split_whitespace`.
   - `crates/nle-media/src/ffmpeg.rs:626` — `manual_range_contains`.
   - `crates/nle-media/src/stream.rs:156` — `too_many_arguments` (8/7).
   - The same five lints fail with external-tool features enabled. CI runs Clippy with `-D warnings`, so this is a merge blocker.

#### Required before merge

- Fix the five Clippy findings without weakening or allow-listing the lints.
- Rerun `cargo clippy --workspace --all-targets --locked -- -D warnings` and the full M1 gate on a clean commit.

### Agent C combined A/B M1 acceptance — 2026-12-08

**Overall verdict:** Agent A M1 and Agent B M1 are merged into `main`; integrated contract, Node, Rust, and real Tauri macOS build/bundle gates pass. M1 is completed and sealed as `v0.2.0-m1-complete`.

#### Agent A — functional acceptance: PASS; merged

- Reviewed clean M1 commit `aba4313` from a separate archive; active backend worktree is on `feat/a-m2-engine-hardening` with 17 uncommitted M2 entries, which were not included in M1 acceptance and were not modified.
- Boundary check: 0 changes under `apps/desktop/src/`, `packages/motion-engine/`, or `packages/shot-library/`; 0 shared-contract edits.
- macOS-only cleanup present: no owned `windows-sys`, Named Pipe, Windows identity helper, Windows cfg, or Windows packaging target; Tauri bundle targets are `app` / `dmg`.
- `cargo fmt --all -- --check` — exit 0.
- `cargo test --workspace --locked` — exit 0 — 49 default Rust tests passed.
- Debug and Release `external-tools` workspace suites — exit 0 — 54 tests each, including real FFmpeg probe/proxy/cache/frame/export parity and Tauri native command tests.
- `cargo clippy --workspace --all-targets --locked -- -D warnings` — exit 0; previous five Clippy blockers are resolved.
- `npm run contracts:check` / `npm run contracts:validate` — exit 0 — 12 valid fixtures, 3 invalid fixtures rejected.
- Fresh `bench_perf` — exit 0 on macOS aarch64 release:
  - core batch100 p50 `4.900833 ms`, p95 `5.430542 ms`, p99 `5.710208 ms`;
  - resident RPC p95 `0.066042 ms`; IPC batch100 p95 `7.073166 ms`;
  - 1080p60 MG frame p95 `11.484125 ms`, p99 `12.537625 ms`;
  - 60-frame 1080p FFV1 bake `2756.386459 ms`, raw/encoded `7.901922×`;
  - export `3.504947584 s` / `17.118658 fps`, `60/60` decoded hashes equal;
  - parent peak RSS `148,881,408 B`, sampled FD peak `12`.
- Merged into `main` with `--no-ff` as `a42272b6397d4ea4119445390ff6b43781d04d93`; tag `v0.2.0-m1-backend` points at that merge commit.
- Post-merge `main` gates all pass: `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets --locked -- -D warnings`; `cargo test --workspace --locked` (49 tests); external-tools suite (54 tests); contract validation (12 positive / 3 negative / 5 schemas); generated TypeScript freshness; TypeScript typecheck; 11 Node tests.

#### Agent B — functional UI/runtime acceptance: PASS; merged

- Final delivery `c946b73` is committed, 5 commits ahead / 0 behind `main`, and the worktree is clean.
- Boundary audit: 0 changes under `crates/`, `apps/desktop/src-tauri/`, `packages/contracts/`, or `scripts/`; only `docs/SYNC.md` and `apps/desktop/M1-HANDOFF.md` are documentation changes outside B-owned implementation paths.
- `npm run check` — exit 0 — 12 valid fixtures / 3 invalid / 5 schemas; 244 UTF-8 files; 78 determinism files; 4 workspaces typechecked; **84 Node tests passed**.
- `npm run build --workspace @next-nle/desktop` — exit 0 — Vite production build with bundled fonts.
- Real Tauri integration on merged `main`:
  - `npm run tauri --workspace @next-nle/desktop -- build --no-bundle --ci` — exit 0 — release binary built at `target/release/next-nle-desktop`.
  - `npm run tauri --workspace @next-nle/desktop -- build --bundles app --ci --no-sign` — exit 0 — `target/release/bundle/macos/next-nle.app` (12.11 MiB).
  - 13 registered `#[tauri::command]` names compile; every command consumed by `TauriNativeBridge` is registered; `invoke(name, { input })` wrapper and `nle://revision` / `nle://job-progress` event names align.
  - GUI launch smoke — app process stayed alive and rendered the full workbench in WKWebView; screenshot confirmed contract `1.1.0` and explicit mock fallback when no `projectRoot` is injected.
- Native end-to-end project injection remains an M2 handoff: `window.__NLE_PROJECT__` / startup project directory and overlay titlebar config are not yet supplied by the native shell.

#### Current decision

- **Agent A:** M1 backend merged into `main` at `a42272b` and tagged `v0.2.0-m1-backend`.
- **Agent B:** M1 desktop/motion delivery merged into `main` at `2c008b0`; native Tauri compile/bundle and GUI launch smoke pass.
- **M1 overall:** `completed`; release tag `v0.2.0-m1-complete`.

### Agent A — precise acceptance gates

1. **Project round-trip:** load and save `project.schema.json` fixtures without losing fields, integer-microsecond precision, orientation, safe areas, tracks, anchors, cue-to-SFX, or variants.
2. **Command bus:** every mutation uses `EditorCommand`; `expectedRevision` is mandatory; stale commands return `REVISION_CONFLICT` with expected/actual revisions.
3. **Transactions:** `transaction.apply` commits all bodies or none; failure leaves project state, revision, and external side effects unchanged.
4. **Undo/Redo:** successful commands are invertible; Undo/Redo pass revision checks and produce deterministic state.
5. **Core purity:** `nle-core` has no Tauri, DOM, renderer, or OS media dependency.
6. **Media:** probe at least one H.264/AAC MP4 and one image; generate a proxy/transcode through a macOS capability-selected path; persist only relative paths.
7. **Bridge:** expose `core.health`, `core.project.open/get`, `core.command.apply/undo/redo`, `core.timeline.inspect`, and `motion.preview.frame`; enforce `core/motion/full` tool filtering.
8. **Tauri:** native shell boots on macOS Apple Silicon; native health command returns contract version.
9. **Tests:** focused Rust tests cover round-trip, conflict, transaction rollback, Undo/Redo, path rejection, and tier filtering.

### Agent B — precise acceptance gates

1. **Shell:** Tauri frontend builds and boots on macOS with WKWebView; it can display project metadata and a timeline preview without owning native media logic.
2. **Shared render entry:** preview, single-frame inspection, and export call one deterministic render function.
3. **Determinism:** identical `frame/fps/props/viewport/seed/handoff` produces identical serialized output and hash; tests cover changed inputs.
4. **Banned APIs:** motion render paths contain no `Math.random`, `Date.now`, `new Date`, system-clock reads, or unseeded randomness.
5. **Starter library:** at least three schema-valid shots covering `hook`, `action`, and `handoff`; all support `16:9`, `9:16`, and `1:1`.
6. **Continuity:** handoff state carries focus and momentum across shots; no full-stage reset at shot boundaries.
7. **Quality evidence:** produce representative frames, at least one motion window/contact sheet, final freeze frame, and a `quality-audit.schema.json` report.
8. **QC:** zero error-severity failures for safe area, subject occlusion, layout jump, determinism, and export parity.

### Agent C — merge red lines

- No unapproved `packages/contracts/` change.
- No generated-type drift or invalid/ignored schema fixture.
- No floating-point seconds at contract boundaries.
- No mutation path bypassing `EditorCommand`.
- No non-atomic transaction or silent conflict overwrite.
- No platform-specific path assumption.
- No render path using randomness or wall-clock time.
- No separate preview/export renderer.
- No quality audit with failed or missing error-severity evidence.
- macOS CI must pass.

### Exit evidence

- macOS CI run linked in `docs/SYNC.md`.
- Contract validation and generated freshness receipts.
- Rust and Node test receipts.
- M1 quality audit with artifact hashes.
- Agent C merge approval.

## M2 — Vibe Motion engine and shot library

**Status:** `done`

### Agent C M2 review — 2026-12-11 (`SYNC-20261211-C04`)

**Verdict:** A03 `BLOCKED`. A04 and A05 `APPROVED` for their scoped deliveries. M2 remains `blocked`.

- `main` at `2217e10` contains both delivery lines. B's integration includes 13 shots, Director QC, the asset pipeline, the native environment and revisions to the director skill. The B M2 handoff and C acceptance are pending.
- Eight of the nine integration gates passed on Apple Silicon. Clippy exited 101 at `crates/nle-media/src/analysis.rs:227`. Fresh evidence includes 148 Node tests, 78 default Rust tests, 96 external-tools Rust tests and an arm64 `.app` bundle. The packaged workbench click-through is pending.
- The historical a02 receipt retains `PARTIAL_FAIL` and differs from current HEAD on 8 of 33 source hashes. The H.264 and HEVC RGB fidelity failure remains blocking. Only hardware HEVC-alpha optimization is deferred to M4. FFV1 requires exact decoded RGBA parity. ProRes 4444 uses its existing alpha and color admission limits.

#### Exit blockers

1. Agent A aligns the new capture request limits while preserving the legacy shape, fixes cold audit publication, MG staging cleanup and Clippy, and returns the full gates and a paired benchmark on the final commit.
2. Agents A and B connect native MG preparation and Program preview. On the final packaged WKWebView workbench, B proves native preview, single-frame inspection and decoded FFV1 export agree for the same real footage and motion composite, revision, canvas and time.
3. Agent B delivers the M2 handoff and a current shot-library composite audit with actual artifact hashes and passing safe-area, layout-jump, determinism, subject-occlusion and decoded export-parity checks. Use reviewable subject bounds on representative footage. Automated semantic perception remains M3 work.
4. Agent B returns Apple Silicon click-through evidence for boot and titlebar, open/create, edit/undo/redo, native import/proxy, rendering, export progress and terminal status after an event gap, visible errors, Director QC and revision updates.
5. Agent C verifies the final macOS CI run, reviews the evidence and records approval before declaring M2 complete.

### Agent C M2 follow-up — 2026-12-11 (`SYNC-20261211-C05`)

**Status:** `blocked`. A06 scoped implementation review is complete. It addresses the capture boundary, Clippy, concurrent audit receipts and MG recoverable publication failures. The A06 benchmark remains `PARTIAL_FAIL` (M1/M2 exit 0/1). H.264 and HEVC absolute RGB and AAC companion video fail. AAC audio criteria pass. Stress QC fails with subject occlusion blocked. Keep a02, A06 and the A06 ablation unchanged. The packaged workbench remains unverified.

1. A07 implements the approved active-service ingest command and native pinned render path. Deliver FFV1 60/60 full decoded straight-RGBA hashes in matching order and count with PTS within one actual container tick, paired 4:2:0 residual results for the declared pressure fixture and both residual and absolute results for representative delivery scenes. Preserve the stress QC failure and all historical exits.
2. B delivers the M2 handoff and representative composites in all three orientations. After A07 integration, B exercises the final packaged WKWebView workbench and proves same-pin preview, native inspection and FFV1 export agree. C requires passing product QC with artifact hashes and reviewable subject bounds.
3. C verifies the final integration receipt and records acceptance from the commit, artifact and CI evidence before M2 can become `done`.

### Agent C M2 exit review — 2026-12-12 (`SYNC-20261212-C06`)

**Status** `blocked`. Candidate `e1e74c0` passed hosted macOS CI and all 18 local checks. Its unsigned arm64 bundle was built and fingerprinted. FFV1 preserved 60/60 decoded RGBA frames. Current H.264 and HEVC pressure and product delivery fail the frozen local-window criteria. Product ROI and A/V checks remain open. The historical a02 and A06 receipts retain their original exits.

1. A closes delivery fidelity and audio timing, completes the missing controls and validates a real failed export job. Keep source-matched benchmarks and all original inputs and thresholds.
2. B collects final packaged WKWebView click-through including the same-pin Program, frame inspection and decoded export proof. The current host requires explicit authorization for `local.next-nle.desktop`. Actual click-through and screenshots remain pending.
3. C runs the independent `sol` review on complete evidence and resolves effective P0/P1 findings before integrating on `main` or considering `v0.3.0-m2-complete`.

### Agent C M2 evidence update — 2026-12-12 (`SYNC-20261212-C06-FOLLOW-UP`)

**Status** `blocked`. The `8ae8912` code candidate passed the 18 local gates, hosted macOS CI, all eight C05 delivery comparisons and native Full service product QC in three orientations. Full-timeline product FFV1 parity is 51/51. Pressure FFV1 is 60/60. The legacy benchmark still reports exit 1 and the previous a02/A06 receipts retain their original exits.

The 2026-12-13 real WKWebView run reused the fingerprinted unsigned arm64 bundle. Native Program switching and Director QC ran in the packaged app. Two exit blockers remain. Opening or creating a different project leaves Save targeting the startup locator, where the checksum guard refuses the write. Importing an FFV1 source that requires a proxy reports that the native bridge cannot build one. See `SYNC-20261213-C06-WKWEBVIEW` for raw receipts and the remaining verification. The independent `sol` review, integration and release tag remain pending.

### Agent C M2 independent review — 2026-12-13 (`SYNC-20261213-C06-REVIEW`)

**Status:** `blocked`. Candidate `7e0f368` closed the sequential save and proxy issues and provided real packaged three-way frame parity and native polling evidence. Codex GPT-6.2 Sol verified these receipts and found nine P1 issues. Save must reject stale activations with identical project identities. Proxy reads and publication must be confined. The regular export must consume the Program pin. Project selection, QC identity, fractional frame timing, motion sample sufficiency and the remaining packaged scenarios require correction and fresh evidence.

### Agent C M2 seal — 2026-12-14 (`SYNC-20261214-C06-SEAL`)

Product candidate `02a76641f22fbe0a1f0c99b238ce3c4f441ad3bb` received a successful [macOS CI run](https://github.com/logex-linux/next-nle/actions/runs/49228469690). The unsigned arm64 bundle passed packaged workbench acceptance on macOS 15.8.3. Its executable SHA-256 is `8e6576ead038e80cc4f1d89363ef718d05f5cb2dfefcec3ed557e96c28a161d5`.

C05 passed eight delivery comparisons and native Full QC passed all three orientations with 51/51 FFV1 parity. The three pressure FFV1 files each matched 60/60 frames. The legacy benchmark exit remains 1. The frozen a02 and A06 data and the pressure absolute-fidelity failures remain available for audit. See the seal record for the local gate restart, original packaged gaps, full artifacts and independent review. The annotated release tag is `v0.3.0-m2-complete`.


### Agent A

- Transparent MG cache keyed by render determinants.
- Shared render snapshot for preview and export.
- Motion-window rendering and contact-sheet capture hooks.
- Export parity instrumentation.

### Agent B

- Full React/SVG/Canvas runtime with deterministic easing, particles, typography, and camera motion.
- Responsive shot templates for all launch orientations.
- Shot library coverage across all narrative roles and major categories.
- Complete `skills/vibe-motion-director/` workflow and QC outputs.

### Agent C red lines

- Library-first composition policy is enforced.
- Every shot has props/handoff schemas, continuity contract, orientation support, and QC requirements.
- No frame depends on ambient state.
- Golden evidence covers motion windows, not only stills.
- Any new renderer feature has determinism and parity tests.

### M2 live-integration handoffs (approved in `SYNC-20261209-C03`)

#### Agent A

- Inject `window.__NLE_PROJECT__` from the native shell with default and startup-argument project directory support.
- Add macOS overlay titlebar config and `window.__NLE_TITLEBAR__` handshake.
- Evaluate raising or configuring the current 300-second `start_exports` limit; never truncate silently.
- Keep native Tauri commands/events as the only supported desktop integration path; port `17420` HTTP dev bridge is deprecated / out-of-scope.

#### Agent B

- Consume injected project target and overlay titlebar handshake without query-string workarounds.
- Replace mock-only media import/proxy flows with native project-relative asset selection where the shell supplies a locator.
- Run packaged-app click-through acceptance for open/create, dispatch, undo/redo, render frame, export progress, errors, and revision events.
- Continue deterministic motion runtime, responsive shot templates, library coverage, and director/QC evidence.

## M3 — Perception, anchors, and variant matrix

**Status:** `done`

Sprint 1 architecture and additive v1.2 contract are frozen in `SYNC-M3-C01` after independent a6api GPT-6.2 Sol design review. Sprint 1 does not claim real-material semantic model certification, multi-matrix native Program/export identity, final `.app` acceptance or M3 completion.

Sprint 2 delivered the packaged Apple Vision helper and real-material capability/fallback matrix, approved-anchor native QC positive/negative evidence in 16:9 / 9:16 / 1:1, adaptive props + FFV1 frame-hash parity, shot-library evidence and real-backend cue/variant regressions (`SYNC-M3-C04`). The local gate suite is green (Node 327; Rust 229 default / 270 external-tools). M3 is complete under `SYNC-M3-C05`. The multi-frame Apple Vision window (`windowTimesMicros`, contiguous global frame times) measures every sampled frame, merges only subjects present in the entire window with a measured union bbox and minimum confidence, and spans the full observation interval; `ApprovedSubject::covers` keeps fail-closed semantics, so a single-frame observation cannot be stretched by `endMicros` over later frames. NativeQc keeps its 3-adjacent-frame capture window. The packaged unsigned arm64 `.app` SHA-256 `9cee7b9f…` passed the real WKWebView click-through (capabilities, window Vision run, explicit override with raw-truth disk proof, Cue accept/undo/redo, variant conflict/atomic rebase/stale rejection, adaptive preview, Director QC negative `blocked` and positive `pass` with approved anchor, same-pin hash parity). M3 five red lines are backed by real receipts; no new lint suppression; v1.2 stays additive and v1.0/v1.1 fixtures remain frozen.

### Agent A

- macOS perception pipeline with confidence and normalized bounds.
- Semantic anchor persistence and query.
- Cue-to-SFX suggestion/ linking.
- Variant overlay evaluation, conflict detection, and rebase.

### Agent B

- Anchor visualization and editing.
- Variant comparison and selection UI.
- Anchor-aware safe-area and subject-occlusion handling.
- Adaptive motion props derived from approved perception output.

### Agent C red lines

- Perception output is deterministic for a fixed model/version/input or clearly marked non-deterministic with evidence.
- Confidence and bounds validate against contracts.
- Variant application is atomic and revision-safe.
- UI cannot silently alter perception truth.
- macOS capability and fallback behavior is documented and tested.

### M4 Hybrid Fusion programme (SYNC-M4-C01)

- Product line: **Real-Virtual Hybrid NLE** — live-action footage, Apple Vision person segmentation/tracking, deterministic motion graphics, and variant matrix in one macOS production tool.
- Sprint 1 vertical slice (delivered): additive `depthLayer` on MG clips (`above_subject` default / `behind_subject`); packaged `nle-vision-helper --segment balanced|accurate` producing bounded, frame/helper/quality-bound gray8 matte cache under `.analysis/masks/`; one shared `RenderEngine::render_frame` path `background footage → behind_subject MG → masked subject foreground → above_subject MG` used by preview and FFV1/export; Director QC excludes `behind_subject` only from overlap contribution while approved evidence and `above_subject` fail-closed rules stay intact; deterministic cross-frame tracking interpolation; Inspector `景深层级` toggle.
- Sprint 1 deferred (explicitly not claimed): one-key hybrid director pipeline command and workbench entry; shot-library templates consuming tracking/depth props; updates to `skills/vibe-motion-director/SKILL.md`. These remain Sprint 2 start work.
- Sprint 2 retained red lines: p50/p95/p99 + peak memory baselines; large-project UI latency; final application icon; security/privacy/rollback review; a real 16:9 + 9:16 hybrid flagship film produced by `next-nle` itself and packaged `.app` click-through.
- Determinism honesty: segmentation/tracking carry `unverified` with repeated-run evidence; deterministic local fallback or explicit error (`SEGMENTATION_UNAVAILABLE`) — never fabricated masks. Contract stays v1.2 additive; v1.0/v1.1/v1.2 fixtures frozen.

## M4 legacy performance and release requirements — Real-Virtual Hybrid NLE performance and macOS release

**Status:** `done`

### Agent C M4 exit record (`SYNC-M4-C04`)

- Final candidate: `feat/m4-hybrid-fusion @ df3e1dc4f78c33a2ee61583a5544badb459d4913`; hosted macOS CI run `49785210529` success; 13/13 offline gates pass.
- Agent C approves the release performance budgets in `target/m4-sprint2b/perf/SUMMARY.md` §8.3; the measured release receipt shows no over-budget regression.
- `UNAVAILABLE_NO_DEV_CERT`: no Apple Developer ID credentials are available, so the release candidate is ad-hoc signed. The ad-hoc signed `.app` + `.dmg` were mounted on real hardware, launched, and completed the M1 smoke flow and the M4 real-virtual closed loop / `原生质检` PASS.
- `docs/RELEASE-SECURITY-ROLLBACK.md` conditions C-1..C-3 are closed; the C-4 residual risk is formally accepted in `docs/SYNC.md` (`SYNC-M4-C04`).

### Agent A

- [x] Benchmark harness for probe, proxy, playback, command apply, render, and export.
- [x] p50/p95/p99 and peak-memory baselines on macOS Apple Silicon.
- [x] Hardware capability matrix and fallback verification.
- [x] Signed/notarized release candidates as applicable.

### Agent B

- [x] Startup, timeline interaction, and large-project UI performance.
- [x] Accessibility and input-latency verification.
- [x] Release UI states, error states, and recovery flows.

### Agent C red lines

- [x] No regression beyond approved budgets without explicit waiver.
- [x] Golden comparisons include tolerance and platform notes.
- [x] Security, privacy, and rollback review pass.
- [x] The macOS release candidate installs, launches, and completes the M1 smoke flow.
- [x] Final tag points at a clean, validated commit.

---

## M5 — Tauri Built-in AI Director Workbench, `nleScene` v2 & Public Open-Source Release

**Status:** `done`

### Scope (Sprints 1–3)
- **Sprint 1 (Route B — AI Director Workbench):** Dockable right-side AI Director panel (`apps/desktop/src/director/`) with `@clip` / `@time` / `@anchor` / `@canvas` pill mentions, Esc-stop (`1000ms` double-Esc guard), connection settings, and turn log; Mandatory Two-Stage Physical Gate (`crates/nle-bridge/src/director.rs`, `apps/desktop/src-tauri/src/director_commands.rs`); atomic active-session `TurnUndo`; dual-channel `DirectorTransport` (Keychain/0o600 BYOK OpenAI-compatible SSE + allowlisted local CLI `pi`/`codex`/`claude`).
- **Sprint 2 (Route A — Motion Engine v2 & Visual Weapon Library):** `nleScene` v2 offline graphics sandbox (`dom`/`canvas2d`/`webgl`, fail-closed SwiftShader + vendored Three.js r170 MIT, locked `getContext`, `OffscreenCanvas` disabled, `NLEMotion.spring`, BigInt multi-sample motion blur, `<= 2600` sub-frame budget); single-path `RenderEngine::render_frame` non-destructive film color grading (`clean_editorial`, `cine_warm`, `teal_orange`, `kodak_2383`, `noir_mono`, `custom`, `plate_frame` invariant); modular Clean-room skills (`skills/vibe-motion-director/`) & 4 Clean-room Web Scene v2 recipes (`packages/shot-library/web-scenes/`).
- **Sprint 3 (3D Architectural Flagship & Open-Source Seal):** 100% copyright-clean 13.5s (405f @ 30fps) 4-act continuous 3D architectural studio flagship (`flagship-architectural-studio.html`) exported in both `16:9` and `9:16` with `405/405` FFV1 RGBA parity and `6/6` segments triple-order SHA-256 identity; public `README.md` rewrite; scratch draft cleanup; synced `THIRD_PARTY_NOTICES.md` across root, app bundle, and all 3 agent plugin directories; final arm64 `.app` (`18.21 MiB`) & `.dmg` (`9.51 MiB`) verified and sealed as `v0.6.0-m5-complete` (`SYNC-M5-C03`).

### Agent C Freeze & Seal Record (`SYNC-M5-C01` / `C02` / `C03`)
- Independent blind reviews: Sprint 1 Design (`2f4d6cb6`) & Code (`e1475124`); Sprint 2 Design (`47c731b3`) & Code (`56121ac2`); M5 Final Seal (`9035dfd3`, 0 P0 / 1 P1 resolved by syncing plugin `THIRD_PARTY_NOTICES.md` copies).
- Contracts remain strictly additive `v1.3.0` (`30 valid / 36 invalid / 5 schemas`; `v1.0–v1.3` frozen sets untouched).
- Offline gates: `515/515` JS tests (`contracts` 27 / `motion-engine` 68 / `shot-library` 39 / `desktop` 381), `78/78` shot-library evidence + 3 continuity chains, `0` Clippy warnings (default & external-tools), `320` default / `368` external-tools Rust tests passed (`3` ignored).

### Agent C Red Lines
- [x] Stage 1 physically blocks all mutating commands and leaves `project.json` / `revision` untouched.
- [x] Stage 2 executes strictly via `EditorCommand`, preserves user `overrides`, and enforces command allowlist.
- [x] `TurnUndo` fails closed on revision conflict and does not lie across app restarts.
- [x] Zero plaintext secrets in `project.json`, frontend storage, `argv`, or logs/errors.
- [x] `nleScene` v2 WebGL/Three.js + motion blur + single-path color grading verified byte-exact (`405/405` FFV1 parity, triple-order SHA-256 match).
- [x] Final arm64 `.app` + `.dmg` built & mounted-DMG verified, full offline gates + hosted macOS CI PASS, sealed as `v0.6.0-m5-complete`.
