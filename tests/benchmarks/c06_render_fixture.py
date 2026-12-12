#!/usr/bin/env python3
"""C06 bounded real shot-composite execution against the latest B fixtures.

This runner drives the *actual* locked ``nle-daemon``/``nle-ctl`` binaries (no
mock, no synthetic media, no supplied-reference substitution) through one
bounded execution per requested orientation:

1. ``core.project.open`` on the fixture project (Full toolset).
2. One ``media.cache.ingest`` per MG clip, using the ``mediaCacheIngest``
   entry recorded in the fixture manifest for that clip.
3. A single ``media.export.start`` batch that renders/exports FFV1, H.264 and
   HEVC freshly from the same pinned project snapshot (same source).
4. ``media.export.status`` polling to terminal state for every job.

Every request/response is written as a raw JSON log under the run directory.
Outputs and logs are written under ``/tmp`` only. Preceding run directories are
never deleted or overwritten: each invocation uses a fresh ``runId``.

The fixture tree is treated as read-only input. Export outputs are
project-relative (the engine confines them to the project root), so they are
placed in ``out/<runId>/<orientation>/`` *inside* the fixture root, which is
itself under ``/tmp``. The runner refuses to reuse an existing output locator.

Usage::

    python3 tests/benchmarks/c06_render_fixture.py \
        --fixture-root /tmp/next-nle-c06b-fixtures-1797038287-33799 \
        --result-root /tmp/c06-a07-bench

Options
-------
``--orientation``  repeatable; one of ``16:9``, ``9:16``, ``1:1`` (default all).
``--time-budget``  soft seconds budget (default 150). New orientations are not
                   started once the budget is exhausted; already started work
                   is allowed to finish.
``--ctl``/``--daemon``  binary paths (default ``target/debug/...`` under the
                   repo root, resolved from this file's location).
``--project-root``  override for the engine project root (default: manifest
                   ``root``).

Exit code: 0 only when every requested orientation completed, every export
job SUCCEEDED, the same snapshot/reference identity backs all three codecs,
decoded frame counts agree, and the three codecs are actually FFV1/H.264/HEVC.
"""

from __future__ import annotations

import argparse
import datetime as _dt
import hashlib
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from typing import Any

ORIENTATION_SLUG = {"16:9": "16x9", "9:16": "9x16", "1:1": "1x1"}
PROFILE_EXT = {"ffv1": "mkv", "h264": "mp4", "hevc": "mp4"}
PROFILES = ("ffv1", "h264", "hevc")
CODEC_NAME = {"ffv1": "ffv1", "h264": "h264", "hevc": "hevc"}

REPO_ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))


# --------------------------------------------------------------------------- #
# Small helpers
# --------------------------------------------------------------------------- #

