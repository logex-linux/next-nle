# M4 Sprint 2B — Security / Privacy / Rollback Review

- Reviewer: SEC (read-only security/privacy/rollback seat)
- Date: 2026-12-16
- Branch: `feat/m4-hybrid-fusion` @ `9fd81eed18d10debb2d8a4d7b957047293c4129e`
- Platform: macOS 15.8.3 (24H241), arm64, node v24.18.0, cargo 1.97.1
- Rollback baseline tag: `v0.4.0-m3-complete` = `61c832c` (M3 seal, contract 1.2.0). Note: `801506d` is the Sprint 2A feature commit, not the M3 tag.
- Receipts: `target/m4-sprint2b/security/audit-receipt.json`, `target/m4-sprint2b/security/rollback-drill.json`, logs under `target/m4-sprint2b/security/logs/`
- Scope discipline: no source file was modified, no lint suppression added, no git state changed. The working tree was already dirty when this review started (`apps/desktop/src/{design-system/tokens.ts,mock/demo-project.ts,state/session.ts}` modified) and other agents added untracked files during it (`apps/desktop/scripts/m4-ui-audit.ts`, `apps/desktop/src/design-system/contrast.ts`, `crates/nle-bridge/tests/m4_perf_bench.rs`). All of that is outside this review's scope and was neither touched nor audited (recorded in `rollback-drill.json` → `workingTreeAtReview`).

**Verdict (short): no P0/P1 security defect found in the diff. Release security seal = PASS with conditions** (see §9): the conditions are the external performance/RSS receipts and the packaged-`.app` acceptance owned by A/C, plus the open medium/low items in §7.

---

## 1. Threat model and trust boundaries

| Boundary | Untrusted input | Control |
|---|---|---|
| Project tree (`<root>/…`) | Web Scene HTML, template SVG, media proxies, provider RGBA, project JSON | confined reader (`ProjectRoot::open_confined_exact` / `confine_input`), `normalize_locator`, path allow-lists |
| Renderer helpers (Node + headless Chromium) | authored HTML/CSS/JS, SVG | helper runs out of process, request via stdin JSON, bounded stdout/stderr, hard deadline, process-group kill |
| Apple Vision helper | frame pixels | local subprocess, stdin/stdout only, no network/file APIs |
| Webview → native | IPC payloads | Tauri 2 capability `core:default` only, `deny_unknown_fields` envelopes, 16 MiB cap, session/revision binding |
| RPC/CLI/daemon | JSON-RPC requests | versioned surfaces, `MAX_RPC_BYTES` framing, UNIX socket 0700/0600 + `peer_cred` uid check, loopback-only TCP unless `--allow-remote` + token |
| Third-party code | design-derived scripts | MIT notices bundled; no vendored upstream files |

Assets: user media (never transmitted), project documents (no silent rewrite), derived caches (disposable), release artifacts.

## 2. Web Scene offline sandbox boundary — PASS (browser-level controls), OS-level sandbox UNVERIFIED

Verified by source audit and by the real Chromium-backed suite (`cargo test -p nle-media --test web_scene_tests` → 13 passed / 0 failed, including `real_helper_renders_frames_admission_and_repeatable_hashes`, `external_network_request_is_blocked`, `scene_path_traversal_is_denied_before_any_helper_runs`, `stateful_cross_order_leak_fails_admission`, `oversized_helper_stdout_is_killed_and_rejected`).

| Control | Evidence |
|---|---|
| HTML read exactly once through the confined reader, 8 MiB cap | `crates/nle-media/src/web_scene.rs:530-550`, `:80` |
| Helper never touches the project tree; embedded renderer written with `create_new` to a private temp path and removed after use | `web_scene.rs:605-648`, `:1240-1249` |
| Single-document loopback server (`GET /scene.html` only, everything else 404 + recorded as a path violation) | `scripts/web-scene-render.mjs:856-874` |
| Page CSP `default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; connect-src 'none'; media/frame/object-src 'none'; base-uri/form-action 'none'` | `web-scene-render.mjs:48-51` |
| CDP `Fetch.enable` on `*` with strict equality against the single allowed URL; everything else `Fetch.failRequest(BlockedByClient)` + recorded | `web-scene-render.mjs:956-970`, `:1009` |
| Host-resolver black hole + dead proxy + background-networking off + clean env (strips `KEY|TOKEN|SECRET|PASSWORD|CREDENTIAL|COOKIE`) | `web-scene-render.mjs:886-911` |
| Harness integrity: closure-scoped `forbidden` array, `__nleForbiddenSnapshot`/`__nleBootstrap`/`__nleFrame`/`__nleSettlePaint` non-writable/non-configurable, banned globals (`Date`, `Math.random`, `performance.now`, `fetch`, `XHR`, `WebSocket`, `EventSource`, `Worker`, `open`, storage, `crypto` RNG, `sendBeacon`) installed non-writable; ctx/subjects deep-frozen | `web-scene-render.mjs:284-410`, `:766-767` |
| Double-shuffled admission: natural + two guaranteed-distinct shuffle orders compared byte-exact three ways, order arrays validated by Rust to cover exactly the sampled set | `web_scene.rs:1362-1364`, `:1478-1500`; `web-scene-render.mjs:666-760` |
| Process containment: helper starts a new process group, hard `kill(-pid, SIGKILL)` on deadline and on `Drop`; helper watchdog kills the browser group at 110 s | `web_scene.rs:651-663`, `:712`, `:756`; `web-scene-render.mjs:1277-1300` |
| Bounded output + deadlines: stdout 2 MiB / stderr 256 KiB with overflow flag, `HELPER_TIMEOUT` deadline, per-CDP-step 30 s timeouts, 3840×2160 / 600 frames / 1 GiB / 6 samples caps | `web_scene.rs:80-88`, `:745-747`, `:922-924`, `:1043-1084`; `web-scene-render.mjs:54-56` |
| Absent helper fails closed (`WEB_SCENE_UNAVAILABLE`) instead of degrading | `web_scene.rs:600-604`, test `missing_browser_reports_unavailable` |
| One-time admission token bound to project/revision/clip/canvas/variant/hashes; store bounded to 32, FIFO eviction, single-take | `crates/nle-bridge/src/service.rs:87-107`, `:851-900`; test `web_scene_admission_store_is_bounded_and_evicts_oldest_first` |

