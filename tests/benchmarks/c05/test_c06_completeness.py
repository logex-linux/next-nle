"""C06 completeness tests for the C05 comparator.

Focus: production must not silently pass when all-frame coverage, semantic ROIs,
PTS parity, FFV1 60/60 straight-RGBA decoding or shared-clock audio drift are
missing. Also locks the <=16-pixel window/ROI clipping fix.

Run:  python3 -m unittest discover -s tests/benchmarks/c05 -p 'test_*.py' -v
"""

from __future__ import annotations

import hashlib
import json
import math
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import unittest
import wave

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import c05_compare as c05  # noqa: E402
import run_c05 as cli  # noqa: E402

B_ROOT = "/tmp/next-nle-c06b-fixtures-1797036859369-21739"
B_MANIFEST = os.path.join(B_ROOT, "manifest.json")


def have_ffmpeg():
    return shutil.which("ffmpeg") is not None and shutil.which("ffprobe") is not None


def _run(argv):
    subprocess.run(argv, check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE)


def _write_tone(path, sample_rate=48000, duration=2.0):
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


def _write_silence(path, sample_rate=48000, duration=2.0):
    """Write a real stereo PCM stream whose every sample is exactly zero."""
    frames = int(sample_rate * duration)
    with wave.open(path, "w") as fh:
        fh.setnchannels(2)
        fh.setsampwidth(2)
        fh.setframerate(sample_rate)
        fh.writeframes(b"\x00\x00\x00\x00" * frames)


def _write_reference_hashes(media, width, height, frames, path):
    """Hash a source media independently of the golden file under test.

    ``frames=None`` hashes every complete decoded frame in the source.
    """
    proc = subprocess.run(
        ["ffmpeg", "-v", "error", "-i", media, "-f", "rawvideo",
         "-pix_fmt", "rgba", "-"],
        check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
    )
    size = width * height * 4
    if len(proc.stdout) % size:
        raise AssertionError("source decode ended mid-frame")
    available = len(proc.stdout) // size
    if frames is None:
        frames = available
    elif available < frames:
        raise AssertionError(
            "source decode has %d frames, expected %d" % (available, frames)
        )
    hashes = []
    for index in range(frames):
        chunk = proc.stdout[index * size : (index + 1) * size]
        hashes.append("sha256:" + hashlib.sha256(chunk).hexdigest())
    with open(path, "w", encoding="utf-8") as fh:
        json.dump({"referenceFrameHashes": hashes}, fh)
    return path


