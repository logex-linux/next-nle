"""C06 receipt-based AAC output trailing-trim tests.

The AAC output of an MP4/M4A carries encoder priming at the front and encoder
padding at the tail. FFmpeg applies the priming from explicit Skip Samples side
data, so the decoded count can legitimately exceed the container ``duration_ts``
by less than one AAC frame. This suite locks the comparator's rule:

* derive the expected sample count from the candidate's own container receipt
  with exact integer fractions;
* trust the receipt only when packets are contiguous and the final packet end
  agrees with ``duration_ts``;
* trim the tail at most once and only when the excess is a positive value
  shorter than one real AAC frame and priming was applied;
* fail closed on missing or inconsistent timing;
* never trim toward a reference length.

Run:  python3 -m unittest discover -s tests/benchmarks/c05 -p 'test_*.py' -v
"""

from __future__ import annotations

import math
import os
import shutil
import struct
import subprocess
import sys
import unittest
import wave

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import c05_compare as c05  # noqa: E402
import run_c05 as cli  # noqa: E402


def have_ffmpeg():
    return shutil.which("ffmpeg") is not None and shutil.which("ffprobe") is not None


def _run(argv):
    subprocess.run(argv, check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE)


def _write_tone(path, sample_rate=48000, duration=1.5):
    """Write a deterministic stereo tone with aperiodic marker impulses.

    The impulses make the comparator's marker windows usable; a pure periodic
    tone is legitimately ambiguous and remains a separate open question.
    """
    frames = int(sample_rate * duration)
    with wave.open(path, "w") as fh:
        fh.setnchannels(2)
        fh.setsampwidth(2)
        fh.setframerate(sample_rate)
        data = bytearray()
        for i in range(frames):
            value = int(0.4 * 32767 * math.sin(2 * math.pi * 440 * i / sample_rate))
            if any(int(frames * mark) <= i < int(frames * mark) + 50
                   for mark in (0.1, 0.5, 0.9)):
                value = min(32767, value + 8000)
            data += struct.pack("<hh", value, value)
        fh.writeframes(bytes(data))


def _build_lossless_pair(root, width=32, height=32, frames=2, fps=30):
    golden = os.path.join(root, "golden.mkv")
    candidate = os.path.join(root, "candidate.mkv")
    tags = (
        "setparams=color_primaries=bt709:color_trc=iec61966-2-1:"
        "colorspace=bt709:range=tv:chroma_location=left"
    )
    _run([
        "ffmpeg", "-y", "-v", "error",
        "-f", "lavfi", "-i",
        "testsrc2=size=%dx%d:rate=%d:duration=%.3f"
        % (width, height, fps, frames / fps),
        "-vf", "format=bgra", "-frames:v", str(frames), "-c:v", "ffv1", golden,
    ])
    _run([
        "ffmpeg", "-y", "-v", "error", "-i", golden,
        "-vf",
        "scale=out_color_matrix=bt709:out_range=tv:out_chroma_loc=left:"
        "flags=accurate_rnd+full_chroma_int+bitexact," + tags,
        "-pix_fmt", "yuv420p", "-c:v", "ffv1", "-frames:v", str(frames), candidate,
    ])
    return golden, candidate


def _check_map(result):
    return {check["id"]: check for check in result["checks"]}