**Residual risk (explicit, not mitigated):**
- **R1** Isolation is browser-level (CSP + CDP Fetch allow-list + host-resolver/proxy black hole + clean env), *not* OS-level. There is no `sandbox-exec`/seatbelt profile, no `--no-sandbox`-free guarantee beyond Chromium's own renderer sandbox, and no network-namespace isolation. A Chromium networking bug that bypasses the proxy/host-resolver flags and the Fetch interception is the failure mode.
- **R2** The helper depends on Node (>= built-ins only) and a *system-installed* Chromium (`require_chrome()`, `web_scene.rs:596-604`). No browser version is pinned, so frame hashes are repeatable on one machine but not provably identical across Chrome versions/font sets: determinism is machine-scoped, and the receipt does not carry a renderer fingerprint (unlike `matte.rs` `helper_fingerprint`).
- **R3** No long-running fuzz, no malicious-page penetration test, no memory-exhaustion test of the injected harness was run (UNVERIFIED — see §9/`S21`).
- **R4** Staging directory name is deterministic per key (`.web-scene/.staging-{key_digest}`, `web_scene.rs:1216-1217`) with no per-key lock; two concurrent identical renders (allowed: default 2 slots, up to 8 via `NLE_WEB_SCENE_MAX_CONCURRENCY`) can delete each other's staging dir. Impact is a fail-closed `WEB_SCENE_FAILED` (staged bytes are re-verified against helper hashes before publish), not corruption. `cache::lock_entry` already exists for this.

**Assessment against the current "offline controlled sandbox" requirement: sufficient, with R1/R3 recorded as accepted risks and an OS-sandbox evaluation deferred.** Recommended follow-ups (not blocking this release): (a) wrap the helper in a `sandbox-exec` profile denying network/writes outside the staging dir and `/private/tmp`; (b) record renderer fingerprint (Chrome version + helper hash) in the Web Scene receipt; (c) add a fuzz corpus of adversarial pages to the admission suite.

## 3. Template SVG bake boundary — PASS

Verified by `cargo test -p nle-media --test template_bake_tests` → 12 passed / 0 failed (`non_svg_frame_content_is_rejected`, `canvas_and_frame_budgets_are_fail_closed`, `staged_file_digest_must_match_the_helper_hash`, `oversized_helper_stdout_is_killed_and_rejected`, `real_helper_rasterizes_transparent_frames_with_repeatable_hashes`).

- SVG is rasterized only as a static `image` inside a loopback page with `default-src 'none'; img-src data:; style-src 'unsafe-inline'` (`scripts/template-raster.mjs:49`, `:356`, `:371`) — scripts in SVG do not execute; the page shell allows no script, no connect.
- Same confinement stack as Web Scene: host-resolver black hole, dead proxy (`template-raster.mjs:401-402`), `default-src 'none'` on the favicon/404 routes, temp helper written `create_new` with **`.mode(0o600)`** and removed by a `Drop` guard (`crates/nle-media/src/template_bake.rs:344-356`, `:234-240`).
- Budgets: 3840×2160, 600 frames, 2 MiB/frame, 16 MiB total, `<svg` required per frame (`template_bake.rs:66-75`, `:96-148`).
- Project-path confinement: the provider is published content-addressed at `.analysis/providers/<sha256>.rgba` via `ProjectRoot::output` (confined, symlink-checked) and hashed again after publish (`apps/desktop/src-tauri/src/commands.rs:1560-1590`).
- `MgKey` / provider-hash binding: the key mirrors `Service::bake_motion` determinants (shotId, sourceHash, props, viewport, seed, handoff, codec, fps, duration, overrides-when-present) and the provider hash is re-verified (`commands.rs:1592-1619`).

**Residual:** same Node/Chromium dependency as §2 (R1/R2); temp-helper leak is fixed here by the `Drop` guard but *not* in the Web Scene lane (see SEC-M-01); cross-process staging/quota is per-process only (see §7/SEC-L-05).

## 4. Path and trust boundary — PASS

- `nle_core::normalize_locator` rejects empty, absolute, `\`, `:`, control characters, `.`/`..` and empty components (`crates/nle-core/src/lib.rs:55-71`); v1.3 Web Scene paths additionally require a `.html` suffix and are checked against the same rules (`crates/nle-core/src/timeline.rs:279-312`).
- `ProjectRoot::open_confined_exact` opens with `O_NOFOLLOW|O_CLOEXEC`, requires a regular file, compares `dev`/`ino` between path metadata and fd metadata, re-verifies the opened descriptor path is inside the root, and repeats the exact-case walk after open (`crates/nle-media/src/lib.rs:199-243`). Case sensitivity is enforced by an explicit exact-case walk even on a case-insensitive APFS volume (test `exact_case_provider_resolution_rejects_aliases_symlinks_and_directories` → 1 passed).
- Outputs are confined and symlink-checked (`lib.rs:314-330`); `cache::prune` refuses unknown namespaces and only deletes 64-hex content-addressed regular files, never following symlinks (`crates/nle-media/src/cache.rs:214-240`).
- Providers are handed to decoders as an immutable confined copy (`confine_input`, `lib.rs:250-313`); `proxy_boundary` proves the decoder receives one descriptor and no source path (3 passed).
- v1.3 document invariants: `overrides` ≤ 64, key type/control-char checks, `target` enum, scene-override requires `webScene`, template overrides may only replace a declared prop value, `depthLayer`/`tracking`/`adaptive` may not be overridden, `shotId:"web-scene"` ⇔ `webScene` (`timeline.rs:268-360`).
- `docs/BOARD.md` constraint respected: the only BOARD change in the delta is Agent C's governance edit adding the `M4 Hybrid Fusion programme (SYNC-M4-C01)` block and moving M4 from `planned` to `in_progress` (`git diff v0.4.0-m3-complete HEAD -- docs/BOARD.md`); no Agent A/B deliverable checkbox was self-checked, and the M4 red lines (including this security/privacy/rollback review) stay open.

Degraded: `cargo test -p nle-media --test proxy_confined` runs **0 tests** in the default feature set (`#![cfg(feature = "external-tools")]`, `crates/nle-media/tests/proxy_confined.rs:1`). The external-tools suite was last green in the Sprint 2A gate (`target/m4-sprint2a/gates/manifest.tsv` rows 10 and 12). SEC did not re-run it; see `S04` = DEGRADED.

