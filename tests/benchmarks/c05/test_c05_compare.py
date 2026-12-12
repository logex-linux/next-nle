"""Narrow tests for the C05 comparator library.

Run:  python3 -m unittest discover -s tests/benchmarks/c05 -v

Pure-math tests need only NumPy. FFmpeg-dependent oracle/control tests are
skipped cleanly when the tools are absent.
"""

from __future__ import annotations

import json
import os
import shutil
import sys
import unittest

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import c05_compare as c05  # noqa: E402
import run_c05 as cli  # noqa: E402


def have_ffmpeg():
    return shutil.which("ffmpeg") is not None and shutil.which("ffprobe") is not None


class ColorMathTest(unittest.TestCase):
    def test_literal_forward_inverse_roundtrip(self):
        ramp = c05.build_ramp(width=64, height=32)
        yuv = c05.rgb_to_yuv(ramp, matrix="bt709", range_="tv")
        planes = {
            "Y": yuv[..., 0],
            "U": yuv[..., 1],
            "V": yuv[..., 2],
        }
        back = c05.planes_to_rgb(planes, matrix="bt709", range_="tv", subsampled=False)
        diff = np.abs(back.astype(np.int16) - ramp.astype(np.int16))
        self.assertLessEqual(float(diff.mean()), c05.MAE_RGB_LIMIT)
        self.assertLessEqual(float((diff.max(-1) > c05.OUTLIER_THRESHOLD).mean()),
                             c05.OUTLIER_LIMIT)

    def test_bt709_coefficients_are_literal(self):
        # Pure white -> Y=235, Cb=Cr=128 (limited BT.709).
        white = np.full((1, 1, 3), 255, dtype=np.uint8)
        yuv = c05.rgb_to_yuv(white)
        self.assertEqual(int(yuv[0, 0, 0]), 235)
        self.assertEqual(int(yuv[0, 0, 1]), 128)
        self.assertEqual(int(yuv[0, 0, 2]), 128)
        # Pure black -> Y=16.
        black = np.zeros((1, 1, 3), dtype=np.uint8)
        self.assertEqual(int(c05.rgb_to_yuv(black)[0, 0, 0]), 16)

    def test_opaque_black_formula(self):
        rgba = np.array([[[200, 100, 50, 128]]], dtype=np.uint8)
        rgb = c05.opaque_black(rgba)
        expected = int(np.floor((200 * 128 + 127) / 255))
        self.assertEqual(int(rgb[0, 0, 0]), expected)
        # Opaque input passes through unchanged.
        rgba_opaque = np.array([[[200, 100, 50, 255]]], dtype=np.uint8)
        self.assertTrue(np.array_equal(c05.opaque_black(rgba_opaque)[0, 0], [200, 100, 50]))

    def test_wrong_matrix_diverges(self):
        ramp = c05.build_ramp(width=64, height=32)
        yuv = c05.rgb_to_yuv(ramp, matrix="bt709", range_="tv")
        planes = {"Y": yuv[..., 0], "U": yuv[..., 1], "V": yuv[..., 2]}
        wrong = c05.planes_to_rgb(planes, matrix="bt601", range_="tv", subsampled=False)
        diff = np.abs(wrong.astype(np.int16) - ramp.astype(np.int16)).astype(np.float64)
        mae = float(diff.mean())
        outlier = float((diff.max(-1) > c05.OUTLIER_THRESHOLD).mean())
        self.assertGreater(mae, c05.MAE_RGB_LIMIT)
        self.assertGreater(outlier, c05.OUTLIER_LIMIT)

    def test_wrong_range_diverges(self):
        ramp = c05.build_ramp(width=64, height=32)
        yuv = c05.rgb_to_yuv(ramp, matrix="bt709", range_="tv")
        planes = {"Y": yuv[..., 0], "U": yuv[..., 1], "V": yuv[..., 2]}
        wrong = c05.planes_to_rgb(planes, matrix="bt709", range_="pc", subsampled=False)
        diff = np.abs(wrong.astype(np.int16) - ramp.astype(np.int16)).astype(np.float64)
        self.assertGreater(float(diff.mean()), c05.MAE_RGB_LIMIT)