class AacTrimReceiptUnitTest(unittest.TestCase):
    """Pure receipt/decision rules, no media or external tools."""

    @staticmethod
    def _diagnosis_receipt(**over):
        receipt = {
            "available": True,
            "problems": [],
            "codec": "aac",
            "sampleRate": 48000,
            "timeBase": "1/48000",
            "timeBaseNum": 1,
            "timeBaseDen": 48000,
            "durationTs": 408000,
            "durationSamples": 408000,
            "packetCount": 400,
            "firstPacketPts": -1024,
            "firstPacketSkipSamples": 1024,
            "lastPacketPts": 407552,
            "lastPacketDuration": 448,
            "lastPacketEnd": 408000,
            "packetsContiguous": True,
            "packetEndMatchesDuration": True,
            "primingApplied": True,
            "aacFrameSamples": 1024,
        }
        receipt.update(over)
        return receipt

    def test_timebase_conversion_is_exact_integer_fraction(self):
        self.assertEqual(c05.aac_ticks_to_samples(408000, 1, 48000, 48000), 408000)
        self.assertEqual(c05.aac_ticks_to_samples(90000, 1, 90000, 48000), 48000)
        self.assertEqual(c05.aac_ticks_to_samples(408000, 1001, 48000, 48000), 408408000)
        # 48000/90000 == 8/15: one tick is not an integer number of samples.
        self.assertIsNone(c05.aac_ticks_to_samples(1, 1, 90000, 48000))
        self.assertIsNone(c05.aac_ticks_to_samples(43007917, 1, 28224000, 48000))
        self.assertIsNone(c05.aac_ticks_to_samples("bad", 1, 48000, 48000))
        self.assertIsNone(c05.aac_ticks_to_samples(408000, 0, 48000, 48000))

    def test_diagnosis_receipt_trims_576_tail_frames_once(self):
        plan = c05.plan_aac_trailing_trim(self._diagnosis_receipt(), 408576)
        self.assertTrue(plan["valid"], plan["problems"])
        self.assertEqual(plan["rawDecodedFrames"], 408576)
        self.assertEqual(plan["expectedFrames"], 408000)
        self.assertEqual(plan["trimFrames"], 576)
        self.assertEqual(plan["appliedTrimFrames"], 576)
        self.assertTrue(plan["trimApplied"])
        self.assertEqual(plan["postTrimFrames"], 408000)
        self.assertEqual(plan["aacFrameSamples"], 1024)

    def test_equal_counts_need_no_trim_and_are_valid(self):
        plan = c05.plan_aac_trailing_trim(self._diagnosis_receipt(), 408000)
        self.assertTrue(plan["valid"], plan["problems"])
        self.assertEqual(plan["trimFrames"], 0)
        self.assertEqual(plan["appliedTrimFrames"], 0)
        self.assertFalse(plan["trimApplied"])
        self.assertEqual(plan["postTrimFrames"], 408000)

    def test_trim_at_one_full_aac_frame_is_rejected(self):
        plan = c05.plan_aac_trailing_trim(self._diagnosis_receipt(), 409024)
        self.assertFalse(plan["valid"])
        self.assertFalse(plan["trimApplied"])
        self.assertTrue(
            any("one AAC frame" in problem for problem in plan["problems"]),
            plan["problems"],
        )
        # Invalid evidence never alters the decoded array.
        self.assertEqual(plan["postTrimFrames"], 409024)

    def test_negative_excess_is_rejected(self):
        plan = c05.plan_aac_trailing_trim(self._diagnosis_receipt(), 407999)
        self.assertFalse(plan["valid"])
        self.assertFalse(plan["trimApplied"])
        self.assertEqual(plan["postTrimFrames"], 407999)

    def test_unprimed_tail_trim_is_rejected(self):
        plan = c05.plan_aac_trailing_trim(
            self._diagnosis_receipt(primingApplied=False), 408576
        )
        self.assertFalse(plan["valid"])
        self.assertFalse(plan["trimApplied"])
        self.assertTrue(
            any("priming" in problem for problem in plan["problems"]),
            plan["problems"],
        )

    def test_unavailable_receipt_fails_closed(self):
        receipt = self._diagnosis_receipt(
            available=False,
            problems=["audio packet timeline is not contiguous"],
            durationSamples=None,
            aacFrameSamples=None,
        )
        plan = c05.plan_aac_trailing_trim(receipt, 408576)
        self.assertFalse(plan["valid"])
        self.assertFalse(plan["trimApplied"])
        self.assertEqual(plan["postTrimFrames"], 408576)
        self.assertIn("audio packet timeline is not contiguous", plan["problems"])

    def test_trim_never_uses_a_reference_length(self):
        # The plan takes no reference argument; the same receipt and decoded
        # count always produce the same decision regardless of source media.
        first = c05.plan_aac_trailing_trim(self._diagnosis_receipt(), 408576)
        second = c05.plan_aac_trailing_trim(self._diagnosis_receipt(), 408576)
        self.assertEqual(first["postTrimFrames"], second["postTrimFrames"])
        self.assertEqual(first["appliedTrimFrames"], second["appliedTrimFrames"])