## 5. Privacy — PASS (local-only processing)

Apple Vision helper (`apps/desktop/src-tauri/resources/nle-vision-helper.swift`):
- Imports are only `Foundation`, `Vision`, `AppKit`, `CoreVideo`.
- Grep for `URLSession|URLRequest|NSURLConnection|CFNetwork|NWConnection|Network\.|Process\(|NSTask|socket\(|connect\(|http://|https://|launchPath|posix_spawn|system\(|popen` → **no matches** (`target/m4-sprint2b/security/logs/vision_helper_privacy_grep.log`, grep exit 1 = clean).
- No file-system reads other than the optional `--file PATH` argument (`swift:132-137`); no writes at all; no `FileManager`/`NSHomeDirectory`/`URL(` usage.
- Protocol: one JSON header line `{"width":W,"height":H}` + exactly `W*H*4` RGBA bytes on stdin, a JSON detection array or a gray8 mask + header on stdout, diagnostics on stderr (`swift:24-121`). Header length capped at 256 bytes; dimensions capped at 8192 (`swift:110`).
- Production callers use stdin only — `grep -rn '"--file"' --include=*.rs .` returns **no matches**; the helper `--file` lane is dead code from the app's perspective (residual R5).
- Callers bound the helper with deadlines and byte budgets: `perception.rs:243-300` (30 s deadline, kill), `matte.rs:32-140` (8 KiB-mask stdout budget, 64 KiB stderr, oversize kills the helper).

Web Scene / template rendering network posture: no outbound sockets are created by the helpers themselves; all network egress would have to come from the browser and is constrained by the CSP, the CDP Fetch allow-list, the host-resolver black hole and the dead proxy (§2). **This is a browser-level boundary, not an OS-level one** (R1). Verified behaviorally: test `external_network_request_is_blocked` passes.

No project media, project documents, or user identifiers are transmitted anywhere: no telemetry, no updater, no remote fetch in `crates/`, `scripts/`, or the Tauri shell (`grep -rn "https\?://" scripts/web-scene-render.mjs scripts/template-raster.mjs` → only `http://127.0.0.1:<port>` loopback URLs). The daemon's TCP lane refuses wildcard/multicast binds and non-loopback addresses unless `--allow-remote` + token (`crates/nle-bridge/src/transport.rs:176-190`); the UNIX socket requires a 0700 directory, sets mode 0600, and drops peers whose uid differs (`transport.rs:136-168`).

## 6. Cache / quota boundary (P1-10) — PASS in-process, cross-process residual

`cargo test -p nle-media --test m4_cache_quota_tests` → 11 passed / 0 failed (`quota_default_and_environment_override`, `quota_evicts_the_oldest_unprotected_unit_and_keeps_protected_and_incoming`, `quota_tie_breaks_equal_mtime_units_by_key`, `quota_fails_closed_without_partial_eviction_when_budget_is_unreachable`, `quota_ignores_staging_lock_and_foreign_content`, `mg_bake_*`, `render_slot*`, `render_web_scene_fails_closed_when_render_slots_are_full`).

- Default quota `DEFAULT_CACHE_QUOTA_BYTES = 8 GiB`, overridable via `NLE_CACHE_QUOTA_BYTES` (`crates/nle-media/src/cache.rs:264-277`; invalid values fall back to 8 GiB).
- Two-phase, fail-closed eviction: measure → plan oldest-first (mtime, then key tie-break) among unprotected units → if the plan cannot reach the budget, **nothing** on disk is touched and `RESOURCE_LIMIT` is returned → delete → re-measure → still over budget ⇒ `RESOURCE_LIMIT` (`cache.rs:464-533`).
- Protected units: the incoming/staging unit and the target unit are named and never evicted; staging paths, hidden lock files and non-cache content are never managed (`cache.rs:480-491`; test `quota_ignores_staging_lock_and_foreign_content`).
- Managed namespaces: `.mg-cache/<key>`, `.web-scene/<key>/`, plus the `.analysis` subtree (incl. `.analysis/masks`, `.analysis/providers`) — `cache.rs:214-220`, `:447-450`.
- Web Scene render slots: default 2, clamped to `1..=8` from `NLE_WEB_SCENE_MAX_CONCURRENCY`, acquired before any staging or helper spawn, released by `Drop` on every exit path including panic unwind (`web_scene.rs:130-186`, `:1209-1217`).
- Enforcement call sites: MG bake (`crates/nle-media/src/mg.rs:406`) and Web Scene publish (`web_scene.rs:1486-1490`).

**Residual R6:** both the quota and the render slots are **per process**. Two app instances (or a second renderer) can each consume 8 GiB / 2 slots; only the total per project root is measured at publish time, and there is no cross-process lock around eviction. This matches the P1-10 residual already recorded in `docs/SYNC.md`; it is a disk-exhaustion risk, not a correctness or confidentiality risk.

**Perf/RSS reference:** `target/m4-sprint2b/perf` **does not exist at review time** (`ls target/` → `m4-sprint1`, `m4-sprint2a` only). The p50/p95/p99 and peak-RSS baselines belong to Agent A/C and must be linked here before the release seal (`S19` = UNVERIFIED). A harness file (`crates/nle-bridge/tests/m4_perf_bench.rs`) appeared in the working tree during this review, so the baselines are in progress but their receipts are not available yet.

