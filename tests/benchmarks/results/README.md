# M1 release benchmark — 2026-12-08

Raw receipt: `m1-macos-aarch64.json`. Measured on Apple M2, 8 logical CPUs, 16 GiB RAM, macOS 14.5, Rust 1.100.1. This is one release run, not a cross-machine performance guarantee. No samples or outliers were removed.

| Measurement | Samples | p50 ms | p95 ms | p99 ms |
| --- | ---: | ---: | ---: | ---: |
| CLI process-cold embedded health RPC | 30 | 1.743292 | 3.718250 | 173.261750 |
| MCP process-cold initialize + EOF/exit | 30 | 2.002334 | 4.111917 | 176.261292 |
| Resident Unix Socket health RPC | 200 | 0.034792 | 0.048375 | 0.053125 |
| 100-command atomic batch, core only | 100 | 4.825708 | 5.109583 | 5.211958 |
| 100-command atomic batch, complete IPC | 100 | 6.469333 | 6.652583 | 6.721708 |
| 1920×1080 / 60 fps MG reference frame | 120 | 10.521042 | 10.882166 | 11.050833 |
| 64×36 mixed cold/warm seek | 90 | 0.005417 | 0.061166 | 78.669541 |

Cold measurements include process spawn, response and successful exit; OS file caches were not flushed. RPC/batch measurements discard 10 explicit warm-up calls. The first-process tail remains in the reported cold p99/max. The frame sample is a deterministic transparent MG-only composition, not a complex 1080p footage playback/GUI benchmark.

- 60-frame 1080p FFV1 MG bake: **2777.736833 ms**; raw **497,664,000 B**, encoded **64,889,551 B**, ratio **7.669401×**.
- 60-frame reference export: **3.59938775 s**, **16.669502 fps**; all **60/60 decoded FFV1 frame hashes equal** the exported reference hashes. This does not meet a 60 fps export-throughput claim.
- Separate small 64×36 preferred-alpha bake selected `hevc_videotoolbox`; the proxy selected `h264_videotoolbox`. No general HEVC-alpha throughput, encoded pixel parity or delivery-codec performance claim follows from these selections.
- Parent-process peak RSS: **151,781,376 B (144.75 MiB)**. Parent FD sampled peak: **12**, sampled every 20 ms over **16.604831 s**. Not a hard FD maximum, aggregate child-process peak or long-duration soak result.
- Real ffprobe was unavailable: probe used the explicitly labelled **FFmpeg diagnostic degraded** backend. Whisper accuracy, semantic subject detection and long-hour soak were not run.

## macOS-only scope

This remains the historical M1 macOS measurement, not a new performance run. Unsupported-platform checks have been retired; current platform cleanup gates are recorded separately in `macos-only-verification.json`. The measured timings and hashes are unchanged.

## Reproduce

Use a normal Rust toolchain with all dependencies in the canonical root lockfile, plus configured FFmpeg. Every benchmark run requires a **new, nonexistent** project directory.

```sh
cargo build -p nle-bridge --release --bins --locked
NLE_BENCH_BIN_DIR=/absolute/cargo-target/release \
  cargo run -p nle-bridge --release --bin bench_perf --locked -- /tmp/new-nle-benchmark
cargo test --workspace --release --locked \
  --features nle-media/external-tools,nle-bridge/external-tools,next-nle-desktop/external-tools \
  -- --test-threads=1
```

The run generates source/proxy media, canonical RGBA/encoded caches, PNG, lossless export and its JSON receipt outside the repository. Only the receipt and `tests/golden/m1-mg-frame.png` are committed. The obsolete isolated lockfile/mirror helper was removed; acceptance uses root `Cargo.lock`, never an isolated substitute.

The bootstrap toolchain initially warned that strip-debug `rust-objcopy` could not locate `libLLVM.dylib`; the optimized benchmark still exited 0. Subsequent release test builds succeeded with `DYLD_LIBRARY_PATH` set to the existing toolchain `lib` directory, without altering repository compiler settings.
