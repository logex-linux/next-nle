"""Focused contract tests for the frozen MG-only pressure silence opt-in.

The opt-in is deliberately narrow: the expected-silence proof accepts only real
stereo inputs that decode to exact zero and agree in sample count, container
duration and start PTS, with each decoded length matching its own origin. It
never certifies marker sync. Any missing origin metadata fails closed.

Run:  python3 -m unittest discover -s tests/benchmarks/c05 -p 'test_*.py' -v
"""

from __future__ import annotations

import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import run_c05 as cli  # noqa: E402


def _origin(**over):
    origin = {
        "available": True,
        "problems": [],
        "codec": "pcm_f32le",
        "sampleRate": 48000,
        "channels": 2,
        "timeBase": "1/1000",
        "tickSeconds": 0.001,
        "startPts": 0,
        "startTime": 0.0,
        "startSeconds": 0.0,
        "durationTs": 1000,
        "durationSeconds": 1.0,
        "frameCount": None,
        "sha256": "a" * 64,
    }
    origin.update(over)
    return origin


def _decoded(**over):
    decoded = {
        "decoded": True,
        "error": None,
        "sampleRate": 48000,
        "sampleFrames": 48000,
        "channels": 2,
        "stereo": True,
        "samplePoints": 96000,
        "exactZero": True,
        "maxAbs": 0.0,
        "rms": 0.0,
        "expectedFramesFromOrigin": 48000,
        "originalLengthDelta": 0,
        "originalLengthOk": True,
    }
    decoded.update(over)
    return decoded


class PressureSilenceContractTest(unittest.TestCase):
    def test_valid_exact_zero_pair_passes_without_marker_sync(self):
        result = cli._evaluate_pressure_silence(
            _origin(), _origin(), _decoded(), _decoded()
        )
        self.assertTrue(result["pass"], result)
        self.assertTrue(result["checks"]["originMetadata"])
        self.assertTrue(result["checks"]["stereo"])
        self.assertTrue(result["checks"]["exactZero"])
        self.assertTrue(result["checks"]["count"])
        self.assertTrue(result["checks"]["duration"])
        self.assertTrue(result["checks"]["startPts"])
        self.assertTrue(result["checks"]["originalLength"])
        # There is deliberately no marker check in this contract.
        self.assertNotIn("markers", result["checks"])
        self.assertIsNone(result["reason"])

    def test_incomplete_origin_metadata_fails_closed(self):
        missing_start = _origin(
            available=False,
            startPts=None,
            startSeconds=None,
            problems=["missing start_pts; start-PTS alignment cannot be proved"],
        )
        result = cli._evaluate_pressure_silence(
            missing_start, _origin(), _decoded(), _decoded()
        )
        self.assertFalse(result["pass"])
        self.assertFalse(result["checks"]["originMetadata"])
        self.assertTrue(
            any("missing start_pts" in problem for problem in result["problems"]),
            result["problems"],
        )

    def test_missing_duration_metadata_fails_closed(self):
        no_duration = _origin(
            available=False,
            durationSeconds=None,
            problems=["missing/invalid positive duration for the audio origin"],
        )
        result = cli._evaluate_pressure_silence(
            _origin(), no_duration, _decoded(), _decoded()
        )
        self.assertFalse(result["pass"])
        self.assertFalse(result["checks"]["originMetadata"])
        self.assertFalse(result["checks"]["duration"])
        self.assertTrue(
            any("duration" in problem for problem in result["problems"]),
            result["problems"],
        )

    def test_nonzero_stream_is_rejected(self):
        nonzero = _decoded(exactZero=False, maxAbs=0.25, rms=0.1)
        result = cli._evaluate_pressure_silence(
            _origin(), _origin(), _decoded(), nonzero
        )
        self.assertFalse(result["pass"])
        self.assertFalse(result["checks"]["exactZero"])
        self.assertIn("exactZero", result["reason"])

    def test_non_stereo_stream_is_rejected(self):
        mono = _decoded(channels=1, stereo=False, samplePoints=48000)
        result = cli._evaluate_pressure_silence(
            _origin(), _origin(), mono, _decoded()
        )
        self.assertFalse(result["pass"])
        self.assertFalse(result["checks"]["stereo"])

    def test_count_duration_and_start_pts_mismatches_are_rejected(self):
        shorter = _decoded(sampleFrames=47998)
        count = cli._evaluate_pressure_silence(
            _origin(), _origin(), _decoded(), shorter
        )
        self.assertFalse(count["pass"])
        self.assertFalse(count["checks"]["count"])
        self.assertEqual(count["sampleCountDelta"], 2)

        long_origin = _origin(durationSeconds=1.1, durationTs=1100)
        duration = cli._evaluate_pressure_silence(
            _origin(), long_origin, _decoded(), _decoded()
        )
        self.assertFalse(duration["pass"])
        self.assertFalse(duration["checks"]["duration"])

        late_origin = _origin(startPts=100, startSeconds=0.1)
        start = cli._evaluate_pressure_silence(
            _origin(), late_origin, _decoded(), _decoded()
        )
        self.assertFalse(start["pass"])
        self.assertFalse(start["checks"]["startPts"])

    def test_original_length_gate_is_per_stream(self):
        long_decode = _decoded(
            sampleFrames=48002,
            expectedFramesFromOrigin=48000,
            originalLengthDelta=2,
            originalLengthOk=False,
        )
        result = cli._evaluate_pressure_silence(
            _origin(), _origin(), long_decode, _decoded()
        )
        self.assertFalse(result["pass"])
        self.assertFalse(result["checks"]["originalLength"])
        self.assertIn("originalLength", result["reason"])

    def test_undecodable_stream_is_rejected(self):
        failed = _decoded(
            decoded=False,
            error="audio decode failed: boom",
            sampleFrames=None,
            exactZero=False,
        )
        result = cli._evaluate_pressure_silence(
            _origin(), _origin(), _decoded(), failed
        )
        self.assertFalse(result["pass"])
        self.assertTrue(
            any("decode: audio decode failed" in problem for problem in result["problems"]),
            result["problems"],
        )
        self.assertFalse(result["checks"]["count"])


if __name__ == "__main__":
    unittest.main(verbosity=2)