## 7. Tauri / IPC boundary, packaging, supply chain — PASS

- Capability: `permissions: ["core:default"]`, `windows: ["main"]`, `platforms: ["macOS"]` (`apps/desktop/src-tauri/capabilities/default.json:5-7`); the compiled ACL manifest agrees (`apps/desktop/src-tauri/gen/schemas/capabilities.json`). No filesystem/shell/http plugin permission is granted.
- IPC envelopes: strict `deny_unknown_fields` structs, and optional envelope keys are fail-closed (an explicit `null` is rejected rather than silently dropped — `commands.rs:213-229`, applied to every optional envelope field such as `expectedContentHash`, `admissionId`, `includeSessionId`).
- Payload caps: `MAX_RPC_BYTES = 16 MiB` (`crates/nle-bridge/src/lib.rs:29`) enforced at the native lane (`commands.rs:624-627`), the bridge (`service.rs:129-132`, `:1788-1790`), the transport framing (`transport.rs:47,63`) and the CLI (`cli.rs:163-175`).
- Command surface: 28 registered commands (`apps/desktop/src-tauri/src/main.rs:20-49`); **no generic file read/write command exists** — every path-taking command resolves through `ProjectRoot` + confined locators, and the only root-taking commands are `project_create`/`project_open`, which are the user-driven project activation.
- v1.3 native-only lanes (`motion_webscene_render`, `motion_template_bake`, `motion_composite_compile`, `media_cache_ingest_v13`) require the required session envelope (`session_envelope`, `commands.rs:139-150`; empty session id rejected), bind revision via `session.check_revision(...)`, and are reached only through `backend::V13_CONTRACT_VERSION` (`commands.rs:1276-1345`, `:1633-1646`).
- CSP: `default-src 'self'; img-src 'self' asset: http://asset.localhost; style-src 'self' 'unsafe-inline'` — no `unsafe-eval`, no remote origin (`apps/desktop/src-tauri/tauri.conf.json:29`).
- Bundle: `resources = ["resources/nle-vision-helper", "../../../THIRD_PARTY_NOTICES.md"]`; the five declared icon files all exist (`tauri.conf.json:35-42`).
- Supply chain: no dependency added since the M3 tag (`git diff --stat v0.4.0-m3-complete HEAD -- Cargo.lock package-lock.json Cargo.toml apps/desktop/src-tauri/Cargo.toml` → empty). Helpers use Node built-ins only (`node:child_process`, `node:crypto`, `node:fs`, `node:http`, `node:os`, `node:path`, `node:zlib`) plus the system Chromium over CDP.
- MIT/third-party: `THIRD_PARTY_NOTICES.md` carries the full OpenFilm MIT text and the adapted-file list; the adapted sources carry the attribution header (`scripts/web-scene-render.mjs:2`, `crates/nle-media/src/web_scene.rs:1`); the notices file is shipped as an app resource. `scripts/template-raster.mjs` is not in the adapted list and has no upstream header (independently written).

### Findings (ordered by severity)

**SEC-M-01 (应修, medium-low) — Web Scene temp helper file leaks on every failure path and is created world-readable.**
`crates/nle-media/src/web_scene.rs:605-648` writes the embedded renderer to `$TMPDIR/next-nle-webscene-<pid>-<seq>-<hash>.mjs` with `create_new` but **no explicit mode** (default 0644 under a typical umask), and the cleanup at `web_scene.rs:1240-1249` runs only **after** `run_helper(...)?` returns `Ok`. Any helper error, timeout, overflow or killed process returns early via `?` and leaves the file behind: repeated failures accumulate `.mjs` files in `$TMPDIR`. The template lane already does this correctly (`template_bake.rs:344-356` sets `.mode(0o600)` and removes through a `Drop` guard, `:234-240`).
Fix: mirror the template lane — `OpenOptionsExt::mode(0o600)` plus a `Drop` guard (or `ResolvedHelper { cleanup: Option<PathBuf> }`) so every exit path removes the file. No cross-user write is possible (`create_new` refuses to follow an existing file), so this is hygiene plus consistency, not privilege escalation.

**SEC-M-02 (应修, low) — `.web-scene/` is missing from `.gitignore`.**
`.gitignore` ignores `.analysis/`, `.mg-cache/`, `.proxies/`, `.transcoded/` but not the new `.web-scene/` cache namespace (`grep -n "web-scene" .gitignore` → no match). A project directory kept under git will show rendered frame caches as untracked content and can be accidentally committed (up to 1 GiB per clip). Fix: add `.web-scene/` and `**/.web-scene/` beside the other cache namespaces.

**SEC-L-03 (建议) — Deterministic staging directory without a per-key lock.**
`web_scene.rs:1216-1217` uses `.web-scene/.staging-{key_digest}`; two concurrent identical renders both `remove_dir_all` + recreate the same directory and each `Drop` deletes it. Outcome is a fail-closed `WEB_SCENE_FAILED` (published bytes are re-verified), never corruption, but it is a self-inflicted flake under the 2-slot (or 8-slot) concurrency budget. Fix: reuse `cache::lock_entry` per key, or make the staging name include a per-render nonce.

**SEC-L-04 (建议) — Helper-path environment overrides are honored in release builds with only an `is_file()` check.**
`NLE_WEB_SCENE_RENDERER` (`web_scene.rs:608-628`), `NLE_TEMPLATE_RASTERIZER` (`template_bake.rs:307-332`) and `NLE_VISION_HELPER` (`perception.rs:182-185`) let an environment-set path replace the helper. Threat: an actor able to control the app's environment could substitute a different binary. Partially mitigated: the Vision helper's bytes are hashed into the backend identity (`perception.rs:203-215`) and into the mask cache key (`matte.rs:24`), and the packaged `.app` resolves the sibling `Resources` binary; but the Web Scene / template helper identity is *not* part of any admission receipt (only the produced hashes are), and browser version is not pinned (R2). Fix: restrict the overrides to debug/CLI builds (or an explicit opt-in env such as `NLE_ALLOW_HELPER_OVERRIDE=1`) and record the resolved helper hash in the render receipt.

