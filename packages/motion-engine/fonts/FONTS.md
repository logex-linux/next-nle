# Bundled motion fonts

All MG rendering uses only these bundled faces (no system fonts, no network), so
layout and pixels match across macOS, Windows and headless export. The CSS
aliases are declared in [fonts.css](fonts.css); deterministic advance tables are
generated into `src/text/font-metrics.generated.ts`.

| CSS family | File(s) | Upstream | Instance / subset | License |
|---|---|---|---|---|
| `NLE Display` | `NLE-Display-600/700/800.woff2` | Inter 4 (`Inter[opsz,wght].ttf`) | static, `opsz=32` (Inter Display), Latin + punctuation + arrows | SIL OFL 1.1 — [licenses/Inter-OFL.txt](licenses/Inter-OFL.txt) |
| `NLE Text` | `NLE-Text-400/500/600.woff2` | Inter 4 | static, `opsz=14`, same Latin subset | SIL OFL 1.1 |
| `NLE Mono` | `NLE-Mono-VF.woff2` | JetBrains Mono (`JetBrainsMono[wght].ttf`) | variable `wght 400–800`, Latin + box drawing | SIL OFL 1.1 — [licenses/JetBrainsMono-OFL.txt](licenses/JetBrainsMono-OFL.txt) |
| `NLE CJK` | `NLE-CJK-VF.woff2` | Noto Sans SC (`NotoSansSC[wght].ttf`) | variable `wght 400–900`, full GB2312 (6763 hanzi + symbols), CJK punctuation, full-width forms, common name characters — 7092 code points | SIL OFL 1.1 — [licenses/NotoSansSC-OFL.txt](licenses/NotoSansSC-OFL.txt) |

Total size: ≈ 2.0 MB (CJK ≈ 1.87 MB). Every file is far below the 10 MiB repository limit.

## Provenance

- Upstream repository: `github.com/google/fonts`, commit `1179807583d55291a13604e30b6affd988d08bb4`.
- Input SHA-256 (verified by the build script before use):
  - `Inter[opsz,wght].ttf` — `29160a80ff49ddcab2c97711247e08b1fab27a484a329ce8b813d820dc559031`
  - `NotoSansSC[wght].ttf` — `a3041811a78c361b1de50f953c805e0244951c21c5bd412f7232ef0d899af0da`
  - `JetBrainsMono[wght].ttf` — `48715a42ec242c21e9f02692891e147d022299a52e48d5e413e1a942193ffeda`
- Output SHA-256 and byte sizes: [fonts.manifest.json](fonts.manifest.json).
- The build is reproducible: two consecutive runs produced byte-identical WOFF2 files and metrics.

## Rebuild

```bash
mkdir -p /tmp/nle-fonts-src && cd /tmp/nle-fonts-src
C=1179807583d55291a13604e30b6affd988d08bb4
curl -sSLo Inter-VF.ttf "https://raw.githubusercontent.com/google/fonts/$C/ofl/inter/Inter%5Bopsz%2Cwght%5D.ttf"
curl -sSLo NotoSansSC-VF.ttf "https://raw.githubusercontent.com/google/fonts/$C/ofl/notosanssc/NotoSansSC%5Bwght%5D.ttf"
curl -sSLo JetBrainsMono-VF.ttf "https://raw.githubusercontent.com/google/fonts/$C/ofl/jetbrainsmono/JetBrainsMono%5Bwght%5D.ttf"
cd -  # back to the repository root
python3 packages/motion-engine/tools/build-fonts.py --src /tmp/nle-fonts-src   # needs fonttools + brotli
```

## License notes

- All three families are licensed under the SIL Open Font License 1.1, which
  permits commercial use, embedding, and redistribution with the license text.
- The files here are subset/instanced ("Modified Versions" under the OFL). They
  are not renamed to any Reserved Font Name: Noto Sans SC's OFL reserves the name
  "Source"; the internal names remain "Noto Sans SC" and the CSS aliases are
  `NLE …`. Inter and JetBrains Mono declare no Reserved Font Name.
- The fonts may not be sold by themselves; bundling them inside next-nle is permitted.

## Coverage guarantees

- Characters outside the subsets are reported by `missingGlyphs()` and fail
  shot QC (`glyph-coverage`, error) before they can render as tofu (乱码).
- Rare characters outside GB2312 require extending `CJK_EXTRA_CHARS` in the build
  script and regenerating; never fall back to system fonts in the render path.
