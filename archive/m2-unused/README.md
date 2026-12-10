# M2 unused/local artifacts archive

Archived on 2026-12-09 after Agent A and Agent B M2 were merged into `main`.

- Base: `main` @ `2217e107d36d0b28e1e6ae51aa09fe85c4d6bcc3`
- Agent A: `feat/a-m2-engine-hardening` @ `ce1fd82649ce95c91673f741ba4ac6804787451e`
- Agent B: `feat/b-m2-live-integration` @ `c7dd00f20194a890229705d2b1ffa8eef90f1bea`
- Purpose: preserve local M2 scripts, screenshots, and acceptance evidence that were written but are not part of the shipped `main` tree.

## Contents

- `frontend-scripts/`: one-off titlebar, QC panel, and library contact-sheet scripts.
- `frontend-captures/`: earlier workbench captures, including inspector, handoff, jobs, shots, and undo states.
- `m2-captures/`: final M2 titlebar, media import, export, QC, narrow-window, and shot-library contact sheets. `m2-08-missing.txt` records the missing QC zoom capture.
- `qc-summary/`: shot-library QC report, machine-readable summary, and continuity-chain images. The full 359 MB frame tree is excluded because it is regenerable.
- `backend-c03/`: C03 gate logs, long-export evidence, stock/WKWebView smoke scripts, screenshots, and verification receipts. AAC temp files and build outputs are excluded.
- `main-validation/`: post-merge Node/Rust/Tauri logs and workbench/M2 screenshots.

## Excluded

- `target/`, `node_modules/`, `dist/`, and other build caches
- the full `packages/shot-library/.tmp/qc-evidence/` frame tree
- `target/c03-aac.*` temporary audio
- runtime media, proxies, analysis caches, and MG caches

This branch is archive-only and is not merged into `main`. The historical M2 performance verdict remains `PARTIAL_FAIL`; archiving these artifacts does not change that status.