**SEC-L-05 (建议) — Vision helper spawn does not clear the environment and kills only the direct child.**
`perception.rs:243-249` and `matte.rs:47-56` spawn with the inherited environment (the Web Scene / template lanes call `env_clear()` and re-add an allow-list, `web_scene.rs:690-711`) and kill with `child.kill()` rather than the process group. The helper performs no `Process`/`system`/`popen` calls (`S07`), so it cannot leak children today; this is defence-in-depth parity with the other two lanes.

**SEC-L-06 (建议, documented compatibility) — `expectedSessionId` is optional on the legacy native lanes.**
`project_create` / `project_open` / `project_save` accept an optional `expectedSessionId` and fall back to the active session when it is omitted (`commands.rs:663`, `:688`, `:729-737`). Every v1.3 lane requires it. This is an explicitly documented legacy-compat choice and the fallback is still bound to the single active session, so no cross-project access is possible; record it as an accepted residual rather than a defect.

**SEC-L-07 (建议) — `nle-vision-helper` binary is gitignored yet required by the bundle.**
`.gitignore` excludes `apps/desktop/src-tauri/resources/nle-vision-helper`; `tauri.conf.json:42` lists it as a required resource. `npm run tauri build` therefore fails unless `scripts/build-vision-helper.sh` has run first. Fail-closed, but the build order must be in the release runbook (it also means the shipped helper is built from the in-tree Swift source of whatever commit is checked out — good for provenance, needs the build step to be part of the release gate).

**Residual R5** — the Vision helper's `--file PATH` lane reads an arbitrary path given on argv. No production code passes it (`grep` evidence), and the helper is only spawned by this crate, so it is not reachable from untrusted input today; consider deleting the lane to shrink the helper's attack surface.

## 8. Data / version rollback

Drill artifacts: `target/m4-sprint2b/security/rollback-drill.json` (machine-readable) and `target/m4-sprint2b/security/logs/*.log`.

### 8.1 v1.3 is strictly additive; old surfaces fail closed — PASS
- `cargo test -p nle-bridge --lib old_surface_gate_tests --locked` → 4 passed / 0 failed: v1.3 clip members (`webScene`, `overrides`) are rejected on the frozen 1.0/1.1/1.2 surfaces for `timeline.update_clip` patches, `project.patch` operations (including `copy` from a v1.3 pointer), nested `transaction.apply` bodies and `variants.upsert` override patches; v1.3 document members (`schemaVersion`, `webScene`, `overrides`, `evidenceDomain`) are named with their JSON pointer; the variant-override path collection stays available on the old surface (no false positives).
- `npm run contracts:validate` → `29 valid fixtures, 35 invalid fixtures rejected, 5 schemas compiled`; the frozen v1.0/v1.1/v1.2 catalogues and fixtures are intact; the unsupported-version negative fixtures use `1.4.0`.
- Rust and TS both declare `CONTRACT_VERSION = 1.3.0` with `1.0.0..1.3.0` supported (`packages/contracts/rust/src/lib.rs:54-55`, `packages/contracts/src/index.ts:1-3`).

### 8.2 Rollback drill (executed, read-only)
`node /tmp/nle-sec-drill.mjs` (temporary script, no repository writes) against `project.schema.json`:

| Drill | Input | Result |
|---|---|---|
| baseline | frozen `project-v12.valid.json` | valid (new binary still reads 1.2 documents) |
| baseline | `project-v13-webscene.valid.json` | valid |
| A — strip v1.3 members | v1.3 fixture minus `webScene`/`overrides` (3 members removed), `schemaVersion` left at `1.3.0` | **valid** |
| B — downgrade to 1.2.0 | A + `schemaVersion: "1.2.0"` + drop the `shotId:"web-scene"` clip | **valid** — a legal v1.2 document |
| C — guard probe | v1.3 clip members kept under `schemaVersion: "1.2.0"` | schema-valid ⇒ **the schema is not the boundary; the bridge's old-surface `UNSUPPORTED` gate is** |
| D — negative control | `project-v13-webscene-bad-path.invalid.json` | rejected |

Conclusion: a v1.3 project can be rolled back to a legal v1.2 document by removing the additive members and the Web Scene clips; a v1.2 client that meets a v1.3 project fails closed with `UNSUPPORTED` instead of silently dropping `webScene`/`overrides` (which is exactly the property that makes the downgrade safe to *choose* and unsafe to *assume*).

### 8.3 Cache cleanup is safe
`.web-scene/`, `.mg-cache/`, `.analysis/` (incl. `.analysis/masks/`, `.analysis/providers/`), `.proxies/`, `.transcoded/` are derived namespaces — source media and the project document live outside them (`cache.rs:214-220`, `:447-450`; `matte.rs:14`; `commands.rs:1567`). Deleting them cannot orphan an authoritative record: bindings are re-validated on read and return `MG_CACHE_STALE` (`render.rs:515-523`, `mg.rs:273`; test `plate_snapshot_tests.rs:154-159`) or a reuse hash mismatch. Deleting `.analysis/` degrades (forces re-analysis / re-bake / re-approval), it does not corrupt. Note `.analysis/providers` exists (template the bake provider) — the review prompt's `.analysis/providers` path is confirmed to be a cache namespace.

