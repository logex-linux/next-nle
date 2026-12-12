# C05 delivery comparator

Narrow, dependency-light comparator for the C05 delivery recipe (literal
BT.709 limited colour, paired 4:2:0 residuals, fixed 16x16/stride-8 window
grid, independent colour oracle and negative controls). Python 3 + NumPy +
FFmpeg/FFprobe. No Cargo, no pytest, no network.

The Q420 recipe literal is
`scale=out_color_matrix=bt709:out_range=tv:out_chroma_loc=left:flags=...`.
`out_chroma_loc=left` is explicit and mandatory: FFmpeg's scale default is
`center`, so omitting it silently produces center-sited planes on odd frame
dimensions while the receipt claims the declared C05 left siting.
`test_c05_compare.py::RecipeChromaSitingRegressionTest` pins make_q420 to a
byte-for-byte explicit-left run and requires it to differ from center.

Scope of this directory is deliberately self-contained. Do not add media
fixtures, generated artifacts, or baselines here.

## Files

| file                 | role                                                        |
|----------------------|-------------------------------------------------------------|
| `c05_compare.py`     | library: colour math, metrics, windows, oracle, result schema |
| `run_c05.py`         | CLI: `oracle` (controls) and `fixture` (reference vs candidate) |
| `test_c05_compare.py`| unit + integration tests                                    |
| `test_c06_aac_trim.py`| receipt-based AAC output trailing-trim tests               |

## Run the tests

```sh
python3 -m unittest discover -s tests/benchmarks/c05 -p 'test_*.py' -v
```

Pure-math tests need only NumPy. FFmpeg-dependent oracle/control tests skip
cleanly when `ffmpeg`/`ffprobe` are absent. All tests are deterministic and
self-isolating (temp dirs are created and removed; no repo writes).

## Run the self-contained control suite

```sh
python3 tests/benchmarks/c05/run_c05.py oracle \
    --result /tmp/c06-a07-bench/oracle.json
```

Exit 0 requires every control to match its expected outcome and no errors.

## Compare a reference/candidate pair

```sh
python3 tests/benchmarks/c05/run_c05.py fixture \
    --golden   <reference RGBA/lossless media> \
    --candidate <candidate yuv420p delivery> \
    --kind historical|production \
    --frames 0,1,15,30,45,59 \
    --reference-hashes <independent native-export reference hashes.json> \
    --label  <free-form label> \
    --result <path/to/result.json>
```

`--frames` accepts a comma list or `all`. Keep it to a small sample until the
engine is integrated; `all` over a 60-frame 1080p source is heavy.

`--reference-hashes` is required for `--kind production`. It accepts a JSON
list of SHA-256 frame hashes or an object with a `referenceFrameHashes` /
`frameHashes` list (the native export receipt/log shape). The full decoded FFV1
RGBA sequence is compared frame-by-frame with that external oracle. The golden
file itself is never used as its own hash oracle. Duplicate frames are legal in
real product references; 60/60 distinctness is only a stress diagnostic.

Signal parity compares the candidate against the independently tagged Q420
recipe, not against the original RGBA source (which legitimately reports
`gbr`/`pc`). The source-vs-delivery conflicts are recorded separately and do not
fail parity. Missing candidate tags still fail `signal-metadata`.

Alpha is measured from the delivery's actual decoded RGBA alpha against 255.
The original reference alpha is never reused as the delivery alpha; a
translucent reference therefore does not create a false alpha failure, and an
unmeasured alpha still fails closed.

### Thresholds are frozen

`MAE_Y <= 3`, `MAE_RGB <= 3`, `outlier <= 0.05` (inclusive), alpha MAE `== 0`,
and the same limits on every 16x16/stride-8 window (clipped borders included).
Do not tune per fixture. The window grid gate is reported as pass/fail exactly
as computed; never suppress a failing gate.

### AAC output trailing trim (receipt-based)

AAC delivery files carry encoder priming and padding, so the decoded sample
count can exceed the container `duration_ts` by less than one AAC frame. When
the candidate codec is `aac`, `run_c05.py` builds a timing receipt with
`c05.probe_aac_timing` and applies `c05.plan_aac_trailing_trim` before the audio
drift gate:

* expected samples are converted from `duration_ts` with exact integer
  fractions (non-integral conversions fail closed, never rounded);
* the receipt is trusted only when every packet has integer pts/duration, the
  packet timeline is contiguous, and the final packet end equals `duration_ts`;
* the tail is trimmed at most once, only when the excess is positive, shorter
  than one real AAC frame, and explicit Skip Samples side data proves priming;
* the decision uses only the candidate's own receipt, never a reference
  length, and records the raw decoded count, expected count, signed excess and
  post-trim count;
* missing or inconsistent AAC timing fails the `audio-drift` check closed.

The existing offset/RMS/count caps are unchanged. Pure 440 Hz marker ambiguity
remains a separate open question; the receipt trim does not touch it.

## Minimal reproducible fresh generator