@unittest.skipUnless(have_ffmpeg(), "ffmpeg/ffprobe not available")
class AacTrimRealMediaTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = c05.make_tempdir("c06-aac-trim-")
        cls.tone = os.path.join(cls.tmp, "tone.wav")
        cls.aac = os.path.join(cls.tmp, "tone.m4a")
        cls.adts = os.path.join(cls.tmp, "tone.aac")
        cls.video_only = os.path.join(cls.tmp, "video-only.mkv")
        _write_tone(cls.tone)
        _run(["ffmpeg", "-y", "-v", "error", "-i", cls.tone,
              "-c:a", "aac", "-b:a", "128k", cls.aac])
        _run(["ffmpeg", "-y", "-v", "error", "-i", cls.tone,
              "-c:a", "aac", "-f", "adts", cls.adts])
        _run(["ffmpeg", "-y", "-v", "error", "-f", "lavfi", "-i",
              "testsrc2=size=32x32:rate=10:duration=0.2",
              "-an", "-c:v", "ffv1", cls.video_only])

    @classmethod
    def tearDownClass(cls):
        c05.cleanup(cls.tmp)

    def test_real_generated_aac_receipt_drives_one_tail_trim(self):
        runner = c05.Runner()
        receipt = c05.probe_aac_timing(runner, self.aac)
        self.assertTrue(receipt["available"], receipt["problems"])
        self.assertEqual(receipt["codec"], "aac")
        self.assertEqual(receipt["sampleRate"], 48000)
        self.assertEqual(receipt["timeBase"], "1/48000")
        self.assertEqual(receipt["durationTs"], 72000)
        self.assertEqual(receipt["durationSamples"], 72000)
        self.assertEqual(receipt["aacFrameSamples"], 1024)
        self.assertTrue(receipt["packetsContiguous"])
        self.assertTrue(receipt["packetEndMatchesDuration"])
        self.assertEqual(receipt["lastPacketEnd"], receipt["durationTs"])
        self.assertTrue(receipt["primingApplied"])
        self.assertEqual(receipt["firstPacketPts"], -receipt["firstPacketSkipSamples"])

        decoded = c05.decode_audio(runner, self.aac, 48000)
        plan = c05.plan_aac_trailing_trim(receipt, len(decoded))
        self.assertTrue(plan["valid"], plan["problems"])
        self.assertEqual(plan["rawDecodedFrames"], len(decoded))
        self.assertGreater(plan["trimFrames"], 0)
        self.assertLess(plan["trimFrames"], 1024)
        self.assertTrue(plan["trimApplied"])
        self.assertEqual(plan["postTrimFrames"], 72000)
        trimmed = decoded[: plan["postTrimFrames"]]
        self.assertEqual(len(trimmed), 72000)

        reference = c05.decode_audio(runner, self.tone, 48000)
        gate = c05.audio_gate_channels(reference, trimmed, 48000)
        self.assertTrue(gate["pass"], gate)
        self.assertEqual(gate["channels"][0]["sampleCountDelta"], 0)

    def test_missing_audio_stream_is_rejected(self):
        runner = c05.Runner()
        receipt = c05.probe_aac_timing(runner, self.video_only)
        self.assertFalse(receipt["available"])
        self.assertIn("no audio stream", receipt["problems"])
        plan = c05.plan_aac_trailing_trim(receipt, 0)
        self.assertFalse(plan["valid"])
        self.assertFalse(plan["trimApplied"])

    def test_non_integer_container_duration_is_rejected(self):
        # Raw ADTS exposes a 1/28224000 time base whose duration_ts does not
        # convert to an exact integer sample count; rounding would invent a
        # trim, so this must fail closed.
        runner = c05.Runner()
        receipt = c05.probe_aac_timing(runner, self.adts)
        self.assertFalse(receipt["available"], receipt)
        self.assertTrue(
            any("exact integer sample count" in problem for problem in receipt["problems"]),
            receipt["problems"],
        )
        plan = c05.plan_aac_trailing_trim(receipt, 73143)
        self.assertFalse(plan["valid"])
        self.assertFalse(plan["trimApplied"])

    def test_fixture_run_applies_receipt_trim_and_passes_audio_gate(self):
        golden, candidate = _build_lossless_pair(self.tmp)
        result = cli.run_fixture(
            golden, candidate, "historical", "0,1", "c06-aac-trim",
            audio_source=self.tone,
            audio_candidate=self.aac,
        )
        check = _check_map(result)["audio-drift"]
        self.assertEqual(check["status"], "pass", check)
        trim = check["metrics"]["aacTrim"]
        self.assertTrue(trim["valid"], trim["problems"])
        self.assertTrue(trim["trimApplied"])
        self.assertLess(trim["trimFrames"], 1024)
        self.assertEqual(trim["postTrimFrames"], 72000)
        self.assertEqual(check["metrics"]["channels"][0]["sampleCountCand"], 72000)
        self.assertEqual(check["metrics"]["channels"][0]["sampleCountDelta"], 0)

    def test_fixture_run_fails_closed_on_untrusted_aac_timing(self):
        golden, candidate = _build_lossless_pair(self.tmp)
        result = cli.run_fixture(
            golden, candidate, "historical", "0,1", "c06-aac-bad-timing",
            audio_source=self.tone,
            audio_candidate=self.adts,
        )
        check = _check_map(result)["audio-drift"]
        self.assertEqual(check["status"], "fail")
        self.assertIn("receipt-based trailing trim cannot be verified",
                      check["notes"])
        self.assertFalse(check["metrics"]["aacTrim"]["valid"])
        self.assertFalse(check["metrics"]["aacTrim"]["trimApplied"])


if __name__ == "__main__":
    unittest.main()