class ThresholdTest(unittest.TestCase):
    def test_inclusive_limits(self):
        ok = c05.residual_checks(3.0, 3.0, 0.05, 0.0)
        self.assertTrue(all(ok.values()), ok)
        over = c05.residual_checks(3.0001, 3.0, 0.05, 0.0)
        self.assertFalse(over["maeY"])
        over2 = c05.residual_checks(3.0, 3.0, 0.0501, 0.0)
        self.assertFalse(over2["outlier"])
        over3 = c05.residual_checks(3.0, 3.0, 0.05, 0.01)
        self.assertFalse(over3["alpha"])

    def test_window_mae_boundary_inclusive(self):
        # 16x16 window all at exactly 3.0 must pass; 3.001 must fail.
        for value, expect_pass in [(3.0, True), (3.001, False)]:
            dy = np.zeros((16, 16), dtype=np.float64)
            dy[:] = value
            drgb = np.zeros((16, 16, 3), dtype=np.float64)
            win = c05.window_metrics(dy, drgb)
            self.assertEqual(win["pass"], expect_pass, value)


class IntegralWindowTest(unittest.TestCase):
    def test_integral_matches_naive(self):
        rng = np.random.default_rng(1234)
        h, w = 40, 56
        dy = rng.random((h, w)) * 20
        drgb = rng.random((h, w, 3)) * 20
        win = c05.window_metrics(dy, drgb, size=16, stride=8)
        ys = c05._window_positions(h, 16, 8)
        xs = c05._window_positions(w, 16, 8)
        naive_max_y = 0.0
        naive_max_rgb = 0.0
        for y in ys:
            for x in xs:
                by = dy[y : y + 16, x : x + 16]
                br = drgb[y : y + 16, x : x + 16]
                naive_max_y = max(naive_max_y, float(by.mean()))
                naive_max_rgb = max(naive_max_rgb, float(br.sum() / (3.0 * 256.0)))
        self.assertAlmostEqual(win["maxMaeY"], naive_max_y, places=9)
        self.assertAlmostEqual(win["maxMaeRGB"], naive_max_rgb, places=9)

    def test_border_windows_are_covered(self):
        # A frame whose only high-residual region touches the bottom-right edge.
        h, w = 30, 34
        dy = np.zeros((h, w))
        dy[h - 3 : h, w - 3 : w] = 100.0
        drgb = np.zeros((h, w, 3))
        win = c05.window_metrics(dy, drgb, size=16, stride=8)
        ys = c05._window_positions(h, 16, 8)
        xs = c05._window_positions(w, 16, 8)
        self.assertIn(h - 16, ys)
        self.assertIn(w - 16, xs)
        self.assertFalse(win["pass"])
        self.assertTrue(any(f["x"] == w - 16 and f["y"] == h - 16 for f in win["failures"]))


