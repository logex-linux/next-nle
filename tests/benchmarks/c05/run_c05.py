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

    ``--pressure-expect-silence`` is a narrow, explicit opt-in for the frozen
    MG-only pressure fixture whose origin has no audio inputs. It is only valid
    together with ``--pressure`` and actual reference/candidate media; when
    separate audio inputs are omitted it decodes the muxed stereo streams from
    those media. It proves that both decoded streams are real stereo and
    exactly zero, with count, duration and start-PTS alignment, but declares
    audio sync markers ``not_applicable`` and never certifies marker sync. It
    is not a general silence bypass: the default gate still rejects
    silent/ambiguous audio and real production fixtures still require actual
    markers.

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
import time
import wave

import numpy as np

import c05_compare as c05


# --------------------------------------------------------------------------- #
# Oracle controls
# --------------------------------------------------------------------------- #

def _oracle_asymmetric_pattern(width=64, height=48):
    """Fixed saturated, asymmetric RGB pattern for the encoded negative.

    The left/right colour split and the off-centre high-frequency stripe block
    make the pattern sensitive to chroma phase while remaining deterministic and
    small enough to encode quickly in the oracle run.
    """
    yy, xx = np.mgrid[0:height, 0:width]
    red = np.zeros((height, width), dtype=np.uint8)
    green = np.zeros((height, width), dtype=np.uint8)
    blue = np.zeros((height, width), dtype=np.uint8)

    # Saturated horizontal/vertical split, deliberately not centred chroma.
    red[yy < height // 2] = 255
    green[xx < width // 2] = 255
    blue[(xx + 2 * yy) % 3 == 0] = 255

    # Opaque saturated rectangle on the left.
    x0, x1 = width // 8, width // 2
    y0, y1 = height // 4, height // 4 + height // 2
    red[y0:y1, x0:x1] = 255
    green[y0:y1, x0:x1] = 0
    blue[y0:y1, x0:x1] = 0

    # High-frequency stripes confined to the right, so left-sited chroma and a
    # wrong siting cannot coincidentally reproduce the same residual.
    sx0, sx1 = width // 2, width - width // 8
    sy0, sy1 = height // 8, height - height // 8
    stripe = ((xx[sy0:sy1, sx0:sx1] + 2 * yy[sy0:sy1, sx0:sx1]) % 2) == 0
    red[sy0:sy1, sx0:sx1][stripe] = 0
    green[sy0:sy1, sx0:sx1][stripe] = 255
    blue[sy0:sy1, sx0:sx1][stripe] = 255

    return np.stack([red, green, blue], axis=-1).astype(np.uint8)


def _write_oracle_pcm(path, sample_rate=48000, duration=0.5, shift=0):
    """Write a deterministic, nonperiodic stereo PCM test signal.

    A chirp plus incommensurate partials and deterministic broadband noise
    gives every marker window a unique lag minimum, unlike a periodic 440 Hz
    tone. ``shift`` right-shifts the exact quantized samples by that many frames
    and zero-fills the head, preserving the sample count.
    """
    frames = int(sample_rate * duration)
    rng = np.random.default_rng(20261211)
    t = np.arange(frames) / float(sample_rate)
    left = (
        0.32 * np.sin(2 * np.pi * (173.0 + 37.0 * t) * t)
        + 0.18 * np.sin(2 * np.pi * 311.0 * t + 0.3)
        + 0.10 * rng.standard_normal(frames)
    )
    right = (
        0.28 * np.sin(2 * np.pi * (211.0 + 29.0 * t) * t + 0.7)
        + 0.16 * np.sin(2 * np.pi * 457.0 * t)
        + 0.10 * rng.standard_normal(frames)
    )
    # Explicit transients at the comparator's start/middle/end probe fractions.
    for fraction in (0.1, 0.5, 0.9):
        start = int(frames * fraction)
        width = 120
        idx = np.arange(width) - (width - 1) / 2.0
        pulse = np.exp(-0.5 * (idx / (width / 6.0)) ** 2)
        left[start : start + width] += 0.35 * pulse
        right[start : start + width] -= 0.30 * pulse

    stereo = np.stack([left, right], axis=1)
    peak = max(1e-12, float(np.max(np.abs(stereo))))
    stereo *= min(1.0, 0.90 / peak)
    pcm = np.clip(np.round(stereo * 32767.0), -32768, 32767).astype("<i2")
    if shift:
        shifted = np.zeros_like(pcm)
        shifted[shift:] = pcm[:-shift]
        pcm = shifted
    with wave.open(path, "wb") as fh:
        fh.setnchannels(2)
        fh.setsampwidth(2)
        fh.setframerate(sample_rate)
        fh.writeframes(pcm.tobytes())
    return path


def _oracle_h264_low_bitrate_negative(
    runner, tmpdir, width=64, height=48, frames=3, fps=3, qp=51
):
    """Encode exact Q420 planes with actual libx264 at a high QP.

    The encoder input is the exact reference Q420 plane set, so the decoded raw
    D420 planes are compared directly with Q. No process failure is converted
    into an expected codec negative: the caller reports ``error`` instead.
    """
    pattern = _oracle_asymmetric_pattern(width, height)
    q_planes = c05.make_q420(
        runner, [pattern] * frames, width, height, fps=fps
    )
    raw = b"".join(
        b"".join(
            [
                np.ascontiguousarray(plane["Y"]).tobytes(),
                np.ascontiguousarray(plane["U"]).tobytes(),
                np.ascontiguousarray(plane["V"]).tobytes(),
            ]
        )
        for plane in q_planes
    )
    candidate = os.path.join(tmpdir, "oracle-h264-low-bitrate-qp%d.mkv" % qp)
    argv = [
        "ffmpeg",
        "-y",
        "-v",
        "error",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "yuv420p",
        "-s",
        "%dx%d" % (width, height),
        "-r",
        str(fps),
        "-color_range",
        "tv",
        "-i",
        "-",
        "-pix_fmt",
        "yuv420p",
        "-c:v",
        "libx264",
        "-qp",
        str(qp),
        "-x264-params",
        "colorprim=bt709:transfer=iec61966-2-1:colormatrix=bt709:"
        "chromaloc=left",
        "-color_range",
        "tv",
        "-chroma_sample_location",
        "1",
        candidate,
    ]
    encoded = runner.run(
        argv, stdin=raw, label="oracle:h264-low-bitrate-encode"
    )
    result = {
        "candidate": candidate,
        "width": width,
        "height": height,
        "encodedFrames": frames,
        "encoder": "libx264",
        "qp": qp,
        "encodeExit": encoded.returncode,
        "encodeCommand": " ".join(argv),
        "exactQFrames": len(q_planes),
        "q420Source": "exact make_q420 planes fed to libx264",
    }
    if encoded.returncode != 0:
        result["error"] = "libx264 encode failed (%d): %s" % (
            encoded.returncode,
            encoded.stderr.decode("utf-8", "replace")[-1000:],
        )
        return result

    try:
        meta = c05.probe_video(runner, candidate)
        decoded = [
            frame
            for _, frame in c05.iter_frames(
                runner, candidate, "yuv420p", width, height
            )
        ]
    except Exception as exc:  # noqa: BLE001 - recorded as a process/decode error
        result["error"] = "probe/decode of encoded media failed: %s" % exc
        return result

    signal_ok, signal_problems = c05.validate_signal(meta)
    result.update(
        {
            "decodedFrames": len(decoded),
            "rawD420ComparedToExactQ": bool(len(decoded) == len(q_planes)),
            "signalValid": bool(signal_ok),
            "signalProblems": signal_problems,
            "declaredSignal": {
                "codec": meta.get("codec"),
                "pixFmt": meta.get("pixFmt"),
                "matrix": meta.get("matrix"),
                "primaries": meta.get("primaries"),
                "transfer": meta.get("transfer"),
                "range": meta.get("range"),
                "chromaLocation": meta.get("chromaLocation"),
            },
            "encodedSizeBytes": os.path.getsize(candidate),
        }
    )
    if len(decoded) != len(q_planes):
        result["error"] = (
            "decoded frame count %d != exact Q frames %d"
            % (len(decoded), len(q_planes))
        )
        return result

    per_frame = []
    for index, (q, d) in enumerate(zip(q_planes, decoded)):
        metrics = c05.frame_metrics(q, d, pattern)
        window = c05.window_metrics(metrics["_dy"], metrics["_drgb"])
        public = c05.public_metrics(metrics)
        public["frame"] = index
        public["window"] = {
            "maxMaeY": window["maxMaeY"],
            "maxMaeRGB": window["maxMaeRGB"],
            "maxOutlier": window["maxOutlier"],
            "failingWindows": window["failingWindows"],
            "pass": window["pass"],
        }
        per_frame.append(public)

    max_mae_y = max(frame["maeY"] for frame in per_frame)
    max_mae_rgb = max(frame["maeRGB"] for frame in per_frame)
    max_outlier = max(frame["outlier"] for frame in per_frame)
    max_window_y = max(frame["window"]["maxMaeY"] for frame in per_frame)
    max_window_rgb = max(frame["window"]["maxMaeRGB"] for frame in per_frame)
    max_window_outlier = max(frame["window"]["maxOutlier"] for frame in per_frame)
    window_ok = (
        max_window_y <= c05.MAE_Y_LIMIT
        and max_window_rgb <= c05.MAE_RGB_LIMIT
        and max_window_outlier <= c05.OUTLIER_LIMIT
    )
    quality_gates = {
        "maeY": bool(max_mae_y <= c05.MAE_Y_LIMIT),
        "maeRGB": bool(max_mae_rgb <= c05.MAE_RGB_LIMIT),
        "outlier": bool(max_outlier <= c05.OUTLIER_LIMIT),
        "window": bool(window_ok),
    }
    failing = [name for name, ok in quality_gates.items() if not ok]
    duration_seconds = float(frames) / float(fps)
    bitrate_kbps = (
        os.path.getsize(candidate) * 8.0 / 1000.0 / duration_seconds
        if duration_seconds > 0.0
        else None
    )
    result.update(
        {
            "frames": per_frame,
            "frameCount": len(per_frame),
            "maxMaeY": max_mae_y,
            "maxMaeRGB": max_mae_rgb,
            "maxOutlier": max_outlier,
            "maxWindowMaeY": max_window_y,
            "maxWindowMaeRGB": max_window_rgb,
            "maxWindowOutlier": max_window_outlier,
            "qualityGates": quality_gates,
            "failingQualityGates": failing,
            "qualityViolation": bool(failing),
            "expectedFailEvaluated": bool(failing),
            "encodedBitrateKbps": bitrate_kbps,
        }
    )
    return result


def run_oracle(tmpdir):
    started = time.monotonic()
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

    # 14. Real high-QP libx264 negative. The encoder input is the exact Q420
    # plane set, and the decoded raw D420 planes are compared against it. The
    # expected-fail outcome is only accepted when the signal tags are correct
    # and at least one frozen quality gate actually fails; any process/probe
    # failure is reported as ``error``, never as the expected codec negative.
    encoded_negative = _oracle_h264_low_bitrate_negative(runner, tmpdir)
    if encoded_negative.get("error"):
        h264_status = "error"
        h264_notes = "encoded negative could not be evaluated: %s" % (
            encoded_negative["error"]
        )
    elif not encoded_negative.get("signalValid"):
        h264_status = "error"
        h264_notes = (
            "encoded negative signalling is not correct; this is not an "
            "expected codec negative: %s"
            % encoded_negative.get("signalProblems")
        )
    elif not encoded_negative.get("qualityViolation"):
        h264_status = "pass"
        h264_notes = (
            "actual high-QP libx264 encode did not trip any frozen quality gate; "
            "the expected negative was not observed"
        )
    else:
        h264_status = "fail"
        h264_notes = (
            "actual libx264 high-QP encode of exact Q420 planes: signal tags are "
            "correct and at least one frozen quality gate fails; decoded raw "
            "D420 is compared directly with exact Q420"
        )
    checks.append(
        c05.make_check(
            "h264-low-bitrate-video-fail",
            group="encoded-negative",
            kind="control",
            expect="fail",
            status=h264_status,
            metrics=encoded_negative,
            notes=h264_notes,
        )
    )

    # 15-17. Audio-pass/video-fail pair from one real encoded video and a
    # deterministic nonperiodic PCM signal, plus a whole-window shifted-audio
    # negative using the exact same decoded waveform.
    audio_source = os.path.join(tmpdir, "oracle-nonperiodic-source.wav")
    audio_candidate = os.path.join(tmpdir, "oracle-nonperiodic-aligned.wav")
    audio_shifted = os.path.join(tmpdir, "oracle-nonperiodic-shifted.wav")
    _write_oracle_pcm(audio_source)
    _write_oracle_pcm(audio_candidate)
    shift_samples = 7
    _write_oracle_pcm(audio_shifted, shift=shift_samples)
    ref_audio = c05.decode_audio(runner, audio_source)
    cand_audio = c05.decode_audio(runner, audio_candidate)
    shifted_audio = c05.decode_audio(runner, audio_shifted)
    aligned_gate = c05.audio_gate_channels(ref_audio, cand_audio)
    shifted_gate = c05.audio_gate_channels(ref_audio, shifted_audio)
    aligned_waveform_equal = bool(
        ref_audio.shape == cand_audio.shape
        and np.array_equal(ref_audio, cand_audio)
    )
    video_failing_gates = encoded_negative.get("failingQualityGates") or []
    video_metrics = {
        "encodedMedia": encoded_negative.get("candidate"),
        "signalValid": encoded_negative.get("signalValid"),
        "failingQualityGates": video_failing_gates,
        "qualityViolation": encoded_negative.get("qualityViolation"),
        "maxMaeY": encoded_negative.get("maxMaeY"),
        "maxMaeRGB": encoded_negative.get("maxMaeRGB"),
        "maxOutlier": encoded_negative.get("maxOutlier"),
        "maxWindowMaeY": encoded_negative.get("maxWindowMaeY"),
        "maxWindowMaeRGB": encoded_negative.get("maxWindowMaeRGB"),
        "maxWindowOutlier": encoded_negative.get("maxWindowOutlier"),
    }
    audio_pair_ok = bool(aligned_waveform_equal and aligned_gate["pass"])
    checks.append(
        c05.make_check(
            "audio-pass-video-fail-audio",
            group="encoded-negative",
            kind="control",
            expect="pass",
            status="pass" if audio_pair_ok else "fail",
            metrics={
                "source": audio_source,
                "candidate": audio_candidate,
                "sampleRate": sr,
                "nonperiodicPcm": True,
                "waveformEqual": aligned_waveform_equal,
                **aligned_gate,
                "videoMetrics": video_metrics,
            },
            notes="generated nonperiodic stereo PCM is exactly aligned; the same "
            "actual high-QP encoded video used below fails its quality gates",
        )
    )
    if encoded_negative.get("error"):
        pair_video_status = "error"
        pair_video_notes = "encoded video for the pair could not be evaluated: %s" % (
            encoded_negative["error"]
        )
    elif not encoded_negative.get("signalValid"):
        pair_video_status = "error"
        pair_video_notes = (
            "encoded video signalling is not correct; this is not an expected "
            "codec negative: %s" % encoded_negative.get("signalProblems")
        )
    elif not encoded_negative.get("qualityViolation"):
        pair_video_status = "pass"
        pair_video_notes = (
            "the paired encoded video did not trip a frozen quality gate; the "
            "expected video-fail half was not observed"
        )
    else:
        pair_video_status = "fail"
        pair_video_notes = (
            "same actual high-QP encoded video metrics as the H.264 negative; "
            "audio passes and at least one video quality gate fails"
        )
    checks.append(
        c05.make_check(
            "audio-pass-video-fail-video",
            group="encoded-negative",
            kind="control",
            expect="fail",
            status=pair_video_status,
            metrics={
                "audioPass": bool(aligned_gate["pass"]),
                "audioWaveformEqual": aligned_waveform_equal,
                "sampleRate": sr,
                **video_metrics,
            },
            notes=pair_video_notes,
        )
    )
    tol_samples = 1
    shifted_offsets = [
        offset
        for channel in shifted_gate.get("channels", [])
        for offset in channel.get("offsets", [])
    ]
    all_offsets_beyond = bool(shifted_offsets) and all(
        offset is not None and abs(offset) > tol_samples
        for offset in shifted_offsets
    )
    shifted_check_names = ("count", "offset", "rms", "markers", "signal")
    shifted_checks = {
        name: bool(
            shifted_gate.get("channels")
            and all(
                channel.get("checks", {}).get(name, False)
                for channel in shifted_gate["channels"]
            )
        )
        for name in shifted_check_names
    }
    shifted_count_deltas = [
        channel.get("sampleCountDelta")
        for channel in shifted_gate.get("channels", [])
    ]
    shifted_count_delta = (
        max(abs(delta) for delta in shifted_count_deltas)
        if shifted_count_deltas
        and all(delta is not None for delta in shifted_count_deltas)
        else None
    )
    exact_shift = bool(
        ref_audio.shape == shifted_audio.shape
        and ref_audio.shape[0] >= shift_samples
        and np.array_equal(
            shifted_audio[shift_samples:], ref_audio[:-shift_samples]
        )
        and np.all(shifted_audio[:shift_samples] == 0.0)
    )
    if not exact_shift or shifted_count_delta != 0:
        shifted_status = "error"
        shifted_notes = (
            "shifted-audio fixture is not the exact source waveform shifted by "
            "%d samples; refusing to evaluate it as the expected negative"
            % shift_samples
        )
    elif shifted_gate["pass"]:
        shifted_status = "pass"
        shifted_notes = (
            "whole-window %d-sample shift unexpectedly passed the unchanged "
            "tolerance" % shift_samples
        )
    elif all_offsets_beyond and not shifted_checks["offset"]:
        shifted_status = "fail"
        shifted_notes = (
            "exact real waveform shifted by %d samples across the whole window; "
            "every marker exceeds the unchanged %d-sample tolerance"
            % (shift_samples, tol_samples)
        )
    else:
        shifted_status = "pass"
        shifted_notes = (
            "whole-window shift failed for a reason other than every marker "
            "exceeding the unchanged tolerance"
        )
    checks.append(
        c05.make_check(
            "audio-shifted-whole-window-fail",
            group="audio",
            kind="control",
            expect="fail",
            status=shifted_status,
            metrics={
                "source": audio_source,
                "candidate": audio_shifted,
                "sampleRate": sr,
                "shiftSamples": shift_samples,
                "tolSamples": tol_samples,
                "exactShiftedWaveform": exact_shift,
                "sampleCountDelta": shifted_count_delta,
                "sampleCountDeltas": shifted_count_deltas,
                "allMarkerOffsetsBeyondTolerance": all_offsets_beyond,
                "offsets": shifted_offsets,
                "checks": shifted_checks,
                **shifted_gate,
            },
            notes=shifted_notes,
        )
    )

    result = c05.build_result(checks, runner, versions)
    result["extra"]["runtimeSeconds"] = round(time.monotonic() - started, 3)
    result["extra"]["exitCode"] = 0 if result["summary"]["overallPass"] else 1
    return result


# --------------------------------------------------------------------------- #
# Fixture comparison
# --------------------------------------------------------------------------- #

def parse_indices(text):
    if text is None or text.lower() == "all":
        return None
    return [int(x) for x in text.split(",") if x.strip() != ""]


AUDIO_SYNC_MARKERS_NOT_APPLICABLE = "not_applicable"
PRESSURE_SILENCE_REASON = "no audio expected at frozen MG-only case"
PRESSURE_SILENCE_DECLARATION = (
    AUDIO_SYNC_MARKERS_NOT_APPLICABLE + "/" + PRESSURE_SILENCE_REASON
)


def _int_or_none(value):
    try:
        return int(value)
    except (TypeError, ValueError):
        return None


def _float_or_none(value):
    if value in (None, "N/A"):
        return None
    try:
        return float(value)
    except (TypeError, ValueError):
        return None


def _file_sha256(path):
    digest = hashlib.sha256()
    try:
        with open(path, "rb") as fh:
            for chunk in iter(lambda: fh.read(1024 * 1024), b""):
                digest.update(chunk)
    except OSError:
        return None
    return digest.hexdigest()


def _probe_pressure_audio_origin(runner, path):
    """Probe the actual audio origin needed to prove a frozen silence case.

    The proof intentionally fails closed: codec, stereo channel count, sample
    rate, container tick, start time and positive duration must all be present.
    A missing start PTS/time or duration is recorded as a problem. The one
    explicit exception is WAV, whose sample origin is zero by format
    definition; that implicit zero is recorded as such rather than assumed for
    containers that do carry timing metadata.
    """
    origin = {
        "path": path,
        "available": False,
        "problems": [],
        "codec": None,
        "sampleRate": None,
        "channels": None,
        "timeBase": None,
        "tickSeconds": None,
        "startPts": None,
        "startTime": None,
        "startSeconds": None,
        "durationTs": None,
        "durationSeconds": None,
        "frameCount": None,
        "formatName": None,
        "startPtsImplicit": False,
        "sha256": _file_sha256(path) if path else None,
    }
    if not path:
        origin["problems"].append("audio input path is absent")
        return origin
    if origin["sha256"] is None:
        origin["problems"].append("cannot hash audio input for the proof receipt")
    argv = [
        "ffprobe",
        "-v",
        "error",
        "-select_streams",
        "a:0",
        "-show_entries",
        "stream=index,codec_type,codec_name,sample_rate,channels,time_base,"
        "start_pts,start_time,duration_ts,duration,nb_frames",
        "-show_entries",
        "format=format_name,duration,start_time",
        "-of",
        "json",
        path,
    ]
    proc = runner.run(
        argv, label="probe-silence-origin:" + os.path.basename(path)
    )
    if proc.returncode != 0:
        origin["problems"].append(
            "ffprobe failed (%d) for the audio origin" % proc.returncode
        )
        return origin
    try:
        data = json.loads(proc.stdout.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError) as exc:
        origin["problems"].append("bad ffprobe JSON for the audio origin: %s" % exc)
        return origin
    streams = data.get("streams") or []
    if not streams:
        origin["problems"].append("no audio stream for the expected-silence proof")
        return origin
    stream = streams[0]
    fmt = data.get("format") or {}
    codec = stream.get("codec_name")
    sample_rate = _int_or_none(stream.get("sample_rate"))
    channels = _int_or_none(stream.get("channels"))
    time_base = stream.get("time_base")
    tick = c05.parse_rational(time_base)
    start_pts = _int_or_none(stream.get("start_pts"))
    start_time = _float_or_none(stream.get("start_time"))
    duration_ts = _int_or_none(stream.get("duration_ts"))
    stream_duration = _float_or_none(stream.get("duration"))
    format_duration = _float_or_none(fmt.get("duration"))
    format_name = fmt.get("format_name")

    origin.update(
        {
            "codec": codec,
            "sampleRate": sample_rate,
            "channels": channels,
            "timeBase": time_base,
            "tickSeconds": tick,
            "startPts": start_pts,
            "startTime": start_time,
            "durationTs": duration_ts,
            "frameCount": _int_or_none(stream.get("nb_frames")),
            "formatName": format_name,
        }
    )
    if not codec:
        origin["problems"].append("missing audio codec_name")
    if sample_rate is None or sample_rate <= 0:
        origin["problems"].append("missing/invalid sample_rate %r" % stream.get("sample_rate"))
    if channels != 2:
        origin["problems"].append("audio origin is not real stereo: channels=%r" % channels)
    if tick is None or tick <= 0.0:
        origin["problems"].append("missing/invalid time_base %r" % time_base)
    if start_pts is not None and tick is not None and tick > 0.0:
        origin["startSeconds"] = float(start_pts) * tick
    elif start_time is not None:
        origin["startSeconds"] = start_time
    elif "wav" in str(format_name or "").lower():
        # WAV has no explicit start_pts because its sample origin is defined as
        # zero. Record that as an explicit implicit-zero proof, never as a
        # blanket assumption for containers that do carry timing metadata.
        origin["startSeconds"] = 0.0
        origin["startPtsImplicit"] = True
    if start_pts is None and not origin["startPtsImplicit"]:
        origin["problems"].append(
            "missing start_pts; start-PTS alignment cannot be proved"
        )
    if origin["startSeconds"] is None:
        origin["problems"].append("missing start PTS/time for the audio origin")

    if stream_duration is not None and stream_duration > 0.0:
        origin["durationSeconds"] = stream_duration
    elif duration_ts is not None and tick is not None and tick > 0.0:
        origin["durationSeconds"] = float(duration_ts) * tick
    elif format_duration is not None and format_duration > 0.0:
        origin["durationSeconds"] = format_duration
    if origin["durationSeconds"] is None or origin["durationSeconds"] <= 0.0:
        origin["problems"].append(
            "missing/invalid positive duration for the audio origin"
        )
        origin["durationSeconds"] = None
    origin["available"] = not origin["problems"]
    return origin


def _decode_pressure_silence(runner, path, sample_rate, origin):
    """Decode one actual stereo stream and record exact-zero/length evidence."""
    try:
        audio = c05.decode_audio(runner, path, sample_rate)
    except Exception as exc:  # noqa: BLE001 - recorded as a failed proof input
        return {
            "decoded": False,
            "error": "audio decode failed: %s" % exc,
            "sampleRate": sample_rate,
            "sampleFrames": None,
            "channels": None,
            "stereo": False,
            "samplePoints": 0,
            "exactZero": False,
            "maxAbs": None,
            "rms": None,
            "expectedFramesFromOrigin": None,
            "originalLengthDelta": None,
            "originalLengthOk": False,
        }
    audio = np.asarray(audio, dtype=np.float64)
    frames = int(audio.shape[0]) if audio.ndim == 2 else 0
    channels = int(audio.shape[1]) if audio.ndim == 2 else 0
    points = int(audio.size)
    max_abs = float(np.max(np.abs(audio))) if points else None
    rms = float(np.sqrt(np.mean(np.square(audio)))) if points else None
    exact_zero = bool(points > 0 and np.all(audio == 0.0))
    expected = None
    duration = origin.get("durationSeconds")
    if duration is not None and sample_rate > 0:
        expected = int(round(float(duration) * sample_rate))
    length_delta = abs(frames - expected) if expected is not None else None
    return {
        "decoded": True,
        "error": None,
        "sampleRate": sample_rate,
        "sampleFrames": frames,
        "channels": channels,
        "stereo": bool(channels == 2),
        "samplePoints": points,
        "exactZero": exact_zero,
        "maxAbs": max_abs,
        "rms": rms,
        "expectedFramesFromOrigin": expected,
        "originalLengthDelta": length_delta,
        "originalLengthOk": bool(length_delta is not None and length_delta <= 1),
    }


def _evaluate_pressure_silence(ref_origin, cand_origin, ref_decoded, cand_decoded):
    """Pure expected-silence contract for the frozen MG-only pressure case.

    It proves the two real stereo streams are exactly zero and mutually aligned
    in count, duration and start PTS, while keeping each decoded length equal to
    its own origin duration. It deliberately has no marker-offset check: marker
    sync is not applicable and must never be certified from silence.
    """
    problems = []
    for label, origin in (("source", ref_origin), ("candidate", cand_origin)):
        if not origin.get("available"):
            for problem in origin.get("problems") or ["origin metadata incomplete"]:
                problems.append("%s origin: %s" % (label, problem))
    for label, decoded in (
        ("source", ref_decoded),
        ("candidate", cand_decoded),
    ):
        if not decoded.get("decoded"):
            problems.append("%s decode: %s" % (label, decoded.get("error") or "failed"))

    ticks = [
        origin.get("tickSeconds")
        for origin in (ref_origin, cand_origin)
        if origin.get("tickSeconds") is not None and origin["tickSeconds"] > 0.0
    ]
    max_tick = max(ticks) if len(ticks) == 2 else None
    start_delta = (
        abs(ref_origin["startSeconds"] - cand_origin["startSeconds"])
        if ref_origin.get("startSeconds") is not None
        and cand_origin.get("startSeconds") is not None
        else None
    )
    duration_delta = (
        abs(ref_origin["durationSeconds"] - cand_origin["durationSeconds"])
        if ref_origin.get("durationSeconds") is not None
        and cand_origin.get("durationSeconds") is not None
        else None
    )
    ref_frames = ref_decoded.get("sampleFrames")
    cand_frames = cand_decoded.get("sampleFrames")
    count_delta = (
        abs(int(ref_frames) - int(cand_frames))
        if ref_frames is not None and cand_frames is not None
        else None
    )
    checks = {
        "originMetadata": bool(
            ref_origin.get("available") and cand_origin.get("available")
        ),
        "stereo": bool(
            ref_decoded.get("stereo") and cand_decoded.get("stereo")
        ),
        "exactZero": bool(
            ref_decoded.get("exactZero") and cand_decoded.get("exactZero")
        ),
        "count": bool(count_delta is not None and count_delta <= 1),
        "duration": bool(
            max_tick is not None
            and duration_delta is not None
            and duration_delta <= max_tick + 1e-9
        ),
        "startPts": bool(
            max_tick is not None
            and start_delta is not None
            and start_delta <= max_tick + 1e-9
        ),
        "originalLength": bool(
            ref_decoded.get("originalLengthOk")
            and cand_decoded.get("originalLengthOk")
        ),
    }
    checks["pass"] = bool(all(checks.values()))
    if checks["pass"]:
        reason = None
    else:
        failed = [name for name, ok in checks.items() if not ok and name != "pass"]
        reason = "expected-silence proof failed: %s" % ", ".join(failed)
    return {
        "pass": checks["pass"],
        "checks": checks,
        "problems": problems,
        "reason": reason,
        "maxTickSeconds": max_tick,
        "sampleCountDelta": count_delta,
        "startPtsDeltaSeconds": start_delta,
        "durationDeltaSeconds": duration_delta,
    }


def run_fixture(golden, candidate, kind, indices_text, result_label,
                roi_manifest=None, audio_source=None, audio_candidate=None,
                audio_sample_rate=48000, pressure=False, result_path=None,
                reference_hashes=None, pressure_expect_silence=False):
    runner = c05.Runner()
    checks = []
    extra_meta = {
        "label": result_label,
        "pressure": bool(pressure),
        "pressureExpectSilence": bool(pressure_expect_silence),
    }
    versions = {
        "ffmpeg": runner.tool_version("ffmpeg"),
        "ffprobe": runner.tool_version("ffprobe"),
        "numpy": np.__version__,
        "python": sys.version.split()[0],
    }
    production = kind == "production"
    if pressure and not production:
        raise ValueError("--pressure requires --kind production")
    if pressure_expect_silence and not pressure:
        raise ValueError("--pressure-expect-silence requires --pressure")
    if pressure_expect_silence:
        if bool(audio_source) != bool(audio_candidate):
            raise ValueError(
                "--pressure-expect-silence needs both --audio-source and "
                "--audio-candidate when either is supplied"
            )
        if not audio_source and not audio_candidate:
            # The known MG-only pressure snapshot muxes its stereo zeros into
            # the actual reference/candidate media. Use those real streams
            # rather than inventing silence when no separate audio is supplied.
            audio_source, audio_candidate = golden, candidate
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
        # limit. This is a real expected-fail control, not a historical note: a
        # pass here means the fixture or the frozen limit drifted. Numeric
        # limits are unchanged.
        abs_kind = "control"
        abs_expect = "fail"
        abs_notes = (
            "pressure fixture: absolute D_RGB vs original R is an expected-fail "
            "control for the historical limit; a pass is an unexpected control "
            "result. The paired/window gates still certify"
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
    if pressure_expect_silence:
        try:
            ref_origin = _probe_pressure_audio_origin(runner, audio_source)
            cand_origin = _probe_pressure_audio_origin(runner, audio_candidate)
            ref_decoded = _decode_pressure_silence(
                runner, audio_source, audio_sample_rate, ref_origin
            )
            cand_decoded = _decode_pressure_silence(
                runner, audio_candidate, audio_sample_rate, cand_origin
            )
            silence = _evaluate_pressure_silence(
                ref_origin, cand_origin, ref_decoded, cand_decoded
            )
            audio_check = c05.make_check(
                "audio-drift",
                group="audio",
                kind=kind,
                expect="pass",
                status="pass" if silence["pass"] else "fail",
                metrics={
                    "source": audio_source,
                    "candidate": audio_candidate,
                    "sampleRate": audio_sample_rate,
                    "expectedAudio": "silence",
                    "pressureExpectSilence": True,
                    "audioSyncMarkers": AUDIO_SYNC_MARKERS_NOT_APPLICABLE,
                    "audioSyncMarkersReason": PRESSURE_SILENCE_REASON,
                    "audioSyncMarkersDeclaration": PRESSURE_SILENCE_DECLARATION,
                    "markerSyncCertified": False,
                    "markers": [],
                    "offsets": [],
                    "pass": bool(silence["pass"]),
                    "checks": {**silence["checks"], "markers": False},
                    "problems": silence["problems"],
                    "reason": silence["reason"],
                    "maxTickSeconds": silence["maxTickSeconds"],
                    "sampleCountDelta": silence["sampleCountDelta"],
                    "startPtsDeltaSeconds": silence["startPtsDeltaSeconds"],
                    "durationDeltaSeconds": silence["durationDeltaSeconds"],
                    "sourceProbe": ref_origin,
                    "candidateProbe": cand_origin,
                    "sourceDecoded": ref_decoded,
                    "candidateDecoded": cand_decoded,
                    "proofInputs": {
                        "scope": PRESSURE_SILENCE_REASON,
                        "source": {
                            "path": audio_source,
                            "sha256": ref_origin.get("sha256"),
                            "origin": ref_origin,
                            "decoded": ref_decoded,
                        },
                        "candidate": {
                            "path": audio_candidate,
                            "sha256": cand_origin.get("sha256"),
                            "origin": cand_origin,
                            "decoded": cand_decoded,
                        },
                    },
                },
                notes="frozen MG-only pressure fixture: both actual stereo streams "
                "are proved exact zero with count/duration/start-PTS alignment and "
                "original-length gates. Audio sync markers are not applicable and "
                "are not certified; this is not a general silence bypass",
            )
        except Exception as exc:  # noqa: BLE001 - recorded as a real error
            audio_check = c05.make_check(
                "audio-drift",
                group="audio",
                kind=kind,
                expect="pass",
                status="error",
                metrics={
                    "source": audio_source,
                    "candidate": audio_candidate,
                    "pressureExpectSilence": True,
                    "audioSyncMarkers": AUDIO_SYNC_MARKERS_NOT_APPLICABLE,
                    "audioSyncMarkersReason": PRESSURE_SILENCE_REASON,
                    "markerSyncCertified": False,
                },
                notes="expected-silence proof failed closed: %s" % exc,
            )
        checks.append(audio_check)
    elif audio_source and audio_candidate:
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
                    "pressureExpectSilence": bool(pressure_expect_silence),
                    "audioSyncMarkers": (
                        AUDIO_SYNC_MARKERS_NOT_APPLICABLE
                        if pressure_expect_silence else None
                    ),
                    "audioSyncMarkersReason": (
                        PRESSURE_SILENCE_REASON if pressure_expect_silence else None
                    ),
                    "audioSyncMarkersDeclaration": (
                        PRESSURE_SILENCE_DECLARATION
                        if pressure_expect_silence else None
                    ),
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
        "pressureExpectSilence": bool(pressure_expect_silence),
        "audioSyncMarkers": (
            AUDIO_SYNC_MARKERS_NOT_APPLICABLE if pressure_expect_silence else None
        ),
        "audioSyncMarkersReason": (
            PRESSURE_SILENCE_REASON if pressure_expect_silence else None
        ),
        "audioSyncMarkersDeclaration": (
            PRESSURE_SILENCE_DECLARATION if pressure_expect_silence else None
        ),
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
                       help="declare a full pressure fixture: absolute-RGB is an "
                            "expected-fail control instead of gating; requires "
                            "--kind production and --frames all")
    p_fix.add_argument("--pressure-expect-silence", action="store_true",
                       help="narrow opt-in for the frozen MG-only pressure "
                            "fixture: prove both actual audio inputs are exact-"
                            "zero stereo with count/duration/start-PTS alignment "
                            "while declaring sync markers not applicable. Requires "
                            "--pressure and actual reference/candidate media; when "
                            "separate audio inputs are omitted their muxed stereo "
                            "streams are used. Not a general silence bypass")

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
                pressure_expect_silence=args.pressure_expect_silence,
            )
        except ValueError as exc:
            parser.error(str(exc))
        path = c05.write_result(result, args.result)

    summary = result["summary"]
    print(json.dumps({"result": path, "summary": summary}, indent=2))
    return 0 if summary["overallPass"] else 1


if __name__ == "__main__":
    sys.exit(main())
