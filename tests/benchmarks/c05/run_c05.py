#!/usr/bin/env python3
"""Narrow CLI for the C05 delivery comparator.

Subcommands
-----------
``oracle``
    Self-contained control suite: independent BT.709 color-ramp oracle, wrong
    matrix / wrong range expected-fail controls, lossless 4:2:0 zero-residual
    control, single localized block negative (global aggregate passes, local
    window fails), and an equal-sample-count middle-drift audio negative.
    Emits a structured raw result. Controls are never counted as production.

``fixture``
    Runs the full paired comparator on an existing reference/candidate pair.
    The A06 fixtures under ``/tmp/a06-final-gates-*/bench-candidate`` are
    *historical*: they exercise the comparator but do not certify the current
    tree. Results are tagged ``kind=historical`` and never counted as a
    production pass. Product fixtures arrive from B later; feed them here and
    tag with ``--kind production``.

Every external command and its exit code is recorded in the result JSON.
Exit code: 0 when all production checks pass, all controls match their expected
outcome, and no check errored; 1 otherwise.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys

import numpy as np

import c05_compare as c05


# --------------------------------------------------------------------------- #
# Oracle controls
# --------------------------------------------------------------------------- #

def run_oracle(tmpdir):
    runner = c05.Runner()
    checks = []
    versions = {
        "ffmpeg": runner.tool_version("ffmpeg"),
        "ffprobe": runner.tool_version("ffprobe"),
        "numpy": np.__version__,
        "python": sys.version.split()[0],
    }

    # 1-3. Independent color oracle: same literal BT.709 ramp YUV, different tags.
    cases = [
        ("oracle-correct-bt709-tv", "bt709", "tv", "pass"),
        ("oracle-wrong-matrix-bt601", "bt601", "tv", "fail"),
        ("oracle-wrong-range-pc", "bt709", "pc", "fail"),
    ]
    for cid, tag_matrix, tag_range, expect in cases:
        res = c05.color_oracle_case(runner, tmpdir, tag_matrix, tag_range, cid)
        status = "pass" if res["pass"] else "fail"
        checks.append(
            c05.make_check(
                cid,
                group="color-oracle",
                kind="control",
                expect=expect,
                status=status,
                metrics={
                    "maeRGB": res["maeRGB"],
                    "outlier": res["outlier"],
                    "declared": res["declared"],
                    "reconstructedWith": res["reconstructedWith"],
                },
                notes="independent ramp target; wrong signalling must fail even "
                "if paired decoders share the mistake",
            )
        )

    # 4. Lossless 4:2:0 same-planes zero-residual control.
    w, h = 320, 192
    ramp = c05.build_ramp(width=w, height=h)
    q_planes = c05.make_q420(runner, [ramp], w, h, fps=1)
    lossless = os.path.join(tmpdir, "q420-lossless.mkv")
    c05.encode_lossless_yuv420(runner, q_planes, w, h, 1, lossless)
    decoded = list(c05.iter_frames(runner, lossless, "yuv420p", w, h))[0][1]
    plane_equal = all(
        np.array_equal(q_planes[0][k], decoded[k]) for k in ("Y", "U", "V")
    )
    opaque_alpha = np.full((h, w), 255, dtype=np.uint8)
    zero = c05.frame_metrics(decoded, decoded, ramp, alpha=opaque_alpha)
    zero_ok = (
        plane_equal
        and zero["maeY"] == 0.0
        and zero["maeRGB"] == 0.0
        and zero["outlier"] == 0.0
        and zero["alphaMae"] == 0.0
    )
    checks.append(
        c05.make_check(
            "lossless-420-zero-residual",
            group="lossless",
            kind="control",
            expect="pass",
            status="pass" if zero_ok else "fail",
            metrics={
                "planesByteIdentical": bool(plane_equal),
                "maeY": zero["maeY"],
                "maeRGB": zero["maeRGB"],
                "outlier": zero["outlier"],
                "alphaMae": zero["alphaMae"],
            },
            notes="FFV1 yuv420p lossless round-trip must yield zero residual",
        )
    )

    # 4b. Alpha must be measured from RGBA; a transparent reference cannot pass.
    transparent_alpha = np.full((h, w), 128, dtype=np.uint8)
    alpha_bad = c05.frame_metrics(decoded, decoded, ramp, alpha=transparent_alpha)
    checks.append(
        c05.make_check(
            "alpha-transparent-reference-fails",
            group="alpha",
            kind="control",
            expect="fail",
            status="pass" if alpha_bad["pass"] else "fail",
            metrics={
                "alphaMae": alpha_bad["alphaMae"],
                "alphaMeasured": alpha_bad["alphaMeasured"],
                "checks": alpha_bad["checks"],
            },
            notes="decoded alpha=128 must produce a non-zero measured alpha MAE and "
            "fail the frozen alpha gate",
        )
    )
    # 4c. Unmeasured alpha can never certify (no hardcoded pass).
    alpha_missing = c05.frame_metrics(decoded, decoded, ramp)
    checks.append(
        c05.make_check(
            "alpha-unmeasured-cannot-pass",
            group="alpha",
            kind="control",
            expect="fail",
            status="pass" if alpha_missing["pass"] else "fail",
            metrics={
                "alphaMae": alpha_missing["alphaMae"],
                "alphaMeasured": alpha_missing["alphaMeasured"],
                "checks": alpha_missing["checks"],
            },
            notes="without a decoded RGBA alpha plane the alpha gate must not pass",
        )
    )

    # 5-6. Localized degradation: global aggregate passes, local window fails.
    w2, h2 = 256, 256
    base_rgb = c05.build_ramp(width=w2, height=h2)
    # The control delivery is an actual opaque RGBA plane; its decoded alpha is
    # measured, not assumed, so the frozen alpha gate is exercised on real data.
    ref_rgba = np.dstack(
        [base_rgb, np.full((h2, w2), 255, dtype=np.uint8)]
    )
    localized_alpha = ref_rgba[..., 3].copy()
    q2 = c05.make_q420(runner, [base_rgb], w2, h2, fps=1)[0]
    d2 = {k: v.copy() for k, v in q2.items()}
    bx, by, bs = 96, 96, 32
    d2["Y"][by : by + bs, bx : bx + bs] = np.clip(
        d2["Y"][by : by + bs, bx : bx + bs].astype(np.int16) + 50, 0, 255
    ).astype(np.uint8)
    half = bs // 2
    d2["U"][by // 2 : by // 2 + half, bx // 2 : bx // 2 + half] = np.clip(
        d2["U"][by // 2 : by // 2 + half, bx // 2 : bx // 2 + half].astype(np.int16) + 50,
        0,
        255,
    ).astype(np.uint8)
    d2["V"][by // 2 : by // 2 + half, bx // 2 : bx // 2 + half] = np.clip(
        d2["V"][by // 2 : by // 2 + half, bx // 2 : bx // 2 + half].astype(np.int16) + 50,
        0,
        255,
    ).astype(np.uint8)
    m = c05.frame_metrics(
        q2, d2, base_rgb, alpha=localized_alpha
    )
    win = c05.window_metrics(m["_dy"], m["_drgb"])
    checks.append(
        c05.make_check(
            "localized-block-global-pass",
            group="localized",
            kind="control",
            expect="pass",
            status="pass" if m["pass"] else "fail",
            metrics={
                "maeY": m["maeY"],
                "maeRGB": m["maeRGB"],
                "outlier": m["outlier"],
                "alphaMae": m["alphaMae"],
                "alphaMeasured": m["alphaMeasured"],
            },
            notes="single 32x32 block; whole-frame aggregate stays inside limits; "
            "alpha is measured from the actual decoded opaque RGBA plane",
        )
    )
    checks.append(
        c05.make_check(
            "localized-block-local-fail",
            group="localized",
            kind="control",
            expect="fail",
            status="pass" if win["pass"] else "fail",
            metrics={
                "maxMaeY": win["maxMaeY"],
                "maxMaeRGB": win["maxMaeRGB"],
                "maxOutlier": win["maxOutlier"],
                "failingWindows": win["failingWindows"],
                "failures": win["failures"][:3],
                "block": {"x": bx, "y": by, "size": bs},
            },
            notes="16x16/stride-8 grid must catch the localized block",
        )
    )

    # 7-8. Audio gate: aligned pass control and equal-sample-count mid-drift fail.
    sr = 48000
    t = np.arange(int(sr * 0.5)) / sr
    ref = np.sin(2 * np.pi * 440 * t) * 0.5
    n = len(ref)
    for frac in (0.1, 0.5, 0.9):  # markers at the comparator's probe fractions
        start = int(n * frac)
        ref[start : start + 50] += 0.2
    aligned = ref.copy()
    gate_ok = c05.audio_gate(ref, aligned, sample_rate=sr)
    checks.append(
        c05.make_check(
            "audio-aligned-pass",
            group="audio",
            kind="control",
            expect="pass",
            status="pass" if gate_ok["pass"] else "fail",
            metrics=gate_ok,
            notes="identical audio must satisfy count/offset/RMS gates",
        )
    )
    drifted = ref.copy()
    mid = int(0.5 * len(ref))
    seg = 2000
    drifted[mid : mid + seg] = ref[mid + 5 : mid + seg + 5]
    gate_bad = c05.audio_gate(ref, drifted, sample_rate=sr)
    checks.append(
        c05.make_check(
            "audio-equal-count-mid-drift",
            group="audio",
            kind="control",
            expect="fail",
            status="pass" if gate_bad["pass"] else "fail",
            metrics=gate_bad,
            notes="equal sample count, middle-only 5-sample drift must fail the "
            "mid marker offset gate as a real signal check",
        )
    )

    # 9-11. Audio negatives that used to pass for the wrong reason.
    empty_gate = c05.audio_gate(np.zeros(0), np.zeros(0), sample_rate=sr)
    checks.append(
        c05.make_check(
            "audio-empty-rejected",
            group="audio",
            kind="control",
            expect="fail",
            status="pass" if empty_gate["pass"] else "fail",
            metrics={k: v for k, v in empty_gate.items() if k != "markers"},
            notes="empty audio has no measurable drift and must fail",
        )
    )
    silent_gate = c05.audio_gate(np.zeros(sr // 2), np.zeros(sr // 2), sample_rate=sr)
    checks.append(
        c05.make_check(
            "audio-silent-tie-rejected",
            group="audio",
            kind="control",
            expect="fail",
            status="pass" if silent_gate["pass"] else "fail",
            metrics={k: v for k, v in silent_gate.items() if k != "markers"},
            notes="stable zero signal ties every lag; it must not certify",
        )
    )
    # A periodic tone has no identifiable marker transients: a lag search can
    # align it by periodicity alone, so it is not a valid "markers absent"
    # control. Instead declare probe windows that fall entirely outside the
    # reference stream. There are no valid windows to measure and the gate must
    # fail closed rather than forge a pass from the periodic alignment.
    tone = np.sin(2 * np.pi * 440 * t) * 0.5
    absent_markers = (1.5, 1.75, 2.0)
    absent_windows = c05.audio_marker_windows(
        tone, markers=absent_markers, sample_rate=sr
    )
    no_valid_windows = all(w["lo"] >= w["hi"] for w in absent_windows)
    no_marker_gate = c05.audio_gate(
        tone, tone.copy(), sample_rate=sr, markers=absent_markers
    )
    marker_absence_confirmed = (
        no_valid_windows
        and not no_marker_gate["pass"]
        and not no_marker_gate["checks"]["markers"]
    )
    checks.append(
        c05.make_check(
            "audio-markers-unavailable-rejected",
            group="audio",
            kind="control",
            expect="fail",
            status="fail" if marker_absence_confirmed else "pass",
            metrics={
                "markerWindows": absent_windows,
                "noValidWindows": no_valid_windows,
                "checks": no_marker_gate["checks"],
                "pass": no_marker_gate["pass"],
                "reason": no_marker_gate["reason"],
                "offsets": no_marker_gate["offsets"],
                "markers": no_marker_gate["markers"],
            },
            notes="predeclared marker windows outside the stream contain no valid "
            "samples; the gate must reject rather than certify a periodic tone",
        )
    )

    return c05.build_result(checks, runner, versions)


# --------------------------------------------------------------------------- #
# Fixture comparison
# --------------------------------------------------------------------------- #

def parse_indices(text):
    if text is None or text.lower() == "all":
        return None
    return [int(x) for x in text.split(",") if x.strip() != ""]


def run_fixture(golden, candidate, kind, indices_text, result_label,
                roi_manifest=None, audio_source=None, audio_candidate=None,
                audio_sample_rate=48000, pressure=False, result_path=None,
                reference_hashes=None):
    runner = c05.Runner()
    checks = []
    extra_meta = {"label": result_label, "pressure": bool(pressure)}
    versions = {
        "ffmpeg": runner.tool_version("ffmpeg"),
        "ffprobe": runner.tool_version("ffprobe"),
        "numpy": np.__version__,
        "python": sys.version.split()[0],
    }
    production = kind == "production"
    if pressure and not production:
        raise ValueError("--pressure requires --kind production")
    requested_indices = parse_indices(indices_text)
    # Production certification is never allowed to sample: decode every frame.
    indices = None if production else requested_indices
    if pressure and indices is not None:
        raise ValueError("--pressure requires a full fixture (--frames all)")

    gmeta = c05.probe_video(runner, golden)
    cmeta = c05.probe_video(runner, candidate)
    width, height = gmeta["width"], gmeta["height"]
    fps = gmeta["frameRate"]
    try:
        fps_int = int(str(fps).split("/")[0])
    except (ValueError, AttributeError):
        fps_int = 60

    # Explicit independent reference hashes. A production reference cannot be
    # certified by hashing the same golden file and comparing it to itself.
    expected_hashes = None
    hash_problems = []
    hash_source = {}
    if reference_hashes:
        expected_hashes, hash_problems, hash_source = c05.load_reference_hashes(
            reference_hashes
        )
        if os.path.realpath(reference_hashes) in {
            os.path.realpath(golden), os.path.realpath(candidate)
        }:
            hash_problems.append(
                "reference-hashes file is the golden/candidate media itself; "
                "a same-file hash is not an independent oracle"
            )
    elif production:
        hash_problems = ["no independent reference-hashes file supplied"]

    def snapshot(extra_extra=None):
        """Write the receipt-so-far so long runs stay observable incrementally."""
        if not result_path:
            return
        extra = dict(extra_meta)
        if extra_extra:
            extra.update(extra_extra)
        c05.write_result(
            c05.build_result(checks, runner, versions, extra=extra), result_path
        )

    # Signal metadata: candidate completeness plus reference/candidate conflicts.
    sig_ok, sig_problems = c05.validate_signal(cmeta)
    checks.append(
        c05.make_check(
            "signal-metadata",
            group="signal",
            kind=kind,
            expect="pass",
            status="pass" if sig_ok else "fail",
            metrics={"declared": cmeta, "problems": sig_problems},
            notes="missing/ambiguous/incompatible signalling blocks certification",
        )
    )
    # Frame count parity.
    count_ok = gmeta["frameCount"] == cmeta["frameCount"]
    checks.append(
        c05.make_check(
            "frame-count-parity",
            group="timing",
            kind=kind,
            expect="pass",
            status="pass" if count_ok else "fail",
            metrics={
                "reference": gmeta["frameCount"],
                "candidate": cmeta["frameCount"],
            },
        )
    )

    # Actual PTS parity within one real container tick, not just frame counts.
    ref_times = c05.probe_frame_times(runner, golden)
    cand_times = c05.probe_frame_times(runner, candidate)
    pts = c05.pts_parity(
        ref_times,
        cand_times,
        c05.parse_rational(gmeta.get("timeBase")),
        c05.parse_rational(cmeta.get("timeBase")),
    )
    checks.append(
        c05.make_check(
            "pts-within-tick",
            group="timing",
            kind=kind,
            expect="pass",
            status="pass" if pts["pass"] else "fail",
            metrics=pts,
            notes="ordered frame PTS must agree within the actual container tick",
        )
    )

    snapshot()

    if (gmeta["width"], gmeta["height"]) != (cmeta["width"], cmeta["height"]):
        checks.append(
            c05.make_check(
                "geometry-parity",
                group="timing",
                kind=kind,
                expect="pass",
                status="fail",
                metrics={"reference": [width, height], "candidate": [cmeta["width"], cmeta["height"]]},
            )
        )
        return c05.build_result(checks, runner, versions, extra={"label": result_label})

    # Decode reference frames as opaque-black RGB. For an FFV1 reference, hash
    # every decoded straight-RGBA frame to make the 60/60 pairing auditable.
    ref_frames = {}
    ref_hashes = []
    ffv1_full_decode = gmeta["codec"] == "ffv1" and indices is None
    for idx, frame in c05.iter_frames(runner, golden, "rgba", width, height, indices):
        rgba = frame["RGBA"]
        ref_frames[idx] = c05.opaque_black(rgba)
        if ffv1_full_decode:
            ref_hashes.append(hashlib.sha256(rgba.tobytes()).hexdigest())
    order = sorted(ref_frames.keys())

    decoded_ordered = order == list(range(gmeta["frameCount"]))
    decoded_full = len(ref_hashes) == gmeta["frameCount"]
    distinct_hashes = len(set(ref_hashes))
    distinct_ok = bool(ref_hashes) and distinct_hashes == len(ref_hashes)
    hash_mismatches = []
    if expected_hashes is not None:
        for index in range(min(len(ref_hashes), len(expected_hashes))):
            if ref_hashes[index] != expected_hashes[index]:
                hash_mismatches.append(
                    {
                        "frame": index,
                        "decoded": ref_hashes[index],
                        "expected": expected_hashes[index],
                    }
                )
    hash_sequence_equal = (
        expected_hashes is not None
        and len(ref_hashes) == len(expected_hashes)
        and not hash_mismatches
    )
    combined_decoded = (
        hashlib.sha256("".join(ref_hashes).encode("ascii")).hexdigest()
        if ref_hashes
        else None
    )
    combined_expected = (
        hashlib.sha256("".join(expected_hashes).encode("ascii")).hexdigest()
        if expected_hashes
        else None
    )
    hash_metrics = {
        "decodedFrames": len(ref_hashes),
        "frameCount": gmeta["frameCount"],
        "ordered": decoded_ordered,
        "distinctFrames": distinct_hashes,
        "duplicateFrames": len(ref_hashes) - distinct_hashes,
        "fullDistinctSequence": bool(distinct_ok),
        "referenceHashesProvided": expected_hashes is not None,
        "hashesIndependent": bool(
            expected_hashes is not None and not hash_problems
        ),
        "referenceHashCount": len(expected_hashes) if expected_hashes is not None else None,
        "referenceHashesSource": hash_source,
        "referenceHashProblems": hash_problems,
        "hashMatchCount": (
            len(ref_hashes) - len(hash_mismatches)
            if expected_hashes is not None and len(ref_hashes) == len(expected_hashes)
            else 0
        ),
        "hashMismatchCount": len(hash_mismatches),
        "hashSequenceEqual": bool(hash_sequence_equal),
        "mismatches": hash_mismatches[:8],
        "firstHash": ref_hashes[0] if ref_hashes else None,
        "lastHash": ref_hashes[-1] if ref_hashes else None,
        "combinedHash": combined_decoded,
        "combinedExpectedHash": combined_expected,
    }

    if production and gmeta["codec"] != "ffv1":
        checks.append(
            c05.make_check(
                "ffv1-rgba-full-decode",
                group="lossless",
                kind="production",
                expect="pass",
                status="fail",
                metrics={"referenceCodec": gmeta["codec"], **hash_metrics},
                notes="production reference must be lossless FFV1 so the "
                "full straight-RGBA sequence can be certified",
            )
        )
    elif ffv1_full_decode:
        # Decode proof only. A production reference additionally needs an
        # explicit independent hash sequence; duplicates are legal for real
        # 17-frame products and are not by themselves a failure.
        if expected_hashes is not None:
            ffv1_ok = decoded_full and decoded_ordered and hash_sequence_equal
            ffv1_notes = (
                "all FFV1 frames decoded as straight RGBA and the full sequence "
                "matches the explicit independent reference hashes"
            )
        else:
            ffv1_ok = decoded_full and decoded_ordered and not production
            ffv1_notes = (
                "all FFV1 frames decoded as straight RGBA; 60/60 distinctness "
                "is a stress diagnostic, not a product hash oracle. Production "
                "requires explicit independent reference hashes."
            )
        checks.append(
            c05.make_check(
                "ffv1-rgba-full-decode",
                group="lossless",
                kind=kind,
                expect="pass",
                status="pass" if ffv1_ok else "fail",
                metrics=hash_metrics,
                command="ffmpeg -v error -i %s -f rawvideo -pix_fmt rgba -" % golden,
                notes=ffv1_notes,
            )
        )

    if production or expected_hashes is not None:
        hash_ok = (
            bool(expected_hashes is not None)
            and not hash_problems
            and decoded_full
            and decoded_ordered
            and hash_sequence_equal
        )
        checks.append(
            c05.make_check(
                "reference-hash-sequence",
                group="lossless",
                kind="production" if production else "historical",
                expect="pass",
                status="pass" if hash_ok else "fail",
                metrics={
                    "source": reference_hashes,
                    "sourceInfo": hash_source,
                    "problems": hash_problems,
                    "expectedFrames": len(expected_hashes) if expected_hashes is not None else None,
                    "decodedFrames": len(ref_hashes),
                    "frameCount": gmeta["frameCount"],
                    "hashMatchCount": hash_metrics["hashMatchCount"],
                    "hashMismatchCount": len(hash_mismatches),
                    "hashSequenceEqual": bool(hash_sequence_equal),
                    "mismatches": hash_mismatches[:8],
                    "combinedDecodedHash": combined_decoded,
                    "combinedExpectedHash": combined_expected,
                    "sameFileAsReference": bool(
                        reference_hashes
                        and os.path.realpath(reference_hashes) == os.path.realpath(golden)
                    ),
                    "sameFileAsCandidate": bool(
                        reference_hashes
                        and os.path.realpath(reference_hashes) == os.path.realpath(candidate)
                    ),
                },
                notes="full decoded FFV1 RGBA sequence compared against an "
                "explicit independent native-export reference hash sequence",
            )
        )

    coverage_ok = (
        len(order) == gmeta["frameCount"]
        and order == list(range(gmeta["frameCount"]))
    )
    checks.append(
        c05.make_check(
            "all-frames-coverage",
            group="timing",
            kind=kind,
            expect="pass",
            status="pass" if coverage_ok else "fail",
            metrics={
                "requested": requested_indices,
                "decoded": len(order),
                "frameCount": gmeta["frameCount"],
                "productionForcedAll": bool(production and requested_indices is not None),
            },
            notes="production requires every frame; sampled runs remain "
            "historical diagnostics only",
        )
    )

    # Build Q420 once with the fixed recipe, store losslessly, confirm byte parity.
    rgb_list = [ref_frames[i] for i in order]
    q_planes = c05.make_q420(runner, rgb_list, width, height, fps=fps_int)
    q_lossless = os.path.join(c05.make_tempdir("c05-q-"), "q420.mkv")
    c05.encode_lossless_yuv420(
        runner, q_planes, width, height, fps_int, q_lossless, tag_signal=True
    )
    q_decoded = [p for _, p in c05.iter_frames(runner, q_lossless, "yuv420p", width, height)]
    byte_equal = all(
        all(np.array_equal(q_planes[i][k], q_decoded[i][k]) for k in ("Y", "U", "V"))
        for i in range(len(order))
    )
    checks.append(
        c05.make_check(
            "lossless-420-byte-identical",
            group="lossless",
            kind="control",
            expect="pass",
            status="pass" if byte_equal else "fail",
            metrics={"frames": len(order), "byteIdentical": bool(byte_equal)},
            notes="lossless FFV1 reference planes must decode byte-identical",
        )
    )
    # Signal parity is measured against the independently tagged Q420 recipe,
    # not against the original RGBA source (which is legitimately gbr/pc).
    qmeta = c05.probe_video(runner, q_lossless)
    q_sig_ok, q_sig_problems = c05.validate_signal(qmeta)
    q_conflicts = c05.signal_conflicts(qmeta, cmeta)
    source_conflicts = c05.signal_conflicts(gmeta, cmeta)
    parity_ok = q_sig_ok and not q_conflicts
    checks.append(
        c05.make_check(
            "signal-metadata-parity",
            group="signal",
            kind=kind,
            expect="pass",
            status="pass" if parity_ok else "fail",
            metrics={
                "reference": qmeta,
                "candidate": cmeta,
                "source": gmeta,
                "q420Problems": q_sig_problems,
                "conflicts": q_conflicts,
                "sourceConflicts": source_conflicts,
                "sourceConflictsExpected": bool(
                    source_conflicts
                    and (gmeta.get("pixFmt") != "yuv420p"
                         or c05._matrix_key(gmeta.get("matrix")) == "gbr")
                ),
            },
            notes="candidate signalling is compared with the independently "
            "tagged Q420 recipe; the RGBA source gbr/pc tags are recorded "
            "separately and are not a delivery parity oracle",
        )
    )
    q_by_idx = {idx: q_decoded[k] for k, idx in enumerate(order)}
    snapshot({"decodedFrames": len(order)})

    # Decode candidate planes at the same indices.
    d_by_idx = {}
    for idx, frame in c05.iter_frames(runner, candidate, "yuv420p", width, height, indices):
        d_by_idx[idx] = frame
    # Measure the delivery's actual decoded RGBA alpha. The reference R is
    # opaque after black-compositing, so alpha MAE is |D_alpha - 255|. Never
    # reuse the original (possibly translucent) reference alpha here.
    d_alpha_by_idx = {}
    for idx, frame in c05.iter_frames(runner, candidate, "rgba", width, height, indices):
        d_alpha_by_idx[idx] = frame["RGBA"][..., 3].copy()
    if sorted(d_by_idx.keys()) != order:
        checks.append(
            c05.make_check(
                "sample-alignment",
                group="timing",
                kind=kind,
                expect="pass",
                status="fail",
                metrics={"reference": order, "candidate": sorted(d_by_idx.keys())},
            )
        )
        c05.cleanup(os.path.dirname(q_lossless))
        return c05.build_result(checks, runner, versions, extra={"label": result_label})

    # Semantic ROI manifest: required for production, optional historical diagnostic.
    rois = []
    roi_problems = []
    if roi_manifest:
        rois, roi_problems = c05.load_roi_manifest(
            roi_manifest, width, height, gmeta["frameCount"]
        )
    if production:
        manifest_ok = bool(rois) and not roi_problems
        checks.append(
            c05.make_check(
                "semantic-roi-manifest",
                group="roi",
                kind="production",
                expect="pass",
                status="pass" if manifest_ok else "fail",
                metrics={
                    "path": roi_manifest,
                    "roiCount": len(rois),
                    "rois": rois,
                    "problems": roi_problems,
                },
                notes="production requires a valid predeclared semantic ROI manifest",
            )
        )
    elif roi_manifest:
        checks.append(
            c05.make_check(
                "semantic-roi-manifest",
                group="roi",
                kind="historical",
                expect="pass",
                status="pass" if (rois and not roi_problems) else "fail",
                metrics={
                    "path": roi_manifest,
                    "roiCount": len(rois),
                    "rois": rois,
                    "problems": roi_problems,
                },
                notes="historical ROI diagnostic",
            )
        )

    # Reconstruction signalling: honour the candidate's declared matrix/range.
    matrix = c05._matrix_key(cmeta["matrix"]) or "bt709"
    range_ = c05._range_key(cmeta["range"]) or "tv"

    per_frame = []
    roi_results = []
    worst_win = {"maxMaeY": -1.0, "maxMaeRGB": -1.0, "maxOutlier": -1.0}
    worst_win_frame = None
    worst_tile = None
    for idx in order:
        m = c05.frame_metrics(
            q_by_idx[idx],
            d_by_idx[idx],
            ref_frames[idx],
            matrix=matrix,
            range_=range_,
            alpha=d_alpha_by_idx.get(idx),
        )
        win = c05.window_metrics(m["_dy"], m["_drgb"])
        pub = c05.public_metrics(m)
        pub["frame"] = idx
        pub["window"] = {
            "maxMaeY": win["maxMaeY"],
            "maxMaeRGB": win["maxMaeRGB"],
            "maxOutlier": win["maxOutlier"],
            "failingWindows": win["failingWindows"],
            "pass": win["pass"],
        }
        per_frame.append(pub)
        if win["maxMaeY"] > worst_win["maxMaeY"]:
            worst_win_frame = idx
            if win["failures"]:
                worst_tile = win["failures"][0]
        worst_win["maxMaeY"] = max(worst_win["maxMaeY"], win["maxMaeY"])
        worst_win["maxMaeRGB"] = max(worst_win["maxMaeRGB"], win["maxMaeRGB"])
        worst_win["maxOutlier"] = max(worst_win["maxOutlier"], win["maxOutlier"])
        for roi in rois:
            if roi.get("frame") is not None and roi["frame"] != idx:
                continue
            rr = c05.region_metrics(
                m["_dy"], m["_drgb"], roi, alpha_dev=m["_alphaDev"]
            )
            rr["frame"] = idx
            roi_results.append(rr)

    max_mae_y = max(f["maeY"] for f in per_frame)
    max_mae_rgb = max(f["maeRGB"] for f in per_frame)
    max_outlier = max(f["outlier"] for f in per_frame)
    alpha_values = [f["alphaMae"] for f in per_frame if f["alphaMae"] is not None]
    max_alpha = max(alpha_values) if len(alpha_values) == len(per_frame) else None
    alpha_measured_all = len(alpha_values) == len(per_frame) and bool(per_frame)
    min_psnr = min(f["psnr"] for f in per_frame)
    abs_mae_mean = float(np.mean([f["absMae"] for f in per_frame]))
    abs_mae_max = max(f["absMae"] for f in per_frame)
    abs_outlier_max = max(f["absOutlier"] for f in per_frame)
    baseline_max = max(f["baselineMae"] for f in per_frame)

    common = {"label": result_label, "sampleFrames": order, "codec": cmeta["codec"]}

    checks.append(
        c05.make_check(
            "paired-mae-y",
            group="residual",
            kind=kind,
            expect="pass",
            status="pass" if max_mae_y <= c05.MAE_Y_LIMIT else "fail",
            metrics={"maxMaeY": max_mae_y, "limit": c05.MAE_Y_LIMIT},
        )
    )
    checks.append(
        c05.make_check(
            "paired-mae-rgb",
            group="residual",
            kind=kind,
            expect="pass",
            status="pass" if max_mae_rgb <= c05.MAE_RGB_LIMIT else "fail",
            metrics={"maxMaeRGB": max_mae_rgb, "limit": c05.MAE_RGB_LIMIT},
        )
    )
    checks.append(
        c05.make_check(
            "paired-outlier",
            group="residual",
            kind=kind,
            expect="pass",
            status="pass" if max_outlier <= c05.OUTLIER_LIMIT else "fail",
            metrics={"maxOutlier": max_outlier, "limit": c05.OUTLIER_LIMIT},
        )
    )
    checks.append(
        c05.make_check(
            "alpha-mae-zero",
            group="residual",
            kind=kind,
            expect="pass",
            status="pass"
            if (alpha_measured_all and max_alpha <= c05.ALPHA_MAE_LIMIT)
            else "fail",
            metrics={
                "maxAlphaMae": max_alpha,
                "alphaMeasuredFrames": len(alpha_values),
                "frameCount": len(per_frame),
                "alphaMeasured": bool(alpha_measured_all),
                "maxAlphaDeviation": max(
                    (f["alphaMaxDeviation"] for f in per_frame
                     if f["alphaMaxDeviation"] is not None),
                    default=None,
                ),
                "minAlphaOpaqueFraction": min(
                    (f["alphaOpaqueFraction"] for f in per_frame
                     if f["alphaOpaqueFraction"] is not None),
                    default=None,
                ),
                "alphaSource": "decoded candidate RGBA",
                "referenceCompositeAlpha": 255,
                "candidateAlphaDecodedFrames": len(d_alpha_by_idx),
            },
            notes="alpha MAE measured from the delivery's actual decoded RGBA "
            "alpha (|D_alpha-255|), not from the original translucent reference",
        )
    )
    win_ok = (
        worst_win["maxMaeY"] <= c05.MAE_Y_LIMIT
        and worst_win["maxMaeRGB"] <= c05.MAE_RGB_LIMIT
        and worst_win["maxOutlier"] <= c05.OUTLIER_LIMIT
    )
    checks.append(
        c05.make_check(
            "window-16x16-stride-8",
            group="window",
            kind=kind,
            expect="pass",
            status="pass" if win_ok else "fail",
            metrics={
                "maxMaeY": worst_win["maxMaeY"],
                "maxMaeRGB": worst_win["maxMaeRGB"],
                "maxOutlier": worst_win["maxOutlier"],
                "worstFrame": worst_win_frame,
                "worstTile": worst_tile,
                "size": c05.WINDOW_SIZE,
                "stride": c05.WINDOW_STRIDE,
            },
        )
    )
    abs_ok = (
        abs_mae_max <= c05.ABS_MAE_HISTORICAL_LIMIT
        and abs_outlier_max <= c05.ABS_OUTLIER_HISTORICAL_LIMIT
    )
    if pressure:
        # An explicit pressure fixture is a deliberately degraded delivery: the
        # absolute D_RGB-vs-original loss is expected to exceed the historical
        # limit. Record that expected outcome instead of gating the tree.
        abs_kind = "historical"
        abs_expect = "fail"
        abs_notes = (
            "pressure fixture: absolute D_RGB vs original R is expected to exceed "
            "the historical limit and is recorded as an expected failure; the "
            "paired/window gates still certify"
        )
    elif production:
        # Real production scenes must keep absolute RGB within the historical
        # limit; this metric affects the exit code.
        abs_kind = "production"
        abs_expect = "pass"
        abs_notes = (
            "absolute D_RGB vs original R; real production scenes must stay "
            "within the historical limit and this gates the exit code"
        )
    else:
        abs_kind = "historical"
        abs_expect = "pass"
        abs_notes = (
            "historical A06 diagnostic: absolute D_RGB vs original R reported "
            "with its historical limit; does not certify the current tree"
        )
    checks.append(
        c05.make_check(
            "absolute-rgb",
            group="absolute",
            kind=abs_kind,
            expect=abs_expect,
            status="pass" if abs_ok else "fail",
            metrics={
                "absMaeMean": abs_mae_mean,
                "absMaeMax": abs_mae_max,
                "absOutlierMax": abs_outlier_max,
                "baselineMaeMax": baseline_max,
                "minPsnr": min_psnr,
                "maeLimit": c05.ABS_MAE_HISTORICAL_LIMIT,
                "outlierLimit": c05.ABS_OUTLIER_HISTORICAL_LIMIT,
                "pressure": bool(pressure),
                "affectsExit": bool(production and not pressure),
                "expectedOutcome": abs_expect,
                "expectedFailConfirmed": (not abs_ok) if pressure else None,
            },
            notes=abs_notes,
        )
    )
    snapshot({"absoluteMeasured": abs_ok})

    # Semantic ROI residual/window results. A missing manifest cannot pass.
    if rois:
        roi_ok = all(r["pass"] for r in roi_results)
        failing = [r for r in roi_results if not r["pass"]]
        checks.append(
            c05.make_check(
                "semantic-roi-residual",
                group="roi",
                kind=kind,
                expect="pass",
                status="pass" if roi_ok else "fail",
                metrics={
                    "roiCount": len(rois),
                    "evaluated": len(roi_results),
                    "failing": len(failing),
                    "failures": failing[:8],
                    "maxMaeY": max((r.get("maeY", 0.0) for r in roi_results), default=None),
                    "maxMaeRGB": max((r.get("maeRGB", 0.0) for r in roi_results), default=None),
                    "maxOutlier": max((r.get("outlier", 0.0) for r in roi_results), default=None),
                },
                notes="same frozen residual and window limits applied to every "
                "predeclared semantic ROI",
            )
        )
    elif production:
        checks.append(
            c05.make_check(
                "semantic-roi-residual",
                group="roi",
                kind="production",
                expect="pass",
                status="fail",
                metrics={},
                notes="no valid semantic ROIs; required ROI verification is absent",
            )
        )

    # Shared-clock audio drift measurement. Production cannot pass without it.
    if audio_source and audio_candidate:
        try:
            ref_probe = c05.probe_audio(runner, audio_source)
            cand_probe = c05.probe_audio(runner, audio_candidate)
            metadata_ok = ref_probe["available"] and cand_probe["available"]
            if not metadata_ok:
                audio_check = c05.make_check(
                    "audio-drift",
                    group="audio",
                    kind=kind,
                    expect="pass",
                    status="fail",
                    metrics={
                        "source": audio_source,
                        "candidate": audio_candidate,
                        "sampleRate": audio_sample_rate,
                        "sourceProbe": ref_probe,
                        "candidateProbe": cand_probe,
                    },
                    notes="audio timed metadata (stream time base / positive "
                    "duration) is unavailable; drift cannot be certified",
                )
                checks.append(audio_check)
                c05.cleanup(os.path.dirname(q_lossless))
                extra = {
                    **common,
                    "frames": per_frame,
                    "roiResults": roi_results,
                    "pts": pts,
                    "requestedFrames": requested_indices,
                    "productionForcedAll": bool(production and requested_indices is not None),
                    "pressure": bool(pressure),
                }
                return c05.build_result(checks, runner, versions, extra=extra)
            ref_audio = c05.decode_audio(runner, audio_source, audio_sample_rate)
            cand_audio = c05.decode_audio(runner, audio_candidate, audio_sample_rate)
            # AAC outputs carry encoder priming and padding. Derive one trailing
            # trim from the candidate's own container receipt (never from the
            # reference length) and fail closed if that evidence is missing or
            # inconsistent.
            aac_trim = None
            if cand_probe.get("codec") == c05.AAC_CODEC:
                aac_timing = c05.probe_aac_timing(runner, audio_candidate)
                aac_trim = c05.plan_aac_trailing_trim(aac_timing, len(cand_audio))
            if aac_trim is not None and not aac_trim["valid"]:
                audio_check = c05.make_check(
                    "audio-drift",
                    group="audio",
                    kind=kind,
                    expect="pass",
                    status="fail",
                    metrics={
                        "source": audio_source,
                        "candidate": audio_candidate,
                        "sampleRate": audio_sample_rate,
                        "sourceProbe": ref_probe,
                        "candidateProbe": cand_probe,
                        "aacTiming": aac_trim["receipt"],
                        "aacTrim": aac_trim,
                    },
                    notes="AAC output timing evidence is missing or inconsistent; "
                    "the receipt-based trailing trim cannot be verified, failing "
                    "closed",
                )
            else:
                if aac_trim is not None:
                    cand_audio = cand_audio[: aac_trim["postTrimFrames"]]
                audio = c05.audio_gate_channels(ref_audio, cand_audio, audio_sample_rate)
                audio_ok = audio["pass"]
                audio_check = c05.make_check(
                    "audio-drift",
                    group="audio",
                    kind=kind,
                    expect="pass",
                    status="pass" if audio_ok else "fail",
                    metrics={
                        "source": audio_source,
                        "candidate": audio_candidate,
                        "sampleRate": audio_sample_rate,
                        "sourceProbe": ref_probe,
                        "candidateProbe": cand_probe,
                        "aacTrim": aac_trim,
                        **audio,
                    },
                    notes="shared-clock start/middle/end offset, per-channel RMS and "
                    "total sample-count gates; empty audio, silent ties and missing "
                    "markers fail. AAC output is trimmed once at the tail only when "
                    "its receipt proves priming and a sub-frame excess",
                )
        except Exception as exc:  # noqa: BLE001 - recorded as a real error
            audio_check = c05.make_check(
                "audio-drift",
                group="audio",
                kind=kind,
                expect="pass",
                status="error",
                metrics={"source": audio_source, "candidate": audio_candidate},
                notes="audio decode/measurement failed: %s" % exc,
            )
        checks.append(audio_check)
    elif production:
        checks.append(
            c05.make_check(
                "audio-drift",
                group="audio",
                kind="production",
                expect="pass",
                status="fail",
                metrics={"source": audio_source, "candidate": audio_candidate},
                notes="required shared-clock source/candidate audio inputs are absent; "
                "audio drift cannot be certified",
            )
        )

    snapshot({"framesEvaluated": len(per_frame)})
    c05.cleanup(os.path.dirname(q_lossless))
    extra = {
        **common,
        "frames": per_frame,
        "roiResults": roi_results,
        "pts": pts,
        "requestedFrames": requested_indices,
        "productionForcedAll": bool(production and requested_indices is not None),
        "pressure": bool(pressure),
    }
    return c05.build_result(checks, runner, versions, extra=extra)


# --------------------------------------------------------------------------- #
# Entry point
# --------------------------------------------------------------------------- #

def main(argv=None):
    parser = argparse.ArgumentParser(description="C05 delivery comparator")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_oracle = sub.add_parser("oracle", help="run self-contained control suite")
    p_oracle.add_argument("--result", required=True, help="path for structured JSON result")

    p_fix = sub.add_parser("fixture", help="compare reference vs candidate media")
    p_fix.add_argument("--golden", required=True, help="reference RGBA/lossless media")
    p_fix.add_argument("--candidate", required=True, help="candidate 4:2:0 delivery media")
    p_fix.add_argument("--result", required=True, help="path for structured JSON result")
    p_fix.add_argument("--kind", default="historical",
                       choices=["historical", "production"],
                       help="tag: historical A06 media vs production product fixture")
    p_fix.add_argument("--frames", default="0,1,15,30,45,59",
                       help="comma frame indices or 'all'; production always decodes all")
    p_fix.add_argument("--label", default=None, help="free-form label for the receipt")
    p_fix.add_argument("--reference-hashes", default=None,
                       help="explicit independent JSON reference frame hash "
                            "sequence (required for production)")
    p_fix.add_argument("--roi-manifest", default=None,
                       help="predeclared semantic ROI manifest (required for production)")
    p_fix.add_argument("--audio-source", default=None,
                       help="shared-clock source audio file (required for production)")
    p_fix.add_argument("--audio-candidate", default=None,
                       help="shared-clock candidate audio file (required for production)")
    p_fix.add_argument("--audio-sample-rate", type=int, default=48000,
                       help="shared decode sample rate for the audio drift gate")
    p_fix.add_argument("--pressure", action="store_true",
                       help="declare a full pressure fixture: absolute-RGB is "
                            "recorded as an expected failure instead of gating; "
                            "requires --kind production and --frames all")

    args = parser.parse_args(argv)
    if args.cmd == "oracle":
        result = run_oracle(c05.make_tempdir("c05-oracle-"))
        path = c05.write_result(result, args.result)
    else:
        try:
            result = run_fixture(
                args.golden, args.candidate, args.kind, args.frames,
                args.label or os.path.basename(args.candidate),
                roi_manifest=args.roi_manifest,
                audio_source=args.audio_source,
                audio_candidate=args.audio_candidate,
                audio_sample_rate=args.audio_sample_rate,
                pressure=args.pressure,
                result_path=args.result,
                reference_hashes=args.reference_hashes,
            )
        except ValueError as exc:
            parser.error(str(exc))
        path = c05.write_result(result, args.result)

    summary = result["summary"]
    print(json.dumps({"result": path, "summary": summary}, indent=2))
    return 0 if summary["overallPass"] else 1


if __name__ == "__main__":
    sys.exit(main())
