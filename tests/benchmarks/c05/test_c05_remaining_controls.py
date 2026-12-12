"""Tests for the remaining C05 encoded-media and audio controls.

These controls are deliberately real: the video negative is an actual
high-QP libx264 encode of the exact Q420 planes, and the audio controls decode
real generated PCM. Each expected-fail control only confirms when its signal is
valid, the measured gate actually fails, and the failure is not a process error.

Run:  python3 -m unittest discover -s tests/benchmarks/c05 -p 'test_*.py' -v
"""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import c05_compare as c05  # noqa: E402
import run_c05 as cli  # noqa: E402


def have_ffmpeg():
    return shutil.which("ffmpeg") is not None and shutil.which("ffprobe") is not None


def _check_map(result):
    return {check["id"]: check for check in result["checks"]}


class _FailEncodeRunner(c05.Runner):
    """Runner that simulates a failed encoder without failing the recipe."""

    def run(self, argv, stdin=None, label=None):
        if label == "oracle:h264-low-bitrate-encode":
            return subprocess.CompletedProcess(
                argv, 1, b"", b"simulated encoder process failure"
            )
        return super().run(argv, stdin=stdin, label=label)


@unittest.skipUnless(have_ffmpeg(), "ffmpeg/ffprobe not available")
class RemainingControlIntegrationTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = c05.make_tempdir("c05-remaining-controls-")
        cls.result = cli.run_oracle(cls.tmp)
        cls.checks = _check_map(cls.result)

    @classmethod
    def tearDownClass(cls):
        c05.cleanup(cls.tmp)

    def test_existing_controls_remain_and_runtime_exit_are_recorded(self):
        existing = (
            "oracle-correct-bt709-tv",
            "oracle-wrong-matrix-bt601",
            "oracle-wrong-range-pc",
            "lossless-420-zero-residual",
            "alpha-transparent-reference-fails",
            "alpha-unmeasured-cannot-pass",
            "localized-block-global-pass",
            "localized-block-local-fail",
            "audio-aligned-pass",
            "audio-equal-count-mid-drift",
            "audio-empty-rejected",
            "audio-silent-tie-rejected",
            "audio-markers-unavailable-rejected",
        )
        for check_id in existing:
            self.assertIn(check_id, self.checks)
            self.assertTrue(self.checks[check_id]["confirmed"], check_id)

        summary = self.result["summary"]
        self.assertEqual(summary["controls"]["total"], 17)
        self.assertEqual(summary["controls"]["confirmed"], 17)
        self.assertEqual(summary["controls"]["unexpected"], 0)
        self.assertEqual(summary["errors"], 0)
        self.assertTrue(summary["overallPass"])
        self.assertGreater(self.result["extra"]["runtimeSeconds"], 0.0)
        self.assertEqual(self.result["extra"]["exitCode"], 0)

    def test_real_h264_low_bitrate_negative_has_valid_signal_and_fails_quality(self):
        check = self.checks["h264-low-bitrate-video-fail"]
        self.assertEqual(check["expect"], "fail")
        self.assertEqual(check["status"], "fail")
        self.assertTrue(check["confirmed"])
        metrics = check["metrics"]

        self.assertTrue(metrics["signalValid"], metrics["signalProblems"])
        self.assertEqual(metrics["signalProblems"], [])
        self.assertEqual(
            metrics["declaredSignal"],
            {
                "codec": "h264",
                "pixFmt": "yuv420p",
                "matrix": "bt709",
                "primaries": "bt709",
                "transfer": "iec61966-2-1",
                "range": "tv",
                "chromaLocation": "left",
            },
        )
        self.assertEqual(metrics["encoder"], "libx264")
        self.assertEqual(metrics["qp"], 51)
        self.assertIn("-qp 51", metrics["encodeCommand"])
        self.assertIn("-chroma_sample_location 1", metrics["encodeCommand"])
        self.assertEqual(metrics["encodeExit"], 0)

        # The decoder consumed the actual raw D420 planes and compared them with
        # the exact Q420 planes that were fed to the encoder.
        self.assertTrue(metrics["rawD420ComparedToExactQ"])
        self.assertEqual(metrics["decodedFrames"], metrics["exactQFrames"])
        self.assertEqual(metrics["decodedFrames"], 3)

        self.assertTrue(metrics["qualityViolation"])
        self.assertTrue(metrics["expectedFailEvaluated"])
        self.assertTrue(metrics["failingQualityGates"])
        self.assertNotIn("alpha", metrics["qualityGates"])
        self.assertFalse(metrics["qualityGates"]["maeY"])
        self.assertGreater(metrics["maxMaeY"], c05.MAE_Y_LIMIT)
        self.assertGreater(metrics["encodedBitrateKbps"], 0.0)
        self.assertLess(metrics["encodedSizeBytes"], 10000)

        records = {record.get("label"): record for record in self.result["commands"]}
        self.assertEqual(records["oracle:h264-low-bitrate-encode"]["exit"], 0)

    def test_audio_pass_video_fail_pair_uses_aligned_pcm_and_same_video_metrics(self):
        audio_check = self.checks["audio-pass-video-fail-audio"]
        video_check = self.checks["audio-pass-video-fail-video"]
        self.assertEqual(audio_check["expect"], "pass")
        self.assertEqual(audio_check["status"], "pass")
        self.assertTrue(audio_check["confirmed"])
        self.assertEqual(video_check["expect"], "fail")
        self.assertEqual(video_check["status"], "fail")
        self.assertTrue(video_check["confirmed"])

        audio = audio_check["metrics"]
        video = video_check["metrics"]
        self.assertTrue(audio["nonperiodicPcm"])
        self.assertTrue(audio["waveformEqual"])
        self.assertTrue(audio["pass"])
        self.assertTrue(audio["channelCountEqual"])
        self.assertEqual(audio["channelCount"], 2)
        for channel in audio["channels"]:
            self.assertTrue(channel["pass"], channel)
            self.assertTrue(channel["checks"]["signal"], channel)
            self.assertTrue(channel["checks"]["markers"], channel)
            self.assertEqual(channel["offsets"], [0, 0, 0])

        self.assertTrue(video["audioPass"])
        self.assertTrue(video["audioWaveformEqual"])
        self.assertTrue(video["signalValid"])
        self.assertTrue(video["qualityViolation"])
        self.assertTrue(video["failingQualityGates"])
        # The pair's video half is the same actual encoded candidate/metrics.
        self.assertEqual(
            video["encodedMedia"], audio["videoMetrics"]["encodedMedia"]
        )
        self.assertEqual(
            video["failingQualityGates"],
            audio["videoMetrics"]["failingQualityGates"],
        )
        self.assertEqual(video["maxMaeY"], audio["videoMetrics"]["maxMaeY"])
        self.assertGreater(video["maxMaeY"], c05.MAE_Y_LIMIT)

    def test_shifted_audio_whole_window_negative_uses_exact_waveform(self):
        check = self.checks["audio-shifted-whole-window-fail"]
        self.assertEqual(check["expect"], "fail")
        self.assertEqual(check["status"], "fail")
        self.assertTrue(check["confirmed"])
        metrics = check["metrics"]

        self.assertEqual(metrics["shiftSamples"], 7)
        self.assertEqual(metrics["tolSamples"], 1)  # unchanged tolerance
        self.assertTrue(metrics["exactShiftedWaveform"])
        self.assertEqual(metrics["sampleCountDelta"], 0)
        self.assertFalse(metrics["pass"])
        self.assertFalse(metrics["checks"]["offset"])
        self.assertTrue(metrics["allMarkerOffsetsBeyondTolerance"])
        self.assertEqual(metrics["offsets"], [7] * 6)
        self.assertTrue(all(abs(offset) > 1 for offset in metrics["offsets"]))
        for channel in metrics["channels"]:
            self.assertTrue(channel["checks"]["count"], channel)
            self.assertTrue(channel["checks"]["rms"], channel)
            self.assertTrue(channel["checks"]["markers"], channel)
            self.assertTrue(channel["checks"]["signal"], channel)
            self.assertFalse(channel["checks"]["offset"], channel)

    def test_encode_process_failure_is_not_reported_as_expected_negative(self):
        tmp = c05.make_tempdir("c05-encode-failure-")
        try:
            result = cli._oracle_h264_low_bitrate_negative(
                _FailEncodeRunner(), tmp
            )
        finally:
            c05.cleanup(tmp)
        self.assertEqual(result["encodeExit"], 1)
        self.assertIn("encode failed", result["error"])
        self.assertNotIn("qualityViolation", result)
        self.assertNotIn("failingQualityGates", result)


if __name__ == "__main__":
    unittest.main(verbosity=2)