### 8.4 Git rollback and upgrade/downgrade of the binary
- Current HEAD `9fd81ee`; rollback target tag `v0.4.0-m3-complete` = **`61c832c`** (M3 seal, contract 1.2.0). `801506d` is the Sprint 2A feature commit — do not use it as the M3 baseline.
- Steps: `git fetch --tags` → `git checkout v0.4.0-m3-complete` → `CARGO_NET_OFFLINE=true cargo test --workspace --locked` → `npm ci && npm run check` → rebuild (`scripts/build-vision-helper.sh`, then `npm run tauri build`).
- Data compatibility: **no database and no persisted-store migration exists in M4** — project state is one JSON document plus derived caches, so a rollback needs no down-migration. Documents written by v1.3 code that contain `webScene`/`overrides`/`evidenceDomain` will be refused by the rolled-back binary (`UNSUPPORTED`), so rollback is *fail-closed, not lossy*; to actually open them in the old build, apply drill B (strip the v1.3 members, drop Web Scene clips, set `schemaVersion` back to `1.2.0`).
- Upgrade path: the new binary keeps reading v1.2 documents (baseline drill) and upgrades only when v1.3 members are written.
- Binary-level caveat: the packaged `.app` bundles `nle-vision-helper`; a binary swapped in without its helper produces `SEGMENTATION_UNAVAILABLE` / `PERCEPTION_BACKEND_UNAVAILABLE` (fail-closed, no fabricated masks), and the Vision helper hash is part of the backend identity, so a mismatched pair is visible in receipts.

## 9. Evidence index

| ID | Command (all offline, `CARGO_NET_OFFLINE=true`) | Result | Receipt |
|---|---|---|---|
| S01 | `cargo test -p nle-media --test web_scene_tests --locked` | 13 passed / 0 failed | `logs/web_scene_and_template_bake_tests.log` |
| S02 | `cargo test -p nle-media --test template_bake_tests --locked` | 12 passed / 0 failed | same log |
| S03 | `cargo test -p nle-media --test proxy_boundary --locked` | 3 passed / 0 failed | `logs/path_confinement_tests.log` |
| S04 | `cargo test -p nle-media --test proxy_confined --locked` | **0 tests ran** (`external-tools` feature) — DEGRADED | `logs/path_confinement_tests.log` |
| S05 | `cargo test -p nle-media --test a07_mg_scope exact_case --locked` | 1 passed / 0 failed | `logs/exact_case_provider_resolution.log` |
| S06 | `cargo test -p nle-media --test m4_cache_quota_tests --locked` | 11 passed / 0 failed | `logs/m4_cache_quota_tests.log` |
| S07 | privacy grep on `nle-vision-helper.swift` | no network/process matches | `logs/vision_helper_privacy_grep.log` |
| S08 | `npm run contracts:validate` | 29 valid / 35 invalid / 5 schemas | `logs/contracts_validate.log` |
| S09 | `cargo test -p nle-bridge --lib old_surface_gate_tests --locked` | 4 passed / 0 failed | `logs/old_surface_gate_tests.log` |
| S10 | read-only rollback drill (`/tmp/nle-sec-drill.mjs`) | drills A–D as §8.2 | `rollback-drill.json` |
| S11/S18 | `git diff --stat v0.4.0-m3-complete HEAD -- Cargo.lock package-lock.json Cargo.toml apps/desktop/src-tauri/Cargo.toml` | empty (no dependency change) | `audit-receipt.json` |
| S12–S17 | source audit of capabilities, commands, envelope/size limits, tauri.conf, helper network posture, harness integrity | PASS | `audit-receipt.json` |
| S19 | `target/m4-sprint2b/perf` baseline | **UNVERIFIED** (directory absent) | — |
| S20 | Tauri native test crate re-run | **UNVERIFIED** by SEC (needs a full desktop build); last green in `target/m4-sprint2a/gates/manifest.tsv` rows 11–12 | `target/m4-sprint2a/gates/manifest.tsv` |
| S21 | fuzz / malicious-page penetration test, OS `sandbox-exec` profile | **UNVERIFIED** (not performed, not implemented) | — |

Receipt summary: 16 PASS, 1 DEGRADED, 3 UNVERIFIED, 0 FAIL.

## 10. Release seal

**Security/privacy/rollback verdict: PASS with conditions** for the `feat/m4-hybrid-fusion` Sprint 2B release candidate. No blocking (P0/P1) security defect was found: sandbox boundaries are enforced in code and covered by passing real-Chromium and real-helper tests, path confinement is defense-in-depth (O_NOFOLLOW + dev/ino + exact-case walk), the Vision helper performs no network or file writes, cache/quota and concurrency bounds are fail-closed in-process, Tauri exposes `core:default` only with no arbitrary file commands, v1.3 is strictly additive and old surfaces fail closed, and no dependency was added.

Conditions to close before the final M4 seal (none is a vulnerability, all are traceable):

1. **C-1 (should fix before seal):** SEC-M-01 — add the `Drop` guard + `mode(0o600)` for the Web Scene temp helper (`web_scene.rs:605-648`, `:1240-1249`). — **FIXED in Sprint 2B closure, see Addendum A.1.**
2. **C-2 (should fix before seal):** SEC-M-02 — add `.web-scene/` to `.gitignore`. — **FIXED in Sprint 2B closure, see Addendum A.2.**
3. **C-3 (owner C/A):** link the p50/p95/p99 + peak-RSS receipts (`target/m4-sprint2b/perf`, absent at review time — S19) and the packaged `.app` real-hardware acceptance; this document cannot seal M4 without them.
4. **C-4 (accepted residual, record in `docs/SYNC.md`):** browser-level (not OS-level) sandbox isolation (R1), unpinned Chromium version ⇒ machine-scoped determinism (R2), no fuzz/pen test (R3), per-process quota/concurrency (R6), env-var helper overrides (SEC-L-04).
5. **C-5 (recommended follow-up, not blocking):** SEC-L-03 per-key staging lock, SEC-L-05 env/process-group parity for the Vision helper spawn, SEC-L-07 build-order note for `nle-vision-helper`, and an `sandbox-exec` evaluation for the renderer helpers.

This review did **not** run: the packaged `.app` click-through, the external-tools test suite, the Tauri native test crate, or any offensive testing. Those are marked `UNVERIFIED` above rather than claimed as passing.

---

## Addendum (Sprint 2B closure)

