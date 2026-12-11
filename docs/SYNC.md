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
