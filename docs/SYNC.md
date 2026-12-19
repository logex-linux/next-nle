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
| `/Users/linnx/Documents/开发/07-nle` | `main` | `2217e107d36d0b28e1e6ae51aa09fe85c4d6bcc3` | C review; A/B M2 already merged | Governance review only in this pass; no A/B business-code edits | None |

The former `/Users/jyxc-dz-0100191/非工作用途/*` registry paths are retired. `git worktree list` on 2026-12-11 reports only the worktree above. Local `m2` and the local remote-tracking ref `origin/archive/m2-unused-20261209` both point to `b6111649cc07580b0d639ddd76bebdd6e8e4e807`. No worktree is registered for `m2`.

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

> Historical request below is preserved from the pre-arbitration worktree. Its pending decisions are superseded by the approved `SYNC-20261208-C01` above; it is not the current contract policy. The alternate-lockfile approach was unavailable and is superseded by canonical root lockfile integration.

## SYNC-20261207-A01 — v1 gaps and Agent A implementation scope

- Date: 2026-12-07
- Agent: A
- Type: contract
- Status: proposed
- Worktree / branch: `next-nle-backend` / `feat/a-m1-core-media`
- Base: `88171e7` (`v0.1.0-contracts`)
- Contract version: `1.0.0` -> unchanged pending C arbitration
- Approval: pending Agent C; this entry does not approve a contract change.
- Scope: core commands/transactions/history/variant evaluation; bounded FFmpeg/cache/composition/analysis; resident bridge, CLI/MCP and Tauri backend; benchmark and golden capture. No frontend, motion-runtime, shot defaults, shared-schema or governance-policy edits.
- Invariants: UTF-8, project-relative POSIX paths, canonical i64 microsecond strings, deterministic core, one revision per outer command, no partial transactions, immutable shared preview/frame/export snapshot, explicit failures and measured evidence.
- Requested arbitration:
  1. `linkGroupId`, source-out interval, `AnchorRef`, anchor-bound MG, explicit `handoffIn/Out`, named checkpoints and ripple commands have no v1 fields/bodies. Do not invent persistent extensions; expose only compatible lower-level primitives until approval.
  2. Rust `CommandClip` drops `playbackRate`, `gainDb`, `pan`, `transform`, subtitle `text/language/styleRef`, although insert-clip schema permits these properties. Rust optional fields serialize as null, violating schemas. Backend must preserve validated original JSON and consume approved definitions rather than silently lose fields.
  3. Public RPC enum has no probe/proxy/cache-ingest/export/composite-tool methods. Native/backend Rust APIs may implement them; new public RPC names require C approval. An unsupported existing method must return an explicit error, never fabricated quality evidence.
  4. Owned manifests need local crate dependency edges and an isolated benchmark target. Canonical root `Cargo.lock` belongs to C: A will generate an owned review lockfile using Cargo's alternate-lockfile option, leaving the root lock untouched. C must integrate this lockfile before locked CI/merge.
  5. Cross-device raw TCP cannot safely carry bearer tokens without TLS. Only loopback token RPC over SSH/TLS tunnels will be offered; non-loopback plaintext binds are rejected.
- Acceptance: fixture identity and rejection; transaction rollback/history/revision/patch/locked-track constraints; UTF-8/traversal/symlink confinement; exact frame selection and lossless RGBA cache/export parity; tool-tier/auth checks; Debug/Release and target-specific compilation; cold/warm p50/p95/p99, throughput and resource peaks.
- Risks / non-goals: v1 does not encode linked/ripple dependencies or subtitle rasterization; no claim of 1080p60, HEVC-alpha, Whisper accuracy, native Windows boot or long-duration soak until exercised with fresh evidence.
- Baseline: only contract smoke tests exist; toolchain and FFmpeg require explicit discovery. Offline Cargo default home lacks dependencies; bootstrap Cargo home will be checked next.
- Follow-ups: C approves additive v1.1 fields/methods and shared lock; B supplies deterministic RGBA frames and render determinant digests; A records exact executable bindings and fresh evidence below.

## SYNC-20261208-A02 — implemented M1 backend bindings (v1.1)

- Agent: A; branch: `feat/a-m1-core-media`; arbitration: `SYNC-20261208-C01`.
- Scope: backend-owned Rust, canonical root lockfile, tests and this integration record. No frontend, motion-runtime, shot-library or shared-contract edits.
- Tauri v2 registers the commands below with `ManagedBackend`; every call uses `invoke(name, { input: DTO })`. DTO properties are camelCase; unknown properties are rejected. Time values are canonical **decimal strings**, never JSON numbers; revisions are nonnegative integers. `command` is the approved `EditorCommand` envelope, while batch `commands` are **CommandBody** objects, not envelopes.

| Command | `input` DTO | Successful result |
| --- | --- | --- |
| `project_create` | `{projectRoot: string, project: Project}` | `{projectId, projectRoot, project, revision, saved: null, revisionEventEmitted}` |
| `project_open` | `{projectRoot: string, locator: string}` | Same receipt, with `saved: {locator, contentHash}` |
| `project_save` | `{locator, expectedRevision, expectedContentHash?: string}` | `{relativePath, contentHash, revision}` |
| `get_snapshot` | `{variantId?: UUID}`; pass `{}` for base | `{project, revision, projectId, projectRoot}` |
| `dispatch` | `{command: EditorCommand}` | `{commandResult: {event, revision}, revisionEventEmitted}` |
| `dispatch_batch` | `{commandId: UUID, expectedRevision, commands: CommandBody[]}` | Same as dispatch; one all-or-nothing transaction/revision |
| `undo` / `redo` | `{commandId: UUID, expectedRevision}` | Same as dispatch |
| `media_probe` | `{locator}` | `{relativePath, contentHash, probe: MediaProbe, probeBackend}` |
| `media_import_probe` | `{locator, assetId: UUID, kind: "footage"\|"audio"\|"image", commandId: UUID, expectedRevision}` | `{asset: Asset, probeBackend, commandResult, revisionEventEmitted}`; appends one asset atomically, does not insert a timeline clip |
| `render_frame` | `{timeMicros: I64Micros, variantId?: UUID, canvasId?: UUID}` | `{revision, timeMicros, width, height, rgbaHash, rgbaLocator, rgbaBase64, colorSpace: "sRGB", alphaMode: "straight", pipeline: "preview-frame-export-shared"}` |
| `start_exports` | `{expectedRevision, exports: ExportSpec[]}` | `{jobIds: string[], revision}` |
| `job_status` | `{jobId}` | Job receipt described below |

`ExportSpec = {locator, startMicros, endMicros, variantId?, canvasId?, voiceIntervals?: [{clipId, startMicros, endMicros}]}`. Export outputs must be confined `.mkv` locators; intervals must be positive, at most 300 seconds. Reference export is FFV1 + PCM, not a delivery-codec performance promise. `render_frame` returns straight RGBA8 in row-major order; base64 is bounded by the 16 MiB IPC budget. The hashed `.analysis/*.rgba` artifact is also retained locally.

### State, persistence, errors and events

- Native operations hold an active-session read lease until completion; project replacement cannot silently discard an in-flight edit. Creating/opening another project while the current project is unsaved is rejected. Save remembers the last persisted content hash; replacing a changed file requires the correct hash and fails with `SOURCE_CHANGED` otherwise. Opening another project creates a new project-scoped session; MG bindings/job-status/history are runtime state, not implicitly restored from disk. Wait for exports to finish before replacing a session.
- Application/input failures reject with `{code: string, message: string, data: object, retryable: boolean}`. Revision conflicts preserve `data.expectedRevision`/`actualRevision`; failed transactions preserve `data.commandPath` and conflict coordinates. Missing outer `input` is a Tauri invocation/protocol error before the command runs. Event delivery failure never rolls back a committed mutation: inspect `revisionEventEmitted`, then resynchronize with `get_snapshot`.
- `nle://revision`: `{projectId, revision, commandId: UUID|null, reason: "create"|"open"|"dispatch"|"import", event: {commandId, revision, commandType}|null}`. Listen before dispatch; identify the project and ignore stale revisions. Undo/Redo/outer batches emit one successful revision event; rejected mutations emit none.
- `nle://job-progress`: `{jobId, projectId, revision, locator, state, phase, completedFrames, totalFrames, renderProgress, result?, error?}`. States: `QUEUED`, `RUNNING`, `SUCCEEDED`, `FAILED`; phases: `queued`, `starting`, `render`, `mixAudio`, `encode`, `complete`, `failed` (or `enqueue` on submission failure). Render counters count **actual rendered frames**; `renderProgress = completedFrames / totalFrames` is not encode/global completion. Query `job_status` after missed events. Result is the reference-export receipt; error is `{code,message}`. Two workers, maximum 16 pending jobs, maximum 64 retained receipts; expired/unknown jobs return `NOT_FOUND`. Observers run outside queue locks; observer panics are reported without destroying queryable status. Output reservations are case-folded and publication never overwrites an output that appeared concurrently.
- Tool paths can be configured with `NLE_FFMPEG` / `NLE_FFPROBE`; otherwise discovery uses PATH and `/Applications/ffmpeg` on macOS. No media process starts for core-only health/edit/catalog operations. If ffprobe is unavailable, `probeBackend = "ffmpeg-diagnostic-degraded"`; this is explicitly degraded evidence, not ffprobe verification.

### Approved public RPC additions and transport

All public calls use `{jsonrpc:"2.0", id, method, params}` with strict per-method schemas from `nle-ctl --toolset full --catalog` / MCP `tools/list`:

- `motion.composite.compile`: `{commandId, expectedRevision, recipe}` -> `{command, revision, executed:false}`. Recipes: `word_captions`, `arrange_beats`, `cut_pauses`, `instantiate_mg`; compilation is deterministic/read-only. Submit the returned command explicitly with `core.command.apply`.
- `media.probe`: `{locator}`; `media.proxy.prepare`: `{locator, maxWidth?}` -> probe / proxy receipts.
- `media.cache.ingest`: `{clipId, key, locator, expectedRevision, variantId?, video?}` -> `MgCache`. Key: `{shotId, sourceHash, props, viewport: CanvasSpec, seed, handoffIn, handoffOut, codec:"preferred"|"ffv1", fps}`. Raw input requires `.rgba` and full frame coverage; `video:true` decodes a transparent provider video. All clip/canvas/fps/handoff determinants and revision are checked before binding; a stale post-bake revision leaves an unbound artifact, not a stale active cache.
- `media.export.start` / `media.export.status`: same params/results as their native counterparts.
- Default transport is resident same-user Unix Socket / Windows Named Pipe, with bounded framed UTF-8 JSON. TCP requires a 32..128-character ASCII Token even on loopback. Non-loopback additionally requires `--allow-remote`; unspecified/wildcard/multicast addresses are always rejected. Raw TCP does **not** encrypt the Token: use an SSH/TLS tunnel on untrusted networks. Tokens are removed before dispatch and never returned by capability negotiation.

### Fresh behavioral evidence (before final performance gates)

- `cargo test --workspace --locked --features nle-media/external-tools,nle-bridge/external-tools,next-nle-desktop/external-tools -- --test-threads=1`: exit 0; contracts 6, native 7, bridge 13, core 19, media 8 = **53 tests**. Includes real hashed asset import, public probe/proxy/MG ingest/frame/export/status, rendered-frame progress, destination-race cleanup, lossless RGBA/FFV1 parity and exact PTS seek. Queue callback deadlock and native save/type bugs were reproduced with failing tests before repair.
- Native Windows execution, Whisper accuracy, semantic detection, long-duration soak, hardware alpha codecs and 1080p60 playback are not established by these tests. Final measurements and target checks follow below.

### Performance and platform receipt

- Release `bench_perf` exited 0 on Apple M2 / 16 GiB / macOS 14.5. Full raw receipt: `tests/benchmarks/results/m1-macos-aarch64.json`; methodology and tail latency: `tests/benchmarks/results/README.md`; golden PNG: `tests/golden/m1-mg-frame.png`.
- p95: CLI process-cold **3.718250 ms**, MCP process-cold **4.111917 ms**, resident Unix Socket RPC **0.048375 ms**, core batch100 **5.109583 ms**, IPC batch100 **6.652583 ms**, 1080p MG frame **10.882166 ms**. Cold p99/max remained **173.261750 / 176.261292 ms**; no outliers were dropped and OS caches were not flushed.
- 60-frame 1080p FFV1 MG bake **2777.736833 ms**, **7.669401×** raw/encoded ratio. Export **3.59938775 s / 16.669502 fps** with **60/60 decoded hashes equal**; no 60 fps export claim. Parent peak RSS **151,781,376 B**, 20 ms sampled FD peak **12** over **16.604831 s**; not child-aggregate or soak evidence.
- `cargo test --workspace --release --locked --features nle-media/external-tools,nle-bridge/external-tools,next-nle-desktop/external-tools -- --test-threads=1`: exit 0, **53 tests**. The initial bootstrap strip-debug warning was resolved for subsequent builds using the existing toolchain library path, not a source/profile workaround.
- `cargo check --workspace --all-targets --target x86_64-pc-windows-gnu --locked`: exit 0, including native Tauri commands/tests and all CLI/benchmark targets. Fixed the Windows `OpenProcessToken` import to its actual `System::Threading` module. Added `icons/icon.ico` embedding the **unchanged existing** `icons/icon.png` pixels; no timeline, frontend or shot visual defaults changed. Installed the x64 GNU Rust target and MinGW resource/compiler tools locally to perform the check. This is cross-compilation, **not native Windows execution**.
- `cargo build --workspace --target x86_64-pc-windows-gnu --locked` with `CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc`: exit 0; linked the Windows x64 workspace executables, including desktop Tauri and CLI/MCP. No Windows execution is claimed.
- Final required gates, in order, all exited 0: `cargo fmt --all -- --check`; `git diff --check`; `cargo test --workspace --locked` (**48 default tests**); `npm run contracts:validate` (**9 v1 + 3 v1.1 positives, 3 negatives, 5 schemas**); `cargo check -p next-nle-desktop --all-targets --locked`. `npm run contracts:check` also exited 0 with generated TypeScript unchanged.
- Canonical root `Cargo.lock` is the only acceptance lockfile; the obsolete isolated lock/helper was removed. Generated caches/media/export spools remain outside the repository; only the small receipt and golden PNG are included.

## SYNC-20261208-A03 — macOS-only backend cleanup

- Date: 2026-12-08
- Agent: A
- Type: implementation
- Status: verified
- Worktree / branch: `../next-nle-backend` / `feat/a-m1-core-media`
- Base: `68a460b5141a94edb9b263e1fba3c47badfaad11`
- Contract version: `1.1.0` unchanged; no shared contract, frontend or motion/shot implementation changes.
- Authority: the user's explicit macOS-only instruction and `DECISION-MACOS-ONLY` in `main` commit `a0e54093bdc0052b79dab6c38fb6657dc4fd229f`. That governance commit was published during cleanup and was read before submission. No governance edit or merge was fabricated.
- Supersession: this entry retires the earlier dual-platform transport/build requirements in A01/A02; those entries remain historical evidence, not current supported-platform instructions.

### Removed / retained

- Deleted `crates/nle-bridge/src/windows_identity.rs` and `apps/desktop/src-tauri/icons/icon.ico`; removed Windows SID, Named Pipe endpoint/client/server, hidden-process flags, `.exe` lookup, NVENC/QSV/AMF selection and all owned Windows cfg branches.
- Removed the direct `windows-sys` target dependency and its four Win32 feature groups. `cargo update --workspace --offline` upgraded zero packages and removed only the `nle-bridge -> windows-sys` lock edge.
- Deleted the ignored stale `gen/schemas/windows-schema.json` and obsolete generated `tests/benchmarks/.tmp/workspace` mirror. Benchmark scripts/receipts no longer advertise unsupported-platform checks; historical macOS timings and hashes are unchanged, not remeasured.
- `nle-core` remains pure Rust / OS-free. Removed device-name and trailing-dot/space portability restrictions; POSIX confinement, control-character, traversal and canonical wire validation remain. A new behavioral regression failed before the fix and now accepts valid host filenames.
- Media and bridge have explicit macOS-only compile guards. Default IPC is same-user Unix Domain Socket with the existing permissions, framed UTF-8, limits and token-protected opt-in TCP policy unchanged. AsyncRead/AsyncWrite and immutable Frame/RenderSnapshot boundaries remain.
- Preserved `/Applications/ffmpeg`, configured/PATH discovery, VideoToolbox with `-allow_sw 1`, native HEVC-alpha preference, ProRes 4444 / lossless alpha fallback, and the shared preview/frame/export reference pipeline. No new throughput claim is made.
- Desktop build rejects unsupported target OS; bundle targets are only `app` / `dmg`, capabilities apply only to `macOS`. Tauri `app.windows` / capability `windows` are **application-window keys**, not Windows OS configuration, and remain untouched. Existing PNG/visual defaults and all 13 native commands/events are unchanged.
- Upstream Tauri/Tokio cross-target lock entries are retained because Cargo resolves them for the canonical lock; they are not an owned implementation. The selected macOS graph has no Microsoft binding crates. Tauri's mandatory `tauri-winres 0.3.7` build-resource helper remains upstream; no fork/manual lock pruning was introduced.

### Fresh macOS evidence

- Required gates in order: `cargo fmt --all -- --check`; `git diff --check`; `cargo test --workspace --locked` (**49 tests**); `cargo check -p next-nle-desktop --all-targets --locked` — all exit 0.
- Debug and Release full `external-tools` workspace suites — each exit 0, **54 tests**, including real hashed import, probe/proxy/cache/frame/status, asynchronous export cleanup/progress and exact RGBA/FFV1 parity.
- `npm run contracts:validate` — exit 0; **9 v1 + 3 v1.1 positives / 3 negatives / 5 schemas**.
- Owned source/dependency/test/config residual scan and selected macOS dependency graph checks passed. Fresh machine-readable receipt: `tests/benchmarks/results/macos-only-verification.json`.

## SYNC-20261208-C02 — M1 backend merge and UTF-8 font gate approval

- Date: 2026-12-08
- Agent: C
- Type: implementation
- Status: approved
- Worktree / branch: `/Users/jyxc-dz-0100191/非工作用途/1207vibemontage` / `main`
- Base: `7b43684`
- Contract version: `1.1.0` unchanged
- Summary: Merge accepted Agent A M1 commit `aba4313` into `main`, tag the verified backend baseline, and approve Agent B's binary-font exception for the UTF-8 gate.

### Backend merge

- Merge commit: `a42272b6397d4ea4119445390ff6b43781d04d93` (`--no-ff`).
- Tag: `v0.2.0-m1-backend` points at the merge commit.
- Conflicts were limited to `docs/SYNC.md` and `tests/benchmarks/README.md`; resolution preserved both the macOS-only architecture decision and Agent A's historical A01/A02/A03 implementation records.
- The active backend worktree was not modified; its uncommitted M2 changes remain outside this merge.

### Post-merge gates

- `cargo fmt --all -- --check` — exit 0.
- `cargo clippy --workspace --all-targets --locked -- -D warnings` — exit 0.
- `cargo test --workspace --locked` — exit 0 — 49 Rust tests passed.
- `cargo test --workspace --locked --features nle-media/external-tools,nle-bridge/external-tools,next-nle-desktop/external-tools -- --test-threads=1` — exit 0 — 54 Rust tests passed.
- `npm run contracts:check` — exit 0 — generated TypeScript unchanged.
- `npm run contracts:validate` — exit 0 — 12 valid fixtures, 3 invalid fixtures rejected, 5 schemas compiled.
- `npm run typecheck` / `npm test` — exit 0 — 11 Node tests passed.

### UTF-8 font gate decision

- **Decision:** approved.
- Agent B's change adds `.woff`, `.woff2`, `.ttf`, and `.otf` to `scripts/check-utf8.mjs` binary extensions.
- Rationale: bundled font files are binary and must not be decoded as UTF-8 text; the change preserves strict UTF-8 validation for all text files while preventing false failures on valid font assets.
- The same change is applied on `main` by Agent C so Agent B can sync `main` without owning or re-editing the governance script.
- Agent B's worktree was read only and was not modified.

### Follow-ups

- Agent B syncs the merged `main`, resolves the previously recorded v1.1 mock/type integration failures, commits the M1 frontend delivery, and requests final merge review.
- M1 overall remains open only for Agent B; backend M1 is merged and tagged.

## SYNC-20261209-B01 — M1 frontend delivery: workbench, motion runtime, shot library

- Date: 2026-12-09
- Agent: B
- Type: implementation
- Status: approved
- Worktree / branch: `../next-nle-frontend` / `feat/b-m1-ui-motion`
- Base: `main` @ `0f4d6e2` (merged in `222128e`); head `8503cb9`
- Paths changed: `apps/desktop/src`, `apps/desktop/tests`, `apps/desktop/scripts/capture.ts`, `apps/desktop/M1-HANDOFF.md`, `apps/desktop/package.json`, `packages/motion-engine`, `packages/shot-library`, `package-lock.json` (workspace dependency edges only), this entry.
- Contract version: `1.1.0` unchanged; no `packages/contracts/` edits.
- Summary: Commits the M1 frontend accepted functionally in C's combined A/B review, syncs with `main`, and resolves the recorded v1.1 integration failures.
- Compatibility: non-contract
- Migration: none
- Approval: approved by Agent C on 2026-12-09 after integrated M1 gates and real Tauri macOS build/bundle validation.

### Blocker resolution (BOARD "Agent B — merge readiness")

- Uncommitted delivery → `265c69f` (M1 baseline, 117 files); stale base → `222128e` merges `main` with no conflicts; branch is 4 commits ahead / 0 behind `main` after this entry.
- C-owned `scripts/check-utf8.mjs` → local edit reverted before the baseline commit; the version from `main` (approved in C02) is in effect; no diff against `main`.
- `apps/desktop/src/bridge/mock-bridge.ts:108` TS2366 → `mutate()` covers every v1.1 `CommandBody` with a `never` guard. `timeline.ripple_insert/remove/trim` are a port of `crates/nle-core/src/ripple.rs` (`apps/desktop/src/bridge/ripple.ts`); `checkpoints.upsert/remove` follow `editor.rs` (`NOT_FOUND` on missing collection/id). Demo project uses `schemaVersion: "1.1.0"`.
- `apps/desktop/tests/shell.test.ts:7` → already expects `1.1.0` via `main`; no B edit needed.

### Shared-package edits for review

- `packages/motion-engine/src/scene/svg.ts` — SVG ids are namespaced per document with a deterministic digest (`namespaceSvgIds`). Fixes a real render bug: two scenes on one page resolved `url(#clip0)` to the wrong `clipPath`, hiding the program-monitor title. Output stays byte-identical per input; regression `packages/shot-library/tests/svg-ids.test.ts`.
- `packages/shot-library/shot-library.json` — regenerated index (10 shots).

### Evidence (macOS arm64, head `8503cb9`)

- `npm run contracts:check` / `npm run contracts:validate` — exit 0 — generated types fresh; 12 valid fixtures, 3 invalid rejected, 5 schemas.
- `npm run check` — exit 0 — UTF-8 265 files; large-file 247 candidates ≤ 10 MiB; determinism 76 render-source files; 4 workspaces typechecked; **74 Node tests** (contracts 5, motion-engine 28, shot-library 16, desktop 25), 0 failed.
- `npm run build --workspace @next-nle/desktop` — exit 0 — Vite production build with bundled fonts.
- `git diff --check` — exit 0; `git status` — clean.
- `npm run validate:shots --workspace @next-nle/shot-library` — exit 0 — 10 shots, 132 shot×orientation×locale configurations, 118 handoff pairs; determinism PASS; 0 errors, 0 warnings.
- `npm run evidence:shots --workspace @next-nle/shot-library` — exit 0 — **60/60 configurations PASS**, continuity chains 16:9 / 9:16 / 1:1 (6 boundaries each) PASS; 60 schema-validated `quality-audit.<locale>.json` reports, 381 PNG frames/contact sheets; export raster diff 0.000%, pixel determinism identical. Artifacts in gitignored `packages/shot-library/.tmp/qc-evidence` (regenerable): `REPORT.md` sha256 `79fd59d80cdcf18d77fc836def1898872e4cdb7b60c469c9d2b50c74bde4f4c8`; concatenated audits sha256 `61e85be437c09de352fd7c40e5f919bbb23f42143d86278649b7300c43157b8f`.
- Workbench capture (`npm run capture --workspace @next-nle/desktop`, mock bridge) — 9 screenshots; insert/undo clip count `36 → 37 → 36`; 196-clip timeline drag p50/p95 16.7 ms.

### Risks / non-goals

- Desktop runs against `MockBridge` in the browser; the Tauri `EditorBridge` path is consumed unchanged and was not exercised end-to-end in WKWebView in this entry.
- Overlay titlebar inset activates only with `?titlebar=overlay` / `window.__NLE_TITLEBAR__` until the window config lands.

### Follow-ups

- Agent C: final M1 merge review of `feat/b-m1-ui-motion`; review the two shared-package edits above.
- Agent A: Tauri overlay titlebar (`titleBarStyle`, `hiddenTitle`, `trafficLightPosition`) and the `__NLE_TITLEBAR__` handshake.

## SYNC-20261209-B02 — desktop UI bound to native Tauri commands

- Date: 2026-12-09
- Agent: B
- Type: implementation
- Status: approved
- Worktree / branch: `../next-nle-frontend` / `feat/b-m1-ui-motion`
- Base: `8edc8e0` (B01)
- Paths changed: `apps/desktop/src/bridge/tauri-bridge.ts` (new), `apps/desktop/src/bridge/rpc-bridge.ts`, `apps/desktop/src/state/session.ts`, `apps/desktop/src/vite-env.d.ts`, `apps/desktop/tests/tauri-bridge.test.ts`, `apps/desktop/M1-HANDOFF.md`, this entry.
- Contract version: `1.1.0` unchanged; no backend, contract or governance edits.
- Summary: The desktop shell called a non-existent `nle_rpc` Tauri command, so inside the native app the session would always fall back to the mock. The UI now consumes the 13 commands registered in A02 exactly as documented (`invoke(name, {input})`, camelCase DTOs, decimal-string times, EditorCommand envelopes for `dispatch`, history DTOs for `undo`/`redo`, `nle://revision` and `nle://job-progress` events).
- Compatibility: non-contract
- Migration: none for A. To open a real session the shell (or `tauri dev`) supplies an existing directory via `window.__NLE_PROJECT__ = {projectRoot, locator?}`, `?projectRoot=`, or `VITE_NLE_PROJECT_ROOT`; without it the UI reports the reason and uses the mock.
- Risks / non-goals: not yet exercised inside a running WKWebView window; media import stays mock-only (native import needs a project-relative locator, which the browser file picker does not provide); export cancellation has no native command.
- Approval: approved by Agent C on 2026-12-09 after integrated M1 gates and real Tauri macOS build/bundle validation.
- Evidence:
  - `npm test --workspace @next-nle/desktop` — exit 0 — 35 tests, including 10 `tauri-bridge` cases against a strict double of the A02 DTOs.
  - `nle-ctl --project-root <tmp> --embedded --toolset full --request -` with `core.project.open {project}` — exit 0 — the real kernel accepts the demo project and the 196-clip stress project.
  - `npm run check` — exit 0 — 84 Node tests (contracts 5, motion-engine 28, shot-library 16, desktop 35); `npm run build --workspace @next-nle/desktop` — exit 0; `git diff --check` — exit 0.
- Follow-ups: Agent A — inject `window.__NLE_PROJECT__` (and the overlay titlebar handshake) from the shell.

## SYNC-20261209-C03 — M1 frontend approval, Tauri integration evidence, and M2 handoffs

- Date: 2026-12-09
- Agent: C
- Type: architecture
- Status: approved
- Worktree / branch: `/Users/jyxc-dz-0100191/非工作用途/1207vibemontage` / `main`
- Base: `0f4d6e2`
- Contract version: `1.1.0` unchanged
- Summary: Approve B01/B02, record real Tauri macOS integration evidence, close M1, and define the A/B M2 live-integration handoffs.

### Approval and merge

- `SYNC-20261209-B01` — **approved**.
- `SYNC-20261209-B02` — **approved**.
- Boundary audit passed: `c946b73` changes no `crates/`, `apps/desktop/src-tauri/`, `packages/contracts/`, or `scripts/` files.
- Frontend M1 merged into `main` with `--no-ff` as `2c008b0`.

### Integrated gates

- `npm run contracts:check` / `npm run contracts:validate` — exit 0 — 12 valid fixtures, 3 invalid fixtures rejected, 5 schemas; generated TypeScript unchanged.
- `npm run check` — exit 0 — 244 UTF-8 files, 78 determinism files, 4 workspaces typechecked, **84 Node tests passed**.
- `npm run build --workspace @next-nle/desktop` — exit 0 — Vite production build with bundled fonts.
- `cargo fmt --all -- --check` — exit 0.
- `cargo clippy --workspace --all-targets --locked -- -D warnings` — exit 0.
- `cargo test --workspace --locked` — exit 0 — 49 Rust tests passed.
- `npm run tauri --workspace @next-nle/desktop -- build --no-bundle --ci` — exit 0 — release binary built at `target/release/next-nle-desktop`.
- `npm run tauri --workspace @next-nle/desktop -- build --bundles app --ci --no-sign` — exit 0 — macOS app bundle built at `target/release/bundle/macos/next-nle.app` (12.11 MiB).
- Tauri surface check — 13 registered commands compile; all commands consumed by `TauriNativeBridge` are registered; `invoke(name, { input })` and `nle://revision` / `nle://job-progress` align.
- GUI launch smoke — process remained alive and rendered the full workbench in WKWebView; with no project root injected, the UI explicitly reported the reason and fell back to `MockBridge` while displaying contract `1.1.0`.

