# Next-NLE Swift Fusion Studio Architecture Specification

- **Branch**: `feat/swift-fusion-app`
- **Target App Path**: `apps/swift-studio/` (SwiftPM, Swift 6 strict concurrency, macOS 14+)
- **Compliance Baseline**: `docs/SWIFT-FUSION-COMPLIANCE.md` (100% Clean-room for GPL-3.0 upstream concepts; MIT attribution for OpenFilm)
- **Kernel Compatibility**: Zero changes to `crates/` v1.0–v1.3 contracts or existing Rust tests.

## 1. System Topology & Three-Way Fusion

```
+------------------------------------------------------------------------+
|  StudioApp (SwiftUI + AppKit + AVFoundation, macOS 14+, @MainActor)    |
|  Left: Media / TranscriptCut / AutoChoreo / AudioPolish                |
|  Center: Preview + Pure-Vector CreatorOverlays + Micros Timeline       |
|  Right: OpenFilm-style AI Director Sidebar + Color/WebScene Inspector  |
+--------------+-------------------+--------------------+----------------+
               |                   |                    |
       +-------v-------+   +-------v--------+   +-------v--------+
       | AutoChoreoKit |   |TranscriptCutKit|   |  DirectorKit   |
       | Apple Vision  |   | Pause & Retake |   | Stage 1/2 Gate |
       | Spring Curves |   | Script Align   |   | BYOK + pi CLI  |
       | Clean-Room    |   | Audio Polish   |   | TurnUndo Guard |
       +-------+-------+   +-------+--------+   +-------+--------+
               |                   |                    |
               +-------------------+--------------------+
                                   |
                        +----------v-----------+
                        |    NLECoreClient     |
                        | actor + Unix Socket  |
                        | 4B-BE JSON-RPC 2.0   |
                        | v1.3 Codable Models  |
                        +----------+-----------+
                                   |
                         Unix Domain Socket (0600)
                                   |
                        +----------v-----------+
                        |   nle-daemon (Rust)  |
                        | crates/nle-bridge    |
                        | EditorCommand / v1.3 |
                        | Vision Depth / FFV1  |
                        +----------------------+
```

## 2. Wire Contract (`NLECoreClient` ↔ `nle-daemon`)

- **Binary**: `nle-daemon --project-root <dir> --toolset full --contract-version 1.3.0 --socket <sock>`
- **Startup Handshake**: Read first stdout JSON line containing `{"status":"STARTING","service":"next-nle","endpoint":"...","toolset":"..."}`.
- **Framing**: POSIX `AF_UNIX` `SOCK_STREAM` with **4-byte big-endian `UInt32` length prefix** + UTF-8 JSON payload (max 16 MiB).
- **JSON-RPC 2.0 Envelope**:
  - Request: `{"jsonrpc":"2.0","id":<int|string>,"method":"<RpcMethod>","params":{...},"contractVersion":"1.3.0"}`
  - Response: `{"jsonrpc":"2.0","id":<id>,"result":{...}}` or `{"jsonrpc":"2.0","id":<id>,"error":{"code":<int>,"message":"...","data":...}}`
- **Time Representation**: `I64Micros` — canonical decimal string of `Int64` microseconds (no leading zeros, no `-0`, no `+`).
- **Atomic Mutation**: Every timeline mutation is wrapped in `EditorCommand { commandId: UUID, expectedRevision: UInt64, body: CommandBody }` submitted via `core.command.apply` (`params: {"command": ...}`). Compound edits use `transaction.apply` (`all_or_nothing`).

## 3. Module Boundaries & Orthogonal Ownership

| Module | Dependencies | Responsibilities |
| :--- | :--- | :--- |
| `NLECoreClient` | Foundation, Darwin | `I64Micros`, v1.3 Codable DTOs (`ProjectSnapshot`, `EditorCommand`, `ColorGradeSpec`, `WebSceneRef`), `DaemonProcessManager`, 4B-BE Unix socket transport, `actor NLECoreClient`, `TurnUndoGuard`. |
| `AutoChoreoKit` | `NLECoreClient`, Vision, CoreGraphics | Clean-room `VNDetectFaceRectanglesRequest` + `VNRecognizeTextRequest` focus scoring, saliency clustering, `ChoreoStyle` / `ChoreoAmplitude`, deterministic spring/quintic/easeOut curves, deadzone & viewport clamping, `EditorCommand` compiler. |
| `TranscriptCutKit` | `NLECoreClient`, Foundation | Clean-room 3-tier pause segmentation (`gentle`/`balanced`/`tight`), token-level retake NG detector (keeps final complete take), transcript strike-through to `EditorCommand` compiler, script alignment, `AudioPolishPipeline` (`-16 LUFS / -1.5 dBTP / LRA 11` & denoise presets). |
| `DirectorKit` | `NLECoreClient`, Security, CryptoKit | OpenFilm-inspired Stage 1 fail-closed zero-write gate (4 read/preview tools only, Beat Sheet + SHA-256 `proposalHash`), Stage 2 authorized execution, `\u{2063}kind:id\u{2063}` context capsules (`@clip`/`@time`/`@anchor`/`@canvas`), 1000ms double-Esc stop guard, BYOK OpenAI-compatible SSE + local `pi` CLI transport, Keychain + `0o600` fallback secret isolation, `TurnUndo` revision guard, `nleScene` v2 recipes & color grading presets. |
| `StudioApp` | All 4 kits, SwiftUI, AVFoundation | Native macOS 14+ 3-column NLE workbench, `CreatorOverlays` pure SwiftUI vector safe zones (Douyin, Xiaohongshu, Bilibili, WeChat Channels — 9:16 & 16:9), timestamped Review Notes & QC export, multi-track microsecond timeline, AI Director sidebar, Inspector (`behind_subject`, color grade, `nleScene` v2, FFV1/C05 export), `--smoke-test` runner. |
| Packaging & Compliance | SwiftPM, Shell, GitHub Actions | `ComplianceTests` (clean-room & forbidden token static gate), `scripts/package-swift-studio.sh` (`NextNLEStudio.app` + embedded `nle-daemon` + `THIRD_PARTY_NOTICES.md`), `.github/workflows/swift-studio-ci.yml`. |

## 4. Invariants & Hard Constraints

1. **Swift 6 Strict Concurrency**: Zero `@unchecked Sendable` hacks, zero compiler warning suppressions, zero warnings under `-Xswiftc -warnings-as-errors`.
2. **Forbidden Tokens**: Zero occurrences of `sky`, `feijian`, `s840207702`, `yunjing`, `miyin`, `非剪`, or copied GPL assets in `apps/swift-studio/Sources/`.
3. **Process Cleanup**: `DaemonProcessManager` and `LocalCLITransport` terminate child process groups cleanly (`SIGTERM` → 300ms → `SIGKILL`) on stop/deinit.
4. **Zero Local `git`**: All repository syncs use GitHub REST API via `gh`.
