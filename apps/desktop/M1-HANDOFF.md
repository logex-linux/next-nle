# M1 handoff — Agent B (desktop workbench)

- Branch: `feat/b-m1-ui-motion` (worktree `next-nle-frontend`), base `v0.1.0-contracts`
- Scope: `apps/desktop/src`, `packages/motion-engine`, `packages/shot-library`, `skills/vibe-motion-director`
- Decision applied: **DECISION-MACOS-ONLY** — the desktop frontend targets macOS/WKWebView only; the MG runtime and shot library stay platform-neutral Web/SVG/Canvas.

## Delivered

| M1 gate | Where |
|---|---|
| Shell boots, project metadata + timeline preview, no native media logic | `src/App.tsx`, `src/shell/*`, `src/state/session.ts` |
| One shared render entry for preview / inspection / export | `src/preview/MotionFrame.tsx` → `renderShotFrame` → `sceneToSvg`; frame server uses the same entry |
| Determinism | request keyed by `frame/fps/props/viewport/seed/handoff`; static gate `check:determinism` passes |
| Starter library (hook/action/handoff, all orientations) | 10 library shots, thumbnails rendered from the shared entry |
| Continuity | `handoffIn/out` inspector, chain detection, relay action, boundary diagnostics |
| Quality evidence | `apps/desktop/scripts/capture.ts` (headless Chromium); screenshots in `.tmp/captures` (gitignored) |
| QC | `continuityIssues()` (safe area, props schema, outgoing descriptor, caption/readability, source overrun) |

Notable fixes found while wiring the workbench:

- **SVG id collision (real render bug).** `clip0`/gradient ids are document-global; shot thumbnails hijacked the program monitor's `clip-path`, so the title disappeared. `sceneToSvg` now namespaces every id with a deterministic digest (`namespaceSvgIds`), keeping byte-identical output. Regression: `packages/shot-library/tests/svg-ids.test.ts`.
- **Demo project could not load.** Two SFX clips overlapped on the same track; moved the UI click from 4.5 s to 4.85 s.
- **MG prop edits never committed.** The schema form passed the live draft as `value`, so `CommitText` saw no change on blur. `CommitText` now takes a distinct `committed` baseline.
- **Thumbnail/program duplicate headline.** First caption changed to a complementary line.

## Evidence

- `npm run check` — exit 0 — contracts fresh, 9 valid fixtures + 3 rejected, UTF-8 (229 files), large files, determinism (75 files), typecheck (4 workspaces), 67 Node tests (4 + 28 + 16 + 19).
- `npm run build --workspace @next-nle/desktop` — exit 0 — Vite production build, fonts bundled (CJK 1.8 MB).
- `npm run capture` with `?bridge=mock&titlebar=overlay` — 9 screenshots: 16:9, 9:16, light/dark, inspector, handoff, jobs, post-undo.
- Timeline drag on the 196-clip stress project (`?project=stress`), 140 pointer moves: p50 16.7 ms, p95 16.7 ms, max 33.3 ms → 60 fps cadence.
- Insert → undo via the mock: clip count 36 → 37 → 36; prop edit → ⌘Z restores the original title (revision 0 → 1 → 2).

## macOS-only notes

- Font stacks contain no Windows fallbacks; `CommitText` uses ⌘ only; shortcut hints are ⌘-style.
- `main.tsx` sets `data-platform="macos"`; `html[data-titlebar='overlay']` adds the 78 px traffic-light inset and `data-tauri-drag-region` makes the bar draggable.
- `TimelinePanel` treats ctrl+wheel as trackpad pinch (macOS), ⌘+wheel as zoom.
- The Tauri window still needs `titleBarStyle: "Overlay"`, `hiddenTitle: true`, `trafficLightPosition`, and `window.__NLE_TITLEBAR__ = 'overlay'` (or `?titlebar=overlay`). Those files are Agent A's write set.

## Changes outside `apps/desktop` needing review

- `packages/motion-engine/src/scene/svg.ts` + `tests/text-svg.test.ts` — id namespacing; test updated to assert reference resolution instead of the literal `clip0`.
- `packages/shot-library/shot-library.json` — regenerated (stress copy no longer claims Windows support).
- `scripts/check-utf8.mjs` — woff/woff2/ttf/otf treated as binary; the gate failed on the bundled fonts. Governance follow-up for Agent C.

## Open items

- Agent A: Tauri overlay titlebar config + `__NLE_TITLEBAR__` handshake; Windows target removal from `tauri.conf.json`/CI stays deferred to C.
- Agent C: remove or gate the `windows-latest` CI job and update `CONSTITUTION.md` §2 / `docs/BOARD.md` for macOS-only; record the SYNC entry; review the two non-B-path edits above.
- Mock backend only: media import/proxies are simulated; `Agent A`'s RPC surface is consumed through `EditorBridge` unchanged.