class FrameMetricsTest(unittest.TestCase):
    def _planes(self, rgb):
        yuv = c05.rgb_to_yuv(rgb, matrix="bt709", range_="tv")
        h, w = rgb.shape[:2]
        return {
            "Y": yuv[..., 0],
            "U": yuv[0::2, 0::2, 1],
            "V": yuv[0::2, 0::2, 2],
        }

    def test_zero_residual(self):
        rgb = c05.build_ramp(width=64, height=48)
        planes = self._planes(rgb)
        alpha = np.full(rgb.shape[:2], 255, dtype=np.uint8)
        m = c05.frame_metrics(planes, planes, rgb, alpha=alpha)
        self.assertEqual(m["maeY"], 0.0)
        self.assertEqual(m["maeRGB"], 0.0)
        self.assertEqual(m["outlier"], 0.0)
        self.assertEqual(m["alphaMae"], 0.0)
        self.assertTrue(m["alphaMeasured"])
        self.assertEqual(m["alphaMaxDeviation"], 0.0)
        self.assertTrue(m["pass"])

    def test_unmeasured_alpha_never_passes(self):
        rgb = c05.build_ramp(width=64, height=48)
        planes = self._planes(rgb)
        m = c05.frame_metrics(planes, planes, rgb)
        self.assertIsNone(m["alphaMae"])
        self.assertFalse(m["alphaMeasured"])
        self.assertFalse(m["checks"]["alpha"])
        self.assertFalse(m["pass"])

    def test_transparent_alpha_is_measured_not_assumed(self):
        rgb = c05.build_ramp(width=64, height=48)
        planes = self._planes(rgb)
        alpha = np.full(rgb.shape[:2], 128, dtype=np.uint8)
        m = c05.frame_metrics(planes, planes, rgb, alpha=alpha)
        self.assertAlmostEqual(m["alphaMae"], 127.0)
        self.assertFalse(m["checks"]["alpha"])
        self.assertFalse(m["pass"])

    def test_absolute_rgb_is_reported(self):
        rgb = c05.build_ramp(width=64, height=48)
        planes = self._planes(rgb)
        m = c05.frame_metrics(planes, planes, rgb)
        # Paired residual is zero but absolute vs the original ramp is not.
        self.assertGreaterEqual(m["absMae"], 0.0)
        self.assertIn("absOutlier", m)
        self.assertIn("psnr", m)


class AudioGateTest(unittest.TestCase):
    def _ref(self):
        sr = 48000
        t = np.arange(int(sr * 0.4)) / sr
        ref = np.sin(2 * np.pi * 440 * t) * 0.5
        n = len(ref)
        for frac in (0.1, 0.5, 0.9):
            start = int(n * frac)
            ref[start : start + 40] += 0.2
        return sr, ref

    def test_aligned_passes(self):
        sr, ref = self._ref()
        gate = c05.audio_gate(ref, ref.copy(), sample_rate=sr)
        self.assertTrue(gate["pass"], gate)
        self.assertEqual(gate["sampleCountDelta"], 0)
        self.assertTrue(all(o == 0 for o in gate["offsets"]))

    def test_equal_count_mid_drift_fails(self):
        sr, ref = self._ref()
        drifted = ref.copy()
        mid = int(0.5 * len(ref))
        lo, hi = mid - 2000, mid + 2000
        drifted[lo + 5 : hi + 5] = ref[lo:hi]
        gate = c05.audio_gate(ref, drifted, sample_rate=sr)
        self.assertFalse(gate["pass"])
        self.assertEqual(gate["sampleCountDelta"], 0)  # equal sample count
        self.assertGreater(abs(gate["offsets"][1]), 1)  # middle marker offset


class LocalizedBlockTest(unittest.TestCase):
    def test_global_pass_local_fail(self):
        rgb = c05.build_ramp(width=256, height=256)
        yuv = c05.rgb_to_yuv(rgb, matrix="bt709", range_="tv")
        q = {
            "Y": yuv[..., 0].copy(),
            "U": yuv[0::2, 0::2, 1].copy(),
            "V": yuv[0::2, 0::2, 2].copy(),
        }
        d = {k: v.copy() for k, v in q.items()}
        bx, by, bs = 96, 96, 32
        d["Y"][by : by + bs, bx : bx + bs] = np.clip(
            d["Y"][by : by + bs, bx : bx + bs].astype(np.int16) + 50, 0, 255
        ).astype(np.uint8)
        alpha = np.full((256, 256), 255, dtype=np.uint8)
        m = c05.frame_metrics(q, d, rgb, alpha=alpha)
        self.assertTrue(m["pass"], "whole-frame aggregate should still pass")
        win = c05.window_metrics(m["_dy"], m["_drgb"])
        self.assertFalse(win["pass"], "local window must catch the block")
        self.assertGreater(win["maxMaeY"], c05.MAE_Y_LIMIT)


