# next-nle Constitution

This constitution is binding for Agent A (backend/media), Agent B (UI/motion), and Agent C (architecture/quality). It applies to every worktree, branch, contract, test, and release candidate.

## 1. Mission and precedence

`next-nle` is a macOS-first AI-native nonlinear editing and code-motion engine. The current product target is macOS on Apple Silicon, combining a native high-performance live-action NLE with a deterministic Vibe Motion system. Windows support is paused until a future explicit migration decision backed by Windows real-hardware validation.

When guidance conflicts, the order is:

1. Security, user data safety, and destructive-action rules.
2. This constitution and approved shared contracts.
3. Milestone acceptance gates in `docs/BOARD.md`.
4. Local implementation preferences.

## 2. Day-1 macOS-only iron rules

1. **The current release target is macOS only, with Apple Silicon first.** Windows implementation, Named Pipe transport, Windows CI, Windows packaging, and Windows acceptance gates are suspended until a future explicit migration decision.
2. Tauri 2 is the only supported desktop shell and must target macOS with WKWebView. Do not introduce a proprietary UI framework or Windows compatibility layer.
3. `crates/nle-core` must remain zero-UI and zero-OS-dependency. `packages/contracts/` must remain pure data contracts with no macOS-specific types, so a future Windows port can reuse them without a contract fork.
4. Use macOS path APIs at runtime and persist only project-relative POSIX paths in contracts. Reject absolute paths, parent traversal, control characters, and non-POSIX separators at trust boundaries.
5. Treat contract paths as case-sensitive even when the macOS filesystem is case-insensitive.
6. Source, fixtures, logs, and persisted metadata are UTF-8. Runtime media may use macOS-native formats.
7. Scripts and CI may target macOS only; cross-platform script portability is not a current gate.
8. Hardware acceleration and codec capabilities must be feature-detected on macOS. Capability differences must produce a documented fallback, not a contract fork.
9. Agent A must remove active Windows-specific code and dependencies from the macOS delivery, including Windows targets, Named Pipe support, Windows identity helpers, and Windows packaging artifacts. Portable core and contract code must be preserved.
10. Agent B must focus on the macOS desktop experience and WKWebView rendering behavior; Windows UI and compatibility work are out of scope.

## 3. Data and editing iron rules

1. All timeline time is signed 64-bit integer microseconds. Rational values are used for frame rate and playback rate. Floating-point seconds are not allowed at contract boundaries.
2. The JSON wire format for `i64` microseconds is a canonical base-10 decimal string. This prevents JavaScript precision loss. Rust and TypeScript must use the provided parsers/formatters.
3. Every editing mutation enters through a serializable `EditorCommand`.
4. Every `EditorCommand` carries `expectedRevision`. A stale command fails with `REVISION_CONFLICT`; silent last-write-wins behavior is forbidden.
5. A successful command increments the project revision exactly once. Undo and Redo are commands with their own revision checks and audit records.
6. `transaction.apply` is All-or-Nothing. If any body command fails validation, conflict, or execution, no partial state, media side effect, or revision change may remain.
7. The core is deterministic and UI-free. Given the same project revision and command sequence, it must produce the same resulting state and event log.
8. Preview, single-frame inspection, and final export must call the same render entry and consume the same immutable render snapshot.
9. Semantic anchors, cue-to-SFX links, and variant overlays are first-class project data, not UI-only side tables.
10. Variant overlays must declare `baseRevision` and use explicit JSON Patch operations. Rebase conflicts must be surfaced.

## 4. Vibe Motion iron rules

1. A frame is uniquely determined by `frame + fps + props + viewport + seed + handoff`.
2. Rendering must not call `Math.random()`, `Date.now()`, `new Date()`, system clocks, network services, or unseeded noise. Random-looking output must derive from the provided seed.
3. Spatial state is continuous across shots. A handoff transfers focus, momentum, and relevant layer state; PPT-style full-stage resets are forbidden.
4. The shared shot library is the first source of compositions. A new shot requires a library entry, schemas, orientation support, continuity contract, and QC evidence.
5. Props and handoff payloads must validate against the selected shot's schemas before rendering.
6. Responsive layouts must support `16:9`, `9:16`, and `1:1` without cropping safety-critical content.
7. Render output must be serializable and hashable for golden regression.
8. Quality evidence is mandatory: representative frames, motion windows, contact sheets, final freeze frame, safe-area checks, subject-occlusion checks, layout-jump checks, determinism checks, and export-parity checks.
9. Any failed error-severity quality check blocks merge and release. Warnings require an explicit owner and rationale.
10. Agent B owns motion implementation; Agent C audits evidence and contract compliance, not visual taste.