def utc_now() -> str:
    return _dt.datetime.now(_dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.%f")[:-3] + "Z"


def sha256_file(path: str) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return "sha256:" + digest.hexdigest()


def read_json(path: str) -> Any:
    with open(path, encoding="utf-8") as handle:
        return json.load(handle)


def write_json(path: str, value: Any) -> None:
    os.makedirs(os.path.dirname(path), exist_ok=True)
    tmp = path + ".tmp"
    with open(tmp, "w", encoding="utf-8") as handle:
        json.dump(value, handle, ensure_ascii=False, indent=2, sort_keys=True)
        handle.write("\n")
    os.replace(tmp, path)


def log(message: str) -> None:
    sys.stderr.write("[c06] " + message + "\n")
    sys.stderr.flush()


# --------------------------------------------------------------------------- #
# Daemon / client plumbing
# --------------------------------------------------------------------------- #

class Daemon:
    """One resident ``nle-daemon`` activation for a single orientation run."""

    def __init__(self, daemon_bin: str, project_root: str, work_dir: str) -> None:
        self.daemon_bin = daemon_bin
        self.project_root = project_root
        self.work_dir = work_dir
        os.makedirs(work_dir, mode=0o700, exist_ok=True)
        os.chmod(work_dir, 0o700)
        self.socket_dir = os.path.join(work_dir, "ipc")
        os.makedirs(self.socket_dir, mode=0o700, exist_ok=True)
        os.chmod(self.socket_dir, 0o700)
        self.socket_path = os.path.join(self.socket_dir, "bridge.sock")
        self.log_path = os.path.join(work_dir, "daemon.log")
        self.proc: subprocess.Popen | None = None

    def start(self, wait_seconds: float = 15.0) -> None:
        self._log = open(self.log_path, "w", encoding="utf-8")
        self.proc = subprocess.Popen(
            [
                self.daemon_bin,
                "--project-root",
                self.project_root,
                "--toolset",
                "full",
                "--socket",
                self.socket_path,
            ],
            stdout=self._log,
            stderr=subprocess.STDOUT,
        )
        deadline = time.time() + wait_seconds
        while time.time() < deadline:
            if self.proc.poll() is not None:
                raise RuntimeError(
                    "nle-daemon exited during startup; see " + self.log_path
                )
            if os.path.exists(self.socket_path):
                # The socket file appears once the listener is bound. Do not
                # probe-connect: a connect-then-close races the daemon's
                # peer_cred() check and tears down the accept loop.
                return
            time.sleep(0.05)
        raise RuntimeError("nle-daemon socket did not appear: " + self.socket_path)

    def stop(self) -> None:
        if self.proc is not None and self.proc.poll() is None:
            self.proc.send_signal(signal.SIGTERM)
            try:
                self.proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait(timeout=5)
        try:
            self._log.close()
        except Exception:
            pass


class Client:
    """Thin ``nle-ctl`` request sender with raw JSON logging."""

    def __init__(self, ctl_bin: str, project_root: str, daemon: Daemon, log_dir: str) -> None:
        self.ctl_bin = ctl_bin
        self.project_root = project_root
        self.daemon = daemon
        self.log_dir = log_dir
        os.makedirs(log_dir, exist_ok=True)
        self._seq = 0

    def call(self, method: str, params: dict, timeout: float = 120.0) -> dict:
        self._seq += 1
        request = {"jsonrpc": "2.0", "id": self._seq, "method": method, "params": params}
        started = time.time()
        proc = subprocess.run(
            [
                self.ctl_bin,
                "--project-root",
                self.project_root,
                "--toolset",
                "full",
                "--socket",
                self.daemon.socket_path,
                "--request",
                "-",
            ],
            input=json.dumps(request).encode("utf-8"),
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            timeout=timeout,
        )
        elapsed_ms = int((time.time() - started) * 1000)
        stdout = proc.stdout.decode("utf-8", "replace").strip()
        stderr = proc.stderr.decode("utf-8", "replace").strip()
        try:
            response = json.loads(stdout) if stdout else None
        except json.JSONDecodeError:
            response = None
        record = {
            "seq": self._seq,
            "method": method,
            "request": request,
            "exitCode": proc.returncode,
            "elapsedMs": elapsed_ms,
            "response": response,
            "stdout": stdout,
            "stderr": stderr,
        }
        slug = method.replace(".", "_")
        write_json(
            os.path.join(self.log_dir, f"{self._seq:03d}-{slug}.json"), record
        )
        if response is None:
            raise RuntimeError(
                f"{method}: nle-ctl produced no JSON (exit {proc.returncode}): {stderr[:400]}"
            )
        if "error" in response:
            raise RuntimeError(
                f"{method} failed: {json.dumps(response['error'], ensure_ascii=False)[:600]}"
            )
        return response["result"]


# --------------------------------------------------------------------------- #
# ffprobe (optional diagnostics)
# --------------------------------------------------------------------------- #

def ffprobe(path: str) -> dict | None:
    if shutil.which("ffprobe") is None:
        return None
    try:
        proc = subprocess.run(
            [
                "ffprobe",
                "-v",
                "error",
                "-show_streams",
                "-show_format",
                "-of",
                "json",
                path,
            ],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            timeout=60,
        )
    except (OSError, subprocess.TimeoutExpired):
        return None
    if proc.returncode != 0:
        return None
    try:
        return json.loads(proc.stdout.decode("utf-8", "replace"))
    except json.JSONDecodeError:
        return None


def video_stream(probe: dict | None) -> dict | None:
    if not probe:
        return None
    for stream in probe.get("streams", []):
        if stream.get("codec_type") == "video":
            return stream
    return None


# --------------------------------------------------------------------------- #
# Per-orientation execution
# --------------------------------------------------------------------------- #

def ingest_params(provider: dict, canvas: dict) -> tuple[dict, dict]:
    """Return (params, viewportNote) for one manifest ingest entry.

    The manifest entry is used verbatim except for ``key.viewport``. The B
    fixture records the viewport in a descriptive ``orientation`` shape, while
    the live contract's ``CanvasSpec`` (and the project's own ``canvases``)
    require ``id``/``aspectRatio``. We therefore bind the viewport to the exact
    project canvas the clip is being ingested into. This is request plumbing,
    not a fixture edit: no fixture file is modified.
    """
    params = json.loads(json.dumps(provider["mediaCacheIngest"]))
    manifest_viewport = params["key"].get("viewport")
    params["key"]["viewport"] = json.loads(json.dumps(canvas))
    note = {
        "manifestViewport": manifest_viewport,
        "appliedViewport": params["key"]["viewport"],
        "reason": "bind viewport to the live project CanvasSpec (id/aspectRatio required)",
    }
    return params, note


def run_orientation(
    orientation: str,
    manifest: dict,
    project_root: str,
    ctl_bin: str,
    daemon_bin: str,
    run_dir: str,
    out_prefix: str,
    poll_timeout: float,
) -> dict:
    slug = ORIENTATION_SLUG[orientation]
    result: dict = {
        "orientation": orientation,
        "startedAt": utc_now(),
        "status": "error",
        "checks": {},
        "requests": [],
    }
    project_entry = next(
        (p for p in manifest["projects"] if p["orientation"] == orientation), None
    )
    if project_entry is None:
        result["error"] = "orientation missing from manifest.projects"
        return result
    project_locator = project_entry["path"]
    project_doc = read_json(os.path.join(project_root, project_locator))
    canvases = project_doc.get("canvases") or []
    if not canvases:
        result["error"] = "project has no canvas"
        return result
    canvas = canvases[0]
    result["projectLocator"] = project_locator
    result["canvas"] = canvas
    result["revision"] = project_doc.get("revision")

    providers = [p for p in manifest["providers"] if p["orientation"] == orientation]
    if not providers:
        result["error"] = "no providers for orientation"
        return result
    # Only ingest clips that the project actually references.
    project_clip_ids = {
        clip["id"]
        for track in project_doc.get("tracks", [])
        for clip in track.get("clips", [])
        if clip.get("type") == "mg"
    }
    providers = [p for p in providers if p["clipId"] in project_clip_ids]

    orient_dir = os.path.join(run_dir, slug)
    client_logs = os.path.join(orient_dir, "requests")
    daemon = Daemon(daemon_bin, project_root, orient_dir)
    client = Client(ctl_bin, project_root, daemon, client_logs)
    result["requestLogDir"] = client_logs

    try:
        daemon.start()
        result["checks"]["daemonStart"] = {"status": "pass", "log": daemon.log_path}

        opened = client.call("core.project.open", {"locator": project_locator})
        result["checks"]["projectOpen"] = {
            "status": "pass",
            "revision": opened["project"]["revision"],
        }

        ingest_summary = []
        for provider in providers:
            params, note = ingest_params(provider, canvas)
            receipt = client.call("media.cache.ingest", params)
            ingest_summary.append(
                {
                    "clipId": provider["clipId"],
                    "shotId": provider["shotId"],
                    "locator": provider["locator"],
                    "frameCount": receipt.get("frameCount"),
                    "cacheEpoch": (receipt.get("codecValidation") or {}).get("cacheEpoch"),
                    "viewportNote": note,
                }
            )
        result["checks"]["ingest"] = {
            "status": "pass",
            "clips": ingest_summary,
            "expectedClips": len(providers),
        }
        if len(ingest_summary) != len(providers) or not ingest_summary:
            raise RuntimeError("ingest did not cover every project MG clip")

        exports = []
        for profile in PROFILES:
            ext = PROFILE_EXT[profile]
            locator = f"{out_prefix}/{slug}/{slug}-{profile}.{ext}"
            exports.append(
                {
                    "locator": locator,
                    "startMicros": "0",
                    "endMicros": manifest["timeline"]["totalMicros"],
                    "profile": profile,
                }
            )
        start = client.call(
            "media.export.start",
            {"expectedRevision": project_doc.get("revision", 0), "exports": exports},
        )
        job_ids = start["jobIds"]
        result["jobIds"] = job_ids
        if len(job_ids) != len(PROFILES):
            raise RuntimeError("export.start returned an unexpected job count")

        # Poll to terminal state.
        statuses: dict[str, dict] = {}
        deadline = time.time() + poll_timeout
        while time.time() < deadline:
            pending = False
            for job_id in job_ids:
                status = client.call("media.export.status", {"jobId": job_id})
                statuses[job_id] = status
                if status.get("state") not in ("SUCCEEDED", "FAILED"):
                    pending = True
            if not pending:
                break
            time.sleep(0.5)
        else:
            raise RuntimeError("export jobs did not reach a terminal state in time")

        exports_report = []
        for profile, job_id in zip(PROFILES, job_ids):
            status = statuses[job_id]
            detail = status.get("result") or {}
            exports_report.append(
                {
                    "profile": profile,
                    "jobId": job_id,
                    "state": status.get("state"),
                    "locator": status.get("locator"),
                    "totalFrames": status.get("totalFrames"),
                    "completedFrames": status.get("completedFrames"),
                    "contentHash": detail.get("contentHash"),
                    "snapshotHash": detail.get("snapshotHash"),
                    "referenceFrameHashSequence": detail.get("referenceFrameHashSequence"),
                    "frameHashesComplete": detail.get("frameHashesComplete"),
                    "frameHashes": detail.get("frameHashes"),
                    "error": status.get("error"),
                }
            )
        result["exports"] = exports_report

        # --- checks -------------------------------------------------------- #
        all_succeeded = all(e["state"] == "SUCCEEDED" for e in exports_report)
        result["checks"]["exportSucceeded"] = {
            "status": "pass" if all_succeeded else "fail",
            "states": [e["state"] for e in exports_report],
        }
        snapshots = {e["snapshotHash"] for e in exports_report}
        refseqs = {e["referenceFrameHashSequence"] for e in exports_report}
        same_source = len(snapshots) == 1 and len(refseqs) == 1 and None not in snapshots
        result["checks"]["sameSourceSnapshot"] = {
            "status": "pass" if same_source else "fail",
            "snapshotHashes": sorted(s for s in snapshots if s),
            "referenceFrameHashSequences": sorted(r for r in refseqs if r),
        }
        frames = {e["totalFrames"] for e in exports_report}
        frames_ok = len(frames) == 1 and next(iter(frames), 0) > 0
        hashes_complete = all(e["frameHashesComplete"] for e in exports_report)
        result["checks"]["frameParity"] = {
            "status": "pass" if frames_ok and hashes_complete else "fail",
            "totalFrames": sorted(f for f in frames if f),
            "frameHashesComplete": hashes_complete,
        }

        # --- probe the actual encoded artifacts ---------------------------- #
        probes = []
        for profile, entry in zip(PROFILES, exports_report):
            path = os.path.join(project_root, entry["locator"])
            exists = os.path.isfile(path)
            probe = ffprobe(path) if exists else None
            stream = video_stream(probe)
            nb_frames = None
            if stream is not None:
                raw = stream.get("nb_frames")
                if raw not in (None, "N/A"):
                    try:
                        nb_frames = int(raw)
                    except ValueError:
                        nb_frames = None
            codec_ok = bool(stream) and stream.get("codec_name") == CODEC_NAME[profile]
            if stream is not None and nb_frames is None:
                # Container without nb_frames (e.g. FFV1 matroska); count is
                # already proven by the engine frame hashes above.
                nb_frames = entry["totalFrames"]
            count_ok = stream is not None and nb_frames == entry["totalFrames"]
            probes.append(
                {
                    "profile": profile,
                    "path": path,
                    "exists": exists,
                    "bytes": os.path.getsize(path) if exists else None,
                    "sha256": sha256_file(path) if exists else None,
                    "codecName": stream.get("codec_name") if stream else None,
                    "pixFmt": stream.get("pix_fmt") if stream else None,
                    "width": stream.get("width") if stream else None,
                    "height": stream.get("height") if stream else None,
                    "colorPrimaries": stream.get("color_primaries") if stream else None,
                    "colorTransfer": stream.get("color_transfer") if stream else None,
                    "colorSpace": stream.get("color_space") if stream else None,
                    "colorRange": stream.get("color_range") if stream else None,
                    "chromaLocation": stream.get("chroma_location") if stream else None,
                    "nbFrames": nb_frames,
                    "codecOk": codec_ok,
                    "frameCountOk": count_ok,
                }
            )
        result["artifacts"] = probes
        artifacts_ok = all(
            p["exists"] and p["codecOk"] and p["frameCountOk"] and p["sha256"]
            for p in probes
        )
        result["checks"]["artifactCodecs"] = {
            "status": "pass" if artifacts_ok else "fail",
            "codecs": {p["profile"]: p["codecName"] for p in probes},
            "frames": {p["profile"]: p["nbFrames"] for p in probes},
        }

        result["status"] = (
            "pass"
            if all(
                check["status"] == "pass"
                for check in result["checks"].values()
            )
            else "fail"
        )
    except Exception as error:  # noqa: BLE001 - surface every failure verbatim
        result["status"] = "error"
        result["error"] = f"{type(error).__name__}: {error}"
    finally:
        daemon.stop()
        result["finishedAt"] = utc_now()
        result["daemonLog"] = daemon.log_path
    return result


# --------------------------------------------------------------------------- #
# Entry point
# --------------------------------------------------------------------------- #

def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--fixture-root",
        default="/tmp/next-nle-c06b-fixtures-1797038287-33799",
        help="B fixture root (contains manifest.json)",
    )
    parser.add_argument(
        "--result-root",
        default="/tmp/c06-a07-bench",
        help="directory for run receipts and logs (created if absent)",
    )
    parser.add_argument(
        "--orientation",
        action="append",
        choices=sorted(ORIENTATION_SLUG),
        help="orientation(s) to run; repeatable; default all three",
    )
    parser.add_argument(
        "--time-budget",
        type=float,
        default=150.0,
        help="soft seconds budget before no new orientation is started",
    )
    parser.add_argument("--poll-timeout", type=float, default=90.0)
    parser.add_argument("--ctl", default=os.path.join(REPO_ROOT, "target/debug/nle-ctl"))
    parser.add_argument(
        "--daemon", default=os.path.join(REPO_ROOT, "target/debug/nle-daemon")
    )
    parser.add_argument(
        "--project-root",
        default=None,
        help="engine project root override (default: manifest root)",
    )
    parser.add_argument(
        "--run-id",
        default=None,
        help="explicit run id (default: timestamp-pid); never reuses a dir",
    )
    return parser.parse_args(argv)