class SignalValidationTest(unittest.TestCase):
    """A07 Decision 1: certification needs explicit, compatible signalling."""

    def _meta(self, **over):
        meta = {
            "matrix": "bt709",
            "range": "tv",
            "primaries": "bt709",
            "transfer": "iec61966-2-1",
            "pixFmt": "yuv420p",
            "chromaLocation": "left",
        }
        meta.update(over)
        return meta

    def test_complete_bt709_tv_signal_passes(self):
        ok, problems = c05.validate_signal(self._meta())
        self.assertTrue(ok, problems)
        self.assertEqual(problems, [])

    def test_missing_primaries_and_transfer_are_reported(self):
        ok, problems = c05.validate_signal(self._meta(primaries=None, transfer=None))
        self.assertFalse(ok)
        self.assertTrue(any("primaries" in p for p in problems), problems)
        self.assertTrue(any("transfer" in p for p in problems), problems)

    def test_wrong_pixfmt_and_chroma_location_fail(self):
        ok, problems = c05.validate_signal(
            self._meta(pixFmt="yuv444p", chromaLocation="center")
        )
        self.assertFalse(ok)
        self.assertTrue(any("pix_fmt" in p for p in problems), problems)
        self.assertTrue(any("chroma_location" in p for p in problems), problems)

    def test_alias_keys_normalize(self):
        self.assertEqual(c05._matrix_key("SMPTE170M"), "bt601")
        self.assertEqual(c05._matrix_key("bt709m"), "bt709")
        self.assertIsNone(c05._matrix_key("unknown"))
        self.assertEqual(c05._range_key("limited"), "tv")
        self.assertEqual(c05._range_key("jpeg"), "pc")
        self.assertIsNone(c05._range_key(None))