### M2 handoffs

1. **Agent A — native project injection and overlay titlebar**
   - Inject `window.__NLE_PROJECT__ = { projectRoot, locator? }` from the native shell, supporting both default and startup-argument project directories.
   - Add macOS overlay titlebar configuration: `titleBarStyle: "Overlay"`, `hiddenTitle: true`, traffic-light positioning, and `window.__NLE_TITLEBAR__ = "overlay"`.
   - After injection, Agent B performs real click-through acceptance: open/create project, dispatch edit, undo/redo, render frame, export job, and event refresh inside WKWebView.
2. **Agent B — live integration acceptance**
   - Consume the injected project target and overlay handshake without query-string workarounds.
   - Replace mock-only media import/proxy paths with native project-relative asset selection where the shell provides a locator.
   - Validate native job progress, errors, revision events, and export results in the packaged app.
3. **Deprecated / out-of-scope**
   - The independent HTTP dev bridge on port `17420` is **deprecated / out-of-scope** and must not consume A/B maintenance effort. Native Tauri commands/events are the supported desktop integration path.
4. **Export duration limit**
   - The current `start_exports` 300-second duration cap remains visible and enforced. Agent A must evaluate in M2 whether to raise it or make it configurable; no silent truncation is permitted.

### Release

- M1 is completed and sealed with tag `v0.2.0-m1-complete`.
- Agent B M2 branch: `feat/b-m2-live-integration`, based on the latest `main`.

## SYNC-20261209-A03 — M2 engine, capture/audit integration and measured partial performance acceptance

- Agent: A; type: implementation; status: **pending Agent C review**.
- Worktree/branch: `../next-nle-backend` / `feat/a-m2-engine-hardening`; base `0f4d6e2` (M1). Newer main B01/B02/C03 entries above were copied verbatim; backend source and approved schemas did not drift from the paired M1 reference.
- Contract `1.1.0` unchanged; no edits to frontend, motion-engine, shot-library, contracts, manifests or lockfile. This entry does **not** declare M2 performance fully accepted.
- Logical commits: `cdc761d` determinant/shared-snapshot/streaming engine; `4419a25` encoded-cache integrity and exact AV parity; `fefe877` captured evidence and native/RPC integration. Benchmark/report/handoff follow in the final scoped commit.

### Supported Agent B / Director interfaces

Existing RPC methods are extended rather than inventing unregistered aliases. CLI `nle-ctl`, resident Unix Socket RPC and MCP `motion|full` toolsets share the catalog and strict validation. Native invocation remains `invoke(name, { input })`.

- Native **`capture_motion_window`** accepts strict camelCase `CaptureOptions`: optional `clipId`, `startMicros`, `endMicros`, `timesMicros`, `variantId`, `canvasId`, `expectedRevision`; defaults `autoMg:false`, `sampleCount:12`, `columns:4`, `thumbnailWidth:320`.
- RPC **`motion.preview.window`** supplies the same capture options. A legacy request containing only explicit times and legacy variant/canvas selectors retains the M1 frames/revision shape. Supply a capture option such as `sampleCount` to request contact sheets. Native typed defaults always select the new capture path.
- Times are canonical decimal-string i64 microseconds; revision is an integer. Ranges are half-open; supplied samples outside them fail. Bounds: 1..24 samples, 1..8 columns, 96..640 thumbnail width, at most 300s/range; auto-MG requires at least3 samples, at most16 windows/192 candidates.
- Capture response includes snapshot/capture hash, revision, cacheHit, receipt relativePath, representativeFrames, all artifacts, contactSheets, motionWindows and finalFreezeFrame. PNG labels preserve full exact timestamps/frame numbers, using two lines at narrow widths. Contact sheets and window evidence include **all candidate samples**, not just selected representatives.
- `autoMg:true` selects opening/action/result per MG window. Windows and representatives are chronologically ordered by exact microseconds; final freeze is the latest exact time, not the largest frame index. Different times can intentionally share a frame number at low fps.
- Native **`quality_audit`** / RPC **`motion.audit.run`** accept strict `QualityOptions`: nested `capture`, optional variant/canvas selectors, `subjectBox`, export locator/profile/start/times and `exportAudioEndMicros`; layout-jump limit0.12 and overlap limit0.25 by default.
- `exportAudioEndMicros` requires an exportLocator, nonnegative export start and positive audio window <=10s. Audio is requested default-mix alignment, not supplied voice/ducking-interval certification.
- Audit response is a wrapper containing **`audit`**, snapshotHash, receipt relativePath, capture, exportParity and methodology. Validate `result.audit` against the approved quality-audit schema, not the wrapper. Unknown subject evidence is **blocked**. Native/RPC errors preserve revision/transaction coordinates; capture/audit are read-only and never increment revision.
- Existing `start_exports` / export RPC accept optional profile `ffv1|h264|hevc` (defaultffv1). FFV1 uses MKV; delivery supports MKV/MP4/MOV and explicitly composites onto opaque black. No cancellation or arbitrary new native command is claimed.

Example RPC capture (an already-open project/revision is required):

```json
{"jsonrpc":"2.0","id":"m2-contact","method":"motion.preview.window","params":{"startMicros":"0","endMicros":"1000000","sampleCount":12,"columns":4,"thumbnailWidth":320,"expectedRevision":3}}
```

Native audit example: `invoke('quality_audit', {input:{capture:{autoMg:true,sampleCount:12},exportLocator:'delivery.mkv',exportProfile:'ffv1',exportStartMicros:'0',exportTimesMicros:['0','500000'],exportAudioEndMicros:'1000000'}})`.

### Determinism, integrity, budgets and methodology

- MG key/cache epoch3 canonicalizes shot/source/props/viewport/seed/handoff/fps/duration/codec and aliases lossless->ffv1. Encoded SHA-256 is stored in codec-validation metadata and checked on every reuse; raw frames remain independently hashed. Unchanged reuse does not rewrite files. Epoch3 prevents reuse of pre-checksum admission metadata.
- Shared immutable RenderSnapshot freezes resolved topology, variant/canvas, source plans, MG bindings, anchors and Cue-SFX before preview/capture/export. Process codec diagnostics do not become rendering determinants.
- HEVC-alpha/ProRes admission software-decodes first/middle/last RGBA frames: RGB MAE<=2, alpha MAE<=1, max alpha<=4, black/white composites<=2 and transparent pixels preserved. FFV1 remains the exact RGBA option; ProRes is tolerance-admitted, not claimed mathematically lossless.
- Capture/audit cache epoch4 checks bounded receipt checksum, identity, actual schema and referenced artifact hashes before reuse. Checksums are integrity checks, **not signatures** against an actor able to rewrite JSON and sidecar.
- Parity uses the actual decoded stream timebase (ffprobe or FFmpeg showinfo); one tick is ceil-converted to microseconds and reported, not a universal1ms claim. FFV1 requires full RGBA hashes. Delivery thresholds and outlier ratios remain visible, even when they fail.
- Audio searches +/-2048 stereo sample frames and reports both channels, offset, frame-count delta and per-channel RMS. Successful measurement is separate from delivery acceptance (offset/count delta<=1 frame and per-channel normalized RMS<=0.05); silent references do not invent alignment.
- Streaming retains one rendered RGBA frame plus256KiB writer, audio-only spool and bounded caches. Queue remains2 workers/16pending/64retained statuses; publication is atomic/no-overwrite. Export still rejects >300s, >100000frames or >8GiB logical RGBA work. At1080p60 the latter conservatively limits ranges to about17.25s; no silent truncation and no raised-duration claim.
- Safe-area, nonblack opening, RGB layout delta and supplied/contrast subject-box checks are **sampled thumbnail diagnostics**, not OCR, semantic segmentation or design certification. Full-frame high-detail stress imagery legitimately flags intrusion/layout changes; findings and evidence are retained.

### Fresh paired Release measurements — performance acceptance PARTIAL_FAIL

Same Apple M2/8 logical CPUs/16GiB, macOS14.5, Rust1.100.1. Immutable M1 source `0f4d6e2` and current M2 were built independently, then timed serially. Both use the identical60-frame1920x1080 RGBA sequence at60fps. The table below is first pair **a01**; final source-current pair **a02** is appended below. These two paired runs are not a statistical speed guarantee; OS caches were not flushed.

| Metric | Fresh M1 | Fresh M2 | Assessment |
|---|---:|---:|---|
| FFV1 MG bake |2735.234ms|2782.251ms|No improvement; checksum verification adds work|
| FFV1 raw/encoded compression |7.6694x|7.6694x|Unchanged64889551 encoded bytes|
| FFV1 export |16.6377fps|39.1895fps|2.355x;60/60 full decoded hashes equal|
| Render-frame p95 |10.680250ms|7.239416ms|Lower in this run|
| Resident RPC p95 |0.066458ms|0.059125ms|Lower in this run; framing/validation included|
| Batch100 RPC p95 |6.479000ms|6.476458ms|Essentially unchanged|
| Parent peak RSS |141049856B|120750080B|Not aggregate FFmpeg RSS|
| Sampled parent FD peak |12|12|20ms sampling can miss transients|
| Contact sheet12frames |not available|247.298ms|Verified full timestamp labels/PNG hashes|
| Contact cache reuse |not available|4.031ms|SHA verified, no rewrite|

- M2 MG reuse: FFV1 405.896ms; preferred460.780ms. Preferred requests admit **ProRes software fallback**, bake6287.745ms/3.0796x; explicit HEVC-alpha attempt+fallback54110.321ms; explicit ProRes6192.201ms. **Hardware-alpha bake/compression target is unmet**. ProRes sampled RGB MAE around0.0065, alpha MAE0; transparent corners/half edges additionally exercised in real small external-tools regressions, not inferred from this stress fixture.
- H264 delivery: hardware-required VT path succeeded,54.8105fps, but sampled RGB MAE mean7.3999/max7.9800 and max outlier ratio0.34205 fail the existing RGB<=3 acceptance. HEVC delivery:3.2262fps via software-allowed VT fallback; actual execution is hardware-or-software **unverified**, RGB mean6.8616/max7.3832 also fails. Alpha is opaque-black by policy, not transparent delivery.
- Sampled export PTS max error334us for MKV, inside its actual1/1000 tick; MP4 audio case error0. FFV1 sampled RGB/alpha errors0 and full baseline60-frame hashes equal.
- Real AAC delivery audio:48000 expected/decoded stereo frames, offset0/frame-count delta0, channel normalized RMS0.003659. Audio acceptance itself passes; its benchmark section still fails overall because delivery **video** RGB exceeds3. No silence alignment or lossless AAC claim.
- Generated quality audit validates the actual approved JSON schema and Rust DTO, but this full-frame stress scene returns **fail** for12 sampled alpha-safe-area intrusions and RGB layout delta0.153485>0.12; subject remains blocked without evidence. This is not a fabricated passing audit.
- **Benchmark process exits: M1=0, M2=1**. M2 persists the complete receipt before failing for exportComparisons/captureQuality/audioAlignment. Never treat a measured offset or successful API call as quality acceptance; no tolerance was widened to fit the result.
- Small committed receipt: `tests/benchmarks/results/m2-macos-aarch64.json` (~31KiB), including source hashes and all percentile buckets. Full reports/media remain outside Git: `/tmp/next-nle-m1-paired-20261208-a01/performance.json` and `/tmp/next-nle-m2-paired-20261208-a01/performance.json`; logs use matching `.log` paths. The artifact label reflects the task date; execution was UTC2026-12-09.

### Independent blind review and final source-current gates

Same-provider blind-review request failed before producing findings with **402 frozen budget pool**; no same-model PASS is claimed. User-authorized pi Step5 performed an independent read-only blind review without prior reviewer output/implementation notes. Findings were repaired and behaviorally tested:

1. Stereo right-channel mute was invisible: new test first failed, then passes with both-channel measurement/per-channel RMS and a separate acceptance gate; a measured9-frame shift is rejected rather than automatically PASS.
2. M2 failed sections still exited0: benchmark now persists receipts then exits nonzero; the real failed stress run demonstrated exit1.
3. Same-length encoded MG corruption reused stale admission: encoded SHA/epoch3 now rejects it and missing checksum metadata, with stable no-rewrite valid reuse tests.
4. Universal1ms was mislabeled container tick: exact MKV/MP4 timebases and strict timing-cache regressions now drive reported tolerance.

Earlier targeted review regressions also cover forged capture/audit receipts, alpha-only FFV1 loss, reverse MG track order/sub-frame final freeze and full candidate evidence. Native tests preserve strict DTO/defaults and revision errors. The current generated320px contact sheet was visually inspected; minimum96px timestamp last-digit rendering is unit-tested.

All six mandatory gates executed sequentially on the current source and **exit0**:

- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets --locked -- -D warnings` — zero warnings/errors; no new lint suppressions.
- `cargo test --workspace --locked` — **62 passed**.
- `cargo test --workspace --locked --features nle-media/external-tools,nle-bridge/external-tools,next-nle-desktop/external-tools -- --test-threads=1` — **75 passed**, real FFmpeg.
- `cargo build --release --workspace --locked` — includes Tauri backend, all CLI/MCP/RPC binaries.
- `npm run contracts:validate` — **12 valid,3 invalid rejected,5 schemas**, plus locator/motion-bound/method-coverage checks.

Gate logs: `/tmp/next-nle-m2-final-{fmt,clippy,default,external,release,schema}.log`. Rust environment uses stable-aarch64 toolchain, isolated CARGO_HOME `/tmp/next-nle-rust-bootstrap/cargo`, target `/tmp/next-nle-a-target`; no dependency/lock changes. `git diff --check` and protected-path scope audit pass; no media/cache artifacts are submitted.

### Remaining acceptance limits / C03 follow-up

- Hardware HEVC-alpha speed/compression and lossy delivery RGB targets are **not accepted** on this machine; do not advertise M2 as a fully passing performance release. Agent C must retain these failures when assessing the branch.
- This batch does not implement or claim C03 project-root startup injection/overlay-titlebar handshake, packaged WKWebView live click-through, signing/bundling, hour-long soak or aggregate child-process RSS. Those are explicit live-integration follow-ups, not evidence supplied by unit tests or a release backend build.
- The300s cap is retained, not raised or configurable; the stricter logical-work budget is disclosed above. Native Tauri remains supported; deprecated port17420 bridge is not revived.

### Final source-current pair a02 — no lint suppressions, acceptance still PARTIAL_FAIL

Final diff review found two newly introduced `allow(dead_code)` fixture annotations. They were removed rather than excused: fixture modules are public only inside benchmark/test binaries, with no production API/workload/threshold changes. All six gates were rerun sequentially: exit0, default62/external75 tests. A second fresh serial M1/M2 pair was measured from the final source; do not use a01 as the final run.

| Metric | Final M1 a02 | Final M2 a02 |
|---|---:|---:|
| FFV1 MG bake |2835.190ms|2909.538ms|
| FFV1 compression |7.6694x|7.6694x|
| Same-API FFV1 export |16.2068fps|33.4015fps|
| Render p95 |10.639250ms|8.419125ms|
| Resident RPC p95 |0.051000ms|0.061042ms|
| Parent peak RSS |140869632B|129810432B|
| Contact generation/cache |not available|283.851ms /5.041ms|

- Adjacent same-snapshot spooled reference15.2673fps versus streaming FFV135.7149fps; sampled RGB/alpha0, full baseline60/60 FFV1 hashes equal. Final native H26448.2057fps still fails RGB mean7.3999/max7.9800; HEVC2.2096fps still fails RGB mean6.8616/max7.3832, hardware/software execution unverified. Never compare lossy opaque delivery as a lossless speedup.
- MG final bake/reuse: FFV12909.538/431.476ms; preferred6610.304/467.719ms admits ProRes3.0796x; HEVC-alpha attempt/fallback66531.761ms; explicit ProRes6972.054ms. Hardware-alpha target remains unmet. Final audio offset0/count delta0/channel normalized RMS0.003659; audit/fidelity failures remain unchanged.
- Final M1 exit0 / M2 exit1. Source-current reports: `/tmp/next-nle-m1-paired-20261208-a02/performance.json`, `/tmp/next-nle-m2-paired-20261208-a02/performance.json`, matching logs. The committed receipt now uses a02/source hashes and preserves a01 report references. Two runs expose timing variation (including RPC regression in a02), not statistical significance.
- No new lint suppressions remain in the M2 diff. Final correction is committed separately without amending prior commits. Same-model blind review was unavailable; post-fix behavioral regression/gates are evidence, not a second same-model blind approval.

## SYNC-20261209-A04 — C03 native startup and bounded long exports

- Agent: A; worktree `../next-nle-backend`; branch `feat/a-m2-engine-hardening`. Base `265ec37b12144a4a608e78f633011bc6442ccc41`; implementation `f783c757e85244c20e4844fe81f9024dae3c8193` (desktop) and `51b0a5692d39864c3f4a4520b8515cadc00d69fe` (media/bridge).
- Status: **PASS** for the Agent A gates and scoped native smoke below; Agent B workbench click-through and Agent C approval are **UNVERIFIED** here. No merge or push. Contract `1.1.0`, frontend, motion/shot packages, CI and prior benchmarks are unchanged. Cargo adds a direct edge to already-locked `libc` for macOS process and disk limits; no version changes.

### Native handoff

- CLI `--project-root <dir>` / `--project-locator <relative-path>` (also `--flag=value`) take precedence per field over `NLE_PROJECT_ROOT` / `NLE_PROJECT_LOCATOR`. With neither root supplied the app uses `~/Library/Application Support/local.next-nle.desktop/projects/default`. Without a locator it opens or atomically creates `project.json`; an explicit locator must already identify a confined regular project file. Out-of-root, malformed and missing explicit targets fail; existing invalid data is not replaced.
- The shell opens the project before creating the window. The first document script can read `window.__NLE_PROJECT__` as a frozen `{ projectRoot, locator }` and `window.__NLE_TITLEBAR__` as `"overlay"`; no query-string fallback is required. Injection and top-level navigation are restricted to the packaged app origin or the configured dev origin, depending on build mode. The macOS window uses Overlay, a hidden title and traffic-light offset `(14, 14)`.
- Fresh unsigned stock `.app` on macOS 14.5/arm64: live process, native window ID and default project with schema `1.1.0` (`target/c03-stock-launch.log`). Separately, a packaged WKWebView probe using the same Rust shell and window config passed all three launches (default, CLI overriding both environment variables, and environment-only). Its first script checked both globals, called native `get_snapshot` before `project_open`, reopened the same ID and wrote `wkwebview-verified.json` via native `project_save` into each isolated project root. Accessibility reported the window for all three. CLI evidence visibly shows the traffic lights, no title text, `tauri:` and `overlay`: `target/c03-wkwebview-htayulpb/cli-window.png`; `target/c03-smoke-run.log` records three passes and exit 0. These are ignored local artifacts, not the Agent B workbench.

### Export behavior and limits

| Policy | Default | Configuration / resource ceiling |
|---|---:|---|
| Requested range | 3600 s (was 300 s) | `NLE_EXPORT_MAX_DURATION_SECONDS`, integer `1..86400`; physical PCM bound can reject sooner |
| Frames | 1,000,000 (was 100,000) | `NLE_EXPORT_MAX_FRAMES`, integer `1..1000000` |
| Encoder deadline | `clamp(4 × ceil(rangeSeconds), 120, 86400)` s | `NLE_EXPORT_ENCODER_TIMEOUT_SECONDS`, integer `1..86400`; per encoder attempt including pool wait, not a whole-job SLA |

- `MediaConfig.export_limits` can supply an explicit policy; invalid config fails instead of falling back. Queue and worker apply the same duration/frame/mixed-PCM checks; the old 8 GiB *logical RGBA* budget is removed, not treated as disk or resident bytes. The per-frame canvas cap remains 128 MiB, with a one-frame producer and 256 KiB writer. Up to 4,096 reference hashes are retained, with `frameHashesComplete` and `referenceFrameHashSequence` covering the distinction; video is not shortened.
- Mix in 30 s blocks, 48 kHz stereo f32. Mixed PCM is bounded at 4 GiB, prepared EBML PCM at 8 GiB and encoded staging at up to 8 GiB. Prepared audio is removed before encode. The per-stage free-space check leaves 512 MiB headroom and divides the remainder between two workers; it is not a cross-process reservation or cumulative output quota. macOS file-size limits and the process watchdog fail individual encodes rather than publish shortened results. Staging is private, cleaned on normal error/timeout, and output publication never overwrites an existing destination. Abrupt process termination or external volume interference is not a cleanup guarantee.
- EBML detection uses the header; seek once on FFmpeg output per prepared window and read later chunks by sample offset. Other containers use input seek with up to 1 s preroll and an accurate output trim, preserving AAC priming, and do not write persistent export PCM chunks. A short audio clip source fails; a cue may end at its natural EOF. Original draft behavior reproduced `INVALID_PCM` on real AAC; no tolerance was relaxed.
- Real 601 s FFV1/MKV exports at 16×16/10 fps: **6,010 decoded frames each**, final PTS **600,900,000 µs**. AAC/MP4-family input used **21 direct chunks**; EBML input used **one 230,784,000-byte preparation, 21 reads, zero direct decodes**. Both match the independent AAC reference byte-for-byte around 30 s; tail offsets/count deltas and both channel RMS errors are zero. Also checked an exact fractional-timing EBML mix, truncated-source rejection, destination-race/timeout cleanup and the OS file cap. See `target/c03-long-export-evidence.json`. A separate 1080p60 queue test admits a 601 s range; this is not a 1080p encode measurement.

### Fresh gates and remaining acceptance

- Exit 0: `git diff --check`; `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets --locked -- -D warnings` (also with the external-tools feature set); `cargo test --workspace --locked` (**73 passed**); `cargo test --workspace --locked --features nle-media/external-tools,nle-bridge/external-tools,next-nle-desktop/external-tools -- --test-threads=1` (**91 passed**); `cargo build --release --workspace --locked`; `npm run contracts:validate` (**12 valid, 3 rejected, 5 schemas**); `npm run tauri --workspace @next-nle/desktop -- build --bundles app --ci --no-sign -- --locked` (one stock `.app`). Workspace logs `target/c03-gate-{default,external,release,tauri}.log`; isolated Cargo cache and target were present and reused.
- **FAIL** (historical M2 verdict `PARTIAL_FAIL`, not rerun or replaced): a02 retains FFV1 16.2068 → 33.4015 fps with 60/60 hashes, H.264/HEVC RGB MAE failures and unmet HEVC-alpha speed/compression; benchmark exit 1. C03 does not change the accepted performance thresholds or evidence.
- **UNVERIFIED**: complete native Agent B click-through (edit/undo/redo, preview/export/progress and revision events), production signing/notarization/DMG, one-hour soak, prolonged 1080p/large-media throughput and aggregate parent/child RSS. Agent C to review both commits, the raised defaults and bounded receipt semantics, and coordinate cross-branch front-end acceptance. No new independent blind review is claimed.

## SYNC-20261209-A05 — C03 independent review follow-up

- Agent: A; worktree `../next-nle-backend`; branch `feat/a-m2-engine-hardening`. Two read-only pi blind reviews (`step-5-working`, max) completed on the A04 desktop and media/bridge implementation ranges, without earlier findings. This is not Agent C approval.
- `2f965c074500551d35c98e28984612743e909682` (desktop): retry staging-name collisions without removing another writer's file. Publish via macOS exclusive rename, retaining the atomic hard-link fallback where supported; fail closed if neither primitive is available. Test payload escaping without Node on the default gate, retain the JS origin test on the external gate, and explicitly deny WKWebView new windows.
- `6a3578575e6bf870e7fd420d98957163710122b8` (media/bridge): share the 4,096-interval, audio-clip-ID and positive-range voice checks before output creation. Quantize both clipped audio endpoints on the programme sample grid; EBML preparation uses the same frame range as the mixer. Dispatch job notifications through one bounded 64-event mailbox per queue so a stalled observer cannot hold workers, a pool permit or staging. Events are best effort under saturation; `job_status` is authoritative. The direct Rust progress hook must remain nonblocking.
- Behavioral Red exits were 101 for each of: fractional clip endpoint losing the second sample, invalid voice reaching the media process, and a blocked observer keeping a timed-out job `RUNNING`. All three pass after the changes. The blocked-observer regression reaches `FAILED/TIMEOUT` and removes staging before the observer is released. The queue-cap test now stalls the encoder instead of the observer; the cap and reservation assertions are unchanged.

### Fresh verification

- Exit 0: `git diff --check`; `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets --locked -- -D warnings` (also with the external-tools feature set); `cargo test --workspace --locked` (**78 passed**); `cargo test --workspace --locked --features nle-media/external-tools,nle-bridge/external-tools,next-nle-desktop/external-tools -- --test-threads=1` (**96 passed**); `cargo build --release --workspace --locked`; `npm run contracts:validate` (**12 valid, 3 rejected, 5 schemas**). Both workspace test runs had 0 failed/ignored. Logs: `target/c03-review-{default,external,release,contracts}.log`.
- Real 601 s FFV1/MKV repeat: AAC and EBML inputs both give 6,010 frames, final PTS 600,900,000 µs, exact seam PCM and zero stereo tail RMS, offset and count delta. AAC: 21 direct reads. EBML: one 230,784,000-byte preparation and 21 chunk reads. Both retain 4,096 reference hashes plus the full sequence digest. Evidence: `target/c03-review-long-export-evidence.json`.
- `npm run tauri --workspace @next-nle/desktop -- build --bundles app --ci --no-sign -- --locked` exit 0. Stock app process alive, schema `1.1.0` default project created, native window ID 35210. Packaged probe build and run both exit 0; default, conflicting CLI/env and env-only startup passed. Each mode denied a loopback cross-origin popup and top-level navigation (no HTTP requests reached the listener), then completed native project read/save. CLI screenshot shows overlay traffic lights and hidden title: `target/c03-wkwebview-i4d0ci32/cli-window.png`. Local-only artifacts: `target/c03-review-{tauri,stock-launch,probe-build,probe-run}.log`.

### Remaining acceptance

- **PASS** for these scoped Agent A gates. **UNVERIFIED** on exFAT/network volumes without hard links, arbitrary WebView redirect paths, direct callbacks that block, and pipe-holding descendants that leave the encoder process group. The encoder watchdog is not a whole-job deadline. Agent C should review the two follow-up commits and notification delivery semantics together with A04 before coordinating Agent B's actual native edit/undo/redo/preview/export/progress/revision click-through. Signing/notarization/DMG, one-hour soak, prolonged 1080p throughput, aggregate RSS and abrupt-termination cleanup remain **UNVERIFIED**.
- Historical M2 verdict `PARTIAL_FAIL` is unchanged; no thresholds, contract, frontend, CI, benchmark code or main changes. No merge, rebase or push.

## SYNC-20261211-C04 — M2 integration review and acceptance decisions

- Date: 2026-12-11
- Agent: C
- Type: architecture | quality
- Status: C04 is Agent C’s post-merge review of `2217e10`. M2 remains `blocked`.
- Worktree / branch: `/Users/linnx/Documents/开发/07-nle` / `main`
- Base: `2217e107d36d0b28e1e6ae51aa09fe85c4d6bcc3`
- Governance paths: `docs/SYNC.md`, `docs/BOARD.md`.
- Contract version: `1.1.0`. The `191f9ed..2217e10` diff under `packages/contracts/` is empty. C accepts the two direct `libc` edges in `nle-media` and `next-nle-desktop` for this review. The root `Cargo.lock` adds only those edges to the existing `0.2.191` package. Both locked Rust test suites resolved it. Future root lockfile changes require a dependency rationale, C authorization and a locked receipt.

### Git topology and ledger correction

- `git rev-parse --show-toplevel`, `git worktree list`, `git branch -a`, `git status --short --branch` and `git log --graph --oneline --decorate --all -40` each exited 0. The only registered worktree is the path above. `main` and its local `origin/main` ref were both at `2217e10`. Local `m2` tracks `origin/archive/m2-unused-20261209` at `b611164`. The two archive refs are at the same commit, one archive-only commit beyond `main`. Local `m2` is not checked out. The three paths in the original registry are absent on this host.
- `2217e10` merges `4db2237` (B integration) and `ce1fd82` (A line). `4db2237` contains `75fb9fc`, `cfe76a6`, and `c7dd00f`. B's changes integrate the asset pipeline and native environment, add three shots to reach 13, and add Director QC and revise the existing director skill. `git diff --name-status 191f9ed..4db2237 -- crates apps/desktop/src-tauri packages/contracts scripts Cargo.lock` exited 0 with no paths. Attribution follows the integration history and handoffs.
- A03 through A05 are present on the A line. The committed board at this HEAD still showed M2 as `planned`. The committed sync log had no B M2 handoff or prior C approval for the already-present M2 merges. This ledger records the §7 approval gap. B's handoff and C's acceptance remain pending.

### A03–A05 decisions

| Delivery | Decision | Scope and evidence |
|---|---|---|
| `SYNC-20261209-A03` — capture, audit and cache integrity | **BLOCKED** | Typed capture and audit preserve editing state and revision. Cache misses write evidence under `.analysis`. Checksums and schema/artifact verification provide integrity checks. The current CLI reproduces the new-option `motion.preview.window` mismatch. Cold same-key audit publication also requires a concurrency regression. |
| `SYNC-20261209-A04` — C03 startup and long export | **APPROVED** | Scoped to native startup and streaming export. CLI fields override environment per field, then defaults apply. The shell provides the frozen project payload and overlay titlebar global on the allowed origin. Native navigation is restricted and popups are denied. Default range and frame ceiling are 3,600 s and 1,000,000 frames, subject to PCM and other resource ceilings. The 601 s regression exercised a 16×16, 10 fps encode. The streaming path drops the old 8 GiB logical RGBA limit, keeps up to 4,096 hashes and records the full sequence digest. The spooled reference still has its own bounds. |
| `SYNC-20261209-A05` — startup publication and export notifications | **APPROVED** | Scoped to `2f965c0` and `6a35785`. Startup project publication uses exclusive rename and hardlink fallback with no replacement. Queue notifications use a 64-event best-effort mailbox. `job_status` supplies authoritative state. The follow-up also preflights voice constraints and accounts for fractional audio endpoints on the programme sample grid. The media paths described below are separate from startup publication. |

- **P1 — A03 RPC boundary.** `crates/nle-bridge/src/catalog.rs:62-65` advertises up to 64 explicit times for the entire method. `crates/nle-bridge/src/service.rs:307-341` sends requests with new options to `crates/nle-media/src/capture.rs:331-335`, which accepts at most 24. Reproduce with `bash target/c04-gates-20261211T044623Z/a03-current-run.sh` using the same HEAD binaries. The executor reported `cargo build --locked --release -p nle-bridge --bin nle-daemon --bin nle-ctl` exit 0. The build receipt records compile output and exit 0. The run receipt binds the built binary hashes and request results to HEAD. The script records samples and per-request exits. Explicit 24 with range options returned exit 0, 25 returned exit 2 / RPC `-32000` / `RESOURCE_LIMIT`, and legacy 25 returned exit 0 with 25 frames. Keep the legacy 64-item schema cap and response shape. Publish the 24-item cap for the new shape and add 24/25 new-shape and 64/65 legacy boundary assertions. Review the additive runtime `motion.audit.run` input, export `profile` and `media.cache.ingest` codec/`durationMicros` changes for compatibility and version ownership with C. See `a03-current-{build,rerun}.log` and `a03-current-summary.tsv` in the same directory.
- **P1 — current Clippy gate.** `crates/nle-media/src/analysis.rs:227-229` triggers `clippy::needless_range_loop` under `-D warnings`; the current command exited 101. It predates M2. Correct the loop and rerun the gate without suppressions. The failure independently blocks integrated M2 acceptance.
- **P1 — MG staging cleanup.** `crates/nle-media/src/mg.rs:323-325` returns immediately after a failed hardlink, before removing the temporary RGBA file, which can reach 4 GiB. This is a source finding for an ordinary I/O error path. Runtime fault-injection evidence is pending. Recheck by tracing cleanup in `git grep -n -E 'temporary_sibling|hard_link|remove_file' -- crates/nle-media/src/mg.rs`. Exercise failure cleanup and competing publication to the same destination without overwrite in a focused regression. Media MG and the two export publication paths currently use hardlinks. Behavior on volumes without hardlinks remains `UNVERIFIED`. A05's exclusive-rename commitment covers startup `project.json`.
- **P1 — A03 cold audit publication.** Two normal cold requests can reach `crates/nle-media/src/quality.rs:135-144` for the same evidence key and generate different `createdAt` values at `:348-367`. `crates/nle-media/src/cache.rs:94-104,127-131` publishes checksum and JSON separately and checks existence before rename. This gives competing requests a path to `CACHE_CONFLICT` or a mismatched receipt pair. Runtime concurrency and interrupted publication remain `UNVERIFIED`. A must prove consistent same-key publication and verified reuse after interruption. Existing tests cover stale revisions and tampered capture artifacts. `createdAt` is audit metadata outside frame generation.
- **P1 — packaged preview and QC integration.** Workbench `apps/desktop/src/preview/PreviewPanel.tsx:152-160` presents `ProxyPlate` and frontend `MotionFrame`. The native `renderFrame` bridge exists, and the workbench has no caller. `crates/nle-media/src/render.rs:364-371` requires bound MG cache for native compositing. The current Tauri workbench has no cache binding path. Director QC `apps/desktop/src/qc/audit.ts:212-224,294-301,357-385` can skip unprovided subjects, compares two frontend SVG serializations for parity, and hashes the contact frame list. A and B must connect the native MG/render path and show actual product audit evidence. Keep each frontend diagnostic’s scope and units explicit. The packaged behavior has not been exercised in this review.

### Historical a02 benchmark decisions

`tests/benchmarks/results/m2-macos-aarch64.json` retains `PARTIAL_FAIL` and benchmark exit 1. Of the 33 recorded source hashes, 25 match current `2217e10`, 32 match the receipt's declared `a7faf90`, and all 33 match `265ec37`. The receipt records `candidateWasUncommitted: true`. The a02 summary reports two failed audit checks, and the standalone a02 report is unavailable on this host. The counts of 12 sampled intrusions and layout delta `0.153485` versus `0.12` come from A03’s detailed a01 stress evidence.

| Item | Decision | Binding criteria |
|---|---|---|
| H.264 and HEVC opaque YUV420 delivery fidelity | **BLOCKED** | H.264 mean/max RGB MAE 7.40/7.98. HEVC 6.86/7.38. Keep benchmark per-sample RGB MAE ≤3, alpha MAE ≤1 and PTS within one container tick. Product opaque-delivery parity also requires alpha MAE =0 and outlier ratio ≤0.05. Default-mix audio retains absolute offset and sample-count delta ≤1 frame each and normalized RMS ≤0.05 per channel. A must retune and rerun both profiles against the same opaque-black reference, with encoder/profile, pixel format/range, sampled MAE, outliers and PTS reported. FFV1 is evaluated separately from the shared snapshot by exact decoded RGBA hashes for every frame, with matching frame count and the applicable PTS check. a02 reports 60/60 exact hashes. |
| Hardware HEVC-alpha bake optimization | **WAIVED_TO_M4** | The deferral applies to the hardware speed/compression work only. `preferred` admitted software ProRes 4444 at about 6.61 s / 3.08×. The explicit HEVC-alpha attempt including fallback took about 66.53 s and also admitted ProRes. Both remain `DEGRADED`. M2 can use FFV1 exact lossless and tolerance-admitted ProRes 4444, subject to fresh parity/admission evidence and all other gates. Existing ProRes first/middle/last decoded RGBA thresholds remain RGB MAE ≤2, alpha MAE ≤1, max alpha error ≤4, black/white composite MAE ≤2, and transparent pixels preserved. M4 requires verified hardware use, speed, compression and fidelity on Apple Silicon. |
| Stress-image quality audit and product evidence | **BLOCKED** for M2 exit. Stress evidence accepted as a negative control. | Keep the historical quality `FAIL`. Agent B must audit a representative shot-library composite with real media, valid artifact-byte hashes and passing safe-area, layout-jump, determinism, subject-occlusion and decoded export-parity checks. Zero failed checks overall. A scene without subject evidence may report `subject_occlusion=blocked`. For M2 acceptance use footage with supplied, reviewable subject bounds. Automated semantic perception remains M3 work. |

No benchmark thresholds, golden expectations, CI gates or shared schemas changed. Agent A must attach a fresh paired benchmark to its final commit and retain its actual exit code. C will check every failed section in that receipt. The declared stress negative control keeps its `FAIL` and any resulting nonzero exit. The separate product audit must reach `PASS`, and any failure beyond the documented negative control or the explicitly deferred hardware optimization continues to block.

### Current-workspace gates — 2026-12-11 UTC

macOS 15.6 / arm64, Rust and Cargo 1.97.1, Node v24.18.0, npm 11.16.0. The first Cargo attempt stalled during crates.io index update. The completed Cargo commands used the existing vendored source through `CARGO_HOME=/tmp/next-nle-cargo-home` and `CARGO_NET_OFFLINE=true`. The workspace used the canonical lockfile. Receipt directory: `target/c04-gates-20261211T044623Z/` with `manifest.tsv` and `resume/manifest.tsv`, raw `.log` and `.exit` files. The completed runs span 04:46:31Z–04:55:08Z. Rows 01–05 are from the opening batch. Its first 06 log records the index stall without a completed exit. Rows 06–09 use the continuation that recorded HEAD and tracked status before and after. Earlier logs in `target/c04-gates/` are a separate evidence batch.

| # | Command | Exit | Evidence |
|---|---|---:|---|
| 01 | `npm run contracts:check` | 0 | 5 generated TypeScript files current |
| 02 | `npm run contracts:validate` | 0 | 5 schemas, 12 valid, 3 invalid rejected, 13 shots |
| 03 | `npm run check` | 0 | 148 Node tests passed, 0 failed. 4 workspaces typechecked. 286 UTF-8 and 91 render-source files checked. |
| 04 | `npm run build --workspace @next-nle/desktop` | 0 | 129 modules transformed, `apps/desktop/dist/` |
| 05 | `cargo fmt --all -- --check` | 0 | Format check clean |
| 06 | `cargo clippy --workspace --all-targets --locked -- -D warnings` | **101** | `analysis.rs:227` |
| 07 | `cargo test --workspace --locked` | 0 | 78 passed, 0 failed or ignored |
| 08 | `cargo test --workspace --locked --features nle-media/external-tools,nle-bridge/external-tools,next-nle-desktop/external-tools -- --test-threads=1` | 0 | 96 passed, 0 failed or ignored, including the real 601 s export regression |
| 09 | `npm run tauri --workspace @next-nle/desktop -- build --bundles app --ci --no-sign` | 0 | `target/release/bundle/macos/next-nle.app`, arm64. `resume/10-artifact-evidence.txt` records binary SHA-256 and linker ad-hoc signature. Actual bundle time was 04:55:08Z after correcting the log’s local-time label. `codesign -v` exited 1. The requested packaging invocation did not enforce `--locked`. |

The packaged workbench click-through and macOS CI evidence for the final integration candidate are pending. Historical stock-app startup and dedicated WKWebView probe receipts are recoverable from `m2:archive/m2-unused/backend-c03/c03-review-{stock-launch,probe-run}.log`. They cover startup, the overlay and origin behavior. The current packaged workbench remains unverified.

### Independent blind review

The independent read-only `review` invocation used `magpie/codex/gpt-6.2-sol` and returned P0 0, P1 9, P2 4. C verified the two runtime-catalog shapes, the cold audit publication sequence, the startup/media ownership distinction, the preview and Director QC call paths, the metric thresholds and the current gate/artifact receipts. The ledger incorporates those findings and corrects the archive-ref count, UTC timestamp and analytical scope of a02. The historical C03 probe receipts were recovered from the archive ref. They do not supply the pending final workbench click-through.

### Remediation and evidence handoff

The planned A/B branches are `fix/a-m2-publication-clippy` and `feat/b-m2-acceptance`, both from `2217e10`. Their worktrees are not registered in this checkout. The proposed paths remain `/Users/linnx/Documents/开发/next-nle-a-m2-fix` and `/Users/linnx/Documents/开发/next-nle-b-m2-accept`. C records the actual paths, baseline, write sets and port reservations before assigning work in them. C owns the shared ledger and approves contract, CI and director skill policy changes.

- **Agent A** owns the scoped changes in `crates/nle-bridge/`, `crates/nle-media/`, Agent A benchmark cases and `apps/desktop/src-tauri/` when native integration is required. Align the capture catalog while preserving the legacy response and cap. Fix concurrent audit publication, MG failure cleanup and Clippy. Coordinate the native MG preparation and shared render snapshot handoff with B through the supported Tauri path. Return a clean commit, scoped regressions, the full integrated gate set, and a source-matched paired benchmark that preserves the stress negative control and the separate delivery and lossless metrics. HW HEVC-alpha optimization moves to M4.
- **Agent B** owns desktop frontend/tests, motion-engine, shot-library and director skill. Send C the handoff covering the three M2 commits, all 13 shots, QC, native asset/proxy, project/titlebar handshake, and the skill changes. Run `npm run validate:shots --workspace @next-nle/shot-library` and `npm run evidence:shots --workspace @next-nle/shot-library`. Attach actual artifact-byte hashes, audit JSON, representative frames, motion windows/contact sheets and final freeze frames for 16:9, 9:16 and 1:1, using the criteria above. Connect the packaged Program preview to the native composite. Update Director QC and the skill to surface missing measurements, explain scope and report real decoded export parity.
- **Agent B packaged-app acceptance** runs on Apple Silicon from the final integrated `.app` with a disposable fixture project and real media. Verify injected boot and overlay titlebar, open and create through the workbench, edit/undo/redo with revision events and stale-revision error, native import/proxy, Program preview with real footage and added shots, and matching native frame and decoded FFV1 output for the same revision/canvas/time. Verify export progress and authoritative terminal status after an event gap, useful error display and Director QC on the representative composite. Return the commit, app hash, macOS version, screenshots or recordings, command transcript and per-action results. C verifies macOS CI, the signed-off evidence and the B handoff before changing M2 status.

## SYNC-20261211-A06 — Capture boundary, cache publication and delivery evidence

- Agent A · 2026-12-11 · implementation and evidence. The measured candidate is the working-tree source over `2217e107d36d0b28e1e6ae51aa09fe85c4d6bcc3`, fingerprinted in the A06 receipt. Agent C approval is pending. M2 remains blocked on delivery fidelity and native workbench integration.
- A06 changes are scoped to `crates/nle-bridge/`, `crates/nle-media/`, new benchmark receipts and this appended entry. Contract `1.1.0`, the root lockfile, Tauri command registration, CI, frontend and golden expectations are unchanged. `serde_json` uses its already-locked `float_roundtrip` feature to preserve receipt metrics across serialization.

### Red and Green evidence

- Clippy Red exited 101 for `needless_range_loop`. The iterator correction preserves RGB accumulation. Both final Clippy invocations exit 0 under `--locked -D warnings`.
- `motion.preview.window` advertises two accepted shapes. Legacy requires `timesMicros` with up to 64 values and permits the old `variantId` and `canvasId` selectors. It still returns `{frames, revision}`. The capture shape accepts up to 24 explicit times and returns the capture wrapper. The existing capture request without `timesMicros` remains valid. New 25 items now fail DTO validation with `-32602`; legacy 65 fails with the same code. Tests verify exact timestamp order at 24 and 64.
- Cold same-key audit callers share the first verified receipt under a per-key publication lock. The checksum precedes the JSON commit marker. A checksum without a JSON receipt is recoverable. Committed pairs and referenced artifacts still undergo validation. Two cold audits with distinct clock results, checksum-only recovery, and a computed fractional metric all pass. Red logs recorded `CACHE_CONFLICT` both for the audit race and for float precision loss.
- MG uses private staging, per-key publication, no-overwrite admission and rollback before manifest commit. A retry can replace a regular, unadmitted encoded orphan after it verifies the raw frames and the replacement. A valid admitted manifest is reused. A corrupt admission or different same-key raw frames fails closed. Directory collisions, competing different-frame bakes, an encoder partial-write failure, encoded publication rollback and interruption before manifest commit have regression coverage. A visible manifest keeps its artifacts if later staging cleanup fails. Force-termination cleanup, hardlink fallback under filesystem faults and cross-process stress remain unverified.
- Red logs are in `target/a06-red/`. Final post-review logs and individual exits are in `target/a06-final-gates/manifest.tsv` and its child directories. On Apple M4/macOS 15.6 with vendored Cargo offline, diff check, fmt, both Clippy modes, locked release build, contracts validation and locked arm64 Tauri packaging all exited 0. Default Rust has 83 passing tests. External-tools has 107. Both have zero failures and zero ignored tests. Contract validation reports 5 schemas, 12 valid fixtures, 3 rejections and 13 shots. Bundle binary SHA-256 `387b196084adafc63b838df2a452793f2fcbdce7b31fdf5910d79137832c8088`, built `2026-12-11T08:12:51Z` with `--no-sign`.

### Same-host paired benchmark and delivery blocker

- The benchmark receipt is `tests/benchmarks/results/m2-macos-aarch64-a06.json`. The source-matched M1 baseline `0f4d6e2` exits 0 and the A06 candidate exits 1. Both have the same 60 decoded FFV1 RGBA frame hashes. Same-API FFV1 export measures 26.81 and 85.99 fps respectively. Render p95 measures 6.664 and 4.983 ms. This is one serial pair. The historical a02 receipt is preserved.
- The current H.264 and HEVC VideoToolbox deliveries use BT.709 limited-range YUV420. RGB MAE mean/max is 7.253/7.861 (H.264) and 6.914/7.559 (HEVC). All six samples per codec exceed 3, and all exceed the product outlier ratio limit of 0.05. Alpha MAE is zero and PTS remains within the container tick. The gate remains failed.
- `tests/benchmarks/results/m2-macos-aarch64-a06-yuv420.tsv` records the opaque-black ablation. Correct 4:2:0 with a lossless sample codec gives mean/max RGB MAE 6.354/6.831, mean PSNR 24.61 dB. The 4:4:4 lossless control gives 0.397/0.398, 52.08 dB. Increasing VideoToolbox from 40M to 80M leaves both 4:2:0 peaks above 7.18. Deliberate range and matrix mismatches increase errors. This identifies chroma resampling as the main loss for these fixtures. It does not establish a universal lower bound or authorize a new delivery profile.
- The AAC case retains `FAIL` for accompanying video, RGB MAE peak 3.402. Its audio criteria pass with zero offset and count delta and worst channel normalized RMS 0.00523. The stress audit retains `FAIL` with 12 safe-area intrusions, layout delta `0.153485 > 0.12`, and subject occlusion blocked. Hardware HEVC-alpha requests still fall back to ProRes and remain `DEGRADED`; the C04 M4 deferral is unchanged. No thresholds or exit logic were changed.

### Agent B native handoff and request for C approval

Use `invoke(name, { input })`. Project locators are project-relative POSIX strings. Time values are canonical decimal microsecond strings. Revision values are integers. The existing Tauri commands are:

| Command | Input | Result and usage |
|---|---|---|
| `get_snapshot` | `{ variantId? }` | Read `project` and `revision` from the active project. After `nle://revision` or a project switch, refresh before comparing frames. |
| `render_frame` | `{ timeMicros, canvasId?, variantId? }` | Returns `revision`, `timeMicros`, `width`, `height`, `rgbaHash`, `rgbaLocator`, `rgbaBase64`, sRGB and straight alpha. It uses the render snapshot acquired for that call. The inline result is subject to the 16 MiB RPC budget after Base64 overhead. |
| `capture_motion_window` | `{ clipId?, startMicros?, endMicros?, timesMicros?, autoMg?, sampleCount?, columns?, thumbnailWidth?, canvasId?, variantId?, expectedRevision? }` | Returns snapshot and capture hashes, representative frames, contact sheets, motion windows and the freeze frame. Explicit `timesMicros` and `sampleCount` each accept at most 24. A cold request writes `.analysis` evidence. |
| `start_exports` | `{ expectedRevision, exports: [{ locator, startMicros, endMicros, canvasId?, variantId?, profile: "ffv1" }] }` | Returns `jobIds` and `revision`. Use a fresh `.mkv` locator for FFV1, with the same canvas and variant as the frame request. The queue pins its snapshot at submission. |
| `job_status` | `{ jobId }` | `state` exposes `SUCCEEDED` or `FAILED`. Read `result.snapshotHash` and reference-frame hashes on success, and `error` on failure. `nle://job-progress` is advisory and may be dropped. |
| `quality_audit` | `{ capture, exportLocator?, exportProfile?, exportStartMicros?, exportTimesMicros?, exportAudioEndMicros?, subjectBox?, maxLayoutJump?, maxSubjectOverlap? }` | Use the matching capture revision/canvas/variant, completed export locator, `exportProfile: "ffv1"` and frame-aligned sample times. Validate `result.audit` against the quality-audit schema. Compare `result.snapshotHash` with the export receipt and the sampled decoded and reference RGBA hashes. Supply normalized, reviewable `subjectBox` for the representative footage audit. |

For a project whose MG is already available in the same service, keep the revision, variant, canvas and MG bindings stable from capture through export submission and audit. Discard a stale revision or mismatched `snapshotHash`. The current `render_frame` reply has a revision and frame hash; it exposes no pinned snapshot selector. A 16:9 and 9:16 MG bake for the same clip currently share a clip-ID binding slot. Cross-canvas pinning and validation require an explicit interface decision before B treats multiple requests as one snapshot.

**C approval requested.** Full RPC already accepts `media.cache.ingest` with `{clipId, locator, expectedRevision, variantId?, video?, key}`. `key` carries `{shotId, sourceHash, props, viewport, seed, handoffIn, handoffOut, fps, codec, durationMicros?}`. It validates the same active revision before and after preparation and binds only in that Service. Provider `.rgba` must cover the clip duration, match the canvas dimensions and be at most 4 GiB; `video:true` selects the encoded-source path. Tauri exposes no command that invokes this RPC within its active Service. Independent CLI/daemon calls are suitable for diagnostics and do not populate the Tauri binding. A requests approval for a narrow Tauri wrapper over the existing Full RPC DTO and a canvas/variant-safe binding and snapshot identity design. New public names, DTOs and shared contracts await C approval. The production Program and Director QC click-through remains B's acceptance work.

### Independent review and disposition

`magpie/codex/gpt-6.2-sol` reviewed the original diff and raw logs read-only. It found P0 0, P1 5, P2 5. The float and orphan findings were reproduced Red and fixed Green before the final full rerun. The receipt now distinguishes audio/video, records correct UTC, separates an attempted encode failure from a completed script, and carries the final source and binary digests. The Tauri MG entry, cross-canvas snapshot and delivery findings remain explicit open decisions for C. No real workbench runtime acceptance or external macOS CI run is claimed.

## SYNC-20261211-C05 — A06 integration review and A07 acceptance decisions

- Owner: Agent C. Shared contract `1.1.0`. M2 remains `blocked` pending A07, B's packaged WKWebView evidence and final acceptance.
- A06 candidate `b4ed39e4ad8b45ebe22ee557081403ff1dd776b4` from `2217e10` is reviewed for scoped fixes and evidence. The approved scope is the `24/64` capture boundary, Clippy, cold-audit publication and ordinary MG failure or interrupted-commit recovery. The test constructs incomplete filesystem states. Abrupt process death, power-loss durability, and clean recovery after durability loss remain `UNVERIFIED`. A06's seven Rust files, one crate manifest, original benchmark records and A06 governance entry form the reviewed delivery. There is no shared-schema, lockfile, CI, golden or frontend diff. The existing `serde_json` crate gains `float_roundtrip`, which affects deserialization in linked workspace builds through Cargo feature unification. No new package is resolved. The cold-audit race test renders evidence from an empty timeline. It does not exercise footage decode. A07 adds real-media concurrent audit and a corruption case where metadata is incomplete, keeping the current admission failure closed.
- A06 benchmark `tests/benchmarks/results/m2-macos-aarch64-a06.json` remains historical with M1/M2 exits `0/1` and `PARTIAL_FAIL`. Measurement was on a dirty tree over `2217e10`. The candidate source hashes bind the measured code to `b4ed39e4`. A06 proves neither delivery certification nor packaged workbench operation.

- Candidate parentage: C04 `c6aaa5a8cfc7fa90a7546006bb9c345ae076ef61` precedes A06 merge `3d8caa18a8f088ba209198e620de6a07ec683c05`. The A06 parent is `b4ed39e4ad8b45ebe22ee557081403ff1dd776b4`. This is a local candidate awaiting the pre-merge workflow.

### Decision 1 — H.264/HEVC opaque 4:2:0 delivery

C approves the following A07 method and its acceptance limits. A06 media and both existing a02/A06 reports, results and exit codes remain immutable. FFV1 retains all 60/60 decoded straight-RGBA frame hashes, equal frame count and frame order, and PTS within one container tick. Report full-sequence parity even when using sampled diagnostics elsewhere.

- From immutable rendered RGBA, construct the opaque black reference `R[p,c] = floor((RGBA[p,c] × A[p] + 127)/255)` with `A'=255`. Produce `Q420` by converting those same RGB samples once to 8-bit YUV420 in BT.709 matrix and primaries, IEC 61966-2-1 transfer and studio/limited range, with left chroma location. Store the raw planes or a lossless FFV1 YUV420 control and confirm byte-identical decoded planes. Use an independent fixed reference recipe, versioned with executable/version, conversion/rounding/scaler switches, chroma siting and reference hashes committed or recorded before any encoder sweep. The recipe uses deterministic FFmpeg/swscale fixed settings and runs independently of candidate encode options. Missing recipe controls block acceptance. Archive `R`, `Q420`, frame index/timing and all comparison inputs by hash. Make the candidate using the same snapshot/ref frames and decode its actual 4:2:0 planes as `D420`; do not rescale, re-time, shift, discard or regrade them to improve the score.
- Verify candidate stream matrix, primaries, transfer, range, 8-bit 4:2:0 format and chroma location from the actual stream/container. Record both sources when available and reject contradictory signaling. Missing, ambiguous or incompatible signal metadata blocks certification. For RGB metrics decode both `Q420` and `D420` using the same frozen BT.709 limited-to-full RGB reconstruction, with the specified chroma location. Always also compare reconstructed candidate RGB with original `R`. This gives paired per-pixel differences. Subtracting two aggregate MAEs is invalid.
- For each frame or predeclared ROI of `N>0` pixels, let `dY = (255/219) × abs(Y_D − Y_Q)` and `dRGB[c] = abs(D_RGB[c] − Q_RGB[c])` on 8-bit RGB units. Apply `MAE_Y = sum(dY)/N ≤3`, `MAE_RGB = sum(dRGB)/(3N) ≤3`, and `O = count(max(dY,dRGB[R],dRGB[G],dRGB[B]) >8)/N ≤0.05`. Require zero alpha MAE. Keep per-frame absolute RGB MAE and `count(max_c(abs(D_RGB[c] − R[c])) >8)/N`, reference baseline loss, PSNR and worst frame/tile in the receipt. These are the existing numeric color and pixel budgets applied to paired encoder residuals, with luma placed on the same 0–255 scale and guarded independently. In addition to frame and semantic-ROI checks, enforce the same residual limits on a fixed luma-pixel 16×16 window grid at stride 8, covering the frame and including clipped border windows. Sixteen pixels match the H.264 macroblock scale, and overlap covers block-boundary phase. Predeclare the grid before tuning. Report worst coordinates and every failure.
- On the full 60-frame pressure fixture, require all residual, identity, timing and signal checks for both codecs. The full-to-original RGB and outlier measurements stay reported with their historical limit and failure status. This fixed fixture is a negative control for absolute 4:2:0 fidelity and for the failing stress QC. It cannot act as a product pass. On representative A/B shot-library composites for 16:9, 9:16 and 1:1, require all residual gates and the original absolute RGB MAE ≤3 and outlier ratio ≤0.05. Apply per frame across short fixed acceptance comps, and on predeclared semantic ROIs such as titles, colored edges and subject-critical overlays. B labels ROIs before encoding. Include a localized degradation control that passes the whole-frame and large-ROI aggregate gates and fails a local window; include low-bitrate actual encoded media as a separate negative control.
- Both lists keep decoded frame count, ordered parity times and PTS within the actual container tick, alpha MAE zero and independent stereo audio gates. With expected audio align both streams on the same measured PTS origin. Apply codec priming and trailing padding exactly once from the recorded timing metadata. Measure the offset at predetermined start, middle and end sync markers, each with absolute offset ≤1 sample frame. Keep each channel normalized RMS ≤0.05 and absolute total sample-count delta ≤1. Absent required audio, ambiguous trim, missing markers or unmatched PTS blocks. Preserve separate video and audio results for AAC. Require a shifted-audio control, an equal-sample-count control with a middle-only drift, and an audio-pass/video-fail control.
- A07 requires the lossless 4:2:0 same-planes zero-residual control, a tagged BT.709 4:4:4 color-ramp control with independently calculated RGB targets, wrong matrix/range and wrong/absent metadata rejections, and low-rate/artifact negative controls. The ramp oracle uses fixed BT.709 coefficient math and quantization before any candidate comparison, with the same existing RGB and outlier budgets. Require a wrong matrix and a wrong range to fail that standalone oracle even if both paired decoders share the mistake. Require at least one uncontrolled threshold violation to be caught by the named metric for each wrong decode or degradation case (metadata tests may fail before measurement). Do not use a single forced RGB decode to certify ambiguous metadata. Assign no portable hardware claim to `allow_sw=1`. The hardware HEVC-alpha M4 deferral is unchanged.
- Engineering basis: A06 correctly matched opaque black reference. Its lossless FFV1 4:2:0 control gives absolute RGB mean/max `6.354152/6.831457`, and FFV1 4:4:4 `0.397400/0.397955` (the separate raw 4:4:4 attempt failed). A06 H.264 `7.253148/7.860747` and HEVC `6.913520/7.559484` still fail absolute. A direct comparison of the six existing samples against the lossless 4:2:0 control gives H.264/HEVC at 40 Mbps worst RGB residual MAE `2.701/1.881` and RGB-only outliers `10.672%/3.934%`. H.264 at 80 Mbps gives `1.546` and `2.593%`. Wrong matrix/range raises H.264 worst RGB residual to `7.228/8.803`. This local diagnostic uses the saved A06 encoded files and six matching reference frames. Its raw replay is `target/c05/a06-residual-frames.tsv` (36 records, exit 0, SHA-256 `237449c22602bab2b40ef2c1717b2e5345bdefe0bd567c8a4757ba14ab0268a1`), generated by `python3 target/c05/replay-a06-residuals.py`. Each row carries encoded and decoded frame fingerprints. The independent reviewer only had the committed receipts and correctly marked this local diagnostic outside its evidence pack. A07 all-frame, local-window and signal results remain `UNVERIFIED`. A07 proves the new required comparisons and must preserve historical/negative-control exit codes. Any required comparator failure keeps A07/M2 blocked.

