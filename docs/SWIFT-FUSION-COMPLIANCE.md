# Swift Fusion App License & Clean-Room Compliance Record

- **Branch**: `feat/swift-fusion-app` (branched from `logex-linux/next-nle` `main` @ `a567310ee6e7ed8f11d40e729dc7c11faae57401`)
- **Audit Date**: 2026-12-23
- **Audit Method**: Remote GitHub REST API (`gh api`) inspection; zero local `git` operations.

## 1. Upstream License Verification

| Repository | License File | Size | SPDX ID | Legal Classification | Engineering Policy |
| :--- | :--- | ---: | :--- | :--- | :--- |
| `s840207702/feijian` | `LICENSE` | 35,150 bytes | `GPL-3.0` | Strong Copyleft (GNU General Public License v3.0) | **100% Clean-Room Isolation** |
| `openfilm/openfilm` | `LICENSE` | 1,078 bytes | `MIT` | Permissive (MIT License, Copyright (c) 2026 OpenFilm contributors) | **Permitted with Attribution** (`THIRD_PARTY_NOTICES.md` + derivative notices where applicable) |
| `logex-linux/next-nle` | First-party | — | First-party | Host repository (`crates/` v1.0–v1.3 contracts) | **Zero-Regression Reuse** |

## 2. Clean-Room Rules for `s840207702/feijian` (GPL-3.0)

Because `s840207702/feijian` is licensed under **GPL-3.0**, `apps/swift-studio/` MUST obey strict clean-room isolation:

1. **Permitted**: Studying high-level creator workflows, UX patterns, and abstract problem formulations (e.g., focus-driven camera framing, silence/retake transcript cutting, platform UI safe-zone overlays, audio loudness polish).
2. **Strictly Prohibited**:
   - Copying, pasting, or translating any source file (Swift, Dart, C/C++, Metal/GLSL shaders, scripts) from `s840207702/feijian`.
   - Importing or bundling any ONNX model weights, icons, posters, device frame PNGs, or platform overlay bitmaps from `s840207702/feijian`.
   - Retaining `feijian` / `yunjing` / `miyin` / `非剪` brand names, proprietary identifiers, or file structures in `apps/swift-studio/`.
3. **Clean-Room Implementation Guarantee**:
   - `AutoChoreoKit`: Written from scratch in Swift using Apple's native Vision framework (`VNDetectFaceRectanglesRequest`, `VNRecognizeTextRequest`) and original spring/damped keyframe planning.
   - `TranscriptCutKit`: Written from scratch in Swift using original pause-gap segmentation and token-level Jaccard/Levenshtein retake detection.
   - `CreatorOverlays`: Pure SwiftUI vector `Shape`/`Path` safe-zone geometry derived from public platform layout specifications (Douyin, Xiaohongshu, Bilibili, WeChat Channels); zero third-party raster assets.
   - `AudioPolishPipeline`: Native Swift preset definitions dispatching to `nle-daemon` / standard FFmpeg `loudnorm` / `afftdn` filters.

## 3. OpenFilm (MIT) Attribution Rules

- OpenFilm (`openfilm/openfilm`, MIT License) architectural concepts (`frame(t)` deterministic authoring mindset, Stage 1 zero-write Beat Sheet preview, Stage 2 authorized execution, `TurnUndo` revision guard, `@clip`/`@time`/`@anchor`/`@canvas` director context capsules) are legally absorbed into `DirectorKit` and `StudioApp`.
- Attribution is maintained in root `THIRD_PARTY_NOTICES.md` and bundled inside `NextNLEStudio.app/Contents/Resources/THIRD_PARTY_NOTICES.md`.

## 4. Automated Verification Gate

- A dedicated clean-room static compliance test suite inside `apps/swift-studio/Tests/` and `.github/workflows/swift-studio-ci.yml` verifies:
  - Zero forbidden upstream identifiers or brand markers (`feijian`, `s840207702`, `yunjing`, `miyin`, `非剪`, `GPL-3.0` contamination, `sky` forbidden token).
  - Zero bundled `.onnx`, `.metal` copied assets, or unauthorized raster platform overlays.
  - Presence of `THIRD_PARTY_NOTICES.md` in repo and `.app` bundle.