- Written by: M4 Sprint 2B Phase 2 closure seat (S1), 2026-12-16, branch `feat/m4-hybrid-fusion`
- Baseline for this addendum: the review above, taken at `9fd81eed18d10debb2d8a4d7b957047293c4129e`. **§1–§10 of this document are left exactly as reviewed**; the only in-place change is the `FIXED in Sprint 2B closure` marker appended to conditions C-1 and C-2 in §10. Everything else below is additive.
- Files touched by this closure: `crates/nle-media/src/web_scene.rs` (SEC-M-01 only), `.gitignore` (SEC-M-02 only), this addendum, plus two new summary documents `target/m4-sprint2b/perf/SUMMARY.md` and `target/m4-sprint2b/ui/SUMMARY.md`. No other file was modified, no lint suppression was added, and no commit was made.

### A.1 SEC-M-01 — FIXED (temp helper `0600` + RAII cleanup on every exit path)

Diff: `crates/nle-media/src/web_scene.rs`, 54 insertions / 22 deletions (this is the only functional change in the file).

What changed, mirroring the template lane (`template_bake.rs:231-247`, `:344-356`):

1. `resolve_helper()` now returns `ResolvedHelper { program: PathBuf, args: Vec<OsString>, cleanup: Option<PathBuf> }` instead of a bare `(PathBuf, Vec<OsString>)`.
2. The embedded renderer temp file is created with `.create_new(true).write(true).mode(0o600)` via `std::os::unix::fs::OpenOptionsExt` — it is never world-readable now (previously the mode came from the umask, typically `0644`). `create_new` still refuses to follow/replace an existing file, so no cross-user write becomes possible.
3. `impl Drop for ResolvedHelper` removes the temp file, guarded by the same trust check the template lane uses: `path.starts_with(std::env::temp_dir())` **and** the file name starts with the new `TEMP_HELPER_PREFIX = "next-nle-webscene-"`. The two `NLE_WEB_SCENE_RENDERER` override branches return `cleanup: None`, so a user-supplied helper path is never deleted.
4. `run_helper(helper: &ResolvedHelper, request: &[u8])` borrows the guard, so the guard outlives the whole render call. Cleanup therefore runs on **success**, on any helper error returning through `?`, on `WEB_SCENE_TIMEOUT` (deadline kill), on stdout/stderr overflow rejection, on a spawn failure, and on panic unwind.
5. The previous post-success manual `std::fs::remove_file` block in `render_web_scene` (reviewed as `web_scene.rs:1240-1249`) was removed, because it only ran after `run_helper(...)?` returned `Ok` — that was exactly the leak SEC described.
6. No new `unsafe`, no `unwrap`/`expect`, no new lint suppression; `cargo check` reports 0 warnings.

Verification (all offline: `CARGO_HOME=/tmp/next-nle-cargo-home CARGO_NET_OFFLINE=true`):

| Command | Exit code | Result |
|---|---:|---|
| `cargo check -p nle-media --locked` | 0 | clean, 0 warnings |
| `cargo test -p nle-media --test web_scene_tests --locked` | 0 | **13 passed / 0 failed** (7.36 s), same 13 tests as review evidence S01 |
| `ls "$TMPDIR"/next-nle-webscene-*.mjs \| wc -l` immediately after that suite | 0 | 0 leftover temp helper files |

Residual / not verified:

- No new regression test was added that asserts the `0600` mode or the failure-path cleanup: this closure seat was restricted to `web_scene.rs`, `.gitignore`, this document and the two SUMMARY files. Evidence is therefore (a) code inspection against the already-reviewed template pattern, (b) the existing 13-test suite, which drives the embedded helper end to end (`real_helper_renders_frames_admission_and_repeatable_hashes`, `oversized_helper_stdout_is_killed_and_rejected`, `invalid_helper_json_is_rejected_and_staging_cleaned`) and leaves no temp helper behind. A dedicated assertion (mode + cleanup-after-error) is the recommended follow-up.
- SEC-L-03 (per-key staging lock), SEC-L-04 (env helper overrides in release builds), SEC-L-05 (Vision helper env/process-group parity), SEC-L-07 (helper build order) and residuals R1–R6 are **unchanged and still open**; nothing in this addendum re-rates them.

### A.2 SEC-M-02 — FIXED (`.web-scene/` ignored)

Diff: `.gitignore`, 2 insertions, 0 deletions — `.web-scene/` and `**/.web-scene/` added directly beneath `.mg-cache/` / `**/.mg-cache/` (lines 31–32), in the same style as the other cache namespaces.

| Command | Exit code | Result |
|---|---:|---|
| `git check-ignore -v .web-scene/foo` | 0 | `.gitignore:32:**/.web-scene/	.web-scene/foo` (rule matched, path ignored) |
| `grep -n "web-scene" .gitignore` | 0 | lines 31 (`.web-scene/`) and 32 (`**/.web-scene/`) |

### A.3 C-3 / S19 — performance baseline receipts now exist (`.app` acceptance still Phase 3)

At review time S19 recorded `target/m4-sprint2b/perf` as **UNVERIFIED (directory absent)**. That directory now exists and contains:

| Path | Content |
|---|---|
| `target/m4-sprint2b/perf/m4-perf.json` | perf receipt (`m4-sprint2b-perf`, release, macos/aarch64, `9fd81ee`), 12 latency distributions + single-sample entries, resource checkpoints, capability matrix, `honestStatus`, methodology |
| `target/m4-sprint2b/perf/m4-capabilities.json` | capability matrix (deep-equal to `m4-perf.json → capabilities`) |
| `target/m4-sprint2b/perf/c05-h264-sampled.json` | C05 comparator (historical sampled): `overallPass: true`, 9/11 historical checks pass, 1/1 control confirmed, 0 errors; production set is empty |
| `target/m4-sprint2b/perf/c05-reference-hashes.json` | 30 reference frame `sha256:` hashes |
| `target/m4-sprint2b/perf/SUMMARY.md` | **new** — consolidated tables + M1/M2 comparison + unverified/degraded list + suggested (unapproved) budgets |
| `tests/benchmarks/results/m4-macos-aarch64.json` | same-run mirror of the receipt in the results directory |