For integration smoke runs, generate a small deterministic source instead of
copying multi-GB A06 media. Fixed flags keep it byte-reproducible. The
canonical smoke pair is **lossless** so the plumbing can be verified green;
add a lossy sample only when you deliberately want to exercise delivery
degradation.

```sh
# 60 frames, 320x192, 60 fps. Deterministic pattern, no external assets.
OUT=/tmp/c05-fresh; rm -rf "$OUT"; mkdir -p "$OUT"

# 1) Reference: RGBA source (opaque) stored losslessly as FFV1 bgra.
ffmpeg -y -v error \
  -f lavfi -i "testsrc2=size=320x192:rate=60:duration=1" \
  -vf "format=bgra" -frames:v 60 \
  -c:v ffv1 "$OUT/golden.mkv"

# 2) Candidate: yuv420p BT.709 limited, left-sited chroma, lossless FFV1.
#    setparams tags primaries/transfer/chroma so signal-metadata passes.
#    out_chroma_loc=left is required: FFmpeg's scale default is center.
ffmpeg -y -v error -i "$OUT/golden.mkv" \
  -vf "scale=out_color_matrix=bt709:out_range=tv:out_chroma_loc=left:flags=accurate_rnd+full_chroma_int+bitexact,setparams=color_primaries=bt709:color_trc=iec61966-2-1:colorspace=bt709:range=tv:chroma_location=left" \
  -pix_fmt yuv420p -c:v ffv1 -frames:v 60 "$OUT/candidate-lossless.mkv"
```

Then:

```sh
python3 tests/benchmarks/c05/run_c05.py fixture \
  --golden "$OUT/golden.mkv" --candidate "$OUT/candidate-lossless.mkv" \
  --kind historical --frames 0,1,15,30,45,59 \
  --label fresh-lossless --result "$OUT/result.json"
```

Verified outcome on this pair: `signal-metadata`, `frame-count-parity`,
`lossless-420-byte-identical`, `paired-mae-*`, `alpha-mae-zero` and the
`window-16x16-stride-8` grid all pass with zero residual. `absolute-rgb` fails
its historical limit because 4:2:0 chroma subsampling moves RGB away from the
original; that is a reported diagnostic, not a certification gate. Run takes
well under a second at this size.

### Optional lossy sample

For a realistic delivery sample, encode the candidate with x264 instead:

```sh
ffmpeg -y -v error -i "$OUT/golden.mkv" \
  -vf "scale=out_color_matrix=bt709:out_range=tv:out_chroma_loc=left:flags=accurate_rnd+full_chroma_int+bitexact" \
  -pix_fmt yuv420p -c:v libx264 -crf 15 -frames:v 60 \
  -x264-params "colorprim=bt709:transfer=iec61966-2-1:colormatrix=bt709" \
  -color_range tv -chroma_sample_location left \
  "$OUT/candidate-h264.mkv"
```

`-x264-params` is required to embed `color_primaries`/`color_trc` in the MKV
stream (plain `-color_primaries`/`-color_trc` flags did not survive the mux in
the tested FFmpeg 8.0.1). Lossy encodes of `testsrc2` legitimately trip the
strict per-window gate (measured: maxMaeY ~5.2, maxMaeRGB ~8.1, outlier ~0.77)
because the 16x16 windows catch hard colour edges. Report that result verbatim;
it is not a generator failure and not something to tune thresholds for.

## Product fixture intake (from Agent B)

Product fixtures arrive from B as a matched pair:

* **golden**: the authoritative reference — lossless FFV1 (bgra/rgba) or other
  pixel-exact media carrying the RGBA source.
* **candidate**: the actual delivery bitstream — `yuv420p`, tagged
  `colorspace=bt709`, `color_range=tv`, `color_primaries=bt709`,
  `color_trc=iec61966-2-1`, `chroma_location=left`, matching frame count and
  geometry.

Feed them with `--kind production`. Only production checks certify the current
tree; historical checks are reported but never counted as a production pass.

Before intake, confirm signalling with `ffprobe` — missing/ambiguous
primaries/transfer blocks certification by design (A07 Decision 1). If B's
bitstream omits `color_primaries`/`color_trc`, the `signal-metadata` check will
fail; that is a real intake defect to fix at the source, not a comparator bug.

## Historical A06 media

The A06 archive under `/tmp/a06-final-gates-*/bench-candidate/` is **read-only**.
Never write into it. Use `--kind historical` and write results under
`/tmp/c06-a07-bench/`. Note: A06 delivery bitstreams carry
`color_primaries`/`color_trc` = unknown, so `signal-metadata` fails for them by
design; the paired residual and window-grid gates still run and are reported
verbatim.

## Disk / load guardrails

* Keep `--frames` to a small sample for 1080p+ sources.
* Write all results and temp media under `/tmp`, never inside the repo.
* `run_c05.py` removes its own Q420 lossless temp dir; verify it is gone after a
  run if disk pressure matters.
* No full benchmark run until the new engine is integrated.