### Decision 2 — Active-session Tauri MG binding

C approves `media_cache_ingest` as a local Tauri invoke command in `commands.rs` plus `generate_handler!` registration. Call `invoke('media_cache_ingest', { expectedSessionId, input })`. `expectedSessionId` is a required native envelope string from the opt-in `get_snapshot` response. It is checked in `ManagedBackend::with_session` before work and never forwarded to RPC. `input` maps 1:1 through `backend::rpc(&session.service, "media.cache.ingest", input)` with the existing Full tier and no RPC/MCP alias or shared schema changes. Return the unmodified success `MgCache` receipt. The invoke itself neither edits the project nor emits a revision event.

```ts
{ clipId: UUID, locator: ProjectRelativePOSIX, expectedRevision: NonnegativeInteger,
  variantId?: UUID, video?: boolean,
  key: { shotId: string, sourceHash: `sha256:${string}`, props: object,
         viewport: CanvasSpec, seed: uint32, handoffIn: object, handoffOut: object,
         codec: 'preferred'|'ffv1'|'lossless'|'hevc-alpha'|'prores4444',
         fps: Rational, durationMicros?: I64Micros } }
```

Unknown or malformed DTO fields return `VALIDATION_FAILED`; no project/clip returns `NOT_FOUND`; wrong native session returns `SESSION_CONFLICT`; revision mismatch returns `REVISION_CONFLICT`; unmatched determinants/selected viewport return `MG_CACHE_STALE`. Preserve provider length/count, decoder and filesystem errors (`INVALID_PATH`, `RESOURCE_LIMIT`, `INVALID_FRAME`, `IO`, etc.) and existing native error data. Use the active Service and a confined provider locator. Path and media admission covers absolute/parent/non-POSIX paths, control characters, case aliases, outside-root targets, file type/bounds and direct local video inputs. Verify case-sensitive path components on macOS volumes. Confine and validate the actual file handle or an immutable confined copy before any probe or decode. Apply the checks to raw and `video:true` sources. Reject media references that require additional paths or protocols. Runtime cache output is backend-derived and no-overwrite. Do not expose a generic RPC, filesystem bridge, arbitrary ffmpeg args, network protocol, user-supplied destination or mutable project root. Keep existing startup origin, popup, and capability restrictions. Check the session activation and revision at the same atomic bind-admission point after prepare as well as before work. Require the current `key.viewport.id` to resolve in the requested evaluated variant and the complete `CanvasSpec` to match. A stale bake may leave its immutable unbound cache artifact. It cannot update the binding.

### Decision 3 — Canvas/variant-safe pinned render snapshot

C approves additive native-only selector arguments. `get_snapshot({ input })` accepts opt-in `includeSessionId?: boolean` and `pinRender?: { expectedSessionId, expectedRevision, canvasId? }` within its existing `{ variantId? }` input. On opt-in expose opaque `sessionId` (unique for activation) and when `pinRender` is requested return `renderPin:{snapshotToken,snapshotHash,projectId,revision,canvasId,variantId}` with resolved canvas and a null base variant. Use an opaque token bound to its activation. Associate activation identity with lookup (for example by an authenticated activation namespace) so a foreign token can be distinguished from a missing token in the same activation. The token cannot grant filesystem authority. The old invocation and response retain their shape when both opt-ins are absent. Shared v1.1 contracts/RPC/MCP stay unchanged.

- In one session, evaluate the exact requested revision/variant, choose the resolved canvas, and select only compatible MG bindings used by that render. Bind atomically to `(clipId, resolvedCanvasId, normalizedVariantId)` with full admitted render determinants validated at selection. Never use a different canvas or variant as a fallback. Identity hashes the evaluated immutable project and source determinants, canvas normalized variant ID (including a distinct base value) and selected MG keys/raw frame hashes under a versioned serialization. Take a single consistent view of the binding table at pin creation. A variant rebase conflict remains visible. Even equal-valued variants retain distinct identities. Unrelated bindings, selection order and session token do not perturb content identity. A pin owns the immutable `Arc<RenderSnapshot>` with the selected layer/cache/source plan. Rebinding replaces future selection while previously admitted work holds original plans. Actual reads check source/cache integrity and return `SOURCE_CHANGED` or `CACHE_CORRUPT` on divergence.
- Use separate optional native envelope `snapshotToken` for `render_frame`, `capture_motion_window`, `start_exports` and `quality_audit`, outside the existing strict `input`. On opting in, those commands consume the same pinned object without rebuilding it. Present revision/canvas/variant selectors must match exactly. Omitted optional selectors inherit the pin. For capture and audit, `autoMg` may select windows from the pinned layers only. Reject any option that would rebuild/rebind the pinned plan with `SNAPSHOT_MISMATCH`. All specs in a pinned export batch must match before any enqueue. `quality_audit` with pinned export parity also requires native `exportJobId`, from the active session, `SUCCEEDED`, with matching locator, content hash and snapshot hash before decoding. Derive profile, export interval and audio expectation from the admitted job spec. Explicit values must agree, and samples must fall within the matching interval. Validate the hash of the bytes the decoder actually reads, with a scoped immutable input or byte-identity verification. Keep the separate full FFV1 sequence proof. Include `snapshotHash` in pinned frame responses and the capture, audit and export results. A malformed native envelope returns structured `VALIDATION_FAILED`. Only omitting the opt-in uses the preexisting path. Keep new response metadata outside the strict `audit` object. Preserve existing input/result/error semantics when the envelope is omitted. Different canvases or variants get independent pins/hashes.
- Admit lookup and stale tests at the active session/current editor revision linearization point. Wrong session, missing/evicted or expired token, stale revision, and selector/receipt conflicts fail without fallback or body work. Native codes are `SESSION_CONFLICT`, `SNAPSHOT_EXPIRED`, `REVISION_CONFLICT`, `SNAPSHOT_MISMATCH` respectively. Jobs already admitted keep their frozen snapshot and may finish after revision change. UI ignores results for an older identity. Fresh calls after edit/undo/redo/activate reacquire a pin. Test reopening the same project at the same revision, rejecting both old tokens and old job receipts. Test concurrent rebind at pin construction and delayed ingest during activate. Bound the per-session pin store to four live lookup entries and 128 MiB retained PTS indexes (four existing 32 MiB per-snapshot ceilings). Eviction only removes future token lookup and does not revoke accepted jobs. Keep existing queue/worker budgets. Media hash verification still applies at use time.

### A07 and B handoff

- **A07** owns the Rust media/bridge/Tauri changes and new benchmark tooling/receipts. Implement the approved local DTO wrapper and pinned native routing. Cover all fields, backward calls, changed-session/revision rejection, out-of-root/file-type rejection, distinct canvas/variant cache selection, unrelated binds, post-pin rebind, incomplete media and atomic queue admission. Match the four real native consumers on revision/pin/frame hash. Add the actual codec, localized degradation, signal, audio and low-level cache regression tests above. Preserve legacy capture `64/65`, new capture `24/25` and omitted-times behavior, and the unpinned native error/result shapes. Submit raw source-matched 4:2:0 reports with artifact hashes and all exits, locked Rust and macOS workflow receipts and full 60/60 FFV1. Preserve original receipts.
- **B now** owns frontend consumption and workbench-only evidence setup. Prepare the native adapter and revision/terminal status UI, actual representative composites in three orientations, protected ROIs and reviewed subject bounds, B handoff, and click-through checklist. Mock/isolated results receive their actual scope. Do not wire a non-existent native API as available or submit its result as product evidence.
- **B after integrated A07** uses the final packaged arm64 `.app` and same-service ingest/pin to drive the Program and Director QC. Exercise CLI/env/default boot and titlebar, open/create, real import/proxy, two canvases and a variant, edit/undo/redo and revision events, actual composited frames, FFV1 export/progress/terminal recovery, mismatch/error paths and native audit. Verify same revision/canvas/variant/token/hash, decoded artifact parity and passing product QC with actual artifact hashes. Send C the commit, binary hash, macOS version, logs, screenshots and per-action observations.

### Integration plan and evidence boundary

The checked-out A06 and the two uncommitted C04 documents are distinct inputs. Assemble C04 against `2217e10` away from `main`, then A06 via `--no-ff` and C05 as a governance-only commit. Resolve the overlapping append by restoring C04 and A06 in that order and verify their bytes. Keep the result as a candidate until §7.5 evidence exists for that integrated tree, including the macOS workflow. Then fast-forward `main` and run the requested local post-integration diff, contract, Clippy and locked Rust checks. Neither historical A06 local receipts nor a post-integration smoke substitute for candidate macOS CI. No release or packaged workbench pass is claimed here.

The first hosted workflow run `48815634877` failed the existing Tauri native audit test with `TOOL_NOT_FOUND` for FFmpeg. The test predates A06. C corrected the runner provisioning to install and version-check FFmpeg and ffprobe and pass the executable paths to the unchanged locked Rust gate. The original failure remains in the workflow history. Only a green run for the corrected candidate can advance `main`.

### Independent review disposition

The read-only blind review used `magpie/codex/gpt-6.2-sol` and returned P0 1, P1 7, P2 4. The P0 is the pre-merge CI ordering. The execution now stages a candidate and holds `main` until the workflow for that tree succeeds. The P1 revisions add local-window gates, an independent color oracle, multi-point A/V timing with an equal-length drift control, case/control-character path checks, activation and binding linearization, variant-specific pins and success-job-derived audit parameters. The P2 revisions add the replay evidence, verify all 39 candidate source hashes at `b4ed39e4`, preserve old response envelopes and retain historical failure details in the board. None of the A07 implementation or product acceptance checks has run in this review.

## SYNC-20261212-B-M2-HISTORICAL — Frontend integration handoff

Agent C reconstructed this handoff from the original commits and their ancestry in `main`. `4db223775be731abb105598b65ebeb5d4e9a00d8` integrated the following sequence. The dates and evidence scopes in earlier records still apply.

| Original commit | Delivered scope |
|---|---|
| `75fb9fc4d11d88dbdfc0a9cba7d6f6806989e5a7` | Desktop shell handshake, project dialog, asset import/proxy and export job UI. Main paths are `apps/desktop/src/bridge/`, the asset pipeline, native environment and shell. |
| `cfe76a65cf62f636bec50218da18232b7ca746e7` | Determinant and RGBA work in `packages/motion-engine/src/runtime/`, plus `chapter-transition-band`, `key-data-checklist`, and `split-screen-compare` in `packages/shot-library/`. The library reached 13 shots. |
| `c7dd00f20194a890229705d2b1ffa8eef90f1bea` | Director QC panel and evidence checks under `apps/desktop/src/qc/`, with handoff updates in `skills/vibe-motion-director/`. |

All three are ancestors of `652bf0159f0216b432a78a3222ab4e28772aa069`. The three-commit source history is now recorded. The original packaged workbench exit evidence remains pending.

## SYNC-20261212-A07 — Active native session and pinned render candidate

The A07 branch contains `310c197dfe922a27765a741c4f008a8a08d42e4d` (native pinning and ingest), `8568c499e830dcf33e8a982bbb1affcfaa4604c7` (comparison and real fixture runner), `53d231f9dfb535ef24f2902d7744dfdd34895989` (reactivation, rebind and export drift regressions), and `f8548217298a5ca535e5d20360c4e9d48610473a` (opaque reference and probe evidence correction). The scoped candidate has `media_cache_ingest` via the existing Full RPC and active native session, case-sensitive confined provider reads, per-canvas and per-variant bindings, opt-in pin receipts, and same-snapshot frame, capture, export and audit commands. Successful pinned jobs retain the admitted spec and identity. Completed jobs release the render snapshot. The shared `1.1.0` wire contract, root lockfile, workflow and all earlier benchmark blobs are byte-identical to `652bf01`. No lint suppression was added.

Focused coverage includes strict legacy/default DTO and capture forms, two-thread scoped MG rebind and complete snapshot selection, reopening the same revision under a new activation, exact-case and project-relative provider errors, and pinned job identity. The external-tools suite exercises a successful native-service FFV1 audit and rejects the same output after its bytes change. Failed-terminal admission is covered at the helper boundary. A real worker-generated FAILED job, a complete Red-before-Green receipt for every first-wave change, and native IPC interaction remain outstanding. A07 status is `CANDIDATE`, with delivery acceptance blocked below.

## SYNC-20261212-B-CLOSING — Native Program and Director QC candidate

Candidate commits `885218eee30e57dc31aeccc7bffb22e24ae0aa36`, `91f963d0574408956a39337d6fec5211d039343a`, and `b588ecf29b4460332fc6f03d9c5978337192fa81` add native MG preparation, Program RGBA validation and drawing, frame-grid-aware Director QC, and a same-pin FFV1 and audit path with authoritative job polling. The frontend registry and type checks are scoped to their tests. Independent native-service tests prove FFV1 export/audit behavior for controlled fixture inputs.

`validate:shots` exited 0 (13 shots, 159 configurations, 187 handoff pairs, zero errors/warnings). `evidence:shots` exited 0 on `e1e74c0`, with 78/78 browser-raster configurations across three orientations and two locales and 3/3 continuity chains. Agent C checked the 234 frame hashes declared by the report and recorded SHA-256 for all 657 files under `packages/shot-library/.tmp/qc-evidence` in the candidate worktree. Separate product fixture intake rendered six alpha providers with 51 generated frames across the three canvases. The native fixture runner exported 17 frames per profile and orientation, with matching reference-frame sequences within each source. The artifact evidence covers Chromium rendering and the native Full service. Final packaged WKWebView workbench evidence remains pending.

## SYNC-20261212-C06 — M2 exit adjudication

**Status** `blocked`. Candidate code `e1e74c0c06cbc12c844de472df0964757bbae478` is published on `review/c06-m2-integration`. Local `main` stays at `652bf0159f0216b432a78a3222ab4e28772aa069`. The suffix is a blocked-decision record and carries no release approval or tag. Earlier a02 and A06 results, exits and waiver scope are preserved.

### Hosted and local gates