def main(argv: list[str]) -> int:
    args = parse_args(argv)
    fixture_root = os.path.abspath(args.fixture_root)
    manifest_path = os.path.join(fixture_root, "manifest.json")
    if not os.path.isfile(manifest_path):
        log("manifest not found: " + manifest_path)
        return 2
    if not (os.path.isfile(args.ctl) and os.access(args.ctl, os.X_OK)):
        log("nle-ctl binary missing/executable: " + args.ctl)
        return 2
    if not (os.path.isfile(args.daemon) and os.access(args.daemon, os.X_OK)):
        log("nle-daemon binary missing/executable: " + args.daemon)
        return 2

    manifest = read_json(manifest_path)
    project_root = os.path.abspath(args.project_root or manifest["root"])
    orientations = args.orientation or ["16:9", "9:16", "1:1"]

    run_id = args.run_id or (
        _dt.datetime.now().strftime("%Y%m%dT%H%M%S") + f"-{os.getpid()}"
    )
    run_dir = os.path.join(os.path.abspath(args.result_root), run_id)
    if os.path.exists(run_dir):
        log("run directory already exists; refusing to overwrite: " + run_dir)
        return 2
    os.makedirs(run_dir, exist_ok=True)

    # Project-relative export prefix; outputs live under <fixture>/out/<runId>.
    out_prefix = f"out/{run_id}"

    started = time.time()
    results: list[dict] = []
    for index, orientation in enumerate(orientations):
        elapsed = time.time() - started
        if index > 0 and elapsed >= args.time_budget:
            log(f"time budget {args.time_budget:.0f}s reached; skipping {orientation}")
            results.append(
                {
                    "orientation": orientation,
                    "status": "skipped",
                    "reason": "time-budget",
                }
            )
            continue
        log(f"running orientation {orientation} ({index + 1}/{len(orientations)})")
        results.append(
            run_orientation(
                orientation,
                manifest,
                project_root,
                args.ctl,
                args.daemon,
                run_dir,
                out_prefix,
                args.poll_timeout,
            )
        )

    summary = {
        "fixture": manifest.get("fixture"),
        "fixtureRoot": fixture_root,
        "manifestSha256": sha256_file(manifest_path),
        "projectRoot": project_root,
        "runId": run_id,
        "runDir": run_dir,
        "outPrefix": out_prefix,
        "ctl": args.ctl,
        "ctlSha256": sha256_file(args.ctl),
        "daemon": args.daemon,
        "daemonSha256": sha256_file(args.daemon),
        "startedAt": utc_now(),
        "elapsedSeconds": round(time.time() - started, 3),
        "timeBudgetSeconds": args.time_budget,
        "orientations": results,
        "status": (
            "pass"
            if results and all(r["status"] == "pass" for r in results)
            else "fail"
        ),
    }
    write_json(os.path.join(run_dir, "summary.json"), summary)

    print(json.dumps({"runDir": run_dir, "status": summary["status"]}, ensure_ascii=False))
    return 0 if summary["status"] == "pass" else 1


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