class FramingTest(unittest.TestCase):
    def test_frame_size_matches_split_roundtrip_yuv420p(self):
        w, h = 8, 6
        rng = np.random.default_rng(7)
        y = rng.integers(0, 256, (h, w), dtype=np.uint8)
        u = rng.integers(0, 256, (h // 2, w // 2), dtype=np.uint8)
        v = rng.integers(0, 256, (h // 2, w // 2), dtype=np.uint8)
        buf = y.tobytes() + u.tobytes() + v.tobytes()
        self.assertEqual(c05.frame_size("yuv420p", w, h), len(buf))
        planes = c05.split_frame(buf, "yuv420p", w, h)
        for name, expect in (("Y", y), ("U", u), ("V", v)):
            self.assertTrue(np.array_equal(planes[name], expect), name)

    def test_rgb24_split_roundtrip(self):
        w, h = 5, 4
        rgb = np.arange(w * h * 3, dtype=np.uint8).reshape(h, w, 3)
        got = c05.split_frame(rgb.tobytes(), "rgb24", w, h)
        self.assertTrue(np.array_equal(got["RGB"], rgb))

    def test_unsupported_pixfmt_raises(self):
        with self.assertRaises(ValueError):
            c05.frame_size("nv12", 4, 4)


class WindowPositionTest(unittest.TestCase):
    def test_positions_cover_borders(self):
        self.assertEqual(c05._window_positions(10, 16, 8), [0])  # smaller than window
        self.assertEqual(c05._window_positions(16, 16, 8), [0])
        self.assertEqual(c05._window_positions(20, 16, 8), [0, 4])  # clipped tail
        self.assertEqual(c05._window_positions(30, 16, 8), [0, 8, 14])

    def test_failure_list_is_capped(self):
        dy = np.full((64, 64), 100.0)
        drgb = np.zeros((64, 64, 3))
        win = c05.window_metrics(dy, drgb)
        self.assertFalse(win["pass"])
        self.assertGreater(win["failingWindows"], 8)
        self.assertEqual(len(win["failures"]), 8)  # capped sample, not exhaustive


class OpaqueBlackTest(unittest.TestCase):
    def test_zero_alpha_becomes_black(self):
        rgba = np.array([[[200, 100, 50, 0]]], dtype=np.uint8)
        self.assertTrue(np.array_equal(c05.opaque_black(rgba)[0, 0], [0, 0, 0]))

    def test_alpha_compositing_uses_rounding_constant(self):
        rgba = np.array([[[10, 20, 30, 64]]], dtype=np.uint8)
        got = c05.opaque_black(rgba)[0, 0]
        expect = [int(np.floor((c * 64 + 127) / 255)) for c in (10, 20, 30)]
        self.assertEqual(got.tolist(), expect)


class ColorMathErrorTest(unittest.TestCase):
    def test_invalid_range_raises(self):
        with self.assertRaises(ValueError):
            c05.rgb_to_yuv(np.zeros((1, 1, 3), np.uint8), range_="weird")

    def test_chroma_shape_mismatch_raises(self):
        planes = {
            "Y": np.zeros((4, 4), np.uint8),
            "U": np.zeros((2, 2), np.uint8),
            "V": np.zeros((2, 2), np.uint8),
        }
        with self.assertRaises(ValueError):
            c05.planes_to_rgb(planes, subsampled=False)


class AudioGateHardeningTest(unittest.TestCase):
    def test_empty_audio_fails(self):
        gate = c05.audio_gate(np.zeros(0), np.zeros(0))
        self.assertFalse(gate["pass"])
        self.assertFalse(gate["checks"]["count"])
        self.assertEqual(gate["reason"], "empty audio stream")

    def test_one_side_empty_fails(self):
        gate = c05.audio_gate(np.zeros(1000), np.zeros(0))
        self.assertFalse(gate["pass"])
        self.assertEqual(gate["reason"], "empty audio stream")

    def test_silent_reference_tie_fails(self):
        sr = 48000
        gate = c05.audio_gate(np.zeros(sr // 2), np.zeros(sr // 2), sample_rate=sr)
        self.assertFalse(gate["pass"])
        self.assertFalse(gate["checks"]["signal"])
        self.assertIn("silent", gate["reason"])

    def test_constant_reference_tie_fails(self):
        sr = 48000
        flat = np.full(sr // 2, 0.25)
        gate = c05.audio_gate(flat, flat.copy(), sample_rate=sr)
        self.assertFalse(gate["pass"])
        self.assertFalse(gate["checks"]["markers"])
        self.assertIn("tie", gate["reason"])

    def test_steady_tone_probes_are_usable(self):
        sr = 48000
        t = np.arange(sr // 2) / sr
        tone = np.sin(2 * np.pi * 440 * t) * 0.5
        gate = c05.audio_gate(tone, tone.copy(), sample_rate=sr)
        self.assertTrue(gate["checks"]["markers"], gate)
        self.assertTrue(gate["pass"], gate)

    def test_out_of_range_marker_windows_fail_closed(self):
        # A periodic tone can be aligned by periodicity, so it cannot prove
        # that marker windows are valid. Predeclared windows that fall entirely
        # outside the stream have no samples to measure and must be rejected.
        sr = 48000
        t = np.arange(sr // 2) / sr
        tone = np.sin(2 * np.pi * 440 * t) * 0.5
        markers = (1.5, 1.75, 2.0)
        windows = c05.audio_marker_windows(tone, markers=markers, sample_rate=sr)
        self.assertTrue(windows)
        self.assertTrue(all(w["lo"] >= w["hi"] for w in windows), windows)
        gate = c05.audio_gate(
            tone, tone.copy(), sample_rate=sr, markers=markers
        )
        self.assertFalse(gate["pass"], gate)
        self.assertFalse(gate["checks"]["markers"], gate)
        self.assertTrue(
            all(not m["available"] and m["samples"] == 0 for m in gate["markers"]),
            gate["markers"],
        )
        self.assertIn("markers", gate["reason"])

    def test_empty_channels_fail(self):
        gate = c05.audio_gate_channels(np.zeros((0, 2)), np.zeros((0, 2)))
        self.assertFalse(gate["pass"])
        self.assertEqual(gate["channelCount"], 0)
        self.assertEqual(gate["reason"], "empty audio stream")

    def test_channel_count_mismatch_fails(self):
        sr = 48000
        t = np.arange(sr // 10) / sr
        mono = np.sin(2 * np.pi * 440 * t) * 0.5
        stereo = np.stack([mono, mono], axis=1)
        gate = c05.audio_gate_channels(stereo, mono)
        self.assertFalse(gate["pass"])
        self.assertFalse(gate["channelCountEqual"])


class AudioGateNegativeTest(unittest.TestCase):
    def _ref(self):
        sr = 48000
        t = np.arange(int(sr * 0.2)) / sr
        return sr, np.sin(2 * np.pi * 440 * t) * 0.5

    def test_sample_count_mismatch_fails(self):
        sr, ref = self._ref()
        gate = c05.audio_gate(ref, ref[:-2], sample_rate=sr)
        self.assertFalse(gate["pass"])
        self.assertEqual(gate["sampleCountDelta"], 2)
        self.assertFalse(gate["checks"]["count"])

    def test_rms_mismatch_fails(self):
        sr, ref = self._ref()
        gate = c05.audio_gate(ref, ref * 0.5, sample_rate=sr)
        self.assertFalse(gate["pass"])
        self.assertFalse(gate["checks"]["rms"])
        self.assertGreater(gate["rmsDelta"], 0.05)


class SummaryPolicyTest(unittest.TestCase):
    """Lock the receipt policy: historical failures are reported but never
    certify, controls must match expectation, errors always fail overall."""

    def test_historical_failure_does_not_fail_overall(self):
        checks = [
            c05.make_check("p", "g", "production", "pass", "pass"),
            c05.make_check("h", "g", "historical", "pass", "fail"),
        ]
        summ = c05.summarize(checks)
        self.assertEqual(summ["historical"], {"total": 1, "passed": 0, "failed": 1})
        self.assertTrue(summ["overallPass"])

    def test_unexpected_control_fails_overall(self):
        checks = [c05.make_check("c", "g", "control", "fail", "pass")]
        summ = c05.summarize(checks)
        self.assertEqual(summ["controls"]["unexpected"], 1)
        self.assertFalse(summ["overallPass"])

    def test_production_failure_fails_overall(self):
        checks = [c05.make_check("p", "g", "production", "pass", "fail")]
        self.assertFalse(c05.summarize(checks)["overallPass"])

    def test_error_status_fails_overall(self):
        checks = [c05.make_check("e", "g", "production", "pass", "error")]
        summ = c05.summarize(checks)
        self.assertEqual(summ["errors"], 1)
        self.assertFalse(summ["overallPass"])

    def test_make_check_control_confirmation(self):
        match = c05.make_check("c", "g", "control", "fail", "fail")
        self.assertTrue(match["confirmed"])
        mismatch = c05.make_check("c", "g", "control", "fail", "pass")
        self.assertFalse(mismatch["confirmed"])
        prod = c05.make_check("p", "g", "production", "pass", "pass")
        self.assertIsNone(prod["confirmed"])

    def test_public_metrics_strips_private_arrays(self):
        m = {"maeY": 1.0, "_dy": np.zeros((2, 2)), "_drgb": np.zeros((2, 2, 3))}
        pub = c05.public_metrics(m)
        self.assertEqual(pub, {"maeY": 1.0})


class CliParsingTest(unittest.TestCase):
    def test_parse_indices(self):
        self.assertIsNone(cli.parse_indices(None))
        self.assertIsNone(cli.parse_indices("all"))
        self.assertEqual(cli.parse_indices("0,1,15"), [0, 1, 15])
        self.assertEqual(cli.parse_indices("0, 1 , ,2"), [0, 1, 2])


class ResultWriterTest(unittest.TestCase):
    def test_write_result_roundtrips_json(self):
        tmp = c05.make_tempdir("c05-writer-")
        try:
            runner = c05.Runner()
            checks = [c05.make_check("p", "g", "production", "pass", "pass")]
            result = c05.build_result(checks, runner, {"numpy": "test"})
            path = c05.write_result(result, os.path.join(tmp, "r.json"))
            with open(path, encoding="utf-8") as fh:
                loaded = json.load(fh)
            self.assertEqual(loaded["schema"], "c05-comparator/1")
            self.assertEqual(loaded["checks"][0]["id"], "p")
            self.assertEqual(loaded["thresholds"]["maeY"], c05.MAE_Y_LIMIT)
        finally:
            c05.cleanup(tmp)


@unittest.skipUnless(have_ffmpeg(), "ffmpeg/ffprobe not available")
class OracleIntegrationTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = c05.make_tempdir("c05-test-")
        cls.runner = c05.Runner()

    @classmethod
    def tearDownClass(cls):
        c05.cleanup(cls.tmp)

    def test_correct_signalling_passes(self):
        res = c05.color_oracle_case(self.runner, self.tmp, "bt709", "tv", "ok")
        self.assertTrue(res["pass"], res)
        self.assertEqual(res["reconstructedWith"], {"matrix": "bt709", "range": "tv"})

    def test_wrong_matrix_fails_oracle(self):
        res = c05.color_oracle_case(self.runner, self.tmp, "bt601", "tv", "wm")
        self.assertFalse(res["pass"], res)
        self.assertGreater(res["maeRGB"], c05.MAE_RGB_LIMIT)
        # The control only measures a wrong matrix if the tag survived the mux
        # and was used for reconstruction; otherwise it fails for the wrong
        # reason (e.g. a silent pixel conversion).
        self.assertEqual(res["reconstructedWith"]["matrix"], "bt601")
        self.assertEqual(res["reconstructedWith"]["range"], "tv")

    def test_wrong_range_fails_oracle(self):
        res = c05.color_oracle_case(self.runner, self.tmp, "bt709", "pc", "wr")
        self.assertFalse(res["pass"], res)
        self.assertGreater(res["maeRGB"], c05.MAE_RGB_LIMIT)
        # Guard the bug where ``range=pc`` was dropped by the muxer: the file
        # must actually declare ``pc`` so reconstruction uses full range and
        # the measured error is a wrong-range decode, not corrupted pixels.
        self.assertEqual(c05._range_key(res["declared"]["range"]), "pc")
        self.assertEqual(res["reconstructedWith"]["range"], "pc")

    def test_lossless_roundtrip_is_byte_identical(self):
        w, h = 128, 96
        rgb = c05.build_ramp(width=w, height=h)
        q = c05.make_q420(self.runner, [rgb], w, h, fps=1)
        path = os.path.join(self.tmp, "lossless.mkv")
        c05.encode_lossless_yuv420(self.runner, q, w, h, 1, path)
        decoded = list(c05.iter_frames(self.runner, path, "yuv420p", w, h))[0][1]
        for k in ("Y", "U", "V"):
            self.assertTrue(np.array_equal(q[0][k], decoded[k]), k)


@unittest.skipUnless(have_ffmpeg(), "ffmpeg/ffprobe not available")
class RecipeChromaSitingRegressionTest(unittest.TestCase):
    """The Q420 recipe must be explicitly left-sited, not FFmpeg's center default.

    Odd frame dimensions make the siting observable in the raw planes: a
    center-sited conversion differs from a left-sited one, while FFmpeg's
    omitted-option default reproduces center. The input below is deliberately
    asymmetric in colour so any phase difference shows up in U/V.
    """

    WIDTH = 15
    HEIGHT = 9

    @classmethod
    def setUpClass(cls):
        cls.tmp = c05.make_tempdir("c05-siting-")
        cls.runner = c05.Runner()
        yy, xx = np.mgrid[0:cls.HEIGHT, 0:cls.WIDTH]
        r = np.where(xx % 2 == 0, 255, 0).astype(np.uint8)
        b = np.where(xx % 2 == 0, 0, 255).astype(np.uint8)
        g = ((yy * 37) % 256).astype(np.uint8)
        cls.rgb = np.stack([r, g, b], axis=-1).astype(np.uint8)

    @classmethod
    def tearDownClass(cls):
        c05.cleanup(cls.tmp)

    def _recipe_planes(self, chroma_option):
        """Run the recipe with an explicit chroma option (None = omit it)."""
        scale = "scale=out_color_matrix=bt709:out_range=tv"
        if chroma_option:
            scale += ":" + chroma_option
        scale += ":flags=" + c05.SWS_FLAGS
        raw = np.ascontiguousarray(self.rgb, dtype=np.uint8).tobytes()
        argv = [
            "ffmpeg", "-v", "error",
            "-f", "rawvideo", "-pix_fmt", "rgb24",
            "-s", "%dx%d" % (self.WIDTH, self.HEIGHT),
            "-r", "1", "-i", "-",
            "-vf", scale,
            "-f", "rawvideo", "-pix_fmt", "yuv420p", "-",
        ]
        proc = self.runner.check(
            argv, stdin=raw, label="regression:recipe:" + (chroma_option or "omitted")
        )
        return c05.split_frame(proc.stdout, "yuv420p", self.WIDTH, self.HEIGHT)

    def _assert_planes_equal(self, actual, expected, context):
        for plane in ("Y", "U", "V"):
            self.assertTrue(
                np.array_equal(actual[plane], expected[plane]),
                "%s: plane %s differs" % (context, plane),
            )

    def test_recipe_literal_declares_explicit_left(self):
        self.assertIn("out_chroma_loc=left", c05.RECIPE_SCALE)

    def test_result_receipt_records_explicit_scale_filter(self):
        result = c05.build_result([], self.runner, {"numpy": "test"})
        self.assertEqual(result["recipe"]["outChromaLocation"], "left")
        self.assertEqual(result["recipe"]["chromaLocation"], "left")
        self.assertIn("out_chroma_loc=left", result["recipe"]["scaleFilter"])
        self.assertIn("out_chroma_loc=left", c05.RECIPE_SCALE)

    def test_make_q420_matches_explicit_left_byte_for_byte(self):
        actual = c05.make_q420(
            self.runner, [self.rgb], self.WIDTH, self.HEIGHT, fps=1
        )[0]
        explicit_left = self._recipe_planes("out_chroma_loc=left")
        self._assert_planes_equal(actual, explicit_left, "make_q420 vs explicit-left")

    def test_make_q420_is_not_center_sited_on_asymmetric_input(self):
        actual = c05.make_q420(
            self.runner, [self.rgb], self.WIDTH, self.HEIGHT, fps=1
        )[0]
        center = self._recipe_planes("out_chroma_loc=center")
        # Guard that the fixture can actually distinguish the two sitings.
        self.assertFalse(np.array_equal(center["U"], self._recipe_planes(
            "out_chroma_loc=left")["U"]), "fixture cannot distinguish siting")
        self.assertFalse(
            np.array_equal(actual["U"], center["U"]),
            "make_q420 produced center-sited chroma (U)",
        )
        self.assertFalse(
            np.array_equal(actual["V"], center["V"]),
            "make_q420 produced center-sited chroma (V)",
        )

    def test_omitting_chroma_option_reproduces_center_default(self):
        # Root-cause control: the pre-fix literal omitted the option and thus
        # matched FFmpeg's center default, not the declared left siting.
        omitted = self._recipe_planes(None)
        center = self._recipe_planes("out_chroma_loc=center")
        left = self._recipe_planes("out_chroma_loc=left")
        self._assert_planes_equal(omitted, center, "omitted vs center")
        self.assertFalse(np.array_equal(omitted["U"], left["U"]))
        self.assertFalse(np.array_equal(omitted["V"], left["V"]))


if __name__ == "__main__":
    unittest.main(verbosity=2)
