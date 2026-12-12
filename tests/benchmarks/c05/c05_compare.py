"""C05 delivery comparator: literal BT.709 limited recipe, plane/RGB residuals,
sliding 16x16/stride-8 window checks, independent color oracle and negative
controls.

Dependency-light: Python 3 standard library + NumPy + FFmpeg/FFprobe. No Cargo,
no pytest. Every external process invocation is recorded (command + exit code)
so the caller can emit a structured raw result.

Design rules encoded here (see docs/SYNC.md, A07 Decision 1):

* Opaque black reference ``R[p,c] = floor((RGBA[p,c] * A[p] + 127) / 255)``.
* Reference 4:2:0 ``Q420`` is produced once from ``R`` with fixed FFmpeg/swscale
  settings (``scale=out_color_matrix=bt709:out_range=tv:out_chroma_loc=left``
  plus deterministic flags) and stored losslessly; decoded planes must be
  byte-identical. The chroma siting is explicit: omitting ``out_chroma_loc``
  makes FFmpeg default to ``center``, which silently contradicts the declared
  left siting and changes the planes on odd frame dimensions.
* Candidate ``D420`` is the actual decoded 4:2:0 plane set. It is never rescaled,
  re-timed or regraded.
* Per frame / ROI of ``N>0`` pixels:
    ``dY    = (255/219) * abs(Y_D - Y_Q)``
    ``dRGB  = abs(D_RGB - Q_RGB)`` on 8-bit RGB units
    ``MAE_Y   = sum(dY)/N            <= 3``
    ``MAE_RGB = sum(dRGB)/(3N)       <= 3``
    ``O       = count(max(dY,dRGB)>8)/N <= 0.05``
  Alpha MAE must be exactly 0.
* The same residual limits are enforced on a fixed luma-pixel 16x16 window grid
  at stride 8, including clipped border windows. The grid is predeclared here.
* Absolute RGB (``D_RGB`` vs original ``R``) is always reported alongside the
  paired residual, with its historical limit and failure status.
* The color oracle computes its RGB targets from fixed BT.709 coefficient math
  and quantization *before* any candidate comparison, so a wrong matrix or wrong
  range fails the standalone oracle even when paired decoders share the mistake.

Thresholds are frozen. Do not tune them per fixture.
"""

from __future__ import annotations

import hashlib
import json
import os
import shutil
import subprocess
from fractions import Fraction
import tempfile

import numpy as np

# --------------------------------------------------------------------------- #
# Frozen thresholds and recipe constants
# --------------------------------------------------------------------------- #

MAE_Y_LIMIT = 3.0
MAE_RGB_LIMIT = 3.0
OUTLIER_LIMIT = 0.05  # inclusive
ALPHA_MAE_LIMIT = 0.0
OUTLIER_THRESHOLD = 8.0
LUMA_SCALE = 255.0 / 219.0
WINDOW_SIZE = 16
WINDOW_STRIDE = 8

# Historical absolute-RGB limit carried in the A06 receipt; reported, not used
# to gate the paired residual checks.
ABS_MAE_HISTORICAL_LIMIT = 3.0
ABS_OUTLIER_HISTORICAL_LIMIT = 0.05

# Fixed swscale flags: deterministic rounding, full chroma interpolation, bitexact.
SWS_FLAGS = "accurate_rnd+full_chroma_int+bitexact"

# The literal reference scale filter. ``out_chroma_loc=left`` is explicit and
# must never be omitted: FFmpeg's scale default is ``center``, so a missing
# option silently produces center-sited chroma while the receipt claims left.
RECIPE_SCALE = (
    "scale=out_color_matrix=bt709:out_range=tv:out_chroma_loc=left:flags="
    + SWS_FLAGS
)

MATRIX_COEFFS = {
    "bt709": (0.2126, 0.7152, 0.0722),
    "bt601": (0.299, 0.587, 0.114),
}


def _matrix_key(name):
    if name is None:
        return None
    n = str(name).strip().lower()
    if n in ("bt709", "bt709m"):
        return "bt709"
    if n in ("bt601", "smpte170m", "bt470bg", "bt470_6", "smpte240m", "bt2020"):
        # Treat any non-BT.709 signalling as a deliberately different matrix for
        # oracle negative controls. Positive controls must declare bt709.
        return "bt601" if n != "bt2020" else "bt601"
    if n in ("gbr", "rgb"):
        return "gbr"
    return None


def _range_key(name):
    if name is None:
        return None
    n = str(name).strip().lower()
    if n in ("tv", "limited", "mpeg"):
        return "tv"
    if n in ("pc", "full", "jpeg"):
        return "pc"
    return None


# --------------------------------------------------------------------------- #
# Literal color math (independent of FFmpeg's scale filter)
# --------------------------------------------------------------------------- #

def rgb_to_yuv(rgb, matrix="bt709", range_="tv"):
    """Encode uint8 RGB (H,W,3) to quantized uint8 YCbCr with literal math."""
    rgb = np.asarray(rgb, dtype=np.float64)
    kr, kg, kb = MATRIX_COEFFS[matrix]
    r = rgb[..., 0] / 255.0
    g = rgb[..., 1] / 255.0
    b = rgb[..., 2] / 255.0
    yf = kr * r + kg * g + kb * b
    cb = (b - yf) / (2.0 * (1.0 - kb))
    cr = (r - yf) / (2.0 * (1.0 - kr))
    if range_ == "tv":
        y = 16.0 + 219.0 * yf
        c = 128.0 + 224.0 * cb
        d = 128.0 + 224.0 * cr
    elif range_ == "pc":
        y = 255.0 * yf
        c = 128.0 + 255.0 * cb
        d = 128.0 + 255.0 * cr
    else:
        raise ValueError("range must be 'tv' or 'pc'")
    return np.stack(
        [
            np.clip(np.round(y), 0, 255),
            np.clip(np.round(c), 0, 255),
            np.clip(np.round(d), 0, 255),
        ],
        axis=-1,
    ).astype(np.uint8)


def _yuv_to_rgb_planes(y, cb, cr, matrix="bt709", range_="tv"):
    kr, kg, kb = MATRIX_COEFFS[matrix]
    y = np.asarray(y, dtype=np.float64)
    cb = np.asarray(cb, dtype=np.float64)
    cr = np.asarray(cr, dtype=np.float64)
    if range_ == "tv":
        yf = (y - 16.0) / 219.0
        cbn = (cb - 128.0) / 224.0
        crn = (cr - 128.0) / 224.0
    elif range_ == "pc":
        yf = y / 255.0
        cbn = (cb - 128.0) / 255.0
        crn = (cr - 128.0) / 255.0
    else:
        raise ValueError("range must be 'tv' or 'pc'")
    r = yf + 2.0 * (1.0 - kr) * crn
    b = yf + 2.0 * (1.0 - kb) * cbn
    g = (yf - kr * r - kb * b) / kg
    rgb = np.stack([r, g, b], axis=-1) * 255.0
    return np.clip(np.round(rgb), 0, 255).astype(np.uint8)


def _upsample_420(plane):
    """Left-sited nearest chroma reconstruction: each chroma sample applies to
    its 2x2 luma block. Frozen comparator convention, applied identically to the
    reference and candidate planes."""
    return np.repeat(np.repeat(plane, 2, axis=0), 2, axis=1)


def planes_to_rgb(planes, matrix="bt709", range_="tv", subsampled=True):
    y = planes["Y"]
    cb = planes["U"]
    cr = planes["V"]
    if subsampled:
        cb = _upsample_420(cb)
        cr = _upsample_420(cr)
    if cb.shape != y.shape or cr.shape != y.shape:
        raise ValueError("chroma plane shape mismatch after upsampling")
    return _yuv_to_rgb_planes(y, cb, cr, matrix=matrix, range_=range_)


def opaque_black(rgba):
    """R[p,c] = floor((RGBA[p,c] * A[p] + 127) / 255); returned as uint8 RGB."""
    rgba = np.asarray(rgba, dtype=np.float64)
    a = rgba[..., 3:4]
    rgb = np.floor((rgba[..., :3] * a + 127.0) / 255.0)
    return np.clip(rgb, 0, 255).astype(np.uint8)