Headline numbers, all read from the receipt (full tables and definitions are in `target/m4-sprint2b/perf/SUMMARY.md`):

- **Parent-process peak RSS: `544,129,024 B` / `518.921875 MiB` (≈ 518.92 MiB)** — `getrusage(RUSAGE_SELF).ru_maxrss` on macOS, parent process only; child processes (FFmpeg / ffprobe / Vision helper / Node+Chrome) are **excluded** (`honestStatus.aggregateChildRss: NOT MEASURED`); no FD sampling, no soak. RSS grew at the `playback` (341,213,184 B) and `c05-compare` (544,129,024 B) checkpoints.
- Representative latency (nearest-rank quantiles, ms, warm-up excluded, no outlier removal): `commandBatch100` p50 1.603500 / p95 2.573834 (n=30); `playback/warmDecode` p50 0.604875 / p95 0.983208 (n=30); `playback/coldSeek` p50 39.539959 / p95 61.283417 / p99 169.179875 (n=30); `probe` p50 52.526667 / p95 64.123417 (n=30); `proxy/cachedManifestHit` p50 0.386250 / p95 0.571083 (n=30); `proxy/coldPrepare` p50 416.850459 / p95 457.249541 (n=10); `renderMgCacheHit` p50 5.117958 / p95 5.378208 (n=30); `renderWebScene/renderCacheHit` p50 5.160500 / p95 6.259875 (n=30); `renderHybridBehindSubject/warm` p50 98.770791 / p95 103.999583 (n=30); `exportFfv1` p50 412.091167 / p95 562.549292 (n=3); `exportH264Delivery` p50 1292.297791 / p95 1527.976750 (n=3).
- Honest status carried by the receipt: C05 **historical sampled comparator PASS**, C05 **production UNVERIFIED** (needs the flagship full-frame reference hash sequence, a predeclared semantic ROI manifest and shared-clock audio — delivered by that lane, not claimed here); CoreML **unavailable** (no shipped model/binding; deterministic `rgba-edge-saliency-v1` fallback); HEVC-alpha preferred bake **PASS** encoding to `hevc_videotoolbox` with `fallbacks: []`; Vision helper health `ok: true` with segmentation; long-hour soak / Whisper / semantic models **NOT RUN**.
- No approved numeric performance budget exists. `target/m4-sprint2b/perf/SUMMARY.md` §8.3 lists **suggested** budgets derived from these measurements, explicitly marked as proposals awaiting Agent C approval.

Perf side of C-3: **satisfied as to receipts** (S19 no longer "directory absent"). Still **not** satisfied by this addendum: the packaged `.app` real-hardware acceptance — that remains a Phase 3 deliverable, exactly as the original §10 C-3 records. Nothing here changes any other §9 evidence row, and the original S19 row is left as written (it is a statement about the state at review time).

### A.4 Status of the §10 conditions after this addendum

| Condition | Status after closure | Evidence |
|---|---|---|
| C-1 / SEC-M-01 | **FIXED** | Addendum A.1 — `mode(0o600)` + `ResolvedHelper` Drop guard; `cargo check` exit 0 (0 warnings); `web_scene_tests` 13 passed / 0 failed, exit 0 |
| C-2 / SEC-M-02 | **FIXED** | Addendum A.2 — `.gitignore` lines 31–32; `git check-ignore -v .web-scene/foo` exit 0 |
| C-3 (perf receipts) | **CLOSED for perf** | Addendum A.3 — `target/m4-sprint2b/perf/{m4-perf,m4-capabilities,c05-h264-sampled,c05-reference-hashes}.json` + `SUMMARY.md` |
| C-3 (packaged `.app` real-hardware acceptance) | **CLOSED (df3e1dc, ad-hoc + UNAVAILABLE_NO_DEV_CERT, target/m4-sprint2b/app-accept/wkwebview-receipt.json PASS)** | `docs/SYNC.md` `SYNC-M4-C04` — packaged `.app` real-hardware acceptance verdict PASS (8/8 items); ad-hoc signing only, no notarization (`UNAVAILABLE_NO_DEV_CERT`) |
| C-4 (accepted residuals R1–R3/R6, SEC-L-04) | **ACCEPTED in docs/SYNC.md (SYNC-M4-C04)** | `docs/SYNC.md` `SYNC-M4-C04` — residuals formally accepted (browser-level sandbox isolation R1, unpinned Chromium R2, no fuzz/pen test R3, per-process quota/concurrency R6, env-var helper overrides SEC-L-04); original §7/§10 text untouched |
| C-5 (recommended follow-ups) | OPEN, unchanged | original §10 text untouched |

### A.5 Addendum evidence index

| ID | Command (offline unless noted) | Exit code | Result |
|---|---|---:|---|
| A-01 | `CARGO_HOME=/tmp/next-nle-cargo-home CARGO_NET_OFFLINE=true cargo check -p nle-media --locked` | 0 | clean, 0 warnings |
| A-02 | `CARGO_HOME=/tmp/next-nle-cargo-home CARGO_NET_OFFLINE=true cargo test -p nle-media --test web_scene_tests --locked` | 0 | 13 passed / 0 failed, 7.36 s |
| A-03 | `ls "$TMPDIR"/next-nle-webscene-*.mjs \| wc -l` (after A-02) | 0 | `0` leftovers |
| A-04 | `git check-ignore -v .web-scene/foo` | 0 | rule `.gitignore:32:**/.web-scene/` matched |
| A-05 | `git diff --stat -- crates/nle-media/src/web_scene.rs .gitignore` | 0 | `web_scene.rs` 54+/22−, `.gitignore` 2+/0− |
| A-06 | `npm run test --workspace @next-nle/desktop` (UI receipts re-confirmed without writing receipts) | 0 | 345 tests / 345 pass / 0 fail → recorded in `target/m4-sprint2b/ui/SUMMARY.md` |
| A-07 | Perf + UI summary documents | — | `target/m4-sprint2b/perf/SUMMARY.md`, `target/m4-sprint2b/ui/SUMMARY.md` |