The exact candidate passed [hosted macOS CI](https://github.com/logex-linux/next-nle/actions/runs/48916876713). The earlier `04a4132` CI run `48915346350` failed Rust formatting. A prior local candidate failed the determinism checker. C rechecked both fixes on the final code candidate. All 18 local gate rows exited 0. They include diff checks, contract generation and validation, full Node checks, desktop build, locked unsigned arm64 bundle, both shot commands, Rust format, both strict Clippy configurations, default and external-tools locked tests (104/133 passed respectively with zero failures), release build, comparator tests (92 passed) and the oracle (13 expected outcomes confirmed). Cargo used the local offline vendored cache. `target/c06/local-gates.tsv` and `target/c06/hosted-ci.json` are compact receipts in the original workspace.

### Final C05 comparison results

Backend non-test blobs match the code that generated the fresh native fixtures and pressure outputs. The final comparator was replayed on those exact inputs. The standalone legacy `bench_perf` exited 1 and retained its raw `exportComparisons`, `captureQuality` and `audioAlignment` failures. An earlier replay incorrectly routed real shots through the pressure mode. The table uses corrected production classification and an independent native reference hash list. The C05 limits were frozen throughout.

| Case | H.264 | HEVC |
|---|---|---|
| Pressure, 60 frames | Exit 1. Worst frame residual RGB MAE 2.811, outliers 11.339%. Worst window RGB MAE 9.641, outliers 78.516%. Absolute RGB MAE 7.898, expected absolute failure. | Exit 1. Worst frame residual RGB MAE 1.929, outliers 4.253%. Worst window RGB MAE 4.977, outliers 55.469%. Absolute RGB MAE 7.550, expected absolute failure. |
| Product 16:9, 17 frames | Exit 1. Absolute RGB MAE 0.684. Worst window RGB MAE 7.826, outliers 78.906%. | Exit 1. Absolute RGB MAE 0.682. Worst window RGB MAE 5.813, outliers 40.625%. |
| Product 9:16, 17 frames | Exit 1. Absolute RGB MAE 0.686. Worst window RGB MAE 6.299, outliers 57.813%. | Exit 1. Absolute RGB MAE 0.688. Worst window RGB MAE 4.896, outliers 33.984%. |
| Product 1:1, 17 frames | Exit 1. Absolute RGB MAE 0.685. Worst window RGB MAE 5.089, outliers 50.391%. | Exit 1. Absolute RGB MAE 0.687. Worst window RGB MAE 4.648, outliers 37.891%. |

- FFV1 golden, spooled and streaming each decoded to 60/60 matching straight RGBA frame hashes against the preserved independent render sequence, in count/order and within the actual 1 ms container tick. Product FFV1 sources matched their independent native 17/17 per orientation. The full-frame reports and receipts are `target/c06/ffv1-all60.json` and `target/c06/benchmark-summary.json` in the original workspace.
- Wrong matrix and wrong range failed as expected at RGB MAE 6.832 and 8.073. A local block passed the full-frame check (RGB MAE 1.594), then failed 25 windows (worst outlier 100%). Equal-length middle-only audio drift failed offset with sample-count delta zero. The lag estimate for this control does not establish exact shift magnitude. Combined oracle exit 0 records expected failures and positives.
- Pressures contain silent audio that cannot certify marker timing. Product comparisons fail the protected ROI and audio gates. The audio capture shows 408,000 versus 408,576 samples and nonzero marker offsets. The reports do not settle which AAC trim or timeline stage accounts for the difference. The A07 real low-bitrate and combined audio-pass/video-fail controls remain open. Exploratory QP=1 software profiles showed promising 16:9 results. Three-orientation production and performance validation are still required for any profile change.

### Packaged workbench and independent review

`npm run tauri --workspace @next-nle/desktop -- build --bundles app --ci --no-sign -- --locked` exited 0. Bundle path from the candidate worktree is `target/release/bundle/macos/next-nle.app`. Executable `Contents/MacOS/next-nle-desktop` is Mach-O arm64 with SHA-256 `e7462bc207516f5e0346888c74c9b799099277224057d0fd28eccdb57a3fb0c8`. The `--no-sign` signature check exited 1 as expected.

`step-use` rejected `local.next-nle.desktop` as `APP_NOT_ALLOWED`. No acceptance screenshot or in-workbench same-pin pixel receipt exists. The pending checks are startup/titlebar, open/create, edit/undo/redo with revision events, media import/proxy, three-canvas and variant native preview, FFV1 progress and event-gap recovery, and Director QC with replayable subject bounds and actual raster/export hashes. The user requires these original artifacts before `sol` may enter independent blind review. Pi reviews found and drove fixes for native hash encoding, failed-invoke pin eviction, retained snapshots after jobs, QC time snapping and export token propagation, and comparator false outcomes. Those reviews do not constitute the independent release review.

## SYNC-20261212-C06-FOLLOW-UP — Delivery and native QC evidence

Candidate `8ae8912de4555433f43f4580b9927e34fb7d6b9c` on `review/c06-m2-integration` succeeds `04828fe5ba3eac853e211b6b7f7add8c9839b1e1` and `9fbdc43f1abb4210354c25cb7933af9fbb77ea4d`. The earlier C06 section records the state at `e1e74c0` and remains historical. A07's delivery update is `2b57aaf731538bd8a2e34243e00fa6658233abd1`. B's independently declared nonperiodic fixture markers are `cfb2d5575d6c196aa2cb1984a114d30f62affdb4`. A's native foreground safety correction is `66ff3bc264088c3ebfeac77023996be1db80c1ce` and B's authored spotlight/fixture correction is `91b4f5fdac577bbdca711738228f7bb3d84354f9`. Main remains at `652bf01`. The shared contract, root lockfile, CI workflow and a02/A06 receipts are unchanged. No lint suppression was added.

The 4:2:0 reference now states left siting in the actual RGB-to-YUV conversion. The previous default produced center-sited samples and merely tagged them as left. Both software delivery profiles use the explicit BT.709 limited recipe, with `libx264 -qp 1` and `libx265 -preset ultrafast -x265-params qp=1`. The former VideoToolbox path stays recorded in the older reports. This is a quality-first software choice. The one-second pressure measurement provides only short-run throughput. For a 60 fps long job, the existing four seconds of encoder time per programme second is equivalent to a 15 fps average, subject to the unchanged 120 s minimum and all other limits. No long-duration delivery certification is made.

The marker fixture retains the original subject bounds, three canvases and 17-frame source lengths. Its AAC comparisons check MP4 packet timing. The decoder applied the declared leading priming skip. The measured 576-sample tail is clipped once against the declared packet end. Source and delivery then contain 408,000 frames with zero offsets at all three markers on both channels. The fixed pressure project contains only MG and muxed digital silence. Its zero-sample-domain proof verifies equal clocks, lengths and exactly zero decoded PCM. Marker synchrony is inapplicable to this case. The separate audio controls include wrong-time and audio-pass/video-fail evidence.

With actual opaque footage, the prior safe-area count included the whole image background. A07 now measures the rendered MG/subtitle foreground in `quality_audit` using the original alpha and ratio thresholds. Capture retains its composite-alpha diagnostic. The audit cache key changed so old evaluations cannot be reused as new evidence. B clipped the intentional darkening layer to the safe rectangle and aligned the authored spotlight cutout to the already-declared actor geometry. The 4-frame preflight at `04828fe` passed, but all three full-timeline audits still failed with 13/17 foreground intrusions from actual shadows and an outgoing handoff transform. B corrected the actual paint extent in `b51e61445cf931ee5b52003d7fcbce4c74b5cdca` using the existing scene clip after handoff with an internal opt-in for the two live-action overlays. The current full native-service runs cover all 17 times in each of three orientations. All 3 audits pass with zero foreground intrusions and 51/51 exact FFV1 frame hashes. Direct inspection of the 51 provider frames also found zero alpha outside the safe rectangles. The pre-fix 16:9 asset still fails with three actual foreground intrusions and subject overlap 0.450901. The 0.25 overlap limit and subject boxes were preserved.

All 18 local gate rows and the [hosted macOS workflow](https://github.com/logex-linux/next-nle/actions/runs/48990942778) passed on `8ae8912`. The locked Rust suites passed 107 tests by default and 140 with external tools. The comparison suite passed 131 tests and all 17 control outcomes matched. Shot validation covered 13 shots and 159 configurations, and browser-raster evidence passed 78/78 configurations. C checked 234 reported frame hashes and indexed all 657 evidence files.

All eight C05 comparisons exited 0 on the final code and fixtures. Across the six 17-frame product exports, maximum local RGB MAE was 0.853 and maximum local outlier share was 1.954%. Absolute RGB MAE was at most 0.717 and absolute outlier share was at most 1.543%. In the 60-frame pressure case, local RGB MAE was 0.540 for H.264 and 0.750 for HEVC. The absolute RGB negative controls were confirmed at 8.240 and 8.238. Independent FFV1 verification remained 60/60 with frame order, count and one-tick PTS preserved. The original `bench_perf` executable still exits 1 on its legacy absolute-delivery checks, stress audit and the companion-video part of `audioAlignment`. In that last case, audio passed and the older video comparator failed. HEVC-alpha remains deferred to M4. Preserve each of those results. Compact receipts are under `target/c06/final-8ae8912/` in the original workspace.

The exact unsigned bundle at `target/release/bundle/macos/next-nle.app` in the candidate worktree contains an arm64 binary with SHA-256 `8abb2ad03b798df24d61be8cb3cb5c10a841ccf87ffae129ae5538fb521ed02b`. StepCode still returns `APP_NOT_ALLOWED` for `local.next-nle.desktop` after the operator's approval selection. The application is absent from the active window-control allowlist. The native CLI preflights and the Chromium shot pack are independent evidence. The final window screenshots and the three-way workbench frame/inspection/decoded FFV1 proof are pending. M2 remains `blocked`. Under the requested review ordering, C06 `sol` has not run, and no release or tag has been approved.

## SYNC-20261213-C06-WKWEBVIEW — Packaged acceptance blocked

The 2026-12-13 window test replaced the previous window-control dependency. Native `open -n`, Core Graphics, `screencapture` and Accessibility drove the same arm64 executable from `8ae8912` on macOS 15.6 (24G84). The pre/post executable SHA-256 was `8abb2ad03b798df24d61be8cb3cb5c10a841ccf87ffae129ae5538fb521ed02b`. Raw screenshots, AX snapshots and disk receipts are in `target/c06/wkwebview/run-8k3kk_om/REPORT.md` in the review worktree.

Project creation and opening worked. Insert, undo and redo displayed r1, r2 and r3. Save at r4 after create and import failed with `SOURCE_CHANGED`, with both the startup and newly created files retained at r0. `state/session.ts` reloads the connected bridge after open or create. In `bridge/tauri-bridge.ts`, `connect()` then prefers the startup locator over the active file locator, while `adopt()` carries the active file hash. Save submits the startup locator with the active file hash, and the native checksum guard refuses the write. Separately, a real H.264 MP4 imported as native playable, a missing path failed, and a real FFV1 Matroska file showed `needs-proxy` without producing a proxy. The Tauri bridge leaves `proxyPrepare` disabled and omits `prepareProxy`, which leads to the placeholder path in `state/asset-pipeline.ts`.

Base and one enabled variant rendered through native Program on all three canvases. The packaged Director QC produced a nine-frame FFV1 export, displayed progress and passed all six checks. At r0, canvas `22222222-0000-4000-8000-000000000001`, Base variant and 1,000,000 µs, the app-written native frame and independent FFmpeg decode were byte-identical, with SHA-256 `a759bc934700b5b5b1b9901ba5a35ab7e2aa7e338cff6bfe50f38f7015968fd0` and PTS error 0. Program and QC displayed the same prefix of the full snapshot hash in the audit. Eight window pixels matched within one RGB level after ICC conversion. The complete canvas backing bytes and opaque token were not independently recorded. An invalid subject box cleared the positive verdict. The literal startup globals, revision event payload and deliberately missed FFV1 progress event recovery have no new direct GUI receipt.

M2 remains `blocked`. Retain the unchanged candidate, local gates, C05 and hosted CI receipts. The real application still needs correct save targeting and a usable proxy pipeline, then a fresh packaged verification and independent `sol` review. No rebuild, source fix, main merge, push or tag was performed in this run.

## SYNC-20261213-C06-PROXY — Native proxy command approval

C approves `invoke("media_proxy_prepare", { expectedSessionId, input: { locator, maxWidth? } })` for the packaged app. The outer required session ID is native-only and must match the active activation. `input` inherits the strict Full `media.proxy.prepare` schema, including optional integer `maxWidth` in `2..=8192`. Preserve the existing four-field receipt (`relativePath`, `contentHash`, `encoder`, `fallbacks`) and structured errors. Check exact-case, confined file admission within the active project before the RPC call, retain activation authority for the operation, and admit only the existing tool's generated outputs inside the project. Omit user-specified output paths or encoder settings. Neither the project revision nor the original asset locator and hash changes upon preparing a proxy. Shared 1.1.0 schemas, public RPC semantics and historical benchmark receipts stay fixed.

For an incompatible source the desktop requests a width-limited MP4 proxy and reports the generated relative locator on success. The proxy is a derived compatibility artifact. The pinned native Program, audit and exports continue reading the frozen source plan, preserving pixel parity. This approval covers the native boundary and leaves acceptance pending real FFmpeg and packaged UI evidence.

C also approves optional native-only `expectedSessionId` on `project_save`. When present, hold the active-session guard across the save and reject a stale activation with `SESSION_CONFLICT` even at the same revision. Omission retains the legacy invocation. The frontend keeps each file locator, checksum and project identity together and reads the activation identity from the same snapshot before the initial save of a newly created project. Existing revision and checksum guards remain in force.

## SYNC-20261213-C06-REVIEW — Native identity and acceptance follow-up

Candidate `7e0f368` passed the local and hosted gates, eight C05 comparisons and the scoped real WKWebView replays. Codex GPT-6.2 Sol independently verified the three-way RGBA proof and native poll-only recovery, then returned `BLOCKED` with 0 P0, 9 P1 and 2 P2. Preserve that exact candidate and its original receipts under `next-nle-m2-evidence/7e0f368`. C requires resolution of save activation identity, proxy read and publication boundaries, ordinary export pinning, stale variant/QC state, the fractional-frame grid, motion sampling and remaining packaged checklist evidence before sealing.

C approves opt-in native `includeSessionId: true` on `project_open` and `project_create` to echo the ID from the actual activation transaction. Existing responses retain their shape when omitted. Use that activation identity for save and never replace it from an unrelated capability or proxy result. C also approves an optional native `expectedSourceHash` envelope on `media_proxy_prepare`; actual imported assets supply the original admitted hash and a mismatch reports `SOURCE_CHANGED`. The shared RPC input and receipt are unchanged. Reuse the Full service's locator schema, preparation and cache-key logic for the confined native path. Limit FFmpeg native input to an admitted immutable descriptor and restrict the allowed input protocol to that descriptor. Verify both keyed cache files before reporting availability. The public legacy RPC and frozen historical evidence remain outside the new native-only guard.

## SYNC-20261214-C06-SEAL — M2 release evidence

Product candidate `02a76641f22fbe0a1f0c99b238ce3c4f441ad3bb` passed [macOS CI](https://github.com/logex-linux/next-nle/actions/runs/49228469690). The locked `--no-sign` build produced a Mach-O arm64 `next-nle.app`. Its executable SHA-256 is `8e6576ead038e80cc4f1d89363ef718d05f5cb2dfefcec3ed557e96c28a161d5`. The packaged workbench ran on macOS 15.8.3 (24H241). The evidence archive beside the main checkout is `next-nle-m2-evidence/02a7664`. It includes the bundle, exact candidate diff, native and FFmpeg output bytes, screenshots, Accessibility trees, original exits and a `SHA256SUMS` manifest. The separate `next-nle-m2-evidence/02a7664-formal` archive contains the final full-run local and packaged manifests, per-step log SHA-256 values and original artifacts. The original `run-8k3kk_om/REPORT.md` is also retained in `next-nle-m2-evidence/7e0f368` with SHA-256 `d0207b09b7dd714312aaedda974022090f5ea22f3f45c05954d8447ec6d2a6ab`.

### Original packaged findings

| Check | Final packaged evidence |
|---|---|
| Startup and titlebar | CLI, environment-only and default project launches show the native window. The QC receipt captures the injected project tuple and literal `overlay`. Screen captures include the macOS traffic lights. |
| Save after activation | The app saved `created.json` at r3 and `existing.json` at r2. The startup file retained SHA-256 `7eac704ebaef43e66d4d1c584e30b3df2697a5b1c1d848ee81890da6b3a32662`. Two ordered regressions cover overlapping opens and a failed proxy followed by Save when both activations have the same root, UUID and revision. |
| Native import and proxy | H.264 imports directly and a missing file shows an error. FFV1 input produces a project-relative H.264/AAC proxy at 960×540. Its SHA-256 is `1fd25348513c510ba2e61418e7fbcc9f79994ad852a19334c79e4406a40caade`. Real FFmpeg tests also cover confined input bytes, expected source hash mismatch, partial cache and concurrent same-key publication. |
| Revision and Program | AX retained the actual r1/r2/r3 revision payloads with project ID, command ID, reason and nested event. A stale import rejected `expectedRevision=1` and `actualRevision=2`, and the saved r2 project has no assets. Twelve bindings produced native Program paints for Base and variant in 16:9, 9:16 and 1:1. A wrong provider for the selected clip returned `MG_CACHE_STALE`. Switching from the variant to a new project repainted Base, and a later edit produced a fresh native r3 paint in the opened project. |
| Jobs and errors | Event mode saw 63 progress events and 62 status polls. Poll-only saw zero progress events and two status polls. Both used `job_status` to accept `SUCCEEDED`. A destination collision after a real worker started produced `FAILED` from `job_status`, left the destination untouched and produced no parity audit. The next poll-only job succeeded. The invalid subject box produced a blocked verdict. |
| Same-pin picture | The MDN footage SHA-256 is `0cd83d944a6ca7822b4a8306cecc60a36e859b041f6702c6a1ad9ead78924451`. A reviewed normalized box `(0.31, 0.20, 0.32, 0.53)` accompanies the stills. At r0, variant `77777777-0000-4000-8000-000000000001`, 960×540, frame 70 (`2335667 µs`, `30000/1001`, MG in-point `100000 µs`), the Canvas backing bytes, native frame and independent FFV1 decode all hash to `b75655b81248fbaf9bf746e6d8ac7645a15b5f6c21fa87b0025f0f0deac1b960`. The regular toolbar export yields the same bytes at frame 70. The QC export starts at the selected timeline time and its first container PTS is zero. Snapshot hash and token digest agree on the pinned frame, export and audit. |
| QC invalidation and sampling | The audit takes three consecutive global samples at `2302300`, `2335667` and `2369034 µs`, while exact parity measures just the selected frame. The adjacency regression measures a layout delta above the unchanged 0.12 limit and a one-sample audit blocks. Rebinding at the same time and revision removes a prior verdict, and the next toolbar export uses the replacement provider. In the separate in-flight test, the worker began before rebinding and finished with pixels from its original pin. The current workbench dropped the old verdict. |

Optional native envelopes validate present keys before dispatch. Omission alone retains the legacy invocation path, and explicit null or a wrong type produces `VALIDATION_FAILED`. The native proxy receives `expectedSourceHash` from the committed import and fails with `SOURCE_CHANGED` when admitted bytes differ. These checks preserve the shared Full RPC shape.

The formal package run in `02a7664-formal/wkwebview/run.json` records all 11 steps at exit 0, with the original log and SHA-256 for each step. Its step 08 repeats the full three-canvas, file, revision and proxy sequence. In the initial run, a toast over the timeline visibility control intercepted the coordinate click. The AX tree stayed at r2 and Program reported the unbound MG source. The exact control's Accessibility press applies the edit and the formal `multi/12-opened-fresh-paint-after-edit.tsv` shows the native 1080×1080 frame at r3. An earlier formal attempt also stopped when the target lost foreground focus. Both attempt histories remain archived. The formal default launch opens the deliberately created default test project and preserves its previously recorded hash.

### Gates and C05

The formal local run in `02a7664-formal/gates/manifest.tsv` has 18/18 exit-0 commands, with `overall=PASS` and a clean, unchanged Git commit. On the first run, shot-evidence exited 1 while removing the temporary Chrome profile (`ENOTEMPTY`). A scoped replay passed, followed by the complete formal run using a dedicated temporary directory. The formal shot gate passed 78/78 configurations and all three continuity chains. The original failure and both passes remain in the archives. Contract generation and schema validation, Node tests (5/28/29/159), standard and external-tools Rust tests (122/163), both strict Clippy profiles, locked local builds, Python comparator tests (131) and the oracle (17/17 expected outcomes) passed. The shared contract remains `1.1.0`. The lockfile, workflow, a02/A06 receipts, legacy benchmark and quality thresholds have zero changes.

The new C05 runs passed both pressure residual comparisons and all six shot-based H.264/HEVC comparisons. The worst product local RGB residual MAE was 0.852865 with 1.953125% maximum local outliers, and the maximum absolute RGB MAE was 0.716711 with 1.542610% absolute outliers. Each product audio comparison retained 408,000 samples after independently accounting for the 576-sample decoder tail. Start, middle and end marker offsets were zero. The pressure RGB absolute controls failed at MAE 8.240498 for H.264 and 8.237969 for HEVC. The oracle retained the required matrix, range, local damage and middle-drift failures. Golden, spooled and streaming pressure FFV1 all matched 60/60 RGBA frames in order within the actual 1 ms tick. The Full native service passed three 17-frame audits with no safe-area intrusions and 51/51 FFV1 parity.

The frozen MG-only pressure sequence has no audible markers. The original marker-offset diagnostics on its FFV1 streams remain blocked. The supplemental `02a7664-formal/pressure-ffv1-silence/receipt.json` independently decodes the three archived real stereo streams and invokes the existing narrow C05 silence check on the same files. Each contains exactly 48,000 stereo sample frames at 48 kHz, with zero-valued samples, a zero start PTS and matching duration. Both pairwise silence checks passed. The six product comparisons independently measured audible sync markers.

The frozen legacy `bench_perf` exited 1 with `exportComparisons`, `captureQuality` and `audioAlignment` failures. The aggregate C05 runner also exited 1 and records `certified=false`. Its only reason is `bench_perf_exit_or_section_not_pass`. The renderer and every other recorded C05 comparison exited 0. Agent C approves the M2 scope as defined by the frozen C05 delivery criteria and the native QC requirements above. The wider legacy throughput certification remains open and its report retains the original exit. Hardware HEVC-alpha optimization keeps its existing M4 deferral.

### Independent review and release authorization

Codex GPT-6.2 Sol's independent `7e0f368` review returned `BLOCKED` with 0 P0, 9 P1 and 2 P2. The review record maps each finding to the successor code and evidence. On `02a7664`, a6api Sol examined the exact bundle and the formal gates and workbench artifacts. The final eligibility review found no P0 and retained `BLOCKED` on one P1 that treated the legacy aggregate benchmark as an M2 exit gate. The user selected `seal-by-c05`. Agent C accepted the required delivery and QC evidence under the frozen C05 criteria and disposed of the legacy certification objection as outside that scope. The raw Sol decision and the disposition of the earlier findings are preserved in `next-nle-m2-evidence/02a7664-release/REVIEW.md`.

The evidence indexes are `20008185479e43ce8c3d64762c4246651970e49e6e83624135fe494fe63c7788` for the product and benchmark archive and `b01404a4e1a3b85b879484ea64d5e9220e0681748fd8ec30af8757e49fae3506` for the formal archive. The annotated tag `v0.3.0-m2-complete` identifies the governance commit delivered to `main`. The final Git and `main` CI coordinates are recorded in the release archive alongside the evidence.

## SYNC-M3-C01 — M3 Sprint 1 architecture and additive contract

**Status:** `FROZEN` for M3 Sprint 1 after independent design review, the dispositions below, and the C02 contract corrections. Changes beyond this scope require a new C entry. All P0/P1 findings were resolved in this document before contract implementation. The scope is restricted to this frozen contract; changes require a new C entry. Baseline is `fa686890f778dd745bfe8062e9a8cfd98822d4fd` (`v0.3.0-m2-complete`). M3 remains active after Sprint 1; this is not a milestone completion record.

### Contract decision and compatibility

Upgrade the shared contract from `1.1.0` to `1.2.0`, strictly additively. Existing schemas, v1.0/v1.1 fixtures, method names, command bodies, time encoding, RPC result envelopes, native optional envelopes and `snapshotToken` selectors remain accepted with unchanged semantics. New v1.2 documents may use new optional project members; missing optional members are read as empty collections and are not silently persisted. Add new v1.2 catalog fixtures, preserving the v1.0/v1.1 files and their method/result behavior byte-for-byte. Every old positive and negative fixture is rerun without changing its expectation or payload.

`RpcRequest` gains an optional `contractVersion`. Omission means the current `1.1.0` surface, including old result envelopes; an explicit `1.0.0`, `1.1.0` or `1.2.0` selects that surface. New methods require `1.2.0`. General request validation accepts the extended method enum, then version dispatch rejects a method outside its selected catalog with the same unknown-method class as any unavailable method. Select matching v1.0/v1.1/v1.2 tool catalogs and input/output schemas in direct RPC, CLI catalog and MCP `tools/list`/`tools/call`; an older catalog is not rewritten to declare the newer enum methods. MCP `initialize.params` may carry `contractVersion`, defaulting to `1.1.0`; tools/list uses that negotiated value, and tools/call constructs the explicitly versioned internal request. `full.session.capabilities` reports supported versions and the negotiated set without changing an omitted-version legacy response. Unknown or unsupported requested versions fail without falling back to a newer one.

The existing `NormalizedRect`, `I64Micros`, `SemanticAnchor`, `CueToSfx`, `VariantOverlay`, `EditorCommand`, `transaction.apply` and three perception RPCs are reused. Unconstrained `metadata`, generic RPC `result` objects and generic JSON Patch are not substitutes for typed M3 contracts. JSON/Rust/TypeScript validation must reject non-finite or out-of-range confidence and rectangle values, rectangles extending outside `[0,1]²`, invalid references, non-canonical microseconds and non-authentic perception bindings. No new dependency, lint suppression or absolute persisted path is allowed. M3 deterministic perception, review identities, variant hashes and motion props may not read clocks, random sources or ambient state. Existing quality-audit `createdAt` continues its legacy `/bin/date` behavior; it is not an M3 perceptual measurement and is excluded from run/model/input/determinism fingerprints, the audit cache determinant and motion keys.

### macOS capability, analysis and trusted ingest

The capability DTO contains `backend`, `available`, `reason`, `modelId`, `modelVersion`, `modelFingerprint`, `determinism`, `platform` and `fallback`. SDK detection and executable availability are separate: Vision/CoreML return `available:false` and status `unverified` in Sprint 1, regardless of framework directory detection. The Rust fallback reports available only after its fixed fixture test succeeds. `perception.capabilities.get` is read-only. The capability matrix is part of the v1.2 RPC result schema and native command tests, not a platform-specific contract fork.

| Path | Sprint 1 disposition | Evidence and fallback |
|---|---|---|
| Rust `rgba-edge-saliency-v1` | Available deterministic analysis fallback; explicitly heuristic and non-semantic | Fixed RGBA, dimensions, algorithm and source fingerprints; repeated cold/warm/process output bytes and hashes must match. It cannot produce an approved semantic subject or clear native subject-occlusion QC by itself. |
| Apple Vision | Capability/SDK detected; no binding or model shipped, hence `UNVERIFIED` and not silently available | Any later backend is marked non-deterministic unless repeated fixed-model/input evidence supports a stronger declaration. Auto selection falls back to Rust with an explicit reason. |
| CoreML | Capability/SDK detected; no model or binding shipped, hence `UNVERIFIED` | Model identity and content hash are required before execution. No download, remote inference or hardware-dependent implicit substitution is allowed. |

`perception.analyze.frame` retains its existing parameters and original analysis result exactly. New v1.2 `perception.runs.analyze` takes the existing analysis arguments plus required `expectedRevision`, optional `backend` and an explicit `VariantSelection` (`base`, `single` or `matrix`), returning `{run, runHandle}` with no project mutation. Its `PerceptionRun` has `id`, `projectId`, `backend`, algorithm/model IDs and content fingerprints as applicable, `inputFingerprint`, `sourceRevision`, `canvasId`, canonical analysis microseconds, `selection`, typed determinism evidence and `observations`. Observations have stable IDs, kind/label/time interval, confidence, optional normalized bbox and an explicit `semantic` or `saliency` classification. The input fingerprint covers the immutable snapshot, selected canvas, exact selection, backend/model and actual frame bytes. Canonical recursive key ordering and SHA-256 cover all numeric evidence and the core output payload; wall-clock audit fields cannot affect hashes.

Determinism status is exactly `deterministic`, `non_deterministic` or `unverified`. Evidence records algorithm version; any model bytes hash; OS version/build, SDK, hardware and compute unit; actual input/model/backend fingerprints; and separately observed payload hashes from at least three fresh processes plus one cache-hit comparison. `deterministic` requires all trials to match under that declared environment, not a global cross-hardware assertion. Unexecuted backends remain `unverified`, and differing output is non-deterministic with its actual mismatch evidence. A deterministic declaration applies only to the measured tuple.

The run handle is an opaque reference to a bounded, process-local admitted run, never a self-asserted payload. Its server-side receipt binds service instance, native activation where applicable, project ID/root, source revision, snapshot/input hash, canvas, full selection and backend/model fingerprints and the exact run bytes. Capacity is bounded at 128; eviction/reopen/activation/source revision/snapshot change invalidates it. There is no dependence on a wall-clock TTL. A successful record consumes it; wrong ownership or identity, and any mutation rejection, leaves no history/event and does not admit new truth. A failed stale source cannot be rebound silently: rerun analysis. The bridge checks this receipt before emitting `perception.runs.record`; direct RPC and Tauri share that admission path rather than receiving a raw run write project capability. Core remains OS-independent.

### Immutable perception truth versus review state

Add optional top-level `perceptionRuns` containing immutable `PerceptionRun` values. The original run and observation payloads are read-only after commit. `perception.runs.record` is the only command that adds a run; changing an existing ID or payload fails. `project.patch`, timeline commands, variant overlays and RPC result shaping cannot mutate `perceptionRuns`. Persistence, save/open, undo and redo retain the complete run/provenance bytes.

Add optional `source: {runId, observationId}` and `review: {status: proposed|approved|rejected, actor, overriddenFields[]}` to `SemanticAnchor`; sourced anchors require both. Add optional top-level `perceptionReviewEvents`, an append-only-at-that-revision journal. Each event has `eventId` equal to its unique command ID, anchor/source IDs, `actor`, `expectedRevision`, `appliedRevision`, review status, changed `fields`, and typed `before`/`after` values. Core derives events, never trusting a UI-authored journal. `anchors.propose` copies an identified observation and logs the proposal. `anchors.review` explicitly approves/rejects with actor and event. `anchors.override` accepts patches only to `label`, `startMicros`, `endMicros`, `bbox`, logs old/new values, and marks the approved override. Confidence, source identity, observation kind and run data never change. Generic `anchors.upsert/remove` cannot alter sourced anchors; legacy/manual behavior remains unchanged.

Undo/redo restores the project and review-journal snapshot at the target revision; redo restores the removed event and original event ID. The journal is a revision-state audit, not a claim that local undo retains an abandoned future or that an external editor is append-only. History operations and open/save never synthesize a different review event.

Enforce perception invariants in nle-core after every `mutate` call, including each nested transaction body and final transaction, and after every variant evaluation/rebase. Compare before/after protected values by stable IDs, not optional fields that can be absent. `perceptionRuns`, `perceptionReviewEvents`, every sourced anchor's source/confidence/review state, each sourced cue's raw source/confidence and protected collection ordering remain byte-identical except for the narrowly authorized command. Inspect all operation types across root and nested `project.patch`: `add`, `replace`, `remove`, `move`, `copy`, `test` resolve both `path` and `from`; root replacement and array moves cannot hide a protected change. The same post-patch comparison covers patch-generated rebase/evaluation. History undo/redo restores previously committed snapshots and cannot be used as a mutation body. Native/UI validation supplements but never substitutes for the core guard.

UI never writes `project.perceptionRuns` or substitutes an observation with an edited draft. Raw observation and review history render read-only. Every proposal/review/override is an intentional `EditorCommand` with expected revision and undoable event; approval is not inferred from selection, pointer movement or visualization.

### Cue-to-SFX recommendation and approval

New v1.2 read-only `perception.cues.suggest` takes run ID, canvas/selection and optional existing audio asset IDs. It deterministically maps each approved sourced beat/action anchor to an eligible existing audio asset in explicit input order, defaulting gain to 0 dB and reason to the fixed algorithm `approved-anchor-audio-v1`. Typed suggestions include `suggestionId`, project ID, source revision, run/observation/anchor IDs, `cueId` equal to the anchor ID, `atMicros`, `sfxAssetId`, finite `gainDb` in `[-60,12]`, reason, confidence and full canvas/selection identity plus a canonical suggestion hash. Unapproved or unknown anchors, wrong run/project/source revision, missing assets and invalid confidence fail closed; suggestions never bind themselves.

`cue.accept_suggestion` carries the complete suggestion and a non-empty actor. Recompute it against the current project and persisted source run; require source revision to equal the current expected revision, approved canonical source chain, suggestion time within the approved anchor interval (inclusive start, exclusive end), a resolvable audio asset in the same project and identical canvas/selection context. Any mismatch returns a conflict before mutation rather than accepting a stale suggestion. `CueToSfx` gains optional typed source/approval metadata. Existing anchor-based cue following receives the approved anchor ID as cue ID and preserves manual editing semantics. Legacy manual `cue.link_sfx` remains unchanged and cannot impersonate a sourced acceptance. Acceptance has its own explicit command, undo/redo and revision conflict behavior.

### Ordered variant matrix and atomic rebase

Legacy `perception.variants.evaluate` retains required `variantId` and the original `{project}` result exactly. New v1.2 `perception.variants.evaluate_matrix` takes expected revision and a required discriminated `VariantSelection`: `{kind:"base"}`; `{kind:"single",variantId}`; or `{kind:"matrix",variantIds}` with one or more ordered unique UUIDs. One-element matrix remains distinct from single; an empty matrix is invalid rather than another spelling of base. Disabled IDs participate in identity and the reported layer list but contribute no patch. Apply enabled patches in declared order, never map/filesystem order. Reject raw truth or immutable-metadata changes. `evaluationHash` covers the base project identity/content, input revision, tagged selection (including order and disabled IDs), and all patch bytes. Return the evaluated project, tagged selection, ordered applied layers and structured conflicts with no mutation. Core/bridge validate all output bounds and references again.

Add `variants.rebase` as one `EditorCommand` body containing ordered unique `variantIds`. It computes all rebased bodies against the same base/current snapshots and applies all replacements or none. All rebased overlays receive exactly `expectedRevision + 1`; one outer command increments revision once. A stale outer revision, missing/expired base, upstream value difference, duplicate selected ID, immutable/protected target, cross-layer path overlap or array-index drift aborts before state, event, history or side-effect change. No silent last-write-wins or auto-resolution. Undo/redo restores the entire pre-/post-matrix.

Structured conflict data has `variantId`, optional `otherVariantId`, `baseRevision`, `targetRevision`, exact RFC6901 `path`/`from`, `op`, machine-readable `reason` and compared base/current values when available. Before comparing values, core decodes every enclosing array index for both `path` and `from`. For ID-bearing collections (including tracks, clips, assets, anchors, cue links, variants, runs and review events), require the requested element's ID to coincide in base/current and compare each enclosing parent's ordered ID sequence; any insertion, deletion or displacement affecting that path is `array-index-drift`. For non-ID-bearing nested arrays, require the relevant parent array to be byte-identical; otherwise conflict instead of guessing. Missing IDs and unprovable identity fail closed. Retrofitting protection cannot rely on two unequal indices happening to hold equal values.

The current single-variant `rebase_variant_body` helper remains only as legacy library behavior until all callers use the stricter common resolver; its protected-path and identity checks are upgraded without changing command/result shapes. New UI/bridge/native paths must use the new atomic `variants.rebase` body. No RPC helper returns a plausible-looking rebased project on conflict.

Sprint 1 matrix comparison/evaluation is read-only and separate from the M2 native single-variant Program selector. Existing `snapshotToken` retains revision/canvas/variant identity and `(clipId,canvasId,variantId)` scoped cache behavior. A matrix must not reuse a single-variant token or collapse into its `variantId`. Multi-matrix native Program/export/pin identity is deferred until it has a distinct matrix identity and concrete tests; this Sprint does not silently alias it.

### Approved subject consumption and deterministic motion

Native quality analysis adds optional discriminated `subjectEvidence` to its optional audit/native envelope: `{mode:"approved_anchor",anchorId}` or `{mode:"manual",box,actor,rationale}`. This field is mutually exclusive with legacy `subjectBox`; direct legacy `subjectBox` and no-evidence behavior remain compatible. Neither mode may coexist with the other or with a conflicting subjectBox/extra key selector. Approved-anchor mode never contains a UI box. Core/bridge resolve only an approved, time-applicable semantic subject whose linked immutable run exists in the same project and whose source canvas/full selection matches the audit target. Unapproved/proposed/rejected/heuristic-only, missing or invalid evidence remains blocked, never replaced by a heuristic bbox/zero box. An approved bbox override is allowed because it is explicit review data; the origin remains observable.

Manual mode preserves M2's reviewed human measurement as a different evidence class; non-empty actor and rationale are required in the new mode, and its report says `manual` rather than approved perception. It does not create/change an anchor or perception run. Legacy manual-box reports retain their original result shape; new quality checks identify `approved_anchor`, `manual`, `heuristic` and `missing` evidence without lowering thresholds. Ambiguous auto-selection is forbidden. Real-material proof of this native path is Sprint 2.

Desktop NativeQc resolves approved anchors through native project/RPC data and sends only an ID in approved mode. The legacy manual form is an explicit selectable mode, not a default silently overriding the anchor. No approved result means no auto-substituted manual box. UI-side `previewVariant` output is never authoritative: local JSON Patch may exist only in mock/draft-specific APIs and is labeled as such. Remove its use from NativeQc Program selection; any native preview, pin, export or audit consumes only the native evaluated snapshot and pin receipt. Native entry points reject draft/emulated/unknown selection identities instead of converting them to a single variant. Matrix comparison uses the new read-only matrix RPC and never repurposes the M2 single-variant Program pin.

Add a pure motion-engine adapter producing optional, bounded safe-area and subject-avoidance props from approved anchors, canvas safe areas and explicit deterministic input. It has no clock, random source, network or environment reads. Shot-library schemas and relevant shot layouts consume only those optional bounded props. Persisting derived props requires an explicit edit command; a preview draft cannot modify a project or perception run. Keys/determinants must include every effective adaptive input, with base, raw/proposed/approved/override and viewport differences covered by fixed fixtures.

### RPC/UI thinness and implementation boundaries

With explicit v1.2 negotiation, new read-only RPCs are `perception.capabilities.get`, `perception.runs.analyze`, `perception.cues.suggest` and `perception.variants.evaluate_matrix`. Existing `perception.analyze.frame` and `perception.variants.evaluate` remain untouched. Mutation uses versioned `core.command.apply` with `perception.runs.record`, `anchors.propose/review/override`, `cue.accept_suggestion` or `variants.rebase`; trusted native materialization resolves the admitted run first. Tauri commands are session-confined wrappers for analysis, admitted-run record, list/analyze, cue suggestion and variant preview/rebase, and emit no direct project/file mutations outside EditorCommand. No native command accepts an arbitrary model/persistence filesystem path.

### Schema/type/fixture delivery

Add strictly typed `PerceptionRun`, observation/provenance/determinism, capability, suggestion/conflict/adaptive DTO definitions and `VariantSelection` in the appropriate pure-data schemas. Extend `project.schema.json`, `command.schema.json`, `rpc-mcp.schema.json` and only necessary quality-audit fields. Update the five generated TypeScript outputs, manually aligned Rust structures/union variants/versions, Rust round-trip defaults, versioned bridge inputs/results and native envelopes. Avoid dependency/lockfile changes. No quality severity, threshold or historical result is weakened.

Schema validates every confidence coordinate/range and strict object shape. Perception/subject rectangles require positive dimensions where measurement is required; preserve existing NormalizedRect zero-size semantics elsewhere. A shared runtime checker in contracts/TS implements finite-number and `x+width<=1`, `y+height<=1` semantics for UI/Node consumers, and nle-core/Rust enforces them independently at every durable/write/read boundary. The JS fixture validator explicitly rejects total-bounds overflow for typed rectangles; tests distinguish per-coordinate and total-bounds failures even though JSON Schema draft-07 cannot express addition directly. Missing approvals, run links and schema version conditions also fail at the core trust boundary rather than relying on generated TS types.

New v1.2 positive fixtures cover an empty upgrade, deterministic run, approved and overridden anchor, accepted cue, ordered variant evaluation and successful atomic rebase. Negative fixtures independently cover bad confidence, rect overflow, non-finite numeric input at runtime, noncanonical time, forged/missing run reference, stale/divergent run admission, unapproved subject consumption, raw-truth patch attempts, absent actor/permission, malformed cue references, duplicate matrix IDs, pointer/from conflict, lost base snapshot and partial-transaction rollback. Every preexisting v1.0/v1.1 positive and negative fixture is rerun unchanged plus Rust round-trip tests for both versions. Generated freshness and fixture counts are reported rather than replacing old files with v1.2-shaped content.

### Sprint 1 evidence and remaining work

Platform: Apple M4 arm64, macOS 15.8.3 (24H241); refresh `uname`/`sw_vers` in the receipt. Cargo uses `CARGO_HOME=/tmp/next-nle-cargo-home` and `CARGO_NET_OFFLINE=true`, with the existing vendored cache and `--locked`. Split commands into bounded runs; no historical M2 result substitutes for a fresh exit. Store stdout/stderr, exit code, exact command, platform, HEAD and counts in `target/m3-sprint1/gates/manifest.tsv` plus per-command `.log` and `.exit`. A missing tool/cache entry is `BLOCKED`, not permission to fetch indefinitely or skip the gate.

Required rows: `git diff --check`; `npm run contracts:check`; `npm run contracts:validate`; `npm run check`; `npm run build --workspace @next-nle/desktop`; `cargo fmt --all -- --check`; default and `nle-media/external-tools,nle-bridge/external-tools,next-nle-desktop/external-tools` `cargo clippy --workspace --all-targets --locked -- -D warnings`; default and the same feature-set `cargo test --workspace --locked` (external-tools adds `-- --test-threads=1`). Record all schema/fixture, per-workspace Node and per-target Rust passed/failed/ignored counts. Preexisting fixture expectations cannot change; their total cannot shrink. New test counts come from the delivered Red tests, and no removed/disabled test may purchase an exit 0. `UNVERIFIED` means a required command did not execute.

Add native-double coverage for raw truth immutability, review event persistence, cue acceptance, matrix ordering, structured conflicts, stable-ID array drift, rebase revision safety and deterministic adaptive props. Test the native production path, legacy RPC/catalog behavior and valid/invalid quality evidence separately from preview mocks. Save focused Red-before-Green receipts. Use actual rendered UI screenshots for the anchor/variant panels when browser automation is available; do not describe mock behavior as `.app` acceptance.

### Independent design review disposition

Independent a6api GPT-6.2 Sol reviewed the original DRAFT read-only and returned `BLOCKED`, P0 0 / P2 2. The report said P1 11; C independently counted the 12 separately listed P1 findings. The corrections above replace rather than layer over contradictory choices.

| P1 | Original defect | Frozen disposition |
|---|---|---|
| 1 | Replacing legacy perception responses | New v1.2 run and matrix methods; old methods/results preserved, versioned request and method fixtures. |
| 2 | UI patch could supply Program/QC identity | Native consumers accept core/native evaluated snapshot only; local mock patch has no native authority. |
| 3 | Manual/anchor QC ambiguity | Discriminated subjectEvidence, mutual exclusion, explicit manual actor/rationale and distinct audit provenance. |
| 4 | Opaque run handle had no identity/lifecycle | Server admission binds all immutable selectors, bounded process lifetime and consume-on-success; failures do not rebind. |
| 5 | Review history was overwritten | Core-derived command ID/revision/actor/before/after journal with explicit history semantics. |
| 6 | Generic patch bypass | Core post-mutation comparisons cover every patch operation, nested transactions, roots, variants and protected ordering. |
| 7 | Runtime/catalog had no negotiation | Explicit version selection and old/current/new catalog and MCP compatibility tests; omission is legacy 1.1. |
| 8 | Deterministic capability lacked proof | Typed measured environment/trial hashes, at least three fresh processes plus cache hit, unexecuted backend unverified/unavailable. |
| 9 | Clock prohibition was overbroad | M3 determinants prohibit clocks; legacy audit createdAt is isolated and excluded from them. |
| 10 | Matrix could alias a single variant | Tagged base/single/matrix selection, distinct hash and no single-variant token reuse. |
| 11 | Array drift compared only values | Resolve `path` and `from` through stable IDs and reject unprovable index identity before value comparison. |
| 12 | Cue acceptance had stale context | Bind approved anchor/run/project/canvas/selection/time/asset and recompute at the current expected revision. |

The P2 bounds gap is handled by typed runtime validation plus schema and negative cases, not static TS types. The P2 evidence gap is handled by the exact gate commands, platform, offline mode and per-command artifacts above.

Sprint 1 excludes real-material semantic Vision/CoreML certification, replacing reviewed manual subject evidence in packaged native QC by default, multi-matrix Program/export identity, hosted M3 CI evidence and final packaged `.app` acceptance. Those remain M3 Sprint 2 or their previously assigned milestones. M3 must be `in_progress`, not `done`, by this delivery.

## SYNC-M3-C02 — M3 contract review corrections

**Status:** complete on 2026-12-14; the focused contract gate passed with 24 valid / 31 invalid fixtures, 26 TypeScript tests and 20 Rust contract tests, all five schemas and generated TypeScript current. This remains within C01 and preserves every v1.0/v1.1 fixture. Unreleased v1.2 draft shapes may be corrected before final C01 freeze; every v1.0/v1.1 input, result and fixture remains compatible. C01 requirements are unchanged except for the precise boundaries below.

For nested review mutations, `eventId` is the originating outer `EditorCommand.commandId`; the append-only event array order is the transaction-suboperation order at that revision. The logical event coordinate is `(eventId, perceptionReviewEvents index)`; multiple children of one transaction must not fabricate random event IDs or overwrite one another. Direct commands retain their single event ID. The existing typed event payload therefore preserves nested review provenance without weakening immutable run truth.

`VariantMatrixResult` is a discriminated result: `status:"evaluated"` has an empty conflicts list, complete schema-valid evaluated `project` and `evaluationHash`; `status:"conflict"` has one or more typed conflicts and forbids `project`. Do not return a partial project or a claimed applied matrix when any layer conflicts. Layer diagnostics on the conflict arm describe inspection only, never mutation. Rust and core/native validation enforce the same success/conflict restraint as JSON Schema, not merely generated static TS types.

Rust `AnchorOverrideOperation` is at least as strict as the command schema. Every allowed field/path/value combination has a typed representation. Labels are non-empty strings, microsecond fields deserialize through `I64Micros`, and bbox values use a validated measurement rectangle. Arbitrary JSON values or path strings cannot bypass it. `PerceptionRect` becomes a real Rust newtype with checked construction/deserialization, finite confidence helpers and `[0,1]` field, positive-size (opt-in), and total-bounds rules. It remains wire-compatible with the four-number DTO. SubjectEvidence manual bounds and every observation sourced bbox use it.

A sourced `subject` anchor must have a positive bounded bbox. Legacy/manual anchors retain legacy bbox rules; this does not revoke existing M1/M2 documents. The fixture validator and Rust/TS runtime checkers cover typed bbox occurrences in project, command, RPC result and QC, including sourced subject bbox and review-event values, without interpreting free-form props as normalized evidence. Typed-only negative fixtures must independently assert that JSON Schema otherwise accepts them and the semantic checker rejects them. Missing fixture minima are 22 positive / 21 negative after this correction, or higher.

Provide strict request DTOs for all four v1.2 methods: required expected revision and tagged selection for run analysis/matrix evaluation, run identity/canvas/selection for cue suggestions, and an empty capability request. Add `rpc-request-v12` fixtures plus explicit version/method runtime rejection tests in the bridge phase; unsupported versions never silently negotiate to a newer catalog. Add the v1.2 MCP initialize negotiation DTO and the versioned session-capability result shape. V1.2 catalog tools expose their exact request/result JSON Schemas, not anonymous object shapes. Subjects, run payloads and manual boxes undergo the same validation when nested in an RPC envelope as they do in project persistence.

Generic M3 patch operations to `/perceptionRuns` or `/perceptionReviewEvents` are forbidden by schema and core. Generic anchors/cue/patch operations on sourced data need the core before/after comparison because schema cannot inspect a referenced source identity. Root replacements and move/copy sources remain guarded. This is not permission to remove old generic project.patch functionality on unrelated fields.

Serialize absent optional bbox, metadata, asset probe, cue reason or audit window IDs as absent, never null, throughout the entire project document. Full-document Rust round-trip fixture assertions replace restricted per-field comparisons. Canonical microseconds now explicitly reject `-0` across JSON Schema, TypeScript and Rust, while preserving all previously valid canonical values. Check that new RPC methods are absent from every tier of old catalogs, rather than consulting only the full tier. Contract fixture assertions retain these totals and report actual per-language results; no core behavior is inferred from a structurally valid synthetic fixture.

## SYNC-M3-C03 — M3 Sprint 1 checkpoint delivery

- Date: 2026-12-15
- Agent: C
- Type: implementation
- Status: complete (Sprint 1 checkpoint; M3 remains `in_progress`)
- Worktree / branch: `/Users/linnx/Documents/开发/07-nle` / `feat/m3-sprint1`
- Base: `fa686890f778dd745bfe8062e9a8cfd98822d4fd` (`v0.3.0-m2-complete`)
- Contract version: `1.2.0` (unchanged from C02; strictly additive)
- Summary: complete the Sprint 1 desktop and native integration surface. The real Inspector now mounts the read-only perception workspace, explicit anchor review/override, analysis/cue recommendations, ordered variant matrix and the adaptive-motion panel. The Program canvas renders a filtered anchor overlay for the exact canvas/selection/frame. Native v1.2 mutations (anchors, cue acceptance, variant rebase, nested transactions) use a session-confined, explicitly versioned `dispatch_v12` lane instead of the legacy 1.1 dispatch. `cue.accept_suggestion` recomputes the fixed recipe against the current project/run (audio asset, canvas, selection, anchor chain, confidence, time, deterministic id and hash). QC resolves approved subject evidence against the pinned base/single Program selection rather than a project-wide matrix. No sidecar M2 analysis caches remain unreadable. The v1.2 catalog schema is versioned so legacy catalogs do not accept `subjectEvidence`. Adaptive avoid rectangles are rejected below the consuming shot schema minimum.
- Compatibility: additive; every v1.0/v1.1 schema, method, fixture expectation and legacy M1/M2 result shape is preserved. `grep` confirms no new `#[allow]` lint suppression.
- Migration: none for consumers; formerly cache-only `.analysis/*.frame.json` files are verified by deterministic recomputation and receive a checksum sidecar.
- Risks / non-goals: this is a Sprint 1 checkpoint, not M3 completion. Real Vision/CoreML certification, real-material E2E, multi-matrix native Program/export identity and the final packaged `.app` WKWebView acceptance remain Sprint 2 work. The UI screenshots are browser/Mock fixture rendering, not `.app` acceptance.
- Approval: pending independent Sprint 2/final review; M3 remains `in_progress`.
- Evidence:
  - `target/m3-sprint1/gates/manifest.tsv` — 10/10 required rows exit 0 on `Darwin-arm64`.
  - `npm run check` — exit 0 — 327 Node tests (contracts 27, motion-engine 28, shot-library 29, desktop 243), 24 valid / 31 invalid fixtures, 5 schemas.
  - `cargo test --workspace --locked` — exit 0 — 228 passed / 0 failed.
  - `cargo test --workspace --locked --features nle-media/external-tools,nle-bridge/external-tools,next-nle-desktop/external-tools -- --test-threads=1` — exit 0 — 269 passed / 0 failed.
  - `cargo clippy` default and external-tools, plus `cargo fmt --check`, `git diff --check`, contract freshness/validation and desktop build all exit 0; per-target results are under `target/m3-sprint1/gates/`.
  - Independent a6api GPT-6.2 Sol review of the uncommitted tree returned P0 0, P1 1, P2 1. The P1 (legacy `motion.audit.run` catalog/service accepted the v1.2 `subjectEvidence` field) was confirmed against source and fixed with a surface-qualified schema cache and explicit v1.0/v1.1 rejection tests; the P2 remains non-blocking. The codex Sol route was unavailable due to provider quota, so the a6api same-model route supplied the independent review.
  - Browser-rendered UI receipts: `target/m3-sprint1/ui/m3-workbench.png` and `target/m3-sprint1/ui/m3-inspector-perception.png` (Mock injected fixture; not `.app` acceptance).
- Follow-ups: Sprint 2 must supply real-material perception/capability evidence, approved-subject native QC in three canvases, real-backend variant/cue regressions, the final unsigned arm64 `.app`, real WKWebView click-through, hosted macOS CI, and the independent final Sol review before M3 can become `done`.

## SYNC-M3-C04 — M3 Sprint 2 real-media backend evidence and Phase 3 blocker

- Date: 2026-12-15
- Agent: C
- Type: implementation / evidence
- Status: Sprint 2 backend evidence complete; M3 remains `in_progress` (not `done`, not封版)
- Worktree / branch: `/Users/linnx/Documents/开发/07-nle` / `feat/m3-sprint1`
- Base: `bc4d1a5ac2bf8839d364b89c8891625e2d5b5ef5`
- Contract version: `1.2.0` (unchanged; strictly additive)
- Summary: add the packaged Apple Vision semantic helper (`VNDetectHumanRectangles`) as the only shipped semantic backend. `nle-media` locates it only via `NLE_VISION_HELPER`, beside the executable, or bundled Resources, fingerprints the helper bytes as the backend identity, requires `--health` to prove the model request, runs three independent helper processes per run, and always reports `unverified` (never fabricated `deterministic`). Capability availability is measured; missing helper or CoreML fails closed with a reason; `auto` keeps the deterministic local saliency fallback. The desktop `AnalysisCuePanel` now exposes an explicit backend selector, disables unavailable choices after a capability read, and continues to write only through `EditorCommand`. Bounding-box normalization now rejects real overflow beyond a 1e-3 rounding epsilon instead of silently clamping it. `scripts/check-utf8.mjs` skips the generated arm64 helper binary by exact name; helper source and `scripts/build-vision-helper.sh` are tracked, the built binary is gitignored and bundled via `tauri.conf.json`/`pretauri`.
- Real-material matrix (Apple M4 arm64, macOS 15.8.3 24H241; local still frame extracted from user-owned footage, fixture `target/m3-sprint2/fixture`):
  - `rgba-edge-saliency-v1`: available, `deterministic`, platform `macos-arm64` (local fallback).
  - `apple-vision`: available when helper is present, `unverified`, `modelId=VNDetectHumanRectangles`, `modelVersion=24H241`, three fresh trials with identical payload hashes (`unverified`, no cache-hit claim), fallback `rgba-edge-saliency-v1`.
  - `coreml`: unavailable (`PERCEPTION_BACKEND_UNAVAILABLE`), explicit reason; no model shipped.
- Approved-anchor native QC (16:9 / 9:16 / 1:1; capture 3.0–4.5s, two frames; approved anchor is the recorded Vision run's subject observation; adaptive `avoidRect` was derived by `@next-nle/motion-engine` from the approved anchor and persisted via `timeline.update_clip` EditorCommand; non-subject target/shape is an authored MG prop):
  - Unapproved anchor: `subject_occlusion=blocked` in all three, overall `blocked` (no box substituted, no false green).
  - Approved anchor: all three `pass`, `safeAreaViolations=0`, `subjectOcclusions=0`, `subjectOverlapScore=0.0`, `layoutJumpScore=0.008193/0.008907/0.012269` (all below 0.12), `temporalStabilityScore=0.991807/0.991093/0.987731`.
  - FFV1 export (`m3-16x9.mkv`, `m3-9x16.mkv`, `m3-1x1.mkv`) each 5 frames; independently decoded RGBA SHA-256 sequences equal the export result `frameHashes` for all three (`frameHashParity=true`).
- Cue/variant real-backend regression (`target/m3-sprint2/cue-report.json`, `variant-report.json`): approved Vision anchor produces a suggestion; acceptance increments revision 3→4, Undo returns cue count 0 at revision 5, Redo restores 1 at revision 6. Ordered matrix `[A,B]` evaluates with layers 1/1 and no conflicts; `[A,C]` returns `conflict` with `reason=value_mismatch`, `path=/canvases/0/safeArea/bottom`, `baseValue=0.05`, `currentValue=0.2`, `op=replace`, base/target revision 1 and no project/hash; atomic rebase `[A,B]` advances revision 1→2 and baseRevisions 2/2; stale rebase expected 1 rejects with `REVISION_CONFLICT` and leaves revision/variants unchanged.
- Shot-library: `validate:shots` exit 0 (13 shots, 159 configurations, 187 handoffs, max layout jump 10.54% short side, determinism PASS); `evidence:shots` exit 0 (78/78 configurations PASS). Raw logs: `target/m3-sprint2/gates/shot-*.log`.
- Gates: `target/m3-sprint2/gates/manifest.tsv` — 10/10 rows `passed` exit 0 on Darwin-arm64: `npm run check` 327 tests (contracts 27, motion-engine 28, shot-library 29, desktop 243); `cargo test --workspace --locked` 229 passed; external-tools 270 passed; both Clippy variants, fmt, contracts, desktop build and diff check exit 0; contracts 24 valid / 31 invalid / 5 schemas; no new lint suppression.
- Independent blind review round 2 (a6api GPT-6.2 Sol, read-only, Sprint 2 uncommitted tree, objective raw sources only): P0 0, P1 1, P2 2. P1 (old tests still asserted `apple-vision.available=false` when helper exists; gates could not pass) was confirmed and fixed in `m3_perception.rs` / `m3_rpc.rs`; P2 (UI backend options did not reflect measured availability) fixed in `AnalysisCuePanel.tsx`; P2 (bbox clamp hid real overflow) fixed in `perception.rs` with tolerance rejection plus boundary tests/helper clamping. The review's note that `.mkv` files were absent from `e2e-all` was resolved by copying the three independent export files there and recording parity. Model fingerprint caveat remains non-blocking: the OS Vision model has no introspectable content hash; helper bytes are recorded as backend identity and `modelFingerprint` stays absent.
- Packaged app: unsigned arm64 `target/release/bundle/macos/next-nle.app`; executable SHA-256 `da782df87f75ce8356a641dae40173a23a18f75de4ca87bdc241f3ac157d40e2`, bundled helper SHA-256 `352269b9c059a918b289145716f35f3a8f70cf7f2d442ae10c9d2bfc441a54fe` (also in `target/m3-sprint2/app-artifact.json`), built after the final P2 fixes. The bundle contains `Contents/Resources/resources/nle-vision-helper` and its `--health` returns `{"ok":true,"model":"VNDetectHumanRectangles"}`.
- **Phase 3 blocker:** the macOS GUI session became locked (`CGSSessionScreenIsLocked`, frontmost `loginwindow`) during acceptance. Real WKWebView click-through input cannot be delivered to the packaged app while locked; only an app launch screenshot/AX tree was obtained. No click-through table, no hosted macOS CI run and no final Sol Phase 4 release review are claimed. Per the phase gate, no merge to `main`, no `v0.4.0-m3-complete` tag and no final M3 `done` status were performed.
- Evidence root: `target/m3-sprint2/` (`e2e-all/report.json`, `e2e-all/*.mkv`, `cue-report.json`, `variant-report.json`, `wk/`, `app-artifact.json`, `gates/`).

### Phase 3 resumed after unlock (2026-12-15 later)

- The macOS session was unlocked and a fresh run attempted the packaged `.app` click-through. During that run two real product defects were found, so the previously locked binary was superseded:
  1. `perception.runs.record` rejected a Vision run after the Tauri/JavaScript bridge round-trip when a float became an integer (`0.0` → `0`); this was fixed in `crates/nle-bridge/src/service.rs` with a JSON numeric-equivalence guard while keeping server-admitted bytes materialized into the command, plus a unit test.
  2. `AdaptiveMotionPanel` reported a saved adaptive prop as stale because `JSON.stringify` compared different native key orders; fixed with stable recursive key ordering.
- The app was rebuilt once after those fixes: unsigned arm64 executable SHA-256 `7ce04892abfa28a285ceae48bebbe7f4b3ddc2f05fd43212a1e8337f2f102b9b`, bundled helper `352269b9c059a918b289145716f35f3a8f70cf7f2d442ae10c9d2bfc441a54fe` (recorded in `target/m3-sprint2/app-artifact.json`). The full local gate receipt was rerun on that code (`target/m3-sprint2/gates/manifest.tsv`): 10/10 rows passed, Node 327, Rust 230 default / 271 external-tools, both Clippy and fmt exit 0.
- The candidate was published through the GitHub API (direct git HTTPS was unavailable on this host) as PR #1 `https://github.com/logex-linux/next-nle/pull/1`; branch `feat/m3-sprint1` remote commit `6ccde8bf87b11b92d91911283ff018d5fce07c34` (tree-identical to local content; API commit hashes differ from local author/committer encoding). First CI run `49553044499` failed because `resources/nle-vision-helper` is a generated binary and was absent on a clean checkout; `.github/workflows/ci.yml` now builds and health-checks the helper before Rust tests/clippy, and a new run `49556266829` was triggered. No merge to `main` and no tag were performed.
- Real `.app` click-through on SHA `7ce048…` completed: capability matrix (`apple-vision available unverified`, `coreml unavailable`, `rgba-edge-saliency-v1 deterministic`), Apple Vision semantic run recorded r3, approved anchor and explicit override (disk JSON proves raw observation bbox x `0.0008480674890482709` unchanged while effective anchor bbox x `0.02`, review overriddenFields `['label','bbox']`), Cue suggestion acceptance r7 / undo r8 / redo r9, variant matrix `[A,B]` evaluation, `[A,C]` conflict path `/canvases/0/safeArea/bottom` reason `value_mismatch`, atomic rebase r1→r2 with `nle://revision` event, and stale rebase rejection `REVISION_CONFLICT` with byte-identical disk file. Adaptive props were saved through `timeline.update_clip` and loaded with the generated provider; screenshot `v2-adaptive-preview.png`.
- **New blocking defect (not fixed;封版 halted):** NativeQc `captureOptions` samples up to three adjacent global frame-grid times inside the selected MG clip, while an Apple Vision `PerceptionRun` observation interval is exactly one frame and `ApprovedSubject::covers` intersects the anchor and observation intervals. Therefore the UI-approved-anchor QC can match at most one sampled frame; on this real project the audit returns `blocked (SUBJECT_EVIDENCE_NOT_APPROVED)` with `only 1/3 evaluated frames had matching approved-anchor subject evidence; missing frames stay blocked`, even after a fresh Vision run at the current picture and an explicit `endMicros` override. The backend explicit-capture three-orientation run passes (see `e2e-all/report.json`), proving the native audit path; the packaged NativeQc capture window/approved-anchor intersection needs a design fix that preserves fail-closed semantics (do not treat missing frames as green). Per the user's stop-loss rule, final Sol review, merge to `main`, `v0.4.0-m3-complete` and M3 `done` are intentionally not executed.
- Click-through raw summary: `target/m3-sprint2/wk/clickthrough-report.json`; screenshots `target/m3-sprint2/wk/v1-*.png`, `v2-*.png`; stale test `target/m3-sprint2/wk/stale-rebase-result.json`.

## SYNC-M3-C05 — M3 completion (NativeQc multi-frame approved-anchor window fix)

- Date: 2026-12-15
- Agent: C
- Type: completion / governance
- Status: **complete — M3 `done`**
- Worktree / branch: `/Users/linnx/Documents/开发/07-nle` / `feat/m3-sprint1`
- Base: `152a3d4be0ea0bc87c4012bf7f5272da30e71c` (previous Phase 3 blocker record)
- Contract version: `1.2.0` (strictly additive; v1.0/v1.1 frozen fixtures and methods untouched)
- Summary: fix the approved-anchor QC blocker without reducing NativeQc to one frame and without weakening `ApprovedSubject::covers`. `perception.runs.analyze` now accepts an optional v1.2 `windowTimesMicros` array of 2–64 strictly increasing contiguous global frame-grid times starting at `analysisMicros`. The Apple Vision window path renders and measures **every** sampled frame (three fresh trials on the first frame for determinism evidence), tracks subjects across all frames, and emits a semantic subject observation only when the same track is measured in every frame: its interval spans the full window and its bbox is the measured union with minimum confidence. Single-frame calls remain byte-compatible. `ApprovedSubject::covers` still intersects the anchor and observation intervals; extending `endMicros` over a single-frame observation remains blocked. NativeQc still captures up to three adjacent global frames; the desktop Analysis panel now offers an explicit “分析片段窗口并记录（3 帧）” action using the same `captureTimesForClip` calculation, records the admitted run through an `EditorCommand`, and never auto-approves an anchor.
- Red→Green evidence:
  - Rust unit `a_window_track_requires_every_frame_and_spans_the_whole_interval` proves 3 frames produce an interval `[0, 6_000_000)` with union bbox and min confidence.
  - Rust unit `a_subject_missing_from_one_sampled_frame_is_never_claimed_for_the_window` proves a missing frame emits no observation (fail-closed).
  - Rust unit `a_single_frame_observation_cannot_be_stretched_over_later_frames_even_with_a_long_anchor` proves `covers(0)` true but `covers(2_000_000)` and `covers(4_000_000)` false even when anchor `endMicros` is 6s.
  - Real .app click-through negative: approved anchor from a pre-adaptive window/observation still returns `blocked (SUBJECT_EVIDENCE_NOT_APPROVED)` after picture change; positive: a fresh window Vision run at r11, proposed/approved anchor at r13, NativeQc returns `pass` with `subjectOcclusions=0`, `subjectOverlapScore=0.0`, `layoutJumpScore=0.029596`, `frame=是 export=是 audit=是`, and `decodedHash == referenceHash == nativeFrameHash`.
- Final packaged app: unsigned arm64 `.app`; executable SHA-256 `9cee7b9faba0aeceead7623cdab7dba41bc76d0c0a77023e4677b33c37fdd035`; bundled `nle-vision-helper` SHA-256 `352269b9c059a918b289145716f35f3a8f70cf7f2d442ae10c9d2bfc441a54fe` (`target/m3-sprint2/app-artifact.json`). All final click-through screenshots and receipts came from this binary (`target/m3-sprint2/wk/final2-clickthrough-report.json`, `final2-binary-binding.json`, `final2-*.png`, `final2-*.tsv`).
- Final click-through: capabilities (`apple-vision available unverified`, `coreml unavailable`, `rgba-edge-saliency-v1 deterministic`); window Vision run r3 (3 frames) and refreshed r11; approved anchor + explicit override (disk raw observation bbox x `0.0008480674890482709` unchanged, effective anchor x `0.02`, review `overriddenFields=['label','bbox']`); Cue accept r7 / undo r8 / redo r9 with `nle://revision`; variant matrix `[A,B]` evaluated, `[A,C]` conflict path `/canvases/0/safeArea/bottom` reason `value_mismatch`, canonical rebase r1→r2, stale rebase expected 1 rejected `REVISION_CONFLICT` with byte-identical disk; adaptive save r10 and binding without `MG_CACHE_STALE/MISSING`; Director QC negative `blocked` and positive `pass` with approved anchor, 3/3 window coverage, and same-pin parity.
- Local gates: fresh receipt `target/m3-sprint2/gates/manifest.tsv` (head `2a039e8`, 10/10 passed) (`npm run check` 327 Node tests; Rust default 234 / external-tools 275; Clippy/fmt/contracts/desktop build exit 0); `validate:shots` and `evidence:shots` exit 0; three-orientation backend E2E `target/m3-sprint2/e2e-all/report.json` remains passing (16:9 / 9:16 / 1:1 positive pass, negative blocked, FFV1 parity true).
- Hosted CI: PR #1 `https://github.com/logex-linux/next-nle/pull/1`; final candidate branch run `https://github.com/logex-linux/next-nle/actions/runs/49574528766` succeeded on remote `89c09296f5531041be123770949318f060baec14` (tree-identical to local `2a039e8`); prior run `49556266829` also succeeded after the CI helper build fix.
- Final Sol blind reviews (two independent read-only passes):
  - Pass 1: P0 0 / P1 2 / P2 0. P1-1 (window input fingerprint bound only first frame) fixed in `8be95dc` with full `windowTimesMicros` + all frame hashes, engine-based verification and new unit tests; P1-2 (premature `done`/CI status/docs) resolved by waiting for green local gates (`2a039e8`) and hosted CI `49574528766` success and updating this record.
  - Pass 2 (re-review): P0 0 / P1 3 / P2 0; all three were governance/evidence record gaps: missing current HEAD gate manifest, premature Phase 4 record, stale app SHA/binary binding. Resolved: `target/m3-sprint2/gates/manifest.tsv` now records the complete 10/10 run at head `2a039e8` (Node 327, Rust 234/275); CI `49574528766` is success; final app evidence is bound to SHA `9cee7b9f…` via `final2-binary-binding.json` and `final2-clickthrough-report.json`; no unresolved P0/P1 remains. Phase 5 merge/tag follows this governance commit.


## SYNC-M4-C01 — M4 Hybrid Fusion architecture and contract freeze (DRAFT for design review)

- Date: 2026-12-16
- Agent: C
- Status: design freeze in review; M4 `in_progress`
- Base: `61c832cf8eb9def26abe4adac54324511befa13b` (`v0.4.0-m3-complete`, main CI run 49581048151 success)
- Contract: v1.2 strictly additive; no version bump in Sprint 1. Add optional `depthLayer: "above_subject" | "behind_subject"` (default absent = `above_subject`) to `MgClip`. No change to M3 perception truth fields; tracking outputs are derived read-only props; all binding/depth/mask changes require EditorCommands.
- Depth-layered compositing: single `RenderEngine::render_layers` implementation for preview, capture, audit and export. When any active MG clip declares `behind_subject`, base footage layers are composited separately, behind MG layers are composited onto the base, a person matte is resolved from the packaged Apple Vision helper (`balanced` default, `accurate` optional) into `.analysis/masks/<frameHash>-<quality>.gray8` with SHA-256 verification, the masked footage foreground is composited over the behind layer, then `above_subject` MG layers follow. No second renderer. Missing helper/mask/tamper returns explicit `SEGMENTATION_UNAVAILABLE`/`MASK_CORRUPT`; no silent fallback to above.
- Segmentation helper: `nle-vision-helper --segment balanced|accurate` reads the same bounded stdin RGBA protocol and writes one JSON header line plus exactly width×height gray8 mask bytes (no base64 dependency). `--health` advertises `segmentation:true` and `segmentationModel`. Probe on real footage frame (target/m4-sprint1/segmentation-probe.json): balanced 512×384 warm 14–18 ms / maxRSS 56 MB, accurate 2016×1512 warm 36–39 ms / maxRSS 81 MB; three fresh processes produced identical SHA-256 for both qualities; status remains `unverified`. Matte cache lives under `.analysis/masks/<content-sha256>-<quality>.gray8`, project-relative and confined, atomic publish, re-hashed on every read; tamper returns `MASK_CORRUPT`, missing helper returns `SEGMENTATION_UNAVAILABLE`, empty matte returns `SEGMENTATION_EMPTY`. Pure-Rust bilinear scaling/alpha masking supplies edge antialiasing.
- Matte input and depth order (design-review P1 resolution): the matte is derived from the exact composited non-MG base frame (all active footage/background layers in snapshot order) at that render time, requires at least one active footage clip (`SEGMENTATION_UNAVAILABLE` otherwise), and is bound to that frame hash + quality + helper identity. `RenderSnapshot` picture/determinant include `depthCompositing` only when an active project clip has `depthLayer=behind_subject`, leaving every legacy/above-only project determinant byte-identical. Preview, capture, QC and export continue through one `render_layers` path.
- QC semantics (design-review P1 resolution): `mg_subject_overlap` skips only the overlap contribution of `behind_subject` clips; `above_subject`/absent remain subject-occluding. Subject evidence is still required for every evaluated frame even when only behind layers exist, so unapproved/missing/mismatched evidence stays `blocked (SUBJECT_EVIDENCE_NOT_APPROVED)`; mixed projects check above layers normally. Safe-area still checks all foreground MG alpha. No-footage/empty-matte failures are explicit errors, never a pass.
- Tracking: `packages/motion-engine/src/perception/tracking.ts` provides deterministic linear interpolation over canonical microsecond samples with explicit `breakBefore` discontinuity, duplicate/invalid rejection and low-confidence flag (tests in `packages/motion-engine/tests/tracking.test.ts`, 31 motion tests pass). Raw observations are never rewritten.
- Hybrid director pipeline and shot-library template migration are **not** completed in this Sprint 1 vertical slice; the shipped slice is the backend depth/segmentation/QC/tracking core plus Inspector `景深层级` toggle. This scope narrowing is recorded for Sprint 2 follow-up and does not claim the one-key director entry or template tracking props exist yet.
- Red lines for Sprint 2 (not Sprint 1 exit): complete one-key hybrid director workflow and template props, p95/memory benchmarks, large-project latency, final icon, security/privacy/rollback review, real 16:9 + 9:16 hybrid flagship export and packaged `.app` acceptance.


### M4 design-review disposition (SYNC-M4-C01)

- Independent a6api GPT-6.2 Sol design review: P0 0 / P1 2 / P2 2.
- P1 QC fail-closed: resolved in implementation: `mg_subject_overlap` skips only overlap contribution of `behind_subject`; subject evidence is still required per evaluated frame even for pure-behind windows; mixed projects check `above_subject`; unapproved/missing/mismatched evidence remains `blocked (SUBJECT_EVIDENCE_NOT_APPROVED)`. Safe-area still checks all foreground MG alpha.
- P1 matte boundary: resolved: matte derives from the exact composited non-MG base frame at render time, requires active footage (`SEGMENTATION_UNAVAILABLE`), empty matte returns `SEGMENTATION_EMPTY`; mask cache path binds frame hash + quality + helper fingerprint + mask SHA-256 and verifies file integrity on read (`MASK_CORRUPT`).
- P2 determinant: `depthCompositing` (segmentation algorithm/quality/helper fingerprint) enters `picture_determinant`/`determinant` only when a project clip has `depthLayer=behind_subject`; legacy/above-only projects keep byte-identical determinants.
- P2 scope: Sprint 1 narrowed to an honest vertical slice (depth/segmentation/QC/tracking core + Inspector depth toggle). One-key director pipeline command/entry, shot-template tracking/depth props and skill update are explicitly deferred to Sprint 2 and recorded in `docs/BOARD.md`.

### M4 Sprint 1 code-review disposition

- Independent a6api GPT-6.2 Sol code review of `521dfdb`: P0 0 / P1 2 / P2 1.
- P1 unbounded helper stdout/stderr: fixed in `8dbadf4` with hard 64 MiB+4 KiB stdout and 64 KiB stderr budgets; overflow kills the helper and returns `SEGMENTATION_FAILED`.
- P1 cache identity: fixed in `8dbadf4`: cache locator includes base frame SHA-256, quality, helper fingerprint and mask SHA-256; `PersonMask` carries the full binding; file hash is verified on every hit.
- P2 tracking precision: fixed in `8dbadf4` with i64 upper-bound validation and BigInt ratio scaling; added >2^53 timestamp test (motion-engine 32 tests pass).
- Real segmentation probe: `target/m4-sprint1/segmentation-probe.json` (balanced 512×384 warm 14–18 ms / 56 MB RSS; accurate 2016×1512 warm 36–39 ms / 81 MB RSS; 3 fresh runs identical; `unverified`).
- Real hybrid composite evidence: `target/m4-sprint1/e2e-report.json`, `preview-behind-0.png`, `e2e/m4-hybrid-0.mkv` (behind_subject: unapproved anchor `blocked`, approved anchor `pass`; preview hash equals FFV1 decoded frame 0; all 3 decoded hashes equal reference sequence).


## SYNC-M4-C02 — M4 Sprint 1 vertical-slice checkpoint

- Date: 2026-12-16
- Agent: C
- Status: M4 remains `in_progress`; Sprint 1 vertical slice checkpoint only (not M4 completion)
- Branch: `feat/m4-hybrid-fusion`; base `61c832cf8eb9def26abe4adac54324511befa13b`
- Code commits: `521dfdb` (depth compositing/Vision matte/tracking core), `8dbadf4` (code-review P1/P2 fixes)
- Local gates: `target/m4-sprint1/gates/manifest.tsv` on code commit `8dbadf4` — **10/10 passed**: diff check, contracts check/validate (24 valid / 31 invalid / 5 schemas), npm check (Node tests: contracts 27, motion-engine 32, shot-library 29, desktop 243), desktop build, cargo fmt, default and external-tools Clippy `-D warnings`, cargo test default **236 passed**, external-tools **277 passed**; shot validate/evidence exit 0 (13 shots, 78/78 configurations; logs `target/m4-sprint1/gates/shot-*.log`).
- Delivered vertical slice: additive `MgClip.depthLayer` (`above_subject` default / `behind_subject`); `nle-vision-helper --segment balanced|accurate` bounded stdout 64 MiB+4 KiB / stderr 64 KiB; `matte.rs` cache bound to frame hash + quality + helper fingerprint + mask SHA-256 under `.analysis/masks/`, tamper `MASK_CORRUPT`, missing helper `SEGMENTATION_UNAVAILABLE`, empty matte `SEGMENTATION_EMPTY`; shared `render_layers` depth path (footage → behind_subject → masked subject → above_subject); QC overlap excludes behind only while subject evidence remains required for every frame; `depthCompositing` enters determinants only when `behind_subject` exists; `tracking.ts` BigInt-ratio deterministic interpolation with i64 bounds and breakpoints; Inspector `景深层级` selector through `EditorCommand`.
- Real evidence: `target/m4-sprint1/segmentation-probe.json` (balanced/accurate three fresh runs identical, unverified; warm ms/RSS recorded); `target/m4-sprint1/e2e-report.json` with `preview-behind-0.png` and `e2e/m4-hybrid-0.mkv` — unapproved anchor blocked, approved window anchor pass, preview SHA-256 equals FFV1 decoded frame 0, 3/3 decoded frame hashes equal reference.
- Explicitly deferred to Sprint 2 (not claimed): one-key hybrid director pipeline/entry, shot-library templates consuming depth/tracking props, `skills/vibe-motion-director` update, p50/p95/p99 + peak memory baselines, large-project UI latency, final icon, security/privacy/rollback review, real 16:9 + 9:16 flagship export and packaged `.app` acceptance.

## SYNC-M4-C03 — M4 Sprint 2A OpenFilm motion-layer fusion and contract freeze

- Date: 2026-12-16
- Agent: C
- Type: architecture / contract freeze / compliance
- Status: design FROZEN after independent sol design/compliance blind review (BLOCKED P0 4 / P1 11 / P2 2, all valid P0/P1 absorbed); implementation in progress; M4 remains `in_progress`.
- Branch: `feat/m4-hybrid-fusion`; base `2b3160b`. (`SYNC-M4-C02` was already assigned to the Sprint 1 checkpoint, so Sprint 2A uses `C03`.)
- Reference: read-only OpenFilm `/Users/linnx/Documents/开发/ref-openfilm` (MIT; `LICENSE` Copyright (c) 2026 OpenFilm contributors). No upstream files are vendored; no OpenFilm brand/logo/domain/namespace is used.

### Contract decision (`1.2.0` → `1.3.0`, strictly additive)

- Frozen surfaces `1.0.0/1.1.0/1.2.0` catalogs and all old fixtures keep their semantics; `rpc-request-unsupported-version-v12.invalid.json` used the placeholder future value `1.3.0`, which is now the supported additive version, so its payload was advanced to `1.4.0` without changing the negative intent.
- `MgClip` (project schema, command Clip, rpc-mcp `ProjectMgClip` — also restoring Sprint 1 `depthLayer`) gains optional `webScene:{path}` (project-relative POSIX `.html`, reserved `shotId:"web-scene"`) and `overrides` (≤64 structured `{target:"template"|"scene",key,property,value}` entries). `nle-core::timeline::validate_project` enforces path, uniqueness, scalar/range, structural-prop (`depthLayer`/`tracking`/`adaptive` may not be overridden) and tracking invariants (`clipStartMicros == clip.startMicros`, strictly increasing in-duration samples; move/trim/split without recompile → `TRACKING_RECOMPILE_REQUIRED`).
- `PerceptionRun.evidenceDomain?: "picture"|"plate"` (default absent = legacy picture); `perception.runs.analyze` adds optional v1.3 `evidenceDomain`. Plate domain binds the approved-anchor run fingerprint to the live-action non-MG plate identity + plate frame hashes, so final hybrid QC stays valid after behind/above MG insertion while any plate/canvas/variant change fails closed.
- New v1.3-only RPC `motion.webscene.render` (Full tier) with typed `WebSceneRenderParams` / `WebSceneRenderResult` / `WebSceneAdmission`; `motion.composite.compile` recipe adds `hybrid_aroll_package`; `media.cache.ingest` adds v1.3 `admissionId` + `webScene`/`overrides` key fields; capture adds optional `waveform` (omitted when false). New native `motion.webscene.render` and ingest require a service-issued one-time admission token bound to project/revision/clip/canvas/variant/scene hash/context hash/key/locator/sourceHash/frame hashes.
- Old surfaces reject v1.3-only request fields/methods/recipes/documents with `UNSUPPORTED` rather than silently ignoring them; Rust (`next-nle-contracts`, `nle-core` `CONTRACT_VERSION`) and TS (`CONTRACT_VERSION`, `CONTRACT_VERSIONS`) version enums updated; `rpc-catalog-v13.valid.json` and v1.3 positive/negative fixtures added (`29 valid / 35 invalid / 5 schemas`).
- Does not touch `docs/BOARD.md`; no lint suppression; `sky` remains forbidden; no dependency added (helper uses Node built-ins + system Chromium CDP).

### Sol design/compliance review disposition (P0 4 / P1 11 / P2 2)

- P0-01 sandbox boundary → single self-contained HTML read once by Rust with confined read, served from an isolated helper that never touches project files; exact-document localhost server + CSP + CDP Fetch allowlist + host-resolver/proxy blackhole + clean env; absent helper fails closed (`WEB_SCENE_UNAVAILABLE`).
- P0-02 published-frame admission → natural-order frame hashes + two guaranteed-distinct shuffle orders compared byte-exact three ways (`natural == A == B`), forbidden-API harness, CSS animation pinning, full-frame resource/overflow checks; scope explicitly stated (sampled triple equality is not a mathematical full-sequence proof).
- P0-03 ingest bypass → server-side admission token consumed by `media.cache.ingest` on every surface for Web Scene clips, re-verifying locator/source/frame hashes and revision.
- P0-04 stale approved-anchor QC after orchestration → `plate` evidence domain above, per-canvas approved anchors, no auto-approval.
- P1-01 surface/version gates & triple clip definitions; P1-02 explicit Tauri v1.3 lane (`dispatch_v13`, `motion_webscene_render`, `media_cache_ingest_v13`); P1-03/05 explicit hybrid plan, footage range/anchor/plate fails-closed, 16:9+9:16 canvases required; P1-04 two-phase commit vs per-canvas ready state/pins; P1-06 scene identity + snapshot stale-check (`MG_CACHE_STALE`); P1-07 1 GiB/600-frame/3840×2160 caps, DOM/SVG-only content, font/image/text checks; P1-08 depthLayer single authority, override validation, stable `packageId` clip IDs preserving overrides; P1-09 tracking single-run samples, clip-local integer micros + clipStart binding; P1-10 waveform opt-in omitted from hash when false, time-axis ticks; P1-11 THIRD_PARTY_NOTICES bundled as app resource, manifest field whitelist + scan test.
- P2-01 `web-scene` bypasses template registry and consumes native evidence in QC; P2-02 explicit gate/golden matrix (template determinant/MgKey/RGBA unchanged, waveform omitted/false identical, 4 negative Web Scene classes).

### MIT compliance

- Root `THIRD_PARTY_NOTICES.md` contains the complete OpenFilm MIT copyright + permission text and the adapted-file list; adapted source/skill files carry an OpenFilm (MIT) attribution header; plugin manifests use next-nle-only names/descriptions/URLs/skills paths with no logo asset.

### Sprint 2A code-review disposition (independent a6api GPT-6.2 Sol, read-only)

- Sol code review of the uncommitted Sprint 2A tree: **BLOCKED, P0 4 / P1 11 / P2 3**.
- Verified and fixed before delivery:
  - **P0-01** helper script no longer written/executed inside the project tree; the embedded renderer is written once with `create_new` to a private temp file (removed after use), while `NLE_WEB_SCENE_RENDERER` remains the explicit test override.
  - **P0-02** page-harness state moved into closure scope; `__nleBootstrap`/`__nleFrame`/forbidden snapshot are non-writable/non-configurable; driver requires strict `ok === true`; forbidden API list returned from closure; admission order arrays validated by Rust to cover exactly the sampled set and differ for multi-frame scenes; Chrome is spawned in the helper's process group so Rust group-kill owns both; event arrays capped at 64. Residual: Chromium renderer sandbox + host-resolver/proxy/CSP/Fetch allowlist remain the browser-level boundary (no OS sandbox-exec layer).
  - **P0-03** `media.cache.ingest` atomically claims the one-time admission token (remove before validation), copies the provider through the confined reader, verifies source hash + every frame hash on that immutable copy before bake/bind, and ties tokens to a monotonic per-service sequence; failures leave no binding.
  - **P0-04** new `expected_web_scene_identity` recomputes scene bytes/hash, overrides hash and context hash (now covering `clipStartMicros` and the per-frame subject sequence hash); `RenderEngine::snapshot` re-validates every Web Scene binding and returns `MG_CACHE_STALE` on scene edit, approval revocation, clip move or depth change.
  - **P1-02** desktop activation opens projects through the explicit `1.3.0` lane (`rpc_versioned`); legacy RPC entry unchanged.
  - **P1-04** v1.3 perception window step accepts exact rational floor/ceil frame-grid steps (30fps alternating 33333/33334 steps as emitted by the workbench) while still rejecting non-contiguous windows.
  - **P1-06** the workbench submits the compiled `EditorCommand` verbatim (`dispatchCommandV13`, preserving `commandId` and `expectedRevision`); conflict handling reports the original revision.
  - **P1-08 (tracking)** composite tracking samples now exclude anchors outside the clip window and never clamp pre-window samples to 0.
  - **P1-09** core validates override value types per property (scene text/color string, visible boolean, layout numbers), tracking `fallback` and `breakBefore` types, canonical `clipStartMicros`, and only applies the structured tracking contract to v1.3 documents/clips.
  - **P1-10** Chrome is no longer detached from the helper process group; Rust's hard kill tears down both helper and browser; event arrays bounded.
  - **P1-11** OpenFilm attribution headers added to the derived renderer script, Web Scene Rust/TS/adapter/director files; `THIRD_PARTY_NOTICES.md` added to Tauri bundle resources and copied beside the Claude/Codex plugin manifests.
  - **P2-01/02** single-frame admission orders no longer duplicate samples (Rust enforces exact sample coverage and distinct multi-frame orders; repeated occurrences are compared); cached capture receipts with `waveform:true` now require the waveform block and reject a missing block as corrupt.
- Remaining non-blocking residuals recorded for Sprint 2B: P1-01 legacy-surface gating is field/pointer-based rather than fully version-scoped schema copies; P1-03 Web Scene approved anchors re-verify run fingerprints, but hybrid compile does not re-verify every anchor run before compile and plate analysis still depends on the variant snapshot path; P1-05 auto-bake of template MG clips/Program binding notification and per-revision state reconciliation remain minimal (readiness is honestly labeled "Web Scene 已就绪（模板 MG 待烘焙）", Undo/Redo resets status); P1-07 template overrides are persisted/validated but production preview/native bake still use `clip.props` (not effective merged props); P1-08 per-canvas vertical anchor layout is not yet wired per canvas; P1-10 outer concurrency/cache budget not added; P2-03 TS bridge receipt type/export tightening. These are not claimed as completed.
- Real sample receipts (before final gates): `target/m4-sprint2a/{preview-behind-webscene.png,contact-sheet-waveform.png,sample-hybrid-webscene.mkv,parity-receipt.json,webscene-render-result.json,capture-waveform-result.json,negative/*.json}` — real-person 16:9 clip (frames 30–35, 2 plate-domain Vision window runs, explicit approval), Web Scene sandbox pass + admission token + ingest, preview == decoded FFV1 frame 0 hash `sha256:e4ef972b83e350d611ab1cefce4ab875f79dce0599da5f33075bb30ce9a5022f`, 6/6 decoded hashes == export hashes, 4 negative scenes rejected (`WEB_SCENE_NONDETERMINISTIC`, `WEB_SCENE_NETWORK_BLOCKED`, `WEB_SCENE_CONSOLE_ERROR`, `WEB_SCENE_TEXT_OVERFLOW`).

### Sprint 2A final gate evidence (all commands offline, `CARGO_HOME=/tmp/next-nle-cargo-home`, `CARGO_NET_OFFLINE=true`)

Receipt: `target/m4-sprint2a/gates/manifest.tsv` — **12/12 rows exit 0** on macOS arm64, `Darwin`:
01 `git diff --check`, 02 `npm run contracts:check`, 03 `npm run contracts:validate`, 04 `npm run check`, 05 `npm run build --workspace @next-nle/desktop`, 06 `npm run validate:shots`, 07 `npm run evidence:shots`, 08 `cargo fmt --all -- --check`, 09 default Clippy `-D warnings`, 10 external-tools Clippy `-D warnings`, 11 `cargo test --workspace --locked`, 12 external-tools `cargo test --workspace --locked -- --test-threads=1`.
- Contracts: 29 valid / 35 invalid fixtures / 5 schemas; catalogs v1.0/v1.1/v1.2/v1.3 valid.
- Node (`npm run check`): 409 tests, 0 fail — contracts 27, motion-engine 55, shot-library 34, desktop 293.
- Rust default: 264 passed / 0 failed / 1 ignored (the explicitly ignored real-media Sprint 2A sample); external-tools: 308 passed / 0 failed / 1 ignored.
- Shot library: validate 13 shots / 159 configurations / 187 handoff pairs PASS (max layout jump 10.54%); evidence 78/78 PASS.
- Real sample (`m4_sprint2a_e2e`, run explicitly with `--ignored`): preview `sha256:e4ef972b83e350d611ab1cefce4ab875f79dce0599da5f33075bb30ce9a5022f` equals decoded FFV1 frame 0; 6/6 decoded hashes equal export hashes; waveform contact sheet `motionWindows[0].waveform.hasAudio=true`; 4 negative classes rejected with `WEB_SCENE_NONDETERMINISTIC` / `WEB_SCENE_NETWORK_BLOCKED` / `WEB_SCENE_CONSOLE_ERROR` / `WEB_SCENE_TEXT_OVERFLOW` (raw responses in `target/m4-sprint2a/negative/`).
- Version freeze note: `rpc-request-unsupported-version-v12.invalid.json` used placeholder future `1.3.0`, now supported; advanced to `1.4.0` preserving negative intent. Rust strictness tests likewise use `1.4.0` for the unsupported example.
- `docs/BOARD.md` and lockfiles unchanged; M4 remains `in_progress`; Sprint 2B items remain open (performance p50/p95/p99 + peak memory baselines, large-project UI latency, final app icon, security/privacy/rollback review, flagship 16:9 + 9:16 film, final packaged `.app` real-hardware acceptance).

## SYNC-M4-C04 — M4 seal: Sprint 2B release candidate `df3e1dc` verified with accepted residuals

- Date: 2026-12-16
- Agent: C
- Type: release
- Status: verified with accepted residuals
- Worktree / branch: `/Users/linnx/Documents/开发/07-nle` / `feat/m4-hybrid-fusion`
- Base: `61c832c`
- Candidate: `df3e1dc4f78c33a2ee61583a5544badb459d4913`
- Paths changed: `docs/SYNC.md` (this append), `docs/BOARD.md` (M4 exit record pointing at `SYNC-M4-C04`), `docs/RELEASE-SECURITY-ROLLBACK.md` (§A.4 C-3/C-4 status closure only — §1–§10 untouched), `tests/benchmarks/results/m4-macos-aarch64.json` (receipt regenerated by the `df3e1dc` release rerun, `generatedAt 2026-12-16T15:04:53Z`). No contract, source, lockfile or workflow file is modified by this seal entry; `docs/RELEASE-SECURITY-ROLLBACK.md` §1–§10 are left exactly as reviewed.
- Contract version: 1.3.0 (unchanged)
- Compatibility: non-contract
- Migration: none
- Summary: M4 (Sprint 2A hybrid fusion + Sprint 2B release baselines/flagship/security closure) is sealed on the unique release candidate `df3e1dc4f78c33a2ee61583a5544badb459d4913`. 13/13 local offline gates pass on that head, hosted macOS CI is green, the release performance / UI / flagship reruns are bound to that commit, the packaged `.dmg` / `.app` was accepted on real hardware, and the `docs/RELEASE-SECURITY-ROLLBACK.md` §A.4 conditions C-1..C-3 are closed with C-4 residuals formally accepted. Nothing beyond the evidence below is claimed.
- Risks / non-goals: ad-hoc signing only (`UNAVAILABLE_NO_DEV_CERT`, no notarization); C-4 residuals accepted (browser-level rather than OS-level sandbox isolation, unpinned Chromium version ⇒ machine-scoped determinism, no fuzz/pen test, per-process quota/concurrency, env-var helper overrides); C-5 follow-ups listed below are not implemented; performance budgets are single-host (`Apple M4`, arm64) measurements; UI/perf receipts are headless-Chromium/dev-build scoped unless stated as the packaged `.app` acceptance; no M1/M2/M3 claim is restated here.
- Approval: Agent C, 2026-12-16 — release seal; also records Agent C's approval of the `target/m4-sprint2b/perf/SUMMARY.md` §8.3 budgets and the §10/§A.4 condition disposition.
- Evidence:
  - `tail -n 25 docs/SYNC.md` (before this entry) — exit 0 — no `SYNC-M4-C04` entry present; append-only edit.
  - `target/m4-sprint2b/gates/manifest.tsv` — 13/13 rows exit 0, head line `# headSha: df3e1dc4f78c33a2ee61583a5544badb459d4913`.
  - `target/m4-sprint2b/perf/SUMMARY.md` + `df3e1dc-release-rerun.log` — release-profile rerun, `1 passed`, wall time `35.76s`, `parentPeakRssBytes=778502144`.
  - `target/m4-sprint2b/ui/SUMMARY.md` §5 — `tests 346 / pass 346 / fail 0`, `duration_ms 2084.48575`, exit 0.
  - `target/m4-sprint2b/flagship/df3e1dc-rerun.log` + `c05-169-production.json` / `c05-916-production.json` — `finished in 316.37s`, both canvases `parity=true` / `qc="pass"`, production C05 `16/16 PASS` + `1/1` control confirmed, `overallPass: true`.
  - `target/m4-sprint2b/app-accept/REPORT.md` + `wkwebview-receipt.json` — packaged `.app` real-hardware acceptance verdict **PASS** (8/8 items).
  - `docs/RELEASE-SECURITY-ROLLBACK.md` §10 + Addendum A.1–A.5 — C-1/C-2 FIXED, C-3 perf receipts delivered and `.app` acceptance delivered by this seal; C-4 accepted; C-5 listed.
  - CI: https://github.com/logex-linux/next-nle/actions/runs/49785210529 (success) — `target/m4-sprint2b/gates/11b2-ci-status.json`: `{"conclusion":"success","headSha":"df3e1dc4f78c33a2ee61583a5544badb459d4913","status":"completed"}`.
- Follow-ups: owner C — create the final annotated release tag (not created by this entry; no git history or refs were changed here). Owner A/B — the C-5 non-blocking items (`SEC-L-03` per-key staging lock, `SEC-L-05` env/process-group parity for the Vision helper spawn, `SEC-L-07` build-order note for `nle-vision-helper`, `sandbox-exec` evaluation for the renderer helpers). Owner C — Developer ID signing/notarization remains `UNAVAILABLE_NO_DEV_CERT` until credentials exist.

### 13/13 local offline gates (`target/m4-sprint2b/gates/manifest.tsv`, head bound to `df3e1dc`)

Rows (all exit 0, macOS arm64 `Darwin`, `CARGO_HOME=/tmp/next-nle-cargo-home`, `CARGO_NET_OFFLINE=true`):
01 `git diff --check` clean; 02 `npm run contracts:check` 5/5 generated files up-to-date; 03 `npm run contracts:validate` 29 valid PASS / 35 invalid REJECT / 5 schemas compiled; 04 `npm run check` **346/346 pass**; 05 `npm run build --workspace @next-nle/desktop` tsc ok + vite build ok; 06 `validate:shots` 13 shots / 159 configs / 187 handoff pairs / 49 files, 0 errors 0 warnings; 07 `evidence:shots` **78/78 configurations PASS** + 3 continuity chains PASS; 08 `cargo fmt --all -- --check` clean; 09 default Clippy `-D warnings` **0 warnings, 0 errors**; 10 external-tools Clippy `-D warnings` **0 warnings, 0 errors**; 11 `cargo test --workspace --locked` **300 passed, 0 failed, 3 ignored** (55 suites); 12 external-tools `cargo test --workspace --locked --features nle-media/external-tools,nle-bridge/external-tools,next-nle-desktop/external-tools -- --test-threads=1` **344 passed, 0 failed, 3 ignored** (55 suites); 13 `cargo build --release --workspace --locked` release build ok (1m 18s).

The 3 ignored tests per profile are the explicitly `--ignored` real-media lanes; they are not counted as passes.

- Contracts remain at `1.3.0` (`29 valid / 35 invalid / 5 schemas`), i.e. Sprint 2A's additive contract is unchanged by Sprint 2B.

### Release reruns on `df3e1dc`

- **perf (release profile)**: `target/m4-sprint2b/perf/df3e1dc-release-rerun.log` — `Finished release profile [optimized]`, `test result: ok. 1 passed; 0 failed`, **wall time `35.76s`**, binary `target/release/deps/m4_perf_bench-66fa729fe0ed47e6`, `parentPeakRssBytes=Some(778502144)` (742.4375 MiB, parent process only; aggregate child RSS is `NOT MEASURED`), capability matrix deep-equal to the receipt. Receipt binding: `git.head = df3e1dc4f78c33a2ee61583a5544badb459d4913`, `generatedAt 2026-12-16T15:04:53Z`.
- **Agent C approves the §8.3 budgets** in `target/m4-sprint2b/perf/SUMMARY.md` as the M4 reference budgets for this single host (`Apple M4`, 10 cores, macOS 15.8.3): `renderMgCacheHit` p95 ≤ 11 ms, `renderWebScene/renderCacheHit` p95 ≤ 11 ms, `playback/warmDecode` p95 ≤ 2 ms, `playback/coldSeek` p95 ≤ 175 ms, `renderHybridBehindSubject/warm` p95 ≤ 225 ms, `commandBatch100` p95 ≤ 6 ms, `exportH264Delivery` p50 ≤ 1750 ms, parent-process peak RSS ≤ 896 MiB (harness-scoped), Vision helper segmentation ≤ 100 ms. The measured `df3e1dc` release receipt shows no over-budget regression against any of them. Provenance note: §8.3 renders the header “APPROVED (Agent C M4 exit, SYNC-M4-C04)” — the generated summary (`target/m4-sprint2b/perf/SUMMARY.md` §8.3, line 178) was synced to this approval record, so the generated header matches this entry with no drift between them. These budgets are host-scoped baselines, not cross-machine SLAs; small-`n` metrics (`exportFfv1` n=3, `exportH264Delivery` n=3, `proxy/coldPrepare` n=10, `renderHybridBehindSubject/cold` n=1) keep the p95/p99 caveats recorded in §8.2.
- **ui rerun**: `target/m4-sprint2b/ui/SUMMARY.md` §5 — `tests 346`, `suites 102`, **`pass 346 / fail 0`**, `duration_ms 2084.48575`, **exit 0** (bound to `df3e1dc`). Known recorded residuals stay as written: two non-text `lineStrong/surface1` 1.52:1 hairlines, no VoiceOver pass, no screen-reader clip tree, dev-build headless Chromium measurements with a mock bridge; **no numeric UI performance budget is approved**.
- **flagship rerun**: `target/m4-sprint2b/flagship/df3e1dc-rerun.log` — `test result: ok. 1 passed`, **`finished in 316.37s`**, `[flagship] 169 done: parity=true qc="pass" subjectEvidence=true` and `[flagship] 916 done: parity=true qc="pass" subjectEvidence=true`. Both canvases report `frameHashParity=true`, `previewEqualsDecoded0=true`, 30 frames, QC audit `status="pass"` with all six checks passing and `subjectEvidenceApprovedAnchorPass=true`, `h264/yuv420p=true`, audio stream present.
  - Production C05 comparator: `c05-169-production.json` and `c05-916-production.json` both `overallPass: true` — **production `16/16` PASS**, **control `1/1` confirmed**, `0` errors, `0` historical checks (historical sampled runs are diagnostics only).
  - Artifacts under `target/m4-sprint2b/flagship/`: `flagship-169.{mkv,mp4}`, `flagship-916.{mkv,mp4}`, `preview-169.png`/`preview-916.png`, `contact-169.png`/`contact-916.png`, `bake-receipt.json`, `capture-169.json`/`capture-916.json`.
  - Honest limits recorded by that lane: one 1080×1080 real-person plate stretched into both canvases (identical footage/audio bytes), preview == decoded FFV1 frame 0, H.264 delivery is lossy, no invented tracking boxes outside the approved anchor window.

### Unique RC artifact (`df3e1dc`), packaging and signing

Single, uniquely bound RC artifact — all earlier historical hashes were cleared:

| Artifact | Path | SHA-256 |
|---|---|---|
| `dmg` | `target/release/bundle/dmg/next-nle_0.1.0_aarch64.dmg` | `03e2a6719394a8bdace41d7d3d5b9e6ad7aaf12560433e867bf00f644ec6f46f` |
| `appExecutable` | `Contents/MacOS/next-nle-desktop` | `6014aa095711163ee95648ec6ddc0aaa548c7a3701e646caea745a5c284f9a91` |
| `visionHelper` | `Contents/Resources/resources/nle-vision-helper` | `5cffb6878e068e0f6e9605eda43680d2f141bbfcc070cc2d23c1c4d2f71c85d6` |
| `icon` | `Contents/Resources/icon.icns` (`CFBundleIconFile=icon.icns`) | `d0dab15ea81ec764a7f4008b5bda8e5bdd5e0263dafe79b35d0ddb8c2f3a77cb` |

- Signing: `adhoc` (`flags=0x20002(adhoc,linker-signed)`, `TeamIdentifier=not set`, `Sealed Resources=none`, `Info.plist=not bound`); evidence `target/m4-sprint2b/app-accept/codesign-df3e1dc.log`.
- Notarization: **`UNAVAILABLE_NO_DEV_CERT`** — no Apple Developer ID certificate exists in this environment. This is a recorded release residual, not a failed check; the ad-hoc signed `.app` inside the verified `.dmg` was launched and exercised on real hardware as below.

### Real-hardware `.app` acceptance (`target/m4-sprint2b/app-accept/REPORT.md`, `wkwebview-receipt.json`)

Verdict **PASS**, 8/8 acceptance items PASS, no open defects, bound to `df3e1dc4f78c33a2ee61583a5544badb459d4913`; `CGSSessionScreenIsLocked == false`, `sky` not used, all launched processes terminated, `/Volumes/next-nle` detached (`disk4` ejected).

- **`MG_CACHE_STALE` re-render deadlock fixed in `df3e1dc`** (`fix(m4): allow webscene rerender to replace stale self-binding`): `RenderEngine::snapshot_variant_for_clip_rerender` omits only the target clip's `MG_CACHE_STALE` binding so a clip can replace its own stale binding, while every other clip stays strictly validated and normal `snapshot_variant` callers keep the strict check. Without it, the packaged one-click hybrid re-render deadlocked against its own stale binding and the app never reached a settled native preview.
- **Settled native preview at `pin r5`**: `target/m4-sprint2b/app-accept/screens/df3e1dc-clean2-169.png/.tsv` (`原生 · pin r5 · 72bc90f8e0c0`, `原生节目画面 1920×1080 · r5 · 0µs`) and `target/m4-sprint2b/app-accept/screens/df3e1dc-clean2-916.png/.tsv` (`原生 · pin r5 · c18ffa5b9993`, `原生节目画面 1080×1920 · r5 · 0µs`); both canvases `已就绪（模板 MG 与 Web Scene 同一 revision 原生绑定）`.
- **Native QC / approved anchor**: `target/m4-sprint2b/app-accept/screens/df3e1dc-clean2-qc.png/.tsv` — `原生质检` status **`通过` / `完成`** with `原生快照已核对。`; receipt `结论 pass` for project `11111111-1111-4111-8111-11111111112b · r5`, canvas `22222222-2222-4222-8222-222222222222`, variant `base`, time `1500000µs`, snapshot `c18ffa5b9993…`; **four-fold hash identical** `sha256:03563e6e81ba88f533017e50e6e09c0fecd833f62401c938921e0c2cfdb0501c` across the getImageData canvas backup, the registered native frame hash, the decoded export hash and the audit reference hash; submitted `approved_anchor` matched (`frame=是 export=是 audit=是`, `person · 66666666-6666-4666-8666-6666666666a2`); export job `export-e7b93afc00000001` terminal state `SUCCEEDED` (`job_status`, 28 polls / 28 progress events, not poll-only), artifact `exports/066cf59d-5c91-4d01-811b-c6045b1d3418-r5-513cc243.mkv`.
- **DMG mount / copy / launch / detach**: `target/m4-sprint2b/app-accept/dmg-mount-df3e1dc.log` — HFS/GPT checksum verification, clean mount at `/Volumes/next-nle`, copy + launch + detach **PASS**.
- **Other M4 items**: dual-canvas preview (16:9 / 9:16 at `1600000µs`) PASS; one-click hybrid default 3 s window succeeding directly at `r5` PASS; depth-layer toggle `behind_subject → above_subject` persisted to disk PASS; `overrides` (`scene:title:text = 封版样板`) persisted to disk PASS.
- **M1 basic smoke closed loop**: create/open → insert `Hero Kinetic Title` (r15) → Undo r16 / Redo r17 → save `project.json` at `revision: 17` (5 clips) → preview `原生节目画面 1080×1920 · r1 · 0µs` → export `Social 9:16` producing `m1-export-root/next-nle-export-social-9x16-r1-2f75e737.mkv` (`138,980,844 B`, `4.0 s`, `ffv1 1080×1920` + audio, status `完成`) — **PASS**.

### Security / privacy / rollback conditions (`docs/RELEASE-SECURITY-ROLLBACK.md` §10, Addendum A.1–A.5, §A.4)

Security verdict at review: **PASS with conditions**, 16 PASS / 1 DEGRADED / 3 UNVERIFIED / 0 FAIL, no blocking P0/P1 defect. Condition disposition at this seal:

| Condition | Status at seal | Basis |
|---|---|---|
| C-1 / SEC-M-01 (temp helper `0600` + RAII cleanup) | **CLOSED — FIXED** | Addendum A.1: `mode(0o600)` + `ResolvedHelper` Drop guard; `cargo check -p nle-media --locked` exit 0, 0 warnings; `web_scene_tests` 13 passed / 0 failed; 0 leftover temp helper files (A-01..A-03) |
| C-2 / SEC-M-02 (`.web-scene/` ignored) | **CLOSED — FIXED** | Addendum A.2: `.gitignore` lines 31–32; `git check-ignore -v .web-scene/foo` exit 0 (A-04) |
| C-3 (perf p50/p95/p99 + peak-RSS receipts, packaged `.app` real-hardware acceptance) | **CLOSED** | Perf receipts delivered per A.3 (`target/m4-sprint2b/perf/{m4-perf,m4-capabilities,c05-h264-sampled,c05-reference-hashes}.json` + `SUMMARY.md`, rerun bound to `df3e1dc`); the remaining `.app` real-hardware acceptance is delivered by this seal (PASS above). The §A.4 table row now reads `CLOSED (df3e1dc, ad-hoc + UNAVAILABLE_NO_DEV_CERT, target/m4-sprint2b/app-accept/wkwebview-receipt.json PASS)`, and the C-4 row reads `ACCEPTED in docs/SYNC.md (SYNC-M4-C04)`; §1–§10 of that document remain exactly as reviewed |
| C-4 accepted residual risk | **ACCEPTED (formal)** | R1 browser-level (not OS-level) sandbox isolation for the Web Scene renderer; R2 unpinned Chromium version ⇒ machine-scoped determinism; R3 no fuzz / malicious-page penetration test; R6 in-process per-process quota/concurrency rather than cross-process budget; SEC-L-04 env-var helper overrides remain usable in release builds. Accepted as documented residuals with the mitigations recorded in §7/§10 of that document; not claimed as fixed |
| C-5 non-blocking follow-ups | **LISTED, NOT IMPLEMENTED** | SEC-L-03 per-key staging lock; SEC-L-05 env/process-group parity for the Vision helper spawn; SEC-L-07 build-order note for `nle-vision-helper`; evaluate an `sandbox-exec` profile for the renderer helpers |

Additional recorded residuals carried into the seal (not re-rated here): the 3 per-profile `--ignored` real-media test lanes; aggregate child-process RSS `NOT MEASURED`; long-hour soak, FD sampling, Whisper/semantic models `NOT RUN`; CoreML `unavailable` (deterministic `rgba-edge-saliency-v1` fallback); Sprint 2A’s non-blocking residuals (legacy-surface gating by field/pointer rather than version-scoped schema copies, per-canvas vertical anchor layout, container-level concurrency budget) remain as recorded in `SYNC-M4-C03`; UI accessibility residuals recorded in `target/m4-sprint2b/ui/SUMMARY.md` §3.4.

No lint suppression was added anywhere in Sprint 2B; `sky` remains forbidden and unused; no dependency was added; `docs/BOARD.md` M4 status moves to `done` via the exit record already in the working tree, and the lockfiles are unchanged.

---

## SYNC-M5-C01 — M5 Sprint 1 (Route B) Architecture, Security & Contract Freeze (2026-12-18)

**Branch:** `feat/m5-director-workbench` (from `main @ 3e6841b`)
**Status:** Frozen for Sprint 1 implementation after independent design blind review (`2f4d6cb6-766f-4dce-88df-f840cba48edc`).

### 1. Contract & Persistence Boundary
- `project.json` remains `schemaVersion: "1.3.0"` (`v1.0–v1.3` frozen schemas and fixtures untouched).
- Chat sessions, turn logs, Stage 1 preview PNGs, and `TurnUndo` metadata live in `<projectRoot>/.nle-chat/` (`.gitignore`d, never hashed into `project.json`).

### 2. Dockable AI Director Sidebar & `@` Pill System
- Right-docked collapsible/resizable panel (`280px–480px`, default `340px`, `⌘⇧D`, 1000ms double-Esc guard adapted from OpenFilm MIT `esc-stop.ts`).
- `@` mention pills (`@clip`, `@time`, `@anchor`, `@canvas`) serialized as `\u2063kind:id\u2063` tokens and resolved into read-only `DirectorContextSnapshot` JSON on submit. Unapproved `@anchor` pills are explicitly flagged non-choreographable.

### 3. Two-Stage Physical Gate (`DirectorToolRouter`)
- **Stage 1 (`PlanAndPreview`)**: Physically exposes ONLY:
  - `director.project.inspect`
  - `director.audio.analyze_pauses` (calls `engine.analyze_audio` with explicit error propagation, never silent `None`)
  - `director.plan.propose` (stages Beat Sheet + `EditorCommand[]` without executing)
  - `director.preview.render_keyframes` (validates `turnId` `^[A-Za-z0-9_-]{1,64}$`, clones project into ephemeral in-memory `Editor`, applies staged commands in memory, renders 2–4 PNGs to `.nle-chat/previews/<turnId>/` using content-addressed `.analysis/` cache reads/masks only; zero `Service::editor` or `project.json` mutation).
  - Any mutating tool/command is rejected fail-closed with `DIRECTOR_STAGE1_WRITE_FORBIDDEN`.
- **Stage 2 (`ApprovedExecute`)**: Triggered only by explicit user approval (`director_turn_approve(turnId, proposalHash, expectedRevision)`):
  - Enforces `proposalHash == sha256(canonical_commands)` and `currentRevision == expectedRevision`.
  - Enforces Stage 2 command-body allowlist (`timeline.*`, `cue.accept_suggestion`, `variants.*`; `perception.*`, `anchors.*`, `history.*` forbidden).
  - Preserves existing user `overrides` on re-choreographed clips and executes via **exactly one** atomic `transaction.apply` through `Service::handle`.
  - Records `turnStartRevision` and `turnEndRevision`.

### 4. Atomic `TurnUndo` Semantics
- Active-session only: `director_turn_undo(turnId)` validates `turnId`, checks `!undone`, enforces `currentRevision == turnEndRevision` (else `DIRECTOR_TURN_UNDO_CONFLICT`), and executes `history.undo` via `Service::handle` (advancing `revision` to `turnEndRevision + 1` while restoring exact `turnStartRevision` timeline/MG state and never altering perception truth).
- Across app restarts (`core.project.open`), persisted turn records have `undoable` invalidated (`sessionExpired: true`) so `TurnUndo` never fails silently or misleads.

### 5. Dual-Channel `DirectorTransport` (Rust/Tauri-only)
- **Channel 1 (`OpenAiCompatibleTransport`)**:
  - Rejects `\r`, `\n`, `\0`, `"`, `\`, and ASCII control chars in `apiKey`/`baseUrl`; enforces `https://` or loopback-only `http://` (`127.0.0.1`, `localhost`, `[::1]`).
  - Stores `apiKey` in macOS Keychain via `/usr/bin/security -i` (stdin mode, zero `argv` exposure) with `0o600` atomic file fallback when Keychain is unavailable; `redact_secret()` scrubs errors/logs.
  - Streams SSE via `/usr/bin/curl -sS -N -X POST -K -` (stdin config, zero new TLS crates) in its own process group (`setpgid`/`killpg` + `wait` reaping on Esc-stop).
- **Channel 2 (`LocalCliTransport`)**:
  - Allowlisted binaries (`pi`, `codex`, `claude`; mock CLI env gated behind `#[cfg(test)]`), zero shell, `env_clear()` + minimal `PATH`/`HOME`/`LANG`/`TERM`, `setpgid`/`killpg` + `wait` reaping, structured JSON line protocol routed through Stage 1/Stage 2 gate.

### 6. Bundle & MIT Attribution
- `apps/desktop/src-tauri/tauri.conf.json` uses Tauri v2 map `bundle.resources` so `THIRD_PARTY_NOTICES.md` lands at `Contents/Resources/THIRD_PARTY_NOTICES.md`.

### SYNC-M5-S1-CHECKPOINT — M5 Sprint 1 Implementation & Gate Status (2026-12-18)
- **Branch:** `feat/m5-director-workbench` (M5 remains `in_progress`, not merged to `main`).
- **Delivered:**
  - Rust/Tauri backend: `crates/nle-bridge/src/director_{store,preview}.rs`, `director.rs`, `apps/desktop/src-tauri/src/director_{secrets,openai,cli,commands}.rs`, `main.rs`, `tauri.conf.json` (`Contents/Resources/THIRD_PARTY_NOTICES.md`), `service.rs` (`invalidate_open_session_turns` on `core.project.open`).
  - Frontend workbench: `apps/desktop/src/director/*`, `App.tsx`, `app.css`.
  - Tests: `m5_director_gate_tests.rs` (2/2), `director_transport_tests.rs` (6/6), `director-pills.test.ts` (21/21), `director-workbench.test.ts` (4/4).
- **Blind Reviews:** Design review (`2f4d6cb6`, 3 P0 / 4 P1 / 1 P2) and Sprint 1 code review (`e1475124`, 4 P0 / 3 P1 / 2 P2) all resolved and re-verified.
- **Pending:** Packaged `next-nle.app` (`17.46 MiB`) built; live WKWebView GUI click-through blocked because host screen is locked (`CGSSessionScreenIsLocked == true`).

---

## SYNC-M5-C02 — M5 Sprint 2 Architecture & Contract Freeze (Route A: Motion Engine Upgrade & Visual Weapon Library) (2026-12-18)

- **Owner:** Agent C (Architecture, Contracts, CI & Final Arbitration)
- **Branch:** `feat/m5-director-workbench` (M5 remains `in_progress`, not merged to `main`)
- **Design Blind Review:** `47c731b3-84c4-45bf-86cb-1bce829a13d7` (4 P0, 5 P1, 4 P2 — all resolved and frozen below)
- **Contract version:** `1.3.0` (strictly additive optional properties; `v1.0–v1.3` frozen fixtures, golden frames, and historical receipts remain 100% byte-identical when absent/disabled).

### 1. Contract Delta (All 3 Schemas + Rust + Generated TS + v1.3 Guards)
- Updated together across `project.schema.json`, `command.schema.json`, `rpc-mcp.schema.json`, `packages/contracts/rust/src/`, and regenerated TS:
  - `WebSceneRef`: additive optional `graphics?: "dom" | "canvas2d" | "webgl"` (default `"dom"`) and `motionBlur?: { enabled: boolean, samples: integer (2..=16), shutterAngle: number (0..=360) }` (default disabled).
  - `Project`: additive optional `colorGrade?: ColorGradeSpec` (`enabled: boolean`, `preset: "clean_editorial" | "cine_warm" | "teal_orange" | "kodak_2383" | "noir_mono" | "custom"`, optional numeric overrides `temperature`, `tint`, `exposure`, `contrast`, `saturation`, `highlights`, `shadows`, `fade`, `vignette`, `grain` — omitted fields inherit preset defaults so `0` can explicitly zero out a preset slider).
  - `EditorCommand`: additive `timeline.set_color_grade` (`{ type: "timeline.set_color_grade", colorGrade: ColorGradeSpec | null }`), supporting revision checks, `transaction.apply` atomicity, `history.undo`/`redo`, and AI Director Stage 2 allowlist (`timeline.*`).
  - `nle-bridge` v1.3 version-gating (`service.rs::v13_document_member`, `first_v13_command`, `catalog::V13_BODIES`): fail-closed on `< 1.3.0` surfaces for `colorGrade`, `timeline.set_color_grade`, `/colorGrade` patches, and `WebSceneRef.{graphics,motionBlur}`.

### 2. `nleScene` v2 Offline Graphics Sandbox & Deterministic Motion Blur
- **Single-file vendored Three.js (`scripts/vendor/three.min.js`, `three@0.170.0`, MIT):** Classic IIFE (~680 KB, zero relative imports, `Math.random`/`performance.now`/`Date.now` routed to deterministic `globalThis.__nleVendorRandom`/`__nleVendorNow` so scene code keeps all forbidden APIs strictly banned with `forbiddenApis: []`). Embedded in `crates/nle-media/src/web_scene.rs` via `include_bytes!` and written to a `0o600` temp file (`vendorThreePath`) cleaned up on Drop only when `graphics == "webgl"`.
- **Loopback allowlist & CSP:** Serves ONLY `/scene.html` and (when `graphics == "webgl"`) `/__nle/vendor/three.js`; CSP `script-src 'unsafe-inline' 'self'`; CDP `Fetch.requestPaused` allowlists only those exact loopback URLs; `--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1` + `--proxy-server=http://127.0.0.1:9`.
- **Fail-closed WebGL determinism:** `dom`/`canvas2d` keep `--disable-gpu`; `webgl` uses `--use-gl=angle --use-angle=swiftshader --enable-unsafe-swiftshader --ignore-gpu-blocklist --enable-webgl`. `checkContent()` gates `<canvas>` on `DATA.graphics` in both `nleBootstrap()` and `nleFrame()`. In `webgl` mode, `HTMLCanvasElement.prototype.getContext` wrapper enforces `preserveDrawingBuffer: true` (and `alpha: true` for `behind_subject`), verifies `gl.getParameter(gl.RENDERER)` contains `SwiftShader` on the actual created context (else `WEB_SCENE_UNSUPPORTED_CONTENT`), and calls `gl.finish()` before screenshot capture.
- **Injected `window.NLEMotion`:** Pure deterministic Mulberry32 `prng(seed)`, closed-form damped harmonic oscillator `spring(t, opts)`, easing curves (`ease`), `clamp`/`lerp`/`remap`/`stagger`.
- **Deterministic Multi-Sample Motion Blur:** Sub-frame times computed in `BigInt` integer microseconds clamped to `[0n, BigInt(durationMicros)]`; linearized premultiplied RGBA accumulation over `s = 0..N-1`; `detectOverflows()`/`checkResources()` run on sample 0; `ctx.subject` uses `DATA.subjects[index]`.
- **Cache identity & budgets:** Shared `web_scene_context_hash(...)` used by both `expected_web_scene_identity` and `render_web_scene` includes `graphics` (`!= "dom"`), `motionBlur` (`enabled == true`), and `vendorThreeSha256` (`graphics == "webgl"`), leaving legacy scene hashes untouched. Total sub-frame budget `(frameCount + 1 + 2 * samples.length) * effectiveSamples <= 2600` fails closed with `RESOURCE_LIMIT`; `budgetMs` passed in stdin JSON (`110_000` default / `170_000` for `180s` WebGL/blur jobs).

### 3. Non-Destructive Film Color Grading (`RenderEngine` Single Path)
- `crates/nle-media/src/color_grade.rs`: pure straight-RGBA8 deterministic grading hooked **exclusively** in `RenderEngine::render_frame` right after `render_layers(snapshot, time_us, false)?` (cloning `rgba` only when `colorGrade.enabled == true`), with `frame_seed = time_us as u64`. Preview, capture, Director QC, and FFV1/H.264 export share this exact single path. `plate_frame()` and `render_foreground_frame()` are untouched so Vision segmentation & plate anchors stay invariant.

### 4. Clean-Room Motion Skills & 4 Killer Fusion Recipes
- `skills/vibe-motion-director/`: `SKILL.md` (preserving all required keywords & MIT attribution) + 100% Clean-room `principles-disney12.md`, `pacing-continuity.md`, `recipes-v2.md` (zero OpenFilm mentions, zero copied external code/assets).
- 4 Clean-room `window.nleScene` recipes under `packages/shot-library/web-scenes/` (supporting `16:9`, `9:16`, `1:1`, `overrides`, `subject`/`tracking`, `depthLayer`):
  1. `kinetic-spring-depth.html` (`behind_subject`, `NLEMotion.spring`, motion blur)
  2. `precision-ruler-metric.html` (`above_subject`, Canvas 2D precision vernier & odometer)
  3. `spotlight-parallax-stage.html` (`behind_subject`, `graphics: "webgl"`, vendored Three.js volumetric spotlight & parallax stage)
  4. `terminal-code-callout.html` (`above_subject`, typewriter code callout & anchor leader)
- `THIRD_PARTY_NOTICES.md` updated with Sprint 2 OpenFilm attributions + Three.js r170 MIT notice and verified in `apps/desktop/tests/m5-sprint2-compliance.test.ts`.

### SYNC-M5-S2-CHECKPOINT — M5 Sprint 2 Implementation, Blind Reviews & Full Offline Gate Receipt (2026-12-19)
- **Branch:** `feat/m5-director-workbench` (M5 remains `in_progress`, not merged to `main`).
- **Delivered:**
  - **Contracts (additive `1.3.0`):** `project.schema.json`, `command.schema.json`, `rpc-mcp.schema.json`, Rust types (`packages/contracts/rust/src/`), generated TS, fixtures (`30 valid / 36 invalid / 5 schemas`).
  - **`nleScene` v2 Sandbox & Motion Blur:** `scripts/web-scene-render.mjs`, `scripts/vendor/three.min.js` (pinned `three@0.170.0` MIT IIFE, 665.1 KB, 0 `Math.random`/clock), `crates/nle-media/src/web_scene.rs` (SwiftShader WebGL fail-closed verification, locked `HTMLCanvasElement.prototype.getContext` across all modes, `OffscreenCanvas` banned, `window.NLEMotion` spring/PRNG, BigInt microsecond sub-frame motion blur, `<= 2600` sub-frame budget, shared `web_scene_context_hash`).
  - **Non-Destructive Film Color Grading:** `crates/nle-media/src/color_grade.rs` (5 presets + `custom`, explicit `0` overrides, SplitMix64 `time_us`-seeded grain), hooked exclusively in `RenderEngine::render_frame` (`plate_frame` invariant), `timeline.set_color_grade` in `nle-core` (Undo/Redo) + `nle-bridge` v1.3 guards + `mock-bridge.ts`.
  - **Clean-Room Skills & 4 Fusion Recipes:** `skills/vibe-motion-director/{SKILL.md,principles-disney12.md,pacing-continuity.md,recipes-v2.md}`, `packages/shot-library/web-scenes/{kinetic-spring-depth,precision-ruler-metric,spotlight-parallax-stage,terminal-code-callout}.html`, `packages/shot-library/src/web-scene-recipes.ts`, Desktop `ColorGradePanel.tsx` + Director/WebScene v2 picker, compliance & Rust tests (`m5-sprint2-compliance.test.ts` 10/10, `m5_sprint2_tests.rs` 5/5).
- **Blind Reviews:**
  - Design review (`47c731b3-84c4-45bf-86cb-1bce829a13d7`): 4 P0 / 5 P1 / 4 P2 — all resolved in `SYNC-M5-C02`.
  - Code review (`56121ac2-7a8e-47e0-a57c-28cbd6b38a4f`): `CONDITIONAL_PASS` (0 P0 / 2 P1 / 2 P2) — both P1s (`terminal-code-callout` `graphics: "canvas2d"` in `model.ts`/`director_commands.rs`; locked `getContext` + `OffscreenCanvas` ban in `web-scene-render.mjs`) and P2-1 (pre-spawn validation in `web_scene.rs`) fixed and re-verified.
- **Full Offline Gates (macOS arm64, `CARGO_HOME=/tmp/next-nle-cargo-home`, `CARGO_NET_OFFLINE=true`):**
  - `git diff --check`: PASS; `contracts:check`: 5/5 up-to-date; `contracts:validate`: 30 valid / 36 invalid / 5 schemas.
  - `npm run check`: **515/515 PASS** (`contracts` 27 + `motion-engine` 68 + `shot-library` 39 + `desktop` 381; UTF-8 672 files; large-files 521 files; determinism 138 files).
  - `desktop build`: PASS (`838ms`); `validate:shots`: 13 shots / 159 configs / 0 errors; `evidence:shots`: **78/78 PASS** + 3 continuity chains.
  - `cargo fmt --check`: PASS; default & external-tools `clippy -D warnings`: 0 warnings, 0 errors.
  - `cargo test --workspace --locked`: default **320 passed, 0 failed, 3 ignored** (59 suites); external-tools **368 passed, 0 failed, 3 ignored** (59 suites); post-P1 rerun `web_scene_tests` 15/15, `m5_sprint2_tests` 5/5, `director_transport_tests` 6/6, `m5_director_gate_tests` 2/2.
  - `tauri build --bundles app --ci --no-sign -- --locked`: `next-nle.app` **18.21 MiB**, executable SHA-256 `ae130d008bd335c7d0f8848f5162e04b06bee2c92787812f7c3c0c564fa8c303`, bundled `Contents/Resources/THIRD_PARTY_NOTICES.md` (`7473 B`).

---

## SYNC-M5-C03 — M5 Final Seal & Open-Source Release (`v0.6.0-m5-complete`) (2026-12-20)

- **Owner:** Agent C (Architecture, Contracts, CI & Final Arbitration)
- **Status:** `done` (merged `feat/m5-director-workbench` into `main`, hosted macOS CI verified `success`, annotated tag `v0.6.0-m5-complete`)
- **Final Seal Blind Review:** `9035dfd3-3d2e-4f92-b0aa-f0d10c0e87ac` (`CONDITIONAL_PASS`: 0 P0 / 1 P1 / 2 P2) — resolved sole P1 by syncing root `THIRD_PARTY_NOTICES.md` into `.agents/plugins/`, `.claude-plugin/`, and `.codex-plugin/` (20/20 compliance tests PASS), and sealed `BOARD.md` / `SYNC.md`.
- **3D Architectural Flagship Export (`flagship-architectural-studio.html`, 13.5s, 405f @ 30fps, clean silent):**
  - Art-polished across 4 visual rounds (top gradient scrim, 0.88–0.90 frosted cards, Act 3 portal clearance, Act 4 elevated/dimmed industrial dark-metal hexagonal prism core above tracked `next-nle` lockup, fine micro-dust motes, matte obsidian floor grid).
  - `16:9` (`1280×720`): `405/405` FFV1 RGBA parity PASS, 3/3 segments triple-order `equal: true`, MP4 `sha256:f668a9c128b7bab8a9b5371279fde23e552c89f112f44a9c6fb7f37c1099b31c`.
  - `9:16` (`720×1280`): `405/405` FFV1 RGBA parity PASS, 3/3 segments triple-order `equal: true`, MP4 `sha256:55a1c7607bc5a064ae7a8a00f44e3e9e6e218e488f259ba9162bfde3d8072cde`.
  - Sandbox refinement: `OffscreenCanvas` locked to `undefined` (non-writable/non-configurable) in `scripts/web-scene-render.mjs` so Three.js r170 `CanvasTexture` cleanly falls back to guarded `<canvas>` without false-positive `forbiddenApis` while blocking `new OffscreenCanvas()`.
- **Open-Source Hygiene:** Public `README.md` rewritten with `docs/assets/flagship-hero.png` (`2.7 MiB` < `10 MiB`), scratch drafts (`docs/M4-SPRINT-2A-CONTEXT.md`, `docs/工作Prompt.md`) and `.DS_Store` removed.
- **Full Offline Gates & RC Bundle (`CARGO_HOME=/tmp/next-nle-cargo-home`, `CARGO_NET_OFFLINE=true`):**
  - `npm run check`: `515/515` PASS (`contracts` 27 / `motion-engine` 68 / `shot-library` 39 / `desktop` 381); `contracts:validate` `30 valid / 36 invalid / 5 schemas`.
  - `validate:shots`: 13 shots / 159 configs / 0 errors; `evidence:shots`: `78/78` PASS + 3 continuity chains.
  - `cargo fmt --check` & both `clippy -D warnings`: 0 warnings, 0 errors.
  - `cargo test --workspace --locked`: default `320 passed, 0 failed, 3 ignored` (59 suites); external-tools `368 passed, 0 failed, 3 ignored` (59 suites).
  - `tauri build --bundles app,dmg --ci --no-sign -- --locked`:
    - `next-nle.app` (`18.21 MiB`), binary SHA-256 `c4f93f091dc535a76a6a7256132f525b5bfff867789c9fc15147c5359ae043a9`
    - `next-nle_0.1.0_aarch64.dmg` (`9.51 MiB`), SHA-256 `30ed77afc6513d40c429fefba665a2104b8a47df7d454e31da75b7e037a5b60c`
    - Mounted `.dmg` verified via `hdiutil attach` (binary SHA-256 match + `Contents/Resources/THIRD_PARTY_NOTICES.md` `7473 B` present).
- **Evidence Archive:** Archived flagship MP4s, art-polished keyframes, contact sheets, receipts, `.dmg`, and `SHA256SUMS.txt` to `../next-nle-m5-evidence/`.