## 5. File ownership matrix

| Path | Agent A | Agent B | Agent C | Rule |
|---|---:|---:|---:|---|
| `packages/contracts/` | Request / consume | Request / consume | Approve / edit | Any change requires prior `docs/SYNC.md` entry and C approval |
| `crates/nle-core/` | Own | No | Review | No UI, Tauri, DOM, or OS media dependencies |
| `crates/nle-media/` | Own | No | Review | macOS capability detection and relative paths |
| `crates/nle-bridge/` | Own | Consume | Review | JSON-RPC/MCP surface must match contract; macOS local IPC only |
| `apps/desktop/src-tauri/` | Own | No | Review | macOS native commands, security, WKWebView integration |
| `apps/desktop/src/` | No | Own | Review | macOS UI and interaction only |
| `packages/motion-engine/` | Consume | Own | Review | Deterministic shared render entry |
| `packages/shot-library/` | Consume | Own | Review | Schema-valid shots and QC evidence |
| `skills/vibe-motion-director/` | No | Own | Approve | C reviews workflow and QC normative language |
| `tests/benchmarks/` | Own cases | Provide motion cases | Own policy | Baselines require macOS Apple Silicon evidence |
| `tests/golden/` | Own capture | Provide motion cases | Own policy | Expectations may not be silently regenerated |
| `.github/workflows/` | Propose | Propose | Own | CI gates cannot be weakened without C approval |
| `CONSTITUTION.md`, `docs/BOARD.md`, `docs/SYNC.md` | Consult | Consult | Own | Governance changes require C approval |

Shared files are serialized through Agent C. Physical worktree isolation reduces collisions but does not grant permission to edit another agent's directory.

## 6. Contract change control

1. Open an entry in `docs/SYNC.md` before editing `packages/contracts/`.
2. State the affected protocols, compatibility impact, migration plan, fixtures, and requested version bump.
3. Agent C approves or rejects the contract change.
4. Update JSON Schemas, Rust types, generated TypeScript, fixtures, and consumers in the same reviewed change.
5. Run contract generation freshness, schema validation, UTF-8 checks, TypeScript checks/tests, and Rust tests.
6. Record approval and evidence in `docs/SYNC.md`.
7. Breaking changes require a major contract version; additive changes require a minor version; clarifications may use a patch version.

## 7. Branch, worktree, and merge policy

1. `main` is always green and releasable.
2. Agent A works in `feat/a-m1-core-media`; Agent B works in `feat/b-m1-ui-motion` for M1.
3. Each worktree starts from a named baseline and has a disjoint write set.
4. No agent commits directly to `main`.
5. A merge requires: passing macOS CI, contract freshness, schema validation, focused tests, quality evidence, ownership review, and Agent C approval.
6. Contract changes additionally require the approval record in `docs/SYNC.md`.
7. Performance or golden-expectation changes require before/after evidence and an explicit rationale.
8. Conflicts are resolved deliberately; never accept a whole worktree diff without inspection.

## 8. Quality evidence and status language

Use only these gate statuses:

- `PASS`: all required fresh checks ran and support the claim.
- `FAIL`: a required check ran and failed.
- `BLOCKED`: a required input, permission, tool, or environment is unavailable.
- `UNVERIFIED`: a required check did not run or evidence is stale.
- `DEGRADED`: a narrower check ran; state exactly what it cannot cover.

A textual "done" is not evidence. Evidence includes command, exit code, relevant output, artifact paths, platform, and commit SHA when available.

## 9. Security and privacy

1. Never commit secrets, tokens, credentials, or private media.
2. Validate all IPC, MCP, CLI, and file inputs at trust boundaries.
3. Use least-privilege Tauri capabilities and scoped filesystem access.
4. Treat media paths, project files, and external-agent output as untrusted data.
5. Do not transmit project media or user data to external services without explicit user consent.
6. Security failures are release blockers.

## 10. Amendment

Agent C maintains this constitution. Amendments require a `docs/SYNC.md` entry, impact assessment, and approval before they take effect.