def _build_lossless_pair(root, width=160, height=96, frames=60, fps=30):
    golden = os.path.join(root, "golden.mkv")
    candidate = os.path.join(root, "candidate.mkv")
    source420 = os.path.join(root, "source420.mkv")
    tags = (
        "setparams=color_primaries=bt709:color_trc=iec61966-2-1:"
        "colorspace=bt709:range=tv:chroma_location=left"
    )
    # Start from a 4:2:0 source so the absolute-RGB diagnostic measures the
    # same class of loss as B's footage plates, not a second 4:2:0 conversion.
    _run([
        "ffmpeg", "-y", "-v", "error",
        "-f", "lavfi", "-i",
        "testsrc2=size=%dx%d:rate=%d:duration=%d" % (width, height, fps, frames // fps),
        "-vf",
        "scale=out_color_matrix=bt709:out_range=tv:out_chroma_loc=left:"
        "flags=accurate_rnd+full_chroma_int+bitexact," + tags,
        "-pix_fmt", "yuv420p", "-frames:v", str(frames), "-c:v", "ffv1", source420,
    ])
    # The source reference is a plain RGBA/BGRA lossless file. It must not
    # masquerade as the delivery signal oracle (it reports gbr/pc).
    _run([
        "ffmpeg", "-y", "-v", "error", "-i", source420,
        "-vf", "format=bgra",
        "-frames:v", str(frames), "-c:v", "ffv1", golden,
    ])
    _run([
        "ffmpeg", "-y", "-v", "error", "-i", golden,
        "-vf",
        "scale=out_color_matrix=bt709:out_range=tv:out_chroma_loc=left:"
        "flags=accurate_rnd+full_chroma_int+bitexact," + tags,
        "-pix_fmt", "yuv420p", "-c:v", "ffv1", "-frames:v", str(frames), candidate,
    ])
    return golden, candidate, source420


def _build_static_pair(root, width=32, height=32, frames=17, fps=1):
    golden = os.path.join(root, "static-golden.mkv")
    candidate = os.path.join(root, "static-candidate.mkv")
    source420 = os.path.join(root, "static-source420.mkv")
    tags = (
        "setparams=color_primaries=bt709:color_trc=iec61966-2-1:"
        "colorspace=bt709:range=tv:chroma_location=left"
    )
    _run([
        "ffmpeg", "-y", "-v", "error",
        "-f", "lavfi", "-i",
        "color=c=gray:size=%dx%d:rate=%d:duration=%d" % (width, height, fps, frames),
        "-vf",
        "scale=out_color_matrix=bt709:out_range=tv:out_chroma_loc=left:"
        "flags=accurate_rnd+full_chroma_int+bitexact," + tags,
        "-pix_fmt", "yuv420p", "-frames:v", str(frames), "-c:v", "ffv1", source420,
    ])
    _run([
        "ffmpeg", "-y", "-v", "error", "-i", source420,
        "-vf", "format=bgra," + tags,
        "-frames:v", str(frames), "-c:v", "ffv1", golden,
    ])
    _run([
        "ffmpeg", "-y", "-v", "error", "-i", golden,
        "-vf",
        "scale=out_color_matrix=bt709:out_range=tv:out_chroma_loc=left:"
        "flags=accurate_rnd+full_chroma_int+bitexact," + tags,
        "-pix_fmt", "yuv420p", "-c:v", "ffv1", "-frames:v", str(frames), candidate,
    ])
    return golden, candidate, source420


def _check_map(result):
    return {check["id"]: check for check in result["checks"]}


@unittest.skipUnless(have_ffmpeg(), "ffmpeg/ffprobe not available")
class ProductionCompletenessTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = c05.make_tempdir("c06-complete-")
        cls.golden, cls.candidate, cls.source420 = _build_lossless_pair(cls.tmp)
        cls.reference_hashes = os.path.join(cls.tmp, "reference-hashes.json")
        _write_reference_hashes(cls.source420, 160, 96, 60, cls.reference_hashes)
        cls.audio = os.path.join(cls.tmp, "tone.wav")
        _write_tone(cls.audio)
        cls.silent = os.path.join(cls.tmp, "silence.wav")
        _write_silence(cls.silent)
        # Known MG-only-style snapshots mux their stereo zeros into the media
        # themselves. Build read-only copies so the no-separate-audio fallback
        # exercises the actual reference/candidate streams.
        cls.golden_with_silence = os.path.join(cls.tmp, "golden-mg-only.mkv")
        cls.candidate_with_silence = os.path.join(cls.tmp, "candidate-mg-only.mkv")
        for source, target in (
            (cls.golden, cls.golden_with_silence),
            (cls.candidate, cls.candidate_with_silence),
        ):
            _run([
                "ffmpeg", "-y", "-v", "error",
                "-i", source, "-i", cls.silent,
                "-map", "0:v:0", "-map", "1:a:0",
                "-c:v", "copy", "-c:a", "copy", target,
            ])
        cls.roi = os.path.join(cls.tmp, "roi.json")
        with open(cls.roi, "w", encoding="utf-8") as fh:
            json.dump(
                {
                    "rois": [
                        {"name": "subject", "x": 0.25, "y": 0.25, "width": 0.5, "height": 0.5},
                        {"name": "tiny-crop", "x": 8, "y": 8, "width": 8, "height": 8,
                         "space": "pixels"},
                    ]
                },
                fh,
            )

    @classmethod
    def tearDownClass(cls):
        c05.cleanup(cls.tmp)

    def _run(self, **over):
        # The synthetic hard-edge testsrc2 plate is a pressure fixture: 4:2:0
        # chroma subsampling legitimately pushes absolute RGB past the
        # historical limit, so the run declares that expected outcome.
        kwargs = dict(
            roi_manifest=self.roi,
            audio_source=self.audio,
            audio_candidate=self.audio,
            pressure=True,
            reference_hashes=self.reference_hashes,
        )
        kwargs.update(over)
        return cli.run_fixture(
            self.golden, self.candidate, "production", "0,1", "c06-unit", **kwargs
        )

    def test_full_production_reports_and_passes_all_required_checks(self):
        result = self._run()
        checks = _check_map(result)
        for check_id in (
            "all-frames-coverage",
            "semantic-roi-manifest",
            "semantic-roi-residual",
            "pts-within-tick",
            "ffv1-rgba-full-decode",
            "audio-drift",
        ):
            self.assertIn(check_id, checks)
            self.assertEqual(checks[check_id]["status"], "pass", check_id)
        self.assertTrue(result["summary"]["overallPass"], result["summary"])
        self.assertEqual(result["summary"]["production"]["failed"], 0)
        self.assertEqual(len(result["extra"]["sampleFrames"]), 60)
        self.assertEqual(
            checks["ffv1-rgba-full-decode"]["metrics"]["decodedFrames"], 60
        )
        self.assertEqual(checks["pts-within-tick"]["metrics"]["maxDeltaSeconds"], 0.0)
        self.assertTrue(checks["semantic-roi-residual"]["metrics"]["evaluated"] >= 120)
        self.assertTrue(checks["audio-drift"]["metrics"]["pass"])

    def test_pressure_records_absolute_expected_fail(self):
        result = self._run()
        checks = _check_map(result)
        absolute = checks["absolute-rgb"]
        self.assertEqual(absolute["kind"], "control")
        self.assertEqual(absolute["expect"], "fail")
        self.assertEqual(absolute["status"], "fail")
        self.assertTrue(absolute["confirmed"])
        self.assertFalse(absolute["metrics"]["affectsExit"])
        self.assertTrue(absolute["metrics"]["expectedFailConfirmed"])
        self.assertTrue(result["summary"]["overallPass"])

    def test_production_without_pressure_fails_on_absolute_loss(self):
        result = self._run(pressure=False)
        checks = _check_map(result)
        absolute = checks["absolute-rgb"]
        self.assertEqual(absolute["kind"], "production")
        self.assertTrue(absolute["metrics"]["affectsExit"])
        self.assertEqual(absolute["status"], "fail")
        self.assertFalse(result["summary"]["overallPass"])
        self.assertEqual(result["summary"]["production"]["failed"], 1)

    def test_pressure_requires_production_kind(self):
        with self.assertRaises(ValueError):
            cli.run_fixture(
                self.golden, self.candidate, "historical", "0,1", "c06-hist",
                pressure=True,
            )

    def test_pressure_expect_silence_accepts_exact_zero_stereo(self):
        result = self._run(
            audio_source=self.silent,
            audio_candidate=self.silent,
            pressure_expect_silence=True,
        )
        checks = _check_map(result)
        audio = checks["audio-drift"]
        self.assertEqual(audio["kind"], "production")
        self.assertEqual(audio["status"], "pass", audio)
        metrics = audio["metrics"]
        self.assertEqual(metrics["audioSyncMarkers"], "not_applicable")
        self.assertIn(
            "no audio expected at frozen MG-only case",
            metrics["audioSyncMarkersReason"],
        )
        self.assertFalse(metrics["markerSyncCertified"])
        self.assertEqual(metrics["markers"], [])
        self.assertEqual(metrics["offsets"], [])
        self.assertFalse(metrics["checks"]["markers"])
        self.assertEqual(
            metrics["audioSyncMarkersDeclaration"],
            "not_applicable/no audio expected at frozen MG-only case",
        )
        for check in (
            "originMetadata", "stereo", "exactZero", "count", "duration",
            "startPts", "originalLength", "pass",
        ):
            self.assertTrue(metrics["checks"][check], check)
        self.assertEqual(metrics["sourceDecoded"]["maxAbs"], 0.0)
        self.assertEqual(metrics["candidateDecoded"]["maxAbs"], 0.0)
        self.assertIsNotNone(metrics["proofInputs"]["source"]["sha256"])
        self.assertIsNotNone(metrics["proofInputs"]["candidate"]["sha256"])
        self.assertEqual(result["extra"]["audioSyncMarkers"], "not_applicable")
        self.assertTrue(
            result["extra"]["audioSyncMarkersReason"].startswith(
                "no audio expected at frozen MG-only case"
            )
        )
        self.assertTrue(result["summary"]["overallPass"], result["summary"])

    def test_pressure_expect_silence_rejects_nonzero_candidate(self):
        result = self._run(
            audio_source=self.silent,
            audio_candidate=self.audio,
            pressure_expect_silence=True,
        )
        audio = _check_map(result)["audio-drift"]
        self.assertEqual(audio["status"], "fail")
        self.assertFalse(audio["metrics"]["checks"]["exactZero"])
        self.assertFalse(audio["metrics"]["pass"])
        self.assertFalse(audio["metrics"]["markerSyncCertified"])
        self.assertFalse(result["summary"]["overallPass"])

    def test_pressure_expect_silence_rejects_nonzero_reference(self):
        result = self._run(
            audio_source=self.audio,
            audio_candidate=self.silent,
            pressure_expect_silence=True,
        )
        audio = _check_map(result)["audio-drift"]
        self.assertEqual(audio["status"], "fail")
        self.assertFalse(audio["metrics"]["checks"]["exactZero"])
        self.assertFalse(result["summary"]["overallPass"])

    def test_pressure_expect_silence_requires_pressure(self):
        with self.assertRaises(ValueError):
            self._run(
                pressure=False,
                audio_source=self.silent,
                audio_candidate=self.silent,
                pressure_expect_silence=True,
            )

    def test_pressure_expect_silence_rejects_one_sided_audio_input(self):
        for audio_source, audio_candidate in (
            (self.silent, None),
            (None, self.silent),
        ):
            with self.assertRaises(ValueError):
                self._run(
                    audio_source=audio_source,
                    audio_candidate=audio_candidate,
                    pressure_expect_silence=True,
                )

    def test_pressure_expect_silence_fails_closed_when_media_has_no_audio(self):
        # No separate audio inputs: the fallback uses the reference/candidate
        # media. These copies are video-only, so the proof must fail closed
        # rather than inventing a silent pass.
        result = self._run(
            audio_source=None,
            audio_candidate=None,
            pressure_expect_silence=True,
        )
        audio = _check_map(result)["audio-drift"]
        self.assertEqual(audio["status"], "fail")
        self.assertFalse(audio["metrics"]["checks"]["originMetadata"])
        self.assertFalse(audio["metrics"]["markerSyncCertified"])
        self.assertFalse(result["summary"]["overallPass"])

    def test_pressure_expect_silence_uses_muxed_reference_candidate_audio(self):
        result = cli.run_fixture(
            self.golden_with_silence,
            self.candidate_with_silence,
            "production",
            "all",
            "c06-mg-only-muxed",
            roi_manifest=self.roi,
            pressure=True,
            reference_hashes=self.reference_hashes,
            pressure_expect_silence=True,
        )
        checks = _check_map(result)
        audio = checks["audio-drift"]
        self.assertEqual(audio["status"], "pass", audio)
        self.assertEqual(audio["metrics"]["source"], self.golden_with_silence)
        self.assertEqual(audio["metrics"]["candidate"], self.candidate_with_silence)
        self.assertTrue(audio["metrics"]["checks"]["exactZero"])
        self.assertFalse(audio["metrics"]["markerSyncCertified"])
        self.assertEqual(
            audio["metrics"]["audioSyncMarkers"], "not_applicable"
        )
        self.assertTrue(result["summary"]["overallPass"], result["summary"])

    def test_default_silence_without_opt_in_still_fails(self):
        result = self._run(
            audio_source=self.silent,
            audio_candidate=self.silent,
        )
        audio = _check_map(result)["audio-drift"]
        self.assertEqual(audio["status"], "fail")
        self.assertFalse(audio["metrics"]["channels"][0]["checks"]["signal"])
        self.assertIn("silent", audio["metrics"]["channels"][0]["reason"])
        self.assertFalse(result["summary"]["overallPass"])

    def test_pressure_measures_a_full_fixture(self):
        # Production forces every frame; a pressure receipt must therefore be
        # measured over the full distinct sequence, never a sample.
        result = self._run()
        self.assertEqual(result["extra"]["sampleFrames"], list(range(60)))
        self.assertTrue(result["extra"]["pressure"])
        self.assertFalse(
            _check_map(result)["all-frames-coverage"]["metrics"]["productionForcedAll"]
            is False
        )

    def test_missing_audio_timed_metadata_fails(self):
        video_only = os.path.join(self.tmp, "video-only.mkv")
        _run([
            "ffmpeg", "-y", "-v", "error", "-i", self.candidate,
            "-an", "-c:v", "copy", video_only,
        ])
        result = cli.run_fixture(
            self.golden, self.candidate, "production", "all", "c06-noaudio-meta",
            roi_manifest=self.roi,
            audio_source=video_only,
            audio_candidate=video_only,
            pressure=True,
        )
        checks = _check_map(result)
        self.assertEqual(checks["audio-drift"]["status"], "fail")
        self.assertIn("timed metadata", checks["audio-drift"]["notes"])

    def test_alpha_is_measured_from_decoded_rgba(self):
        result = self._run()
        checks = _check_map(result)
        alpha = checks["alpha-mae-zero"]
        self.assertEqual(alpha["status"], "pass")
        self.assertTrue(alpha["metrics"]["alphaMeasured"])
        self.assertEqual(alpha["metrics"]["maxAlphaMae"], 0.0)
        self.assertEqual(alpha["metrics"]["alphaMeasuredFrames"], 60)

    def test_ffv1_gate_requires_full_distinct_sequence(self):
        result = self._run()
        check = _check_map(result)["ffv1-rgba-full-decode"]
        self.assertEqual(check["status"], "pass")
        self.assertEqual(check["metrics"]["decodedFrames"], 60)
        self.assertEqual(check["metrics"]["distinctFrames"], 60)
        self.assertTrue(check["metrics"]["fullDistinctSequence"])
        self.assertTrue(check["metrics"]["hashesIndependent"])

    def test_signal_parity_uses_tagged_q420_not_rgba_source(self):
        result = self._run()
        checks = _check_map(result)
        parity = checks["signal-metadata-parity"]
        self.assertEqual(parity["status"], "pass", parity)
        self.assertEqual(parity["metrics"]["conflicts"], [])
        self.assertEqual(parity["metrics"]["q420Problems"], [])
        self.assertEqual(parity["metrics"]["reference"]["matrix"], "bt709")
        self.assertEqual(parity["metrics"]["reference"]["range"], "tv")
        self.assertEqual(parity["metrics"]["source"]["matrix"], "gbr")
        self.assertEqual(parity["metrics"]["source"]["range"], "pc")
        self.assertTrue(
            any("matrix" in problem for problem in parity["metrics"]["sourceConflicts"])
        )
        self.assertTrue(parity["metrics"]["sourceConflictsExpected"])

    def test_reference_hash_sequence_is_required_and_checked(self):
        result = self._run(reference_hashes=None)
        checks = _check_map(result)
        self.assertFalse(result["summary"]["overallPass"])
        self.assertEqual(checks["reference-hash-sequence"]["status"], "fail")
        self.assertIn(
            "no independent reference-hashes",
            " ".join(checks["reference-hash-sequence"]["metrics"]["problems"]),
        )

    def test_reference_hash_mismatch_fails_production(self):
        bad = os.path.join(self.tmp, "bad-reference-hashes.json")
        with open(self.reference_hashes, encoding="utf-8") as fh:
            hashes = json.load(fh)["referenceFrameHashes"]
        hashes[0] = "sha256:" + ("0" * 64)
        with open(bad, "w", encoding="utf-8") as fh:
            json.dump({"referenceFrameHashes": hashes}, fh)
        result = self._run(reference_hashes=bad)
        checks = _check_map(result)
        self.assertFalse(result["summary"]["overallPass"])
        ref = checks["reference-hash-sequence"]
        self.assertEqual(ref["status"], "fail")
        self.assertEqual(ref["metrics"]["hashMismatchCount"], 1)
        self.assertFalse(ref["metrics"]["hashSequenceEqual"])

    def test_product_17_duplicate_frames_use_independent_full_sequence_hashes(self):
        tmp = c05.make_tempdir("c06-static17-")
        try:
            golden, candidate, source420 = _build_static_pair(tmp)
            ref_hashes = os.path.join(tmp, "reference-hashes.json")
            _write_reference_hashes(source420, 32, 32, 17, ref_hashes)
            result = cli.run_fixture(
                golden, candidate, "production", "all", "c06-static17",
                roi_manifest=self.roi,
                audio_source=self.audio,
                audio_candidate=self.audio,
                reference_hashes=ref_hashes,
            )
            checks = _check_map(result)
            self.assertTrue(result["summary"]["overallPass"], result["summary"])
            ffv1 = checks["ffv1-rgba-full-decode"]
            self.assertEqual(ffv1["status"], "pass")
            self.assertEqual(ffv1["metrics"]["decodedFrames"], 17)
            self.assertFalse(ffv1["metrics"]["fullDistinctSequence"])
            self.assertGreater(ffv1["metrics"]["duplicateFrames"], 0)
            ref = checks["reference-hash-sequence"]
            self.assertEqual(ref["status"], "pass")
            self.assertTrue(ref["metrics"]["hashSequenceEqual"])
            self.assertEqual(ref["metrics"]["hashMismatchCount"], 0)
        finally:
            c05.cleanup(tmp)

    def test_pts_check_reports_measured_positive_tick(self):
        result = self._run()
        pts = _check_map(result)["pts-within-tick"]
        self.assertEqual(pts["status"], "pass")
        self.assertTrue(pts["metrics"]["ticksMeasured"])
        self.assertGreater(pts["metrics"]["maxTick"], 0.0)

    def test_sampled_request_is_forced_to_all_frames_in_production(self):
        result = self._run()
        checks = _check_map(result)
        self.assertTrue(checks["all-frames-coverage"]["metrics"]["productionForcedAll"])
        self.assertEqual(result["extra"]["sampleFrames"], list(range(60)))
        self.assertEqual(result["summary"]["production"]["failed"], 0)

    def test_missing_roi_manifest_fails_production(self):
        result = self._run(roi_manifest=None)
        checks = _check_map(result)
        self.assertFalse(result["summary"]["overallPass"])
        self.assertEqual(checks["semantic-roi-manifest"]["status"], "fail")
        self.assertEqual(checks["semantic-roi-residual"]["status"], "fail")

    def test_missing_audio_fails_production(self):
        result = self._run(audio_source=None, audio_candidate=None)
        checks = _check_map(result)
        self.assertFalse(result["summary"]["overallPass"])
        self.assertEqual(checks["audio-drift"]["status"], "fail")
        self.assertIn("absent", checks["audio-drift"]["notes"])

    def test_missing_one_audio_side_fails_production(self):
        result = self._run(audio_candidate=None)
        checks = _check_map(result)
        self.assertFalse(result["summary"]["overallPass"])
        self.assertEqual(checks["audio-drift"]["status"], "fail")

    def test_non_ffv1_reference_fails_production(self):
        h264_ref = os.path.join(self.tmp, "reference-h264.mp4")
        _run([
            "ffmpeg", "-y", "-v", "error", "-i", self.golden,
            "-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "18", h264_ref,
        ])
        result = cli.run_fixture(
            h264_ref, self.candidate, "production", "all", "c06-non-ffv1",
            roi_manifest=self.roi,
            audio_source=self.audio,
            audio_candidate=self.audio,
            reference_hashes=self.reference_hashes,
        )
        checks = _check_map(result)
        self.assertFalse(result["summary"]["overallPass"])
        self.assertEqual(checks["ffv1-rgba-full-decode"]["status"], "fail")


@unittest.skipUnless(have_ffmpeg(), "ffmpeg/ffprobe not available")
class AlphaSemanticsTest(unittest.TestCase):
    def test_translucent_reference_still_measures_opaque_delivery_alpha(self):
        tmp = c05.make_tempdir("c06-alpha-")
        try:
            width, height = 32, 32
            rgba = np.zeros((height, width, 4), dtype=np.uint8)
            rgba[..., :3] = 200
            rgba[..., 3] = 128  # translucent reference; R is opaque after composite
            golden = os.path.join(tmp, "translucent-golden.mkv")
            proc = subprocess.run(
                [
                    "ffmpeg", "-y", "-v", "error", "-f", "rawvideo",
                    "-pix_fmt", "rgba", "-s", "%dx%d" % (width, height),
                    "-r", "1", "-i", "-", "-c:v", "ffv1", "-pix_fmt", "bgra",
                    golden,
                ],
                input=rgba.tobytes(), check=True,
                stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            )
            self.assertEqual(proc.returncode, 0)
            runner = c05.Runner()
            base = c05.opaque_black(rgba)
            planes = c05.make_q420(runner, [base], width, height, fps=1)
            candidate = os.path.join(tmp, "opaque-candidate.mkv")
            c05.encode_lossless_yuv420(
                runner, planes, width, height, 1, candidate, tag_signal=True
            )
            result = cli.run_fixture(
                golden, candidate, "historical", "all", "alpha-translucent"
            )
            alpha = _check_map(result)["alpha-mae-zero"]
            self.assertEqual(alpha["status"], "pass", alpha)
            self.assertTrue(alpha["metrics"]["alphaMeasured"])
            self.assertEqual(alpha["metrics"]["maxAlphaMae"], 0.0)
            self.assertEqual(alpha["metrics"]["alphaSource"], "decoded candidate RGBA")
        finally:
            c05.cleanup(tmp)


class ReferenceHashLoaderTest(unittest.TestCase):
    def test_accepts_prefixed_list_and_nested_export_result(self):
        tmp = c05.make_tempdir("c06-hash-loader-")
        try:
            digest = "a" * 64
            path = os.path.join(tmp, "hashes.json")
            with open(path, "w", encoding="utf-8") as fh:
                json.dump({"result": {"referenceFrameHashes": ["sha256:" + digest]}}, fh)
            hashes, problems, source = c05.load_reference_hashes(path)
            self.assertEqual(problems, [])
            self.assertEqual(hashes, [digest])
            self.assertEqual(source["key"], "referenceFrameHashes")
        finally:
            c05.cleanup(tmp)

    def test_rejects_malformed_digest(self):
        tmp = c05.make_tempdir("c06-hash-loader-bad-")
        try:
            path = os.path.join(tmp, "hashes.json")
            with open(path, "w", encoding="utf-8") as fh:
                json.dump({"referenceFrameHashes": ["not-a-hash"]}, fh)
            hashes, problems, _ = c05.load_reference_hashes(path)
            self.assertEqual(hashes, [])
            self.assertTrue(problems)
        finally:
            c05.cleanup(tmp)


class WindowClippingTest(unittest.TestCase):
    def test_frames_up_to_16_are_clipped_not_index_errors(self):
        for height, width in [(8, 8), (15, 9), (16, 16), (9, 15), (20, 10), (10, 20)]:
            dy = np.zeros((height, width), dtype=np.float64)
            drgb = np.zeros((height, width, 3), dtype=np.float64)
            win = c05.window_metrics(dy, drgb)
            self.assertTrue(win["pass"], (height, width))
            self.assertEqual(win["effectiveHeight"], min(16, height))
            self.assertEqual(win["effectiveWidth"], min(16, width))
            self.assertGreaterEqual(win["windowCount"], 1)

    def test_small_crop_high_residual_fails_every_clipped_window(self):
        for height, width in [(8, 8), (15, 9), (16, 16)]:
            dy = np.full((height, width), 100.0)
            drgb = np.zeros((height, width, 3), dtype=np.float64)
            win = c05.window_metrics(dy, drgb)
            self.assertFalse(win["pass"], (height, width))
            self.assertEqual(win["failingWindows"], win["windowCount"])

    def test_region_metrics_clips_a_small_roi(self):
        dy = np.zeros((20, 20), dtype=np.float64)
        drgb = np.zeros((20, 20, 3), dtype=np.float64)
        alpha_dev = np.zeros((20, 20), dtype=np.float64)
        dy[5:15, 5:15] = 100.0
        inside = c05.region_metrics(
            dy, drgb, {"name": "inside", "frame": None, "x": 5, "y": 5,
                       "width": 10, "height": 10},
            alpha_dev=alpha_dev,
        )
        self.assertFalse(inside["pass"])
        self.assertEqual(inside["window"]["effectiveHeight"], 10)
        self.assertEqual(inside["window"]["effectiveWidth"], 10)
        self.assertEqual(inside["window"]["windowCount"], 1)
        outside = c05.region_metrics(
            dy, drgb, {"name": "outside", "frame": None, "x": 0, "y": 0,
                       "width": 5, "height": 5},
            alpha_dev=alpha_dev,
        )
        self.assertTrue(outside["pass"])
        self.assertEqual(outside["window"]["windowCount"], 1)

    def test_region_metrics_without_alpha_cannot_pass(self):
        dy = np.zeros((20, 20), dtype=np.float64)
        drgb = np.zeros((20, 20, 3), dtype=np.float64)
        roi = {"name": "no-alpha", "frame": None, "x": 0, "y": 0,
               "width": 8, "height": 8}
        result = c05.region_metrics(dy, drgb, roi)
        self.assertIsNone(result["alphaMae"])
        self.assertFalse(result["checks"]["alpha"])
        self.assertFalse(result["pass"])

    def test_region_metrics_measures_non_opaque_alpha(self):
        dy = np.zeros((20, 20), dtype=np.float64)
        drgb = np.zeros((20, 20, 3), dtype=np.float64)
        alpha_dev = np.zeros((20, 20), dtype=np.float64)
        alpha_dev[2:6, 2:6] = 127.0
        roi = {"name": "semi", "frame": None, "x": 0, "y": 0,
               "width": 8, "height": 8}
        result = c05.region_metrics(dy, drgb, roi, alpha_dev=alpha_dev)
        self.assertGreater(result["alphaMae"], 0.0)
        self.assertFalse(result["checks"]["alpha"])
        self.assertFalse(result["pass"])


class PtsParityTest(unittest.TestCase):
    def test_pts_within_one_tick_passes(self):
        times = [0.0, 1.0 / 30.0, 2.0 / 30.0]
        result = c05.pts_parity(times, times, 1.0 / 1000.0, 1.0 / 1000.0)
        self.assertTrue(result["pass"], result)
        self.assertEqual(result["maxDeltaSeconds"], 0.0)

    def test_pts_beyond_tick_fails(self):
        ref = [0.0, 1.0 / 30.0, 2.0 / 30.0]
        cand = [0.0, 1.0 / 30.0, 2.0 / 30.0 + 0.01]
        result = c05.pts_parity(ref, cand, 1.0 / 1000.0, 1.0 / 1000.0)
        self.assertFalse(result["pass"])
        self.assertFalse(result["withinTick"])

    def test_pts_count_mismatch_fails(self):
        result = c05.pts_parity([0.0, 0.1], [0.0], 0.001, 0.001)
        self.assertFalse(result["pass"])
        self.assertFalse(result["countEqual"])

    def test_missing_tick_cannot_certify(self):
        times = [0.0, 1.0 / 30.0]
        result = c05.pts_parity(times, times, None, None)
        self.assertFalse(result["pass"])
        self.assertFalse(result["ticksMeasured"])
        self.assertIsNone(result["maxTick"])

    def test_zero_tick_cannot_certify(self):
        times = [0.0, 1.0 / 30.0]
        result = c05.pts_parity(times, times, 0.0, 0.0)
        self.assertFalse(result["pass"])
        self.assertFalse(result["ticksMeasured"])

    def test_one_missing_tick_cannot_certify(self):
        times = [0.0, 1.0 / 30.0]
        result = c05.pts_parity(times, times, 1.0 / 1000.0, None)
        self.assertFalse(result["pass"])
        self.assertFalse(result["ticksMeasured"])


class SignalConflictTest(unittest.TestCase):
    def _meta(self, **over):
        meta = {
            "matrix": "bt709",
            "range": "tv",
            "primaries": "bt709",
            "transfer": "iec61966-2-1",
            "chromaLocation": "left",
        }
        meta.update(over)
        return meta

    def test_matching_reference_has_no_conflict(self):
        self.assertEqual(c05.signal_conflicts(self._meta(), self._meta()), [])

    def test_contradictory_matrix_and_range_are_reported(self):
        problems = c05.signal_conflicts(
            self._meta(matrix="bt601", range="pc"), self._meta()
        )
        self.assertTrue(any("matrix" in p for p in problems), problems)
        self.assertTrue(any("range" in p for p in problems), problems)

    def test_untagged_reference_is_not_a_conflict(self):
        ref = self._meta(matrix=None, range=None, primaries=None, transfer=None)
        self.assertEqual(c05.signal_conflicts(ref, self._meta()), [])


class RoiManifestTest(unittest.TestCase):
    def test_normalized_and_pixel_rois_are_clipped(self):
        tmp = c05.make_tempdir("c06-roi-")
        try:
            path = os.path.join(tmp, "roi.json")
            with open(path, "w", encoding="utf-8") as fh:
                json.dump(
                    {
                        "rois": [
                            {"name": "norm", "x": 0.1, "y": 0.2,
                             "width": 0.5, "height": 0.5},
                            {"name": "pixel", "x": 2, "y": 3, "width": 8, "height": 9,
                             "space": "pixels"},
                        ]
                    },
                    fh,
                )
            rois, problems = c05.load_roi_manifest(path, 100, 50, 60)
            self.assertEqual(problems, [])
            self.assertEqual(len(rois), 2)
            self.assertEqual((rois[0]["x"], rois[0]["y"]), (10, 10))
            self.assertEqual((rois[1]["x"], rois[1]["y"]), (2, 3))
        finally:
            c05.cleanup(tmp)

    def test_invalid_manifest_fails_closed(self):
        tmp = c05.make_tempdir("c06-roi-bad-")
        try:
            path = os.path.join(tmp, "roi.json")
            with open(path, "w", encoding="utf-8") as fh:
                json.dump({}, fh)
            rois, problems = c05.load_roi_manifest(path, 100, 50, 60)
            self.assertEqual(rois, [])
            self.assertTrue(problems)
        finally:
            c05.cleanup(tmp)

    @unittest.skipUnless(os.path.exists(B_MANIFEST), "B fixture manifest absent")
    def test_b_manifest_subject_box_resolves_for_each_orientation(self):
        for width, height in ((1920, 1080), (1080, 1920), (1080, 1080)):
            rois, problems = c05.load_roi_manifest(B_MANIFEST, width, height, 60)
            self.assertEqual(problems, [], (width, height))
            self.assertEqual(len(rois), 1)
            roi = rois[0]
            self.assertGreaterEqual(roi["x"], 0)
            self.assertGreaterEqual(roi["y"], 0)
            self.assertLessEqual(roi["x"] + roi["width"], width)
            self.assertLessEqual(roi["y"] + roi["height"], height)


@unittest.skipUnless(have_ffmpeg(), "ffmpeg/ffprobe not available")
class AudioDriftControlTest(unittest.TestCase):
    def test_oracle_confirms_local_mid_drift_control(self):
        tmp = c05.make_tempdir("c06-oracle-")
        try:
            result = cli.run_oracle(tmp)
        finally:
            c05.cleanup(tmp)
        checks = _check_map(result)
        self.assertIn("audio-equal-count-mid-drift", checks)
        self.assertTrue(checks["audio-equal-count-mid-drift"]["confirmed"])
        self.assertGreater(abs(checks["audio-equal-count-mid-drift"]["metrics"]["offsets"][1]), 1)
        self.assertTrue(checks["audio-aligned-pass"]["confirmed"])
        # The localized positive control must measure alpha from the actual
        # RGBA reference plane instead of omitting it (which fails closed).
        localized = checks["localized-block-global-pass"]
        self.assertTrue(localized["confirmed"], localized)
        self.assertTrue(localized["metrics"]["alphaMeasured"], localized)
        self.assertEqual(localized["metrics"]["alphaMae"], 0.0)
        # Marker absence must be proven by predeclared windows with no samples,
        # not by a periodic tone that aligns to itself.
        markers = checks["audio-markers-unavailable-rejected"]
        self.assertTrue(markers["confirmed"], markers)
        self.assertTrue(markers["metrics"]["noValidWindows"], markers)
        self.assertFalse(markers["metrics"]["checks"]["markers"], markers)
        self.assertFalse(markers["metrics"]["pass"], markers)

    @unittest.skipUnless(os.path.exists(os.path.join(B_ROOT, "media/tone-48k.wav")),
                         "B tone absent")
    def test_b_tone_shared_clock_and_mid_only_drift(self):
        runner = c05.Runner()
        tone = os.path.join(B_ROOT, "media/tone-48k.wav")
        ref = c05.decode_audio(runner, tone)
        self.assertGreater(ref.shape[0], 0)
        self.assertEqual(ref.shape[1], 2)
        self.assertTrue(c05.audio_gate_channels(ref, ref.copy())["pass"])
        drifted = ref.copy()
        mid = ref.shape[0] // 2
        drifted[mid:mid + 2000, 0] = ref[mid + 5:mid + 2005, 0]
        gate = c05.audio_gate_channels(ref, drifted)
        self.assertFalse(gate["pass"])
        self.assertEqual(gate["channels"][0]["sampleCountDelta"], 0)
        self.assertGreater(abs(gate["channels"][0]["offsets"][1]), 1)
        self.assertTrue(gate["channels"][1]["pass"])


@unittest.skipUnless(
    have_ffmpeg() and os.path.exists(B_MANIFEST),
    "ffmpeg/ffprobe or B fixture manifest not available",
)
class BFixtureProductionIntegrationTest(unittest.TestCase):
    """Use B's regular fixture as read-only source; write only under /tmp."""

    @classmethod
    def setUpClass(cls):
        cls.tmp = c05.make_tempdir("c06-b-fixture-")
        with open(B_MANIFEST, encoding="utf-8") as fh:
            cls.manifest = json.load(fh)
        root = cls.manifest["root"]
        plate = os.path.join(root, "media/plate-16x9.mp4")
        cls.tone = os.path.join(root, "media/tone-48k.wav")
        cls.golden = os.path.join(cls.tmp, "golden-16x9.mkv")
        cls.candidate = os.path.join(cls.tmp, "candidate-16x9.mkv")
        tags = (
            "setparams=color_primaries=bt709:color_trc=iec61966-2-1:"
            "colorspace=bt709:range=tv:chroma_location=left"
        )
        _run([
            "ffmpeg", "-y", "-v", "error", "-i", plate,
            "-vf", "format=bgra," + tags,
            "-c:v", "ffv1", "-pix_fmt", "bgra", cls.golden,
        ])
        _run([
            "ffmpeg", "-y", "-v", "error", "-i", cls.golden,
            "-vf",
            "scale=out_color_matrix=bt709:out_range=tv:out_chroma_loc=left:"
            "flags=accurate_rnd+full_chroma_int+bitexact," + tags,
            "-pix_fmt", "yuv420p", "-c:v", "ffv1", cls.candidate,
        ])
        cls.reference_hashes = os.path.join(cls.tmp, "reference-hashes.json")
        _write_reference_hashes(plate, 1920, 1080, None, cls.reference_hashes)

    @classmethod
    def tearDownClass(cls):
        c05.cleanup(cls.tmp)

    def test_b_16x9_full_production_receipt_passes(self):
        result = cli.run_fixture(
            self.golden, self.candidate, "production", "all", "c06-b-16x9",
            roi_manifest=B_MANIFEST,
            audio_source=self.tone,
            audio_candidate=self.tone,
            reference_hashes=self.reference_hashes,
        )
        checks = _check_map(result)
        self.assertTrue(result["summary"]["overallPass"], result["summary"])
        self.assertEqual(result["summary"]["production"]["failed"], 0)
        self.assertEqual(result["summary"]["errors"], 0)
        for check_id in (
            "signal-metadata",
            "signal-metadata-parity",
            "frame-count-parity",
            "pts-within-tick",
            "all-frames-coverage",
            "ffv1-rgba-full-decode",
            "reference-hash-sequence",
            "semantic-roi-manifest",
            "semantic-roi-residual",
            "audio-drift",
            "paired-mae-y",
            "paired-mae-rgb",
            "paired-outlier",
            "alpha-mae-zero",
            "window-16x16-stride-8",
            "absolute-rgb",
        ):
            self.assertEqual(checks[check_id]["status"], "pass", check_id)
        self.assertEqual(checks["ffv1-rgba-full-decode"]["metrics"]["decodedFrames"], 60)
        self.assertEqual(len(result["extra"]["sampleFrames"]), 60)
        self.assertGreaterEqual(checks["semantic-roi-residual"]["metrics"]["evaluated"], 60)


if __name__ == "__main__":
    unittest.main(verbosity=2)