# --------------------------------------------------------------------------- #
# Subprocess helpers (all invocations are recorded)
# --------------------------------------------------------------------------- #

class Runner:
    """Runs external tools and records every command + exit code."""

    def __init__(self):
        self.records = []

    def run(self, argv, stdin=None, label=None):
        proc = subprocess.run(
            argv,
            input=stdin,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            check=False,
        )
        self.records.append(
            {
                "label": label,
                "command": " ".join(argv),
                "exit": proc.returncode,
                "stderr": proc.stderr.decode("utf-8", "replace")[-2000:],
            }
        )
        return proc

    def check(self, argv, stdin=None, label=None):
        proc = self.run(argv, stdin=stdin, label=label)
        if proc.returncode != 0:
            raise RuntimeError(
                "command failed (%d): %s\n%s"
                % (proc.returncode, " ".join(argv), proc.stderr.decode("utf-8", "replace"))
            )
        return proc

    def tool_version(self, tool):
        proc = self.run([tool, "-version"], label="version:" + tool)
        first = proc.stdout.decode("utf-8", "replace").splitlines()
        return first[0] if first else "unknown"


def frame_size(pix_fmt, width, height):
    if pix_fmt == "yuv420p":
        return width * height + 2 * (width // 2) * (height // 2)
    if pix_fmt == "yuv444p":
        return width * height * 3
    if pix_fmt == "rgb24":
        return width * height * 3
    if pix_fmt == "rgba":
        return width * height * 4
    raise ValueError("unsupported pix_fmt: " + pix_fmt)


def split_frame(buf, pix_fmt, width, height):
    arr = np.frombuffer(buf, dtype=np.uint8)
    if pix_fmt == "yuv420p":
        ysz = width * height
        csz = (width // 2) * (height // 2)
        return {
            "Y": arr[:ysz].reshape(height, width),
            "U": arr[ysz : ysz + csz].reshape(height // 2, width // 2),
            "V": arr[ysz + csz : ysz + 2 * csz].reshape(height // 2, width // 2),
        }
    if pix_fmt == "yuv444p":
        sz = width * height
        return {
            "Y": arr[:sz].reshape(height, width),
            "U": arr[sz : 2 * sz].reshape(height, width),
            "V": arr[2 * sz : 3 * sz].reshape(height, width),
        }
    if pix_fmt == "rgb24":
        return {"RGB": arr.reshape(height, width, 3)}
    if pix_fmt == "rgba":
        return {"RGBA": arr.reshape(height, width, 4)}
    raise ValueError("unsupported pix_fmt: " + pix_fmt)


def iter_frames(runner, path, pix_fmt, width, height, indices=None):
    """Stream decoded frames. Yields (index, frame_dict) for requested indices
    (all frames when ``indices`` is None)."""
    want = None if indices is None else set(indices)
    argv = [
        "ffmpeg",
        "-v",
        "error",
        "-i",
        path,
        "-f",
        "rawvideo",
        "-pix_fmt",
        pix_fmt,
        "-",
    ]
    proc = subprocess.Popen(
        argv, stdout=subprocess.PIPE, stderr=subprocess.PIPE
    )
    runner.records.append(
        {"label": "decode:" + os.path.basename(path), "command": " ".join(argv)}
    )
    size = frame_size(pix_fmt, width, height)
    idx = 0
    try:
        while True:
            buf = proc.stdout.read(size)
            if len(buf) < size:
                break
            if want is None or idx in want:
                yield idx, split_frame(buf, pix_fmt, width, height)
            idx += 1
    finally:
        proc.stdout.close()
        stderr = proc.stderr.read()
        proc.stderr.close()
        code = proc.wait()
        if runner.records:
            runner.records[-1]["exit"] = code
            runner.records[-1]["stderr"] = stderr.decode("utf-8", "replace")[-2000:]
        if code != 0:
            raise RuntimeError("decode failed (%d): %s" % (code, " ".join(argv)))
    if want is not None:
        missing = want - set(range(idx))
        if missing:
            raise RuntimeError("requested frame indices beyond stream: %s" % sorted(missing))


def probe_video(runner, path):
    argv = [
        "ffprobe",
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-count_frames",
        "-show_entries",
        "stream=codec_name,width,height,pix_fmt,color_space,color_transfer,"
        "color_primaries,color_range,chroma_location,r_frame_rate,nb_read_frames,"
        "time_base",
        "-of",
        "json",
        path,
    ]
    proc = runner.check(argv, label="probe:" + os.path.basename(path))
    data = json.loads(proc.stdout.decode("utf-8"))
    stream = data.get("streams", [{}])[0]
    return {
        "codec": stream.get("codec_name"),
        "width": stream.get("width"),
        "height": stream.get("height"),
        "pixFmt": stream.get("pix_fmt"),
        "matrix": stream.get("color_space"),
        "transfer": stream.get("color_transfer"),
        "primaries": stream.get("color_primaries"),
        "range": stream.get("color_range"),
        "chromaLocation": stream.get("chroma_location"),
        "frameRate": stream.get("r_frame_rate"),
        "timeBase": stream.get("time_base"),
        "frameCount": int(stream.get("nb_read_frames") or 0),
    }


def parse_rational(text):
    """Parse an FFprobe rational (``30000/1001``) or decimal to float."""
    if text is None:
        return None
    try:
        return float(Fraction(str(text)))
    except (ValueError, ZeroDivisionError):
        try:
            return float(text)
        except (TypeError, ValueError):
            return None


def _normalise_frame_hash(value):
    """Return a bare lowercase SHA-256 hex digest, or ``None`` if malformed."""
    if not isinstance(value, str):
        return None
    text = value.strip().lower()
    if text.startswith("sha256:"):
        text = text[7:]
    if len(text) != 64 or any(c not in "0123456789abcdef" for c in text):
        return None
    return text


def _find_reference_hash_list(data):
    if isinstance(data, list):
        return data, "list"
    if isinstance(data, dict):
        for key in ("referenceFrameHashes", "frameHashes", "reference_hashes"):
            if isinstance(data.get(key), list):
                return data[key], key
        for key in ("result", "response", "receipt", "export", "data"):
            if key in data and isinstance(data[key], (dict, list)):
                found = _find_reference_hash_list(data[key])
                if found is not None:
                    return found
    return None


def load_reference_hashes(path):
    """Load an explicit, independent per-frame reference hash sequence.

    Accepted shapes are a JSON list of SHA-256 strings, or a JSON object with
    a ``referenceFrameHashes``/``frameHashes`` list (including a nested native
    export result). Hashes may carry a ``sha256:`` prefix. The file is an
    external oracle; it must not be the golden/candidate media itself.

    Returns ``(hashes, problems, source)``.
    """
    if not path:
        return [], ["no reference-hashes file supplied"], {}
    try:
        with open(path, "rb") as fh:
            raw_bytes = fh.read()
        data = json.loads(raw_bytes.decode("utf-8"))
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as exc:
        return [], ["cannot read reference-hashes JSON: %s" % exc], {"path": path}
    found = _find_reference_hash_list(data)
    if found is None:
        return [], [
            "reference-hashes JSON has no referenceFrameHashes/frameHashes list"
        ], {"path": path}
    raw_hashes, key = found
    hashes = []
    problems = []
    for index, value in enumerate(raw_hashes):
        digest = _normalise_frame_hash(value)
        if digest is None:
            problems.append("reference hash %d is not a SHA-256 digest: %r" % (index, value))
        else:
            hashes.append(digest)
    source = {
        "path": path,
        "key": key,
        "sha256": "sha256:" + hashlib.sha256(raw_bytes).hexdigest(),
        "count": len(hashes),
    }
    return hashes, problems, source


def probe_frame_times(runner, path):
    """Return the stream's frame presentation times in seconds, in order.

    ``pts_time`` is preferred; ``best_effort_timestamp_time`` is the fallback.
    A failed probe is reported as an empty list, never silently as parity.
    """
    argv = [
        "ffprobe",
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-show_entries",
        "frame=best_effort_timestamp_time,pts_time",
        "-of",
        "json",
        path,
    ]
    proc = runner.run(argv, label="pts:" + os.path.basename(path))
    if proc.returncode != 0:
        return []
    try:
        data = json.loads(proc.stdout.decode("utf-8"))
    except json.JSONDecodeError:
        return []
    times = []
    for frame in data.get("frames", []):
        value = frame.get("pts_time")
        if value in (None, "N/A"):
            value = frame.get("best_effort_timestamp_time")
        if value in (None, "N/A"):
            continue
        try:
            times.append(float(value))
        except (TypeError, ValueError):
            continue
    return times


def pts_parity(ref_times, cand_times, ref_tick, cand_tick):
    """Ordered frame PTS parity within one actual container tick.

    Both streams must expose the same number of ordered timestamps and every
    paired timestamp must agree within the coarser container tick.
    """
    count_equal = len(ref_times) == len(cand_times)
    # A certificate needs an actually measured container tick on both sides.
    # A missing/zero tick makes "within one tick" meaningless (everything would
    # pass), so it can never certify.
    measured_ticks = [
        t for t in (ref_tick, cand_tick) if t is not None and t > 0.0
    ]
    ticks_measured = len(measured_ticks) == 2
    tick = max(measured_ticks) if measured_ticks else None
    ordered_ref = all(b >= a for a, b in zip(ref_times, ref_times[1:]))
    ordered_cand = all(b >= a for a, b in zip(cand_times, cand_times[1:]))
    diffs = [
        abs(a - b) for a, b in zip(ref_times, cand_times)
    ] if count_equal else []
    max_diff = max(diffs) if diffs else None
    within = bool(diffs) and tick is not None and max_diff <= tick + 1e-9
    return {
        "referenceCount": len(ref_times),
        "candidateCount": len(cand_times),
        "countEqual": bool(count_equal),
        "referenceTick": ref_tick,
        "candidateTick": cand_tick,
        "ticksMeasured": bool(ticks_measured),
        "maxTick": tick,
        "orderedReference": bool(ordered_ref),
        "orderedCandidate": bool(ordered_cand),
        "maxDeltaSeconds": max_diff,
        "withinTick": bool(within),
        "pass": bool(
            count_equal and ordered_ref and ordered_cand and within and ticks_measured
        ),
    }


def signal_conflicts(ref_meta, cand_meta):
    """Reject contradictory reference/candidate signalling.

    Only fields the reference actually declares are compared; an untagged
    reference is not itself a contradiction. Candidate completeness is checked
    separately by :func:`validate_signal`.
    """
    problems = []
    unknown = {None, "", "unknown", "unspecified", "reserved"}
    for key in ("matrix", "range", "primaries", "transfer", "chromaLocation"):
        ref_value = ref_meta.get(key)
        if ref_value in unknown:
            continue
        cand_value = cand_meta.get(key)
        if key == "matrix":
            if _matrix_key(ref_value) != _matrix_key(cand_value):
                problems.append("matrix %r != %r" % (ref_value, cand_value))
        elif key == "range":
            if _range_key(ref_value) != _range_key(cand_value):
                problems.append("range %r != %r" % (ref_value, cand_value))
        elif ref_value != cand_value:
            problems.append("%s %r != %r" % (key, ref_value, cand_value))
    return problems


def validate_signal(meta):
    """Return (ok, problems). Missing/ambiguous/incompatible signalling blocks
    certification, per A07 Decision 1."""
    problems = []
    if _matrix_key(meta.get("matrix")) != "bt709":
        problems.append("matrix=%r (need bt709)" % meta.get("matrix"))
    if _range_key(meta.get("range")) != "tv":
        problems.append("range=%r (need tv/limited)" % meta.get("range"))
    if meta.get("primaries") not in ("bt709",):
        problems.append("primaries=%r (need bt709)" % meta.get("primaries"))
    if meta.get("transfer") not in ("iec61966-2-1",):
        problems.append("transfer=%r (need iec61966-2-1)" % meta.get("transfer"))
    if meta.get("pixFmt") != "yuv420p":
        problems.append("pix_fmt=%r (need yuv420p)" % meta.get("pixFmt"))
    if meta.get("chromaLocation") not in ("left",):
        problems.append("chroma_location=%r (need left)" % meta.get("chromaLocation"))
    return (not problems), problems


# --------------------------------------------------------------------------- #
# Metrics
# --------------------------------------------------------------------------- #

def _integral(a):
    return np.pad(a.cumsum(axis=0).cumsum(axis=1), ((1, 0), (1, 0)), mode="constant")


def _window_positions(length, size, stride):
    if length <= 0:
        return []
    if length < size:
        return [0]
    pos = list(range(0, length - size + 1, stride))
    if pos[-1] != length - size:
        pos.append(length - size)
    return pos


def window_metrics(dy, drgb, size=WINDOW_SIZE, stride=WINDOW_STRIDE):
    """16x16 stride-8 window checks over a frame.

    ``dy``   : HxW luma residual already scaled to 0-255
    ``drgb`` : HxWx3 per-channel RGB residual
    Returns worst-window aggregates and every failing window.
    """
    height, width = dy.shape
    if height <= 0 or width <= 0:
        raise ValueError("window_metrics needs a non-empty frame")
    # A window is at most 16x16 but is clipped to the actual frame/ROI extent.
    # This is required for semantic ROI crops smaller than the 16-pixel window.
    win_h = min(size, height)
    win_w = min(size, width)
    combined = np.maximum(dy, drgb.max(axis=-1))
    ii_y = _integral(dy)
    ii_s = _integral(drgb.sum(axis=-1))
    ii_o = _integral((combined > OUTLIER_THRESHOLD).astype(np.float64))

    ys = _window_positions(height, size, stride)
    xs = _window_positions(width, size, stride)
    gy, gx = np.meshgrid(np.asarray(ys), np.asarray(xs), indexing="ij")
    y0 = gy
    x0 = gx
    y1 = gy + win_h
    x1 = gx + win_w
    area = float(win_h * win_w)

    sum_y = ii_y[y1, x1] - ii_y[y0, x1] - ii_y[y1, x0] + ii_y[y0, x0]
    sum_s = ii_s[y1, x1] - ii_s[y0, x1] - ii_s[y1, x0] + ii_s[y0, x0]
    sum_o = ii_o[y1, x1] - ii_o[y0, x1] - ii_o[y1, x0] + ii_o[y0, x0]

    mae_y = sum_y / area
    mae_rgb = sum_s / (3.0 * area)
    outlier = sum_o / area

    fail_mask = (
        (mae_y > MAE_Y_LIMIT)
        | (mae_rgb > MAE_RGB_LIMIT)
        | (outlier > OUTLIER_LIMIT)
    )
    failures = []
    if fail_mask.any():
        fy, fx = np.nonzero(fail_mask)
        for k in range(min(len(fy), 8)):
            yy = int(ys[fy[k]])
            xx = int(xs[fx[k]])
            failures.append(
                {
                    "x": xx,
                    "y": yy,
                    "maeY": float(mae_y[fy[k], fx[k]]),
                    "maeRGB": float(mae_rgb[fy[k], fx[k]]),
                    "outlier": float(outlier[fy[k], fx[k]]),
                }
            )

    return {
        "size": size,
        "stride": stride,
        "effectiveHeight": win_h,
        "effectiveWidth": win_w,
        "windowsX": len(xs),
        "windowsY": len(ys),
        "windowCount": int(len(xs) * len(ys)),
        "maxMaeY": float(mae_y.max()),
        "maxMaeRGB": float(mae_rgb.max()),
        "maxOutlier": float(outlier.max()),
        "failingWindows": int(fail_mask.sum()),
        "failures": failures,
        "pass": bool(not fail_mask.any()),
    }


def residual_checks(mae_y, mae_rgb, outlier, alpha_mae):
    """Frozen inclusive limits. Each predicate is a real assertion on the value.

    ``alpha_mae`` is ``None`` when no decoded alpha was measured; an unmeasured
    alpha can never satisfy the gate (no hardcoded passing alpha claim).
    """
    return {
        "maeY": mae_y <= MAE_Y_LIMIT,
        "maeRGB": mae_rgb <= MAE_RGB_LIMIT,
        "outlier": outlier <= OUTLIER_LIMIT,
        "alpha": alpha_mae is not None and alpha_mae <= ALPHA_MAE_LIMIT,
    }


def region_metrics(dy, drgb, roi, size=WINDOW_SIZE, stride=WINDOW_STRIDE,
                   alpha_dev=None):
    """Apply the frozen residual and window limits to one semantic ROI.

    ``dy``/``drgb`` are full-frame residual maps from :func:`frame_metrics`.
    Using those maps avoids re-deriving chroma crops and makes sub-16-pixel ROI
    crops exercise the same clipped-window path as the full-frame grid.

    ``alpha_dev`` is the full-frame ``|A-255|`` map decoded from the reference
    RGBA. It is required for the ROI alpha gate; ``None`` means alpha was not
    measured and the ROI cannot pass.
    """
    x0 = int(roi["x"])
    y0 = int(roi["y"])
    x1 = x0 + int(roi["width"])
    y1 = y0 + int(roi["height"])
    rdy = dy[y0:y1, x0:x1]
    rdrgb = drgb[y0:y1, x0:x1]
    n = int(rdy.size)
    if n <= 0:
        return {
            "name": roi.get("name"),
            "frame": roi.get("frame"),
            "x": x0,
            "y": y0,
            "width": int(roi["width"]),
            "height": int(roi["height"]),
            "pixels": 0,
            "alphaMeasured": False,
            "checks": {"maeY": False, "maeRGB": False, "outlier": False, "alpha": False},
            "pass": False,
            "error": "empty ROI",
        }
    combined = np.maximum(rdy, rdrgb.max(axis=-1))
    mae_y = float(rdy.sum() / n)
    mae_rgb = float(rdrgb.sum() / (3.0 * n))
    outlier = float((combined > OUTLIER_THRESHOLD).sum() / n)
    if alpha_dev is None:
        alpha_mae = None
    else:
        rad = np.asarray(alpha_dev, dtype=np.float64)[y0:y1, x0:x1]
        if rad.shape != rdy.shape:
            raise ValueError("alpha_dev shape does not match residual maps")
        alpha_mae = float(rad.mean())
    checks = residual_checks(mae_y, mae_rgb, outlier, alpha_mae)
    win = window_metrics(rdy, rdrgb, size=size, stride=stride)
    return {
        "name": roi.get("name"),
        "frame": roi.get("frame"),
        "x": x0,
        "y": y0,
        "width": int(roi["width"]),
        "height": int(roi["height"]),
        "pixels": n,
        "maeY": mae_y,
        "maeRGB": mae_rgb,
        "outlier": outlier,
        "alphaMae": alpha_mae,
        "alphaMeasured": alpha_mae is not None,
        "checks": checks,
        "window": {
            "maxMaeY": win["maxMaeY"],
            "maxMaeRGB": win["maxMaeRGB"],
            "maxOutlier": win["maxOutlier"],
            "failingWindows": win["failingWindows"],
            "windowCount": win["windowCount"],
            "effectiveHeight": win["effectiveHeight"],
            "effectiveWidth": win["effectiveWidth"],
            "pass": win["pass"],
        },
        "pass": bool(all(checks.values()) and win["pass"]),
    }


def _orientation_for(width, height):
    if not width or not height:
        return None
    ratio = float(width) / float(height)
    for name, target in (("16:9", 16.0 / 9.0), ("9:16", 9.0 / 16.0), ("1:1", 1.0)):
        if abs(ratio - target) <= 0.02:
            return name
    return None


def _roi_from_box(box, width, height, name, frame=None):
    """Convert a normalized or pixel ROI box to integer pixel bounds."""
    if not isinstance(box, dict):
        raise ValueError("ROI %r is not an object" % name)
    for key in ("x", "y", "width", "height"):
        if key not in box:
            raise ValueError("ROI %r missing %s" % (name, key))
    pixel_space = box.get("space") == "pixels" or box.get("normalized") is False
    if pixel_space:
        x0 = int(round(float(box["x"])))
        y0 = int(round(float(box["y"])))
        x1 = int(round(float(box["x"]) + float(box["width"])))
        y1 = int(round(float(box["y"]) + float(box["height"])))
    else:
        x0 = int(round(float(box["x"]) * width))
        y0 = int(round(float(box["y"]) * height))
        x1 = int(round((float(box["x"]) + float(box["width"])) * width))
        y1 = int(round((float(box["y"]) + float(box["height"])) * height))
    x0 = max(0, min(width, x0))
    y0 = max(0, min(height, y0))
    x1 = max(0, min(width, x1))
    y1 = max(0, min(height, y1))
    if x1 <= x0 or y1 <= y0:
        raise ValueError("ROI %r is empty after clipping" % name)
    return {
        "name": name,
        "frame": frame,
        "x": x0,
        "y": y0,
        "width": x1 - x0,
        "height": y1 - y0,
    }


def load_roi_manifest(path, width, height, frame_count=None):
    """Load a predeclared semantic ROI manifest.

    Supported shapes:
    * ``{"rois": [{name, x, y, width, height, frame?, space?}, ...]}``
    * Agent B's regular fixture manifest (``comparator420.subjectBox`` keyed by
      orientation, or ``prebenchmark.orientations[*].roi``).

    Returns ``(rois, problems)``. Production callers must fail closed when
    ``rois`` is empty or ``problems`` is non-empty.
    """
    problems = []
    if not path:
        return [], ["no ROI manifest supplied"]
    try:
        with open(path, encoding="utf-8") as fh:
            data = json.load(fh)
    except (OSError, json.JSONDecodeError) as exc:
        return [], ["cannot read ROI manifest: %s" % exc]

    raw_rois = []
    if isinstance(data.get("rois"), list):
        raw_rois = data["rois"]
    else:
        orientation = _orientation_for(width, height)
        boxes = None
        if isinstance(data.get("comparator420"), dict):
            boxes = data["comparator420"].get("subjectBox")
        if boxes is None and isinstance(data.get("orientations"), dict):
            entries = data["orientations"]
            if orientation in entries and isinstance(entries[orientation], dict):
                boxes = {orientation: entries[orientation].get("roi")}
        if isinstance(boxes, dict) and orientation in boxes:
            box = boxes[orientation]
            if box:
                raw_rois = [
                    {"name": "subjectBox:%s" % orientation, **box}
                ]
            else:
                problems.append("manifest has no ROI for orientation %s" % orientation)
        else:
            problems.append(
                "manifest has no 'rois' list and no usable subjectBox/orientation ROI"
            )

    rois = []
    for index, raw in enumerate(raw_rois):
        name = raw.get("name", "roi-%d" % index) if isinstance(raw, dict) else "roi-%d" % index
        frame = raw.get("frame") if isinstance(raw, dict) else None
        if frame is not None:
            try:
                frame = int(frame)
            except (TypeError, ValueError):
                problems.append("ROI %r has non-integer frame %r" % (name, frame))
                continue
            if frame < 0 or (frame_count is not None and frame >= frame_count):
                problems.append(
                    "ROI %r frame %d outside 0..%s" % (name, frame, (frame_count or 0) - 1)
                )
                continue
        try:
            rois.append(_roi_from_box(raw, width, height, name, frame=frame))
        except (ValueError, TypeError) as exc:
            problems.append(str(exc))
    if not rois and not problems:
        problems.append("manifest contains no ROIs")
    return rois, problems


def frame_metrics(q, d, r_rgb, matrix="bt709", range_="tv", alpha=None):
    """Paired Q420-vs-D420 residual plus absolute D_RGB-vs-R diagnostics.

    ``alpha`` must be the delivery's actual decoded 8-bit alpha plane. Alpha
    MAE is measured as ``mean(|A - 255|)`` because the delivery is opaque after
    black-compositing the reference; an unmeasured alpha (``None``) fails the
    alpha gate instead of assuming pass. Never pass the original translucent
    reference RGBA alpha here: ``R`` is opaque by construction.
    """
    q_rgb = planes_to_rgb(q, matrix=matrix, range_=range_, subsampled=True)
    d_rgb = planes_to_rgb(d, matrix=matrix, range_=range_, subsampled=True)

    n = q["Y"].size
    dy = LUMA_SCALE * np.abs(
        d["Y"].astype(np.float64) - q["Y"].astype(np.float64)
    )
    drgb = np.abs(d_rgb.astype(np.int16) - q_rgb.astype(np.int16)).astype(np.float64)
    combined = np.maximum(dy, drgb.max(axis=-1))

    mae_y = float(dy.sum() / n)
    mae_rgb = float(drgb.sum() / (3.0 * n))
    outlier = float((combined > OUTLIER_THRESHOLD).sum() / n)
    outlier_rgb = float((drgb.max(axis=-1) > OUTLIER_THRESHOLD).sum() / n)

    abs_d = np.abs(d_rgb.astype(np.int16) - r_rgb.astype(np.int16)).astype(np.float64)
    abs_mae = float(abs_d.mean())
    abs_outlier = float((abs_d.max(axis=-1) > OUTLIER_THRESHOLD).sum() / n)
    baseline = np.abs(q_rgb.astype(np.int16) - r_rgb.astype(np.int16)).astype(np.float64)
    baseline_mae = float(baseline.mean())

    mse = float(((d_rgb.astype(np.float64) - q_rgb.astype(np.float64)) ** 2).mean())
    psnr = 99.0 if mse == 0.0 else float(10.0 * np.log10((255.0 * 255.0) / mse))

    # Alpha is measured from the decoded reference RGBA, never assumed.
    if alpha is None:
        alpha_mae = None
        alpha_max = None
        alpha_opaque = None
        alpha_dev = None
    else:
        a = np.asarray(alpha, dtype=np.float64)
        if a.shape != q["Y"].shape:
            raise ValueError("alpha plane shape does not match luma plane")
        alpha_dev = np.abs(a - 255.0)
        alpha_mae = float(alpha_dev.mean())
        alpha_max = float(alpha_dev.max())
        alpha_opaque = float((a == 255.0).mean())

    checks = residual_checks(mae_y, mae_rgb, outlier, alpha_mae)
    return {
        "pixels": int(n),
        "maeY": mae_y,
        "maeRGB": mae_rgb,
        "outlier": outlier,
        "outlierRGB": outlier_rgb,
        "alphaMae": alpha_mae,
        "alphaMeasured": alpha_mae is not None,
        "alphaMaxDeviation": alpha_max,
        "alphaOpaqueFraction": alpha_opaque,
        "absMae": abs_mae,
        "absOutlier": abs_outlier,
        "baselineMae": baseline_mae,
        "psnr": psnr,
        "checks": checks,
        "pass": all(checks.values()),
        "_dy": dy,
        "_drgb": drgb,
        "_alphaDev": alpha_dev,
    }


def public_metrics(m):
    return {k: v for k, v in m.items() if not k.startswith("_")}


# --------------------------------------------------------------------------- #
# Audio gate (independent signal check)
# --------------------------------------------------------------------------- #

SILENCE_RMS = 1e-6
TIE_EPSILON = 1e-9


def audio_marker_windows(ref, markers=(0.1, 0.5, 0.9), sample_rate=48000):
    """Return the marker probe windows (fractions of the reference length).

    The windows are the comparator's drift probes. Whether each probe is
    actually usable is decided by :func:`audio_gate` from the measured error
    curve: a probe whose error does not change with lag is a degenerate tie and
    must not certify.
    """
    ref = np.asarray(ref, dtype=np.float64).ravel()
    win = max(8, int(0.02 * sample_rate))
    windows = []
    for m in markers:
        center = int(m * len(ref))
        lo = max(0, center - win // 2)
        hi = min(len(ref), center + win // 2)
        windows.append({"marker": m, "lo": lo, "hi": hi})
    return windows


def audio_gate(ref, cand, sample_rate=48000, markers=(0.1, 0.5, 0.9),
               tol_samples=1, rms_tol=0.05):
    ref = np.asarray(ref, dtype=np.float64).ravel()
    cand = np.asarray(cand, dtype=np.float64).ravel()
    count_delta = abs(len(cand) - len(ref))
    if ref.size == 0 or cand.size == 0:
        # Empty audio has no measurable drift; it can never certify.
        return {
            "sampleCountRef": int(len(ref)),
            "sampleCountCand": int(len(cand)),
            "sampleCountDelta": int(count_delta),
            "offsets": [],
            "markers": [],
            "rmsRef": 0.0,
            "rmsCand": 0.0,
            "rmsDelta": None,
            "checks": {"count": False, "offset": False, "rms": False,
                       "markers": False, "signal": False},
            "pass": False,
            "reason": "empty audio stream",
        }
    maxlag = max(1, int(0.01 * sample_rate))
    offsets = []
    marker_info = []
    for window in audio_marker_windows(ref, markers=markers, sample_rate=sample_rate):
        lo, hi = window["lo"], window["hi"]
        seg = ref[lo:hi]
        errors = {}
        for lag in range(-maxlag, maxlag + 1):
            a = lo + lag
            b = hi + lag
            if a < 0 or b > len(cand) or b <= a:
                continue
            errors[lag] = float(np.abs(cand[a:b] - seg).mean())
        if not errors:
            best_lag = None
            best_err = None
            available = False
        else:
            best_lag = min(errors, key=lambda lag: errors[lag])
            best_err = errors[best_lag]
            # The probe is usable only when the error curve has a real minimum:
            # at least one edge lag must be measurably worse than the best lag.
            # Silence and any stable zero tie produce a flat curve (unusable).
            edge_errors = [errors[lag] for lag in (-maxlag, maxlag) if lag in errors]
            available = bool(
                seg.size > 0
                and edge_errors
                and max(edge_errors) > best_err + TIE_EPSILON
            )
        offsets.append(best_lag)
        marker_info.append(
            {
                "marker": window["marker"],
                "lo": lo,
                "hi": hi,
                "samples": int(seg.size),
                "bestLag": best_lag,
                "bestError": best_err,
                "available": available,
            }
        )
    rms_ref = float(np.sqrt(np.mean(ref ** 2)))
    rms_c = float(np.sqrt(np.mean(cand ** 2)))
    rms_delta = abs(rms_c - rms_ref) / max(rms_ref, 1e-12)
    ok_count = count_delta <= 1
    ok_offsets = all(o is not None and abs(o) <= tol_samples for o in offsets)
    ok_rms = rms_delta <= rms_tol
    # A silent/flat reference makes every lag an equally good tie; reject it.
    ok_signal = rms_ref > SILENCE_RMS
    ok_markers = bool(marker_info) and all(info["available"] for info in marker_info)
    passed = bool(ok_count and ok_offsets and ok_rms and ok_markers and ok_signal)
    if passed:
        reason = None
    elif not ok_signal:
        reason = "silent/zero reference cannot certify drift"
    elif not ok_markers:
        reason = "audio markers unavailable or degenerate (tie)"
    elif not ok_count:
        reason = "sample count mismatch"
    else:
        reason = "audio drift outside tolerance"
    return {
        "sampleCountRef": int(len(ref)),
        "sampleCountCand": int(len(cand)),
        "sampleCountDelta": int(count_delta),
        "offsets": offsets,
        "markers": marker_info,
        "rmsRef": rms_ref,
        "rmsCand": rms_c,
        "rmsDelta": rms_delta,
        "checks": {
            "count": ok_count,
            "offset": ok_offsets,
            "rms": ok_rms,
            "markers": ok_markers,
            "signal": ok_signal,
        },
        "pass": passed,
        "reason": reason,
    }


def decode_audio(runner, path, sample_rate=48000, channels=2):
    """Decode any source/candidate audio to shared-clock float PCM.

    Both inputs are decoded at the same rate/channel count with no resampling
    of only one side, so the drift gate measures the actual streams rather than
    a resampler artefact. Returns an ``(samples, channels)`` float64 array.
    """
    argv = [
        "ffmpeg",
        "-v",
        "error",
        "-i",
        path,
        "-vn",
        "-ac",
        str(channels),
        "-ar",
        str(sample_rate),
        "-f",
        "f32le",
        "-",
    ]
    proc = runner.check(argv, label="audio-decode:" + os.path.basename(path))
    data = np.frombuffer(proc.stdout, dtype="<f4").astype(np.float64)
    if data.size % channels:
        data = data[: data.size - (data.size % channels)]
    return data.reshape(-1, channels)


def probe_audio(runner, path):
    """Probe the audio stream's timing metadata.

    Missing stream timing (time base / positive duration) blocks the audio
    certificate: drift cannot be measured against an unclocked stream.
    """
    argv = [
        "ffprobe",
        "-v",
        "error",
        "-select_streams",
        "a:0",
        "-show_entries",
        "stream=index,codec_name,sample_rate,channels,time_base,duration,nb_frames",
        "-show_entries",
        "format=duration",
        "-of",
        "json",
        path,
    ]
    proc = runner.run(argv, label="probe-audio:" + os.path.basename(path))
    if proc.returncode != 0:
        return {
            "available": False,
            "problems": ["ffprobe failed (%d)" % proc.returncode],
            "path": path,
        }
    try:
        data = json.loads(proc.stdout.decode("utf-8"))
    except json.JSONDecodeError as exc:
        return {"available": False, "problems": ["bad ffprobe JSON: %s" % exc], "path": path}
    streams = data.get("streams") or []
    if not streams:
        return {"available": False, "problems": ["no audio stream"], "path": path}
    stream = streams[0]
    problems = []
    sample_rate = stream.get("sample_rate")
    channels = stream.get("channels")
    time_base = stream.get("time_base")
    duration = stream.get("duration")
    if duration in (None, "N/A"):
        duration = (data.get("format") or {}).get("duration")
    try:
        sample_rate_i = int(sample_rate)
    except (TypeError, ValueError):
        sample_rate_i = 0
    try:
        channels_i = int(channels)
    except (TypeError, ValueError):
        channels_i = 0
    tick = parse_rational(time_base)
    duration_f = parse_rational(duration)
    if sample_rate_i <= 0:
        problems.append("missing/invalid sample_rate %r" % sample_rate)
    if channels_i <= 0:
        problems.append("missing/invalid channels %r" % channels)
    if tick is None or tick <= 0.0:
        problems.append("missing/invalid time_base %r" % time_base)
    if duration_f is None or duration_f <= 0.0:
        problems.append("missing/invalid duration %r" % duration)
    return {
        "available": not problems,
        "problems": problems,
        "path": path,
        "codec": stream.get("codec_name"),
        "sampleRate": sample_rate_i,
        "channels": channels_i,
        "timeBase": time_base,
        "tickSeconds": tick,
        "duration": duration_f,
        "frameCount": stream.get("nb_frames"),
    }


# --------------------------------------------------------------------------- #
# Receipt-based AAC output trailing trim
# --------------------------------------------------------------------------- #

AAC_CODEC = "aac"


def aac_ticks_to_samples(ticks, time_base_num, time_base_den, sample_rate):
    """Convert container ticks to sample frames with exact integer fractions.

    Returns ``None`` when the conversion is not an exact integer number of
    samples. Callers must fail closed rather than round: a rounded sample
    boundary cannot justify a trim.
    """
    try:
        ticks_i = int(ticks)
        num_i = int(time_base_num)
        den_i = int(time_base_den)
        rate_i = int(sample_rate)
    except (TypeError, ValueError):
        return None
    if num_i <= 0 or den_i <= 0 or rate_i <= 0:
        return None
    value = Fraction(ticks_i * rate_i * num_i, den_i)
    if value.denominator != 1:
        return None
    return int(value)


def _aac_rational_ints(text):
    if not isinstance(text, str) or "/" not in text:
        return None
    num, den = text.split("/", 1)
    try:
        num_i = int(num)
        den_i = int(den)
    except ValueError:
        return None
    if num_i <= 0 or den_i <= 0:
        return None
    return num_i, den_i


def _aac_packet_skip_samples(packet):
    """Return the packet's explicit Skip Samples side data (0 when absent)."""
    for item in packet.get("side_data_list") or []:
        name = str(item.get("side_data_type") or "").lower()
        if "skip samples" in name:
            try:
                return int(item.get("skip_samples"))
            except (TypeError, ValueError):
                return None
    return 0


def _aac_frame_samples(packets, time_base, sample_rate):
    """Derive one actual AAC frame size from the packet duration mode.

    The final packet of a container commonly carries a shortened duration
    (the encoder padding), so the mode is used rather than the max. Ties are
    resolved deterministically toward the larger sample count.
    """
    if not packets or time_base is None:
        return None
    counts = {}
    for packet in packets:
        samples = aac_ticks_to_samples(
            packet["duration"], time_base[0], time_base[1], sample_rate
        )
        if samples is not None and samples > 0:
            counts[samples] = counts.get(samples, 0) + 1
    if not counts:
        return None
    return max(counts.items(), key=lambda item: (item[1], item[0]))[0]


def probe_aac_timing(runner, path):
    """Probe AAC stream/packet timing into an explicit, trustworthy receipt.

    The receipt is trusted only when the stream exposes a positive sample
    duration, every packet carries integer pts/duration, the packet timeline is
    contiguous, and the final packet end agrees with ``duration_ts``. Any
    missing or inconsistent timing is recorded as a problem so the caller can
    fail closed.
    """
    problems = []
    stream_argv = [
        "ffprobe",
        "-v",
        "error",
        "-select_streams",
        "a:0",
        "-show_entries",
        "stream=codec_name,sample_rate,channels,time_base,start_pts,duration_ts",
        "-of",
        "json",
        path,
    ]
    proc = runner.run(stream_argv, label="probe-aac-timing:" + os.path.basename(path))
    if proc.returncode != 0:
        return {
            "available": False,
            "problems": ["ffprobe stream failed (%d)" % proc.returncode],
            "path": path,
        }
    try:
        stream_data = json.loads(proc.stdout.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError) as exc:
        return {
            "available": False,
            "problems": ["bad ffprobe stream JSON: %s" % exc],
            "path": path,
        }
    streams = stream_data.get("streams") or []
    stream = streams[0] if streams else {}
    codec = stream.get("codec_name")
    if not streams:
        problems.append("no audio stream")
    if codec != AAC_CODEC:
        problems.append("codec is not aac: %r" % codec)
    try:
        sample_rate = int(stream.get("sample_rate"))
    except (TypeError, ValueError):
        sample_rate = 0
        problems.append("missing/invalid sample_rate %r" % stream.get("sample_rate"))
    time_base = stream.get("time_base")
    time_base_ints = _aac_rational_ints(time_base)
    if time_base_ints is None:
        problems.append("missing/invalid time_base %r" % time_base)
    try:
        duration_ts = int(stream.get("duration_ts"))
    except (TypeError, ValueError):
        duration_ts = None
        problems.append("missing/invalid duration_ts %r" % stream.get("duration_ts"))
    if duration_ts is not None and duration_ts <= 0:
        problems.append("non-positive duration_ts %r" % duration_ts)
    try:
        start_pts = int(stream.get("start_pts"))
    except (TypeError, ValueError):
        start_pts = None

    packet_argv = [
        "ffprobe",
        "-v",
        "error",
        "-select_streams",
        "a:0",
        "-show_packets",
        "-show_entries",
        "packet=pts,duration,side_data_list",
        "-of",
        "json",
        path,
    ]
    proc = runner.run(packet_argv, label="probe-aac-packets:" + os.path.basename(path))
    packets = []
    if proc.returncode != 0:
        problems.append("ffprobe packets failed (%d)" % proc.returncode)
    else:
        try:
            packets = json.loads(proc.stdout.decode("utf-8")).get("packets") or []
        except (UnicodeDecodeError, json.JSONDecodeError) as exc:
            problems.append("bad ffprobe packet JSON: %s" % exc)
    if not packets:
        problems.append("no audio packets")

    normalized = []
    packet_fields_ok = True
    for index, packet in enumerate(packets):
        try:
            pts = int(packet.get("pts"))
            duration = int(packet.get("duration"))
        except (TypeError, ValueError):
            problems.append("packet %d missing/invalid pts or duration" % index)
            packet_fields_ok = False
            break
        normalized.append(
            {
                "pts": pts,
                "duration": duration,
                "skipSamples": _aac_packet_skip_samples(packet),
            }
        )

    contiguous = None
    last_packet_end = None
    end_matches_duration = None
    priming_applied = None
    if normalized and packet_fields_ok:
        contiguous = all(
            normalized[i + 1]["pts"] == normalized[i]["pts"] + normalized[i]["duration"]
            for i in range(len(normalized) - 1)
        )
        if not contiguous:
            problems.append("audio packet timeline is not contiguous")
        last = normalized[-1]
        last_packet_end = last["pts"] + last["duration"]
        if duration_ts is not None:
            end_matches_duration = last_packet_end == duration_ts
            if not end_matches_duration:
                problems.append(
                    "last packet end %d != duration_ts %d"
                    % (last_packet_end, duration_ts)
                )
        first = normalized[0]
        priming_applied = bool(
            first["pts"] < 0 and first["skipSamples"] == -first["pts"]
        )

    duration_samples = None
    if duration_ts is not None and time_base_ints is not None and sample_rate > 0:
        duration_samples = aac_ticks_to_samples(
            duration_ts, time_base_ints[0], time_base_ints[1], sample_rate
        )
        if duration_samples is None:
            problems.append(
                "duration_ts does not convert to an exact integer sample count"
            )

    frame_samples = None
    if normalized and time_base_ints is not None and sample_rate > 0:
        frame_samples = _aac_frame_samples(normalized, time_base_ints, sample_rate)
        if frame_samples is None:
            problems.append("cannot derive an AAC frame size from packet durations")

    return {
        "available": not problems,
        "problems": problems,
        "path": path,
        "codec": codec,
        "sampleRate": sample_rate,
        "channels": stream.get("channels"),
        "timeBase": time_base,
        "timeBaseNum": time_base_ints[0] if time_base_ints else None,
        "timeBaseDen": time_base_ints[1] if time_base_ints else None,
        "startPts": start_pts,
        "durationTs": duration_ts,
        "durationSamples": duration_samples,
        "packetCount": len(normalized),
        "firstPacketPts": normalized[0]["pts"] if normalized else None,
        "firstPacketSkipSamples": normalized[0]["skipSamples"] if normalized else None,
        "lastPacketPts": normalized[-1]["pts"] if normalized else None,
        "lastPacketDuration": normalized[-1]["duration"] if normalized else None,
        "lastPacketEnd": last_packet_end,
        "packetsContiguous": contiguous,
        "packetEndMatchesDuration": end_matches_duration,
        "primingApplied": priming_applied,
        "aacFrameSamples": frame_samples,
        "packets": normalized,
    }


def plan_aac_trailing_trim(receipt, decoded_frames):
    """Decide whether one trailing AAC trim is justified by the receipt.

    The trim is derived only from the candidate's own container duration and
    actual decoded count. It is never derived from a reference length, and it
    is applied at most once, only when the excess is a positive tail shorter
    than one real AAC frame and priming was demonstrably applied.
    """
    problems = list(receipt.get("problems") or [])
    try:
        decoded = int(decoded_frames)
    except (TypeError, ValueError):
        decoded = None
        problems.append("invalid decoded frame count %r" % (decoded_frames,))
    expected = receipt.get("durationSamples")
    frame_samples = receipt.get("aacFrameSamples")
    trim = None
    if decoded is None:
        problems.append("decoded frame count unavailable")
    elif not isinstance(expected, int):
        problems.append("container duration in samples unavailable")
    else:
        trim = decoded - expected
        if trim < 0:
            problems.append(
                "decoded frames %d < container duration %d" % (decoded, expected)
            )
        elif not isinstance(frame_samples, int) or frame_samples <= 0:
            problems.append("AAC frame size unavailable; tail trim unsafe")
        elif trim >= frame_samples:
            problems.append(
                "trailing excess %d >= one AAC frame %d" % (trim, frame_samples)
            )
        elif trim > 0 and not receipt.get("primingApplied"):
            problems.append("AAC priming not applied; tail trim unsafe")
    valid = bool(receipt.get("available")) and not problems and trim is not None
    if valid and trim is not None and not 0 <= trim < (frame_samples or 0):
        valid = False
    applied = trim if valid and trim is not None and trim > 0 else 0
    post = expected if valid and isinstance(expected, int) else decoded
    return {
        "available": bool(receipt.get("available")),
        "valid": bool(valid),
        "problems": problems,
        "rawDecodedFrames": decoded,
        "expectedFrames": expected if isinstance(expected, int) else None,
        "aacFrameSamples": frame_samples if isinstance(frame_samples, int) else None,
        "trimFrames": trim,
        "appliedTrimFrames": applied,
        "trimApplied": bool(applied > 0),
        "postTrimFrames": post,
        "primingApplied": receipt.get("primingApplied"),
        "receipt": receipt,
    }


def audio_gate_channels(ref, cand, sample_rate=48000, markers=(0.1, 0.5, 0.9)):
    """Independent per-channel audio gate over a shared-clock stereo pair."""
    ref = np.asarray(ref, dtype=np.float64)
    cand = np.asarray(cand, dtype=np.float64)
    if ref.ndim == 1:
        ref = ref[:, None]
    if cand.ndim == 1:
        cand = cand[:, None]
    if ref.shape[0] == 0 or cand.shape[0] == 0 or ref.shape[1] == 0 or cand.shape[1] == 0:
        return {
            "channelCount": 0,
            "channelCountRef": int(ref.shape[1]),
            "channelCountCand": int(cand.shape[1]),
            "channelCountEqual": ref.shape[1] == cand.shape[1],
            "channels": [],
            "pass": False,
            "reason": "empty audio stream",
        }
    channels = min(ref.shape[1], cand.shape[1])
    results = [
        audio_gate(ref[:, c], cand[:, c], sample_rate=sample_rate, markers=markers)
        for c in range(channels)
    ]
    count_equal = ref.shape[1] == cand.shape[1]
    return {
        "channelCount": channels,
        "channelCountRef": int(ref.shape[1]),
        "channelCountCand": int(cand.shape[1]),
        "channelCountEqual": bool(count_equal),
        "channels": results,
        "pass": bool(count_equal and channels > 0 and all(r["pass"] for r in results)),
        "reason": None if count_equal else "channel count mismatch",
    }


# --------------------------------------------------------------------------- #
# FFmpeg reference recipe
# --------------------------------------------------------------------------- #

def make_q420(runner, rgb_frames, width, height, fps=60):
    """Convert opaque-black RGB frames to Q420 raw planes with fixed swscale
    settings, including an explicit left chroma siting.

    The ``out_chroma_loc=left`` option is part of the recipe literal. Omitting
    it lets FFmpeg default to center, which disagrees with the declared C05
    left siting on odd frame dimensions. Returns a list of plane dicts in input
    order."""
    raw = b"".join(np.ascontiguousarray(f, dtype=np.uint8).tobytes() for f in rgb_frames)
    argv = [
        "ffmpeg",
        "-v",
        "error",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgb24",
        "-s",
        "%dx%d" % (width, height),
        "-r",
        str(fps),
        "-i",
        "-",
        "-vf",
        RECIPE_SCALE,
        "-f",
        "rawvideo",
        "-pix_fmt",
        "yuv420p",
        "-",
    ]
    proc = runner.check(argv, stdin=raw, label="recipe:rgb24->yuv420p-bt709-tv")
    buf = proc.stdout
    size = frame_size("yuv420p", width, height)
    frames = []
    for i in range(len(rgb_frames)):
        frames.append(split_frame(buf[i * size : (i + 1) * size], "yuv420p", width, height))
    return frames


def encode_lossless_yuv420(runner, planes, width, height, fps, path,
                           tag_signal=False):
    """Store raw 4:2:0 planes losslessly as FFV1.

    ``tag_signal`` attaches the independent reference recipe tags
    (BT.709 matrix/primaries, sRGB transfer, limited range, left chroma). The
    tags do not alter the raw planes; they make Q420 a signal-metadata oracle
    that is independent of the original RGBA source container.
    """
    raw = b"".join(
        b"".join(
            [
                np.ascontiguousarray(p["Y"]).tobytes(),
                np.ascontiguousarray(p["U"]).tobytes(),
                np.ascontiguousarray(p["V"]).tobytes(),
            ]
        )
        for p in planes
    )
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
        "-i",
        "-",
    ]
    if tag_signal:
        argv.extend([
            "-vf",
            "setparams=color_primaries=bt709:color_trc=iec61966-2-1:"
            "colorspace=bt709:range=tv:chroma_location=left",
            "-color_range",
            "tv",
        ])
    argv.extend(["-c:v", "ffv1", "-pix_fmt", "yuv420p", path])
    runner.check(
        argv, stdin=raw,
        label="lossless:q420-ffv1" + ("-tagged" if tag_signal else ""),
    )
    return path


# --------------------------------------------------------------------------- #
# Independent color oracle
# --------------------------------------------------------------------------- #

def build_ramp(width=256, height=64):
    yy, xx = np.mgrid[0:height, 0:width]
    r = (xx * 255 // (width - 1)).astype(np.uint8)
    g = (yy * 255 // (height - 1)).astype(np.uint8)
    b = ((xx + yy) * 255 // (width + height - 2)).astype(np.uint8)
    return np.stack([r, g, b], axis=-1).astype(np.uint8)


def _ffmpeg_colorspace(name):
    """Map a logical matrix key to the FFmpeg colour-space option name."""
    if name == "bt601":
        return "smpte170m"
    return name


def write_yuv444_lossless(runner, yuv, path, tag_matrix="bt709", tag_range="tv"):
    """Write literal-math YUV444 planes as lossless FFV1, tagging metadata with
    setparams so the encoder never converts the pixels.

    ``setparams`` alone marks the frame range but the Matroska muxer drops it,
    so the wrong-range control silently decoded with the default range and
    measured pixel corruption instead of a wrong-range decode. The explicit
    ``-color_range`` stream option persists the tag (ffprobe then reports it)
    while leaving the stored planes byte-identical to the literal input.
    """
    height, width = yuv.shape[:2]
    raw = np.ascontiguousarray(yuv.transpose(2, 0, 1)).tobytes()
    setparams = (
        "setparams=color_primaries=bt709:color_trc=iec61966-2-1:"
        "colorspace=%s:range=%s:chroma_location=left"
        % (_ffmpeg_colorspace(tag_matrix), tag_range)
    )
    argv = [
        "ffmpeg",
        "-y",
        "-v",
        "error",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "yuv444p",
        "-s",
        "%dx%d" % (width, height),
        "-r",
        "1",
        "-i",
        "-",
        "-vf",
        setparams,
        "-color_range",
        tag_range,
        "-c:v",
        "ffv1",
        "-pix_fmt",
        "yuv444p",
        path,
    ]
    runner.check(argv, stdin=raw, label="oracle:encode-yuv444-%s-%s" % (tag_matrix, tag_range))
    return path


def color_oracle_case(runner, tmpdir, tag_matrix, tag_range, name):
    """Encode the same literal BT.709 ramp YUV, but tag it with the given
    matrix/range, then decode honouring the declared signalling and compare the
    reconstructed RGB against the independent ramp target."""
    ramp = build_ramp()
    yuv = rgb_to_yuv(ramp, matrix="bt709", range_="tv")
    path = os.path.join(tmpdir, "ramp-%s.mkv" % name)
    write_yuv444_lossless(runner, yuv, path, tag_matrix=tag_matrix, tag_range=tag_range)
    meta = probe_video(runner, path)
    declared_matrix = _matrix_key(meta["matrix"]) or "bt709"
    declared_range = _range_key(meta["range"]) or "tv"
    frame = next(iter_frames(runner, path, "yuv444p", ramp.shape[1], ramp.shape[0]))
    planes = frame[1]
    decoded = planes_to_rgb(
        planes, matrix=declared_matrix, range_=declared_range, subsampled=False
    )
    diff = np.abs(decoded.astype(np.int16) - ramp.astype(np.int16)).astype(np.float64)
    n = ramp.shape[0] * ramp.shape[1]
    mae = float(diff.mean())
    outlier = float((diff.max(axis=-1) > OUTLIER_THRESHOLD).sum() / n)
    ok = (mae <= MAE_RGB_LIMIT) and (outlier <= OUTLIER_LIMIT)
    return {
        "name": name,
        "declared": {
            "matrix": meta["matrix"],
            "range": meta["range"],
            "primaries": meta["primaries"],
            "transfer": meta["transfer"],
        },
        "reconstructedWith": {"matrix": declared_matrix, "range": declared_range},
        "maeRGB": mae,
        "outlier": outlier,
        "pass": bool(ok),
    }


# --------------------------------------------------------------------------- #
# Structured result writer
# --------------------------------------------------------------------------- #

def make_check(cid, group, kind, expect, status, metrics=None, command=None,
               exit_code=None, notes=""):
    """kind: production | control | historical.
    expect: pass | fail. ``confirmed`` is only meaningful for controls."""
    confirmed = None
    if kind == "control":
        confirmed = (status == expect)
    return {
        "id": cid,
        "group": group,
        "kind": kind,
        "expect": expect,
        "status": status,
        "confirmed": confirmed,
        "metrics": metrics or {},
        "command": command,
        "exit": exit_code,
        "notes": notes,
    }


def summarize(checks):
    production = [c for c in checks if c["kind"] == "production"]
    controls = [c for c in checks if c["kind"] == "control"]
    historical = [c for c in checks if c["kind"] == "historical"]
    prod_pass = sum(1 for c in production if c["status"] == "pass")
    prod_fail = sum(1 for c in production if c["status"] != "pass")
    ctrl_ok = sum(1 for c in controls if c["confirmed"])
    ctrl_bad = sum(1 for c in controls if not c["confirmed"])
    hist_pass = sum(1 for c in historical if c["status"] == "pass")
    hist_fail = sum(1 for c in historical if c["status"] != "pass")
    errors = [c for c in checks if c["status"] == "error"]
    overall_ok = prod_fail == 0 and ctrl_bad == 0 and len(errors) == 0
    return {
        "production": {"total": len(production), "passed": prod_pass, "failed": prod_fail},
        "controls": {"total": len(controls), "confirmed": ctrl_ok, "unexpected": ctrl_bad},
        "historical": {"total": len(historical), "passed": hist_pass, "failed": hist_fail},
        "errors": len(errors),
        "overallPass": bool(overall_ok),
    }


def build_result(checks, runner, tool_versions, extra=None):
    return {
        "schema": "c05-comparator/1",
        "thresholds": {
            "maeY": MAE_Y_LIMIT,
            "maeRGB": MAE_RGB_LIMIT,
            "outlier": OUTLIER_LIMIT,
            "outlierThreshold": OUTLIER_THRESHOLD,
            "alphaMae": ALPHA_MAE_LIMIT,
            "windowSize": WINDOW_SIZE,
            "windowStride": WINDOW_STRIDE,
            "absMaeHistoricalLimit": ABS_MAE_HISTORICAL_LIMIT,
            "absOutlierHistoricalLimit": ABS_OUTLIER_HISTORICAL_LIMIT,
        },
        "recipe": {
            "reference": "floor((RGBA*A+127)/255), A'=255",
            "matrix": "bt709",
            "transfer": "iec61966-2-1",
            "range": "tv/limited",
            "chromaLocation": "left",
            "scaleFilter": RECIPE_SCALE,
            "outChromaLocation": "left",
            "swsFlags": SWS_FLAGS,
            "upsampling": "left-sited nearest 2x2 replication (frozen)",
            "tools": tool_versions,
        },
        "checks": checks,
        "summary": summarize(checks),
        "commands": runner.records,
        "extra": extra or {},
    }


def write_result(result, path):
    parent = os.path.dirname(os.path.abspath(path))
    if parent:
        os.makedirs(parent, exist_ok=True)
    with open(path, "w", encoding="utf-8") as fh:
        json.dump(result, fh, indent=2, sort_keys=True)
        fh.write("\n")
    return path


def make_tempdir(prefix="c05-"):
    return tempfile.mkdtemp(prefix=prefix)


def cleanup(path):
    shutil.rmtree(path, ignore_errors=True)
