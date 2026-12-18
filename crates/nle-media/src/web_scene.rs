//! Adapted from OpenFilm (MIT License, Copyright (c) 2026 OpenFilm contributors); see THIRD_PARTY_NOTICES.md.
//! M4 Sprint 2A — offline Web Scene sandbox rendering and frame admission.
//!
//! A Web Scene is a single self-contained HTML file that draws into the DOM/SVG
//! and exposes `window.nleScene = { frame(t, ctx), ready?, durationSeconds? }`.
//! This module never renders a scene in-process: it reads the HTML bytes once
//! through the confined project reader, hands them to an out-of-process helper
//! (`scripts/web-scene-render.mjs`) that runs headless Chrome behind a
//! single-document loopback server, and admits the transparent RGBA frames the
//! helper produced.
//!
//! # Helper protocol (stdin JSON -> stdout JSON)
//!
//! Request (written by `render_web_scene`, read by the helper):
//! ```json
//! {
//!   "htmlBase64": "<scene HTML bytes, base64>",
//!   "width": 1920, "height": 1080,
//!   "fps": { "numerator": 30, "denominator": 1 },
//!   "frameCount": 60,
//!   "durationMicros": "2000000",
//!   "orientation": "16:9",
//!   "seed": 7,
//!   "props": { },
//!   "overrides": [ { "target": "scene", "key": "...", "property": "...", "value": ... } ],
//!   "depthLayer": "above_subject",
//!   "safeArea": { "top": 0.05, "right": 0.05, "bottom": 0.05, "left": 0.05 },
//!   "scenePath": "scenes/x.html",
//!   "timeline": { "startMicros": "0" },
//!   "subjects": [ null | { "anchorId": "...", "box": {...}, "confidence": 0.9, "tracking": null | {...} } ],
//!   "samples": [0, 12, 24, 36, 48, 59],
//!   "outputPath": "<absolute staging path>/frames.rgba"
//! }
//! ```
//!
//! Success stdout:
//! ```json
//! {
//!   "ok": true, "frameCount": 60, "frameHashes": ["<64 hex>", ...],
//!   "samples": [ { "timeMicros": "0", "frameIndex": 0,
//!                  "sha256A": "<hex>", "sha256B": "<hex>", "equal": true } ],
//!   "orderA": [1, 12, 24, 36, 48, 59, 0], "orderB": [59, 48, 36, 24, 12, 0],
//!   "sampledTimesMicros": ["0", "400000", ...],
//!   "forbiddenApis": [], "blockedRequests": [], "consoleErrors": [],
//!   "fontErrors": [], "textOverflows": [], "width": 1920, "height": 1080
//! }
//! ```
//! Failure stdout: `{ "ok": false, "code": "<WEB_SCENE_* | RESOURCE_LIMIT>", "message": "...", "detail": ... }`.
//!
//! `frameHashes`, `sha256A` and `sha256B` are raw 64-character lowercase hex
//! digests of straight RGBA frame bytes; this module normalizes them to the
//! contract `sha256:<hex>` form. Every other 64-hex digest in the admission
//! document is produced here, never by the helper.
//!
//! # Admission scope
//!
//! Admission proves, for the sampled clip-local times, that natural-order,
//! rotated and reversed re-renders are byte-identical, that no forbidden
//! non-deterministic API was called, that no animated state stays live
//! (`document.getAnimations()` is paused and sampled at `t`), and that every
//! rendered frame passed the resource/font/image/text-overflow checks. It does
//! not claim a mathematical proof over unsampled times.

use crate::{
    canonical_json, digest, hash_file, MediaError, ProjectRoot, RenderEngine, RenderSnapshot,
    Result,
};
use next_nle_contracts::PerceptionRect;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAX_HTML_BYTES: u64 = 8 * 1024 * 1024;
const MAX_WIDTH: u32 = 3840;
const MAX_HEIGHT: u32 = 2160;
const MAX_FRAMES: u64 = 600;
const MAX_TOTAL_BYTES: u64 = 1024 * 1024 * 1024;
const DEFAULT_HELPER_TIMEOUT_SECS: u64 = 120;
const EXTENDED_HELPER_TIMEOUT_SECS: u64 = 180;
const DEFAULT_BUDGET_MS: u64 = 110_000;
const EXTENDED_BUDGET_MS: u64 = 170_000;
const MAX_TOTAL_SUBFRAMES: u64 = 2600;
const HELPER_STDOUT_LIMIT: usize = 2 * 1024 * 1024;
const HELPER_STDERR_LIMIT: usize = 256 * 1024;
const MAX_SAMPLES: usize = 6;
/// Prefix of the embedded renderer's temp helper file (SEC-M-01 cleanup guard).
const TEMP_HELPER_PREFIX: &str = "next-nle-webscene-";
/// Prefix of the vendored Three.js temp file (`graphics == "webgl"` only).
const TEMP_VENDOR_PREFIX: &str = "next-nle-three-";
/// Single-file vendored Three.js r170 (MIT) served only to WebGL scenes.
const VENDOR_THREE_BYTES: &[u8] = include_bytes!("../../../scripts/vendor/three.min.js");
/// In-process Web Scene render concurrency slots (outer bound on helper processes).
const DEFAULT_RENDER_CONCURRENCY: usize = 2;
const MIN_RENDER_CONCURRENCY: usize = 1;
const MAX_RENDER_CONCURRENCY: usize = 8;
/// Runtime override for the slot count: `1..=8`; any other value falls back.
pub const RENDER_CONCURRENCY_ENV: &str = "NLE_WEB_SCENE_MAX_CONCURRENCY";
/// Fixed placeholder the bridge replaces with its one-time opaque admission id.
const ADMISSION_PLACEHOLDER: &str = "00000000-0000-4000-8000-000000000000";
const HELPER_CODES: [&str; 12] = [
    "WEB_SCENE_UNAVAILABLE",
    "WEB_SCENE_INVALID",
    "WEB_SCENE_PATH_DENIED",
    "WEB_SCENE_NETWORK_BLOCKED",
    "WEB_SCENE_NONDETERMINISTIC",
    "WEB_SCENE_CONSOLE_ERROR",
    "WEB_SCENE_RESOURCE_MISSING",
    "WEB_SCENE_TEXT_OVERFLOW",
    "WEB_SCENE_OVERRIDE_INVALID",
    "WEB_SCENE_UNSUPPORTED_CONTENT",
    "WEB_SCENE_TIMEOUT",
    "WEB_SCENE_FAILED",
];

/// Result of one admitted Web Scene render. The `result` value carries the full
/// `WebSceneRenderResult` shape with `admissionId: ""` for the bridge to fill.
#[derive(Debug, Clone)]
pub struct WebSceneRenderOutcome {
    pub clip_id: String,
    pub canvas_id: String,
    pub revision: u64,
    pub scene_path: String,
    pub scene_sha256: String,
    pub context_hash: String,
    pub overrides_hash: String,
    pub locator: String,
    pub source_hash: String,
    pub frame_count: u64,
    pub frame_hashes: Vec<String>,
    pub key: Value,
    pub admission: Value,
    pub result: Value,
}

fn fail(code: &str, message: impl Into<String>) -> MediaError {
    MediaError::new(code, message)
}

static ACTIVE_RENDER_SLOTS: Mutex<usize> = Mutex::new(0);

/// Slot count for this process: `NLE_WEB_SCENE_MAX_CONCURRENCY` when it parses
/// to `1..=8`, otherwise the default of 2.
fn render_concurrency_limit() -> usize {
    match std::env::var(RENDER_CONCURRENCY_ENV) {
        Ok(raw) => raw
            .trim()
            .parse::<usize>()
            .ok()
            .filter(|limit| (MIN_RENDER_CONCURRENCY..=MAX_RENDER_CONCURRENCY).contains(limit))
            .unwrap_or(DEFAULT_RENDER_CONCURRENCY),
        Err(_) => DEFAULT_RENDER_CONCURRENCY,
    }
}

/// One held Web Scene render slot. Dropping it releases the slot, so every exit
/// path of `render_web_scene` — success, error return or panic unwind — frees it.
#[derive(Debug)]
pub struct RenderSlot {
    _private: (),
}

impl Drop for RenderSlot {
    fn drop(&mut self) {
        let mut active = ACTIVE_RENDER_SLOTS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *active = active.saturating_sub(1);
    }
}

/// Claim one in-process render slot or fail closed immediately (never blocks).
/// `render_web_scene` takes a slot before it stages or spawns a helper, and tests
/// use the same handle to hold the limit open deterministically.
pub fn acquire_render_slot() -> Result<RenderSlot> {
    let limit = render_concurrency_limit();
    let mut active = ACTIVE_RENDER_SLOTS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if *active >= limit {
        return Err(MediaError::new(
            "RESOURCE_LIMIT",
            "Web Scene render concurrency limit reached",
        ));
    }
    *active += 1;
    Ok(RenderSlot { _private: () })
}

/// One approved, sourced semantic subject anchor bound to the pinned snapshot.
#[derive(Debug, Clone)]
struct ApprovedAnchor {
    id: String,
    label: String,
    start: i64,
    end: i64,
    observation_start: i64,
    observation_end: i64,
    bbox: Value,
    confidence: f64,
    run_id: String,
    observation_id: String,
}

impl ApprovedAnchor {
    /// The reviewed rectangle applies only while the frame time is inside both
    /// the approved anchor interval and the recorded observation interval.
    fn covers(&self, time: i64) -> bool {
        let start = self.start.max(self.observation_start);
        let end = self.end.min(self.observation_end);
        start < end && time >= start && time < end
    }
}

fn micros_of(value: &Value) -> Option<i64> {
    value.as_str().and_then(|text| text.parse::<i64>().ok())
}

/// A rectangle is evidence only when it is a real, bounded perception rectangle.
fn checked_bbox(value: &Value) -> Option<Value> {
    let rect = PerceptionRect::new(
        value["x"].as_f64()?,
        value["y"].as_f64()?,
        value["width"].as_f64()?,
        value["height"].as_f64()?,
    )
    .ok()?;
    serde_json::to_value(rect).ok()
}

fn selection_matches(snapshot: &RenderSnapshot, selection: &Value) -> bool {
    match snapshot.variant.strip_prefix("variant:") {
        Some(id) => selection["kind"] == "single" && selection["variantId"] == id,
        None => snapshot.variant == "base:" && selection["kind"] == "base",
    }
}

/// Resolve approved sourced subject anchors from the pinned snapshot alone.
///
/// Only `review.status == "approved"`, non-empty reviewer, `kind == "subject"`
/// anchors that link a same-project/same-canvas/same-selection recorded run and
/// a bounded semantic observation are admitted. Unapproved anchors, raw
/// observations and heuristic boxes are never read as truth. The returned list
/// is sorted by `(startMicros, endMicros, id)` so frame selection is
/// deterministic.
fn approved_anchors(
    engine: &RenderEngine,
    snapshot: &RenderSnapshot,
) -> Result<Vec<ApprovedAnchor>> {
    let project = &snapshot.project;
    let project_id = project["id"].as_str().unwrap_or_default();
    let canvas_id = snapshot.canvas["id"].as_str().unwrap_or_default();
    let project_revision = project["revision"].as_u64();
    let runs = project["perceptionRuns"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut anchors = Vec::new();
    for anchor in snapshot.semantic_anchors.iter() {
        if anchor["review"]["status"] != "approved"
            || anchor["kind"] != "subject"
            || !anchor["review"]["actor"]
                .as_str()
                .is_some_and(|actor| !actor.trim().is_empty())
        {
            continue;
        }
        let label = anchor["label"].as_str().unwrap_or_default();
        if label.trim().is_empty() {
            continue;
        }
        let (Some(run_id), Some(observation_id)) = (
            anchor["source"]["runId"].as_str(),
            anchor["source"]["observationId"].as_str(),
        ) else {
            continue;
        };
        let Some(run) = runs.iter().find(|run| run["id"] == run_id) else {
            continue;
        };
        if run["projectId"] != project_id || run["canvasId"] != canvas_id {
            continue;
        }
        let source_revision = run["sourceRevision"].as_u64();
        if source_revision
            .zip(project_revision)
            .map_or(true, |(source, current)| source > current)
        {
            continue;
        }
        if !selection_matches(snapshot, &run["selection"]) {
            continue;
        }
        // Re-verify the recorded run against the current plate/picture before admitting
        // its anchor as scene truth. A stale or tampered fingerprint contributes nothing.
        let expected_fingerprint = match run.get("evidenceDomain").and_then(Value::as_str) {
            Some("plate") => crate::perception::recorded_run_plate_input_fingerprint_with_engine(
                engine, snapshot, run,
            ),
            None | Some("picture") => {
                crate::perception::recorded_run_input_fingerprint_with_engine(engine, snapshot, run)
            }
            Some(_) => continue,
        };
        if expected_fingerprint
            .as_ref()
            .map(|expected| run["inputFingerprint"].as_str() != Some(expected.as_str()))
            .unwrap_or(true)
        {
            continue;
        }
        let Some(observation) = run["observations"].as_array().and_then(|observations| {
            observations
                .iter()
                .find(|observation| observation["observationId"] == observation_id)
        }) else {
            continue;
        };
        if observation["classification"] != "semantic"
            || checked_bbox(&observation["bbox"]).is_none()
        {
            continue;
        }
        let (Some(observation_start), Some(observation_end)) = (
            micros_of(&observation["startMicros"]),
            micros_of(&observation["endMicros"]),
        ) else {
            continue;
        };
        let (Some(start), Some(end)) = (
            micros_of(&anchor["startMicros"]),
            micros_of(&anchor["endMicros"]),
        ) else {
            continue;
        };
        if observation_end <= observation_start || end <= start {
            continue;
        }
        let Some(bbox) = checked_bbox(&anchor["bbox"]) else {
            continue;
        };
        let Some(confidence) = anchor["confidence"]
            .as_f64()
            .filter(|value| (0.0..=1.0).contains(value))
        else {
            continue;
        };
        let Some(anchor_id) = anchor["id"].as_str() else {
            continue;
        };
        anchors.push(ApprovedAnchor {
            id: anchor_id.to_owned(),
            label: label.to_owned(),
            start,
            end,
            observation_start,
            observation_end,
            bbox,
            confidence,
            run_id: run_id.to_owned(),
            observation_id: observation_id.to_owned(),
        });
    }
    anchors.sort_by(|a, b| (a.start, a.end, &a.id).cmp(&(b.start, b.end, &b.id)));
    Ok(anchors)
}

fn rect_numbers(bbox: &Value) -> (f64, f64, f64, f64) {
    (
        bbox["x"].as_f64().unwrap_or(0.0),
        bbox["y"].as_f64().unwrap_or(0.0),
        bbox["width"].as_f64().unwrap_or(0.0),
        bbox["height"].as_f64().unwrap_or(0.0),
    )
}

/// Interpolate the tracked subject box at an exact timeline microsecond using
/// the same linear rule as `interpolateTracking` in `@next-nle/motion-engine`:
/// exact samples return themselves, a gap or a discontinuous segment returns
/// `None`, and a value between two samples is linearly mixed.
fn interpolate_tracking(samples: &[ApprovedAnchor], time: i64) -> Option<Value> {
    if samples.is_empty() {
        return None;
    }
    if let Some(sample) = samples.iter().find(|sample| sample.start == time) {
        return Some(json!({
            "box": sample.bbox,
            "confidence": sample.confidence,
            "anchorId": sample.id,
            "interpolated": false,
        }));
    }
    let right_index = samples.iter().position(|sample| sample.start > time)?;
    if right_index == 0 {
        return None;
    }
    let left = &samples[right_index - 1];
    let right = &samples[right_index];
    // A gap between the two approved anchors is a break: never interpolate across it.
    if left.end < right.start {
        return None;
    }
    let span = (right.start - left.start) as f64;
    if span <= 0.0 || time <= left.start || time >= right.start {
        return None;
    }
    let ratio = (time - left.start) as f64 / span;
    let (lx, ly, lw, lh) = rect_numbers(&left.bbox);
    let (rx, ry, rw, rh) = rect_numbers(&right.bbox);
    let mix = |a: f64, b: f64| a + (b - a) * ratio;
    Some(json!({
        "box": {
            "x": mix(lx, rx),
            "y": mix(ly, ry),
            "width": mix(lw, rw),
            "height": mix(lh, rh),
        },
        "confidence": left.confidence.min(right.confidence),
        "anchorId": left.id,
        "interpolated": true,
    }))
}

/// Approved subject context for one clip-local frame time.
fn subject_at(anchors: &[ApprovedAnchor], timeline_time: i64) -> Value {
    let Some(anchor) = anchors.iter().find(|anchor| anchor.covers(timeline_time)) else {
        return Value::Null;
    };
    let same_run: Vec<ApprovedAnchor> = anchors
        .iter()
        .filter(|candidate| candidate.run_id == anchor.run_id)
        .cloned()
        .collect();
    let tracking = if same_run.len() > 1 {
        interpolate_tracking(&same_run, timeline_time).unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    json!({
        "anchorId": anchor.id,
        "box": anchor.bbox,
        "confidence": anchor.confidence,
        "tracking": tracking,
    })
}

fn frame_micros(index: u64, fps_numerator: i64, fps_denominator: i64) -> i64 {
    let value = i128::from(index) * 1_000_000 * i128::from(fps_denominator);
    let numerator = i128::from(fps_numerator);
    i64::try_from(value.div_euclid(numerator) + i128::from(value.rem_euclid(numerator) != 0))
        .unwrap_or(i64::MAX)
}

/// Deterministic sample indices: everything for short scenes, otherwise six
/// evenly spaced indices that always include the first and last frame.
fn sample_indices(frame_count: u64) -> Vec<u64> {
    if frame_count <= MAX_SAMPLES as u64 {
        return (0..frame_count).collect();
    }
    let span = frame_count - 1;
    let steps = (MAX_SAMPLES - 1) as u64;
    (0..MAX_SAMPLES as u64).map(|k| k * span / steps).collect()
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let packed = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((packed >> 18) & 63) as usize] as char);
        out.push(TABLE[((packed >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((packed >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(packed & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn is_hex64(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn prefixed_hex(value: &str, field: &str) -> Result<String> {
    if !is_hex64(value) {
        return Err(fail(
            "WEB_SCENE_FAILED",
            format!("helper {field} is not a lowercase sha256 hex digest"),
        ));
    }
    Ok(format!("sha256:{value}"))
}

/// Validate the project-relative scene path before any filesystem access.
fn validate_scene_path(path: &str) -> Result<()> {
    let schema = nle_core::schema::contract(nle_core::schema::Contract::Project);
    if schema
        .definition("WebSceneRef", &json!({ "path": path }))
        .is_err()
        || !path.ends_with(".html")
        || path.starts_with('/')
        || path.contains(['\\', ':'])
        || path.chars().any(|c| c.is_control())
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(fail(
            "WEB_SCENE_PATH_DENIED",
            "Web Scene path must be a project-relative POSIX .html path without traversal",
        ));
    }
    nle_core::normalize_locator(path).map_err(|_| {
        fail(
            "WEB_SCENE_PATH_DENIED",
            "Web Scene path is not a canonical locator",
        )
    })?;
    Ok(())
}

/// Read the scene HTML exactly once through the confined project reader.
fn read_scene_html(root: &ProjectRoot, path: &str) -> Result<(Vec<u8>, String)> {
    let confined =
        root.confine_input(path, MAX_HTML_BYTES)
            .map_err(|error| match error.code.as_str() {
                "INVALID_PATH" | "PATH_ESCAPE" | "SOURCE_CHANGED" => {
                    fail("WEB_SCENE_PATH_DENIED", error.message)
                }
                _ => error,
            })?;
    let mut html = Vec::new();
    std::fs::File::open(confined.path())?
        .take(MAX_HTML_BYTES + 1)
        .read_to_end(&mut html)?;
    if html.is_empty() {
        return Err(fail("WEB_SCENE_INVALID", "Web Scene HTML is empty"));
    }
    if html.len() as u64 > MAX_HTML_BYTES {
        return Err(fail("RESOURCE_LIMIT", "Web Scene HTML exceeds 8 MiB"));
    }
    Ok((html, confined.digest().to_owned()))
}

fn node_executable() -> Result<PathBuf> {
    if let Some(configured) = std::env::var_os("NLE_NODE") {
        let path = PathBuf::from(configured);
        if path.is_file() {
            return Ok(path);
        }
        return Err(fail(
            "WEB_SCENE_UNAVAILABLE",
            "configured NLE_NODE executable is missing",
        ));
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join("node");
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(fail(
        "WEB_SCENE_UNAVAILABLE",
        "node executable is unavailable",
    ))
}

fn require_chrome() -> Result<()> {
    if let Some(configured) = std::env::var_os("NEXT_NLE_CHROME") {
        if PathBuf::from(configured).is_file() {
            return Ok(());
        }
        return Err(fail(
            "WEB_SCENE_UNAVAILABLE",
            "configured NEXT_NLE_CHROME executable is missing",
        ));
    }
    for candidate in [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "/Applications/Google Chrome Canary.app/Contents/MacOS/Google Chrome Canary",
    ] {
        if Path::new(candidate).is_file() {
            return Ok(());
        }
    }
    Err(fail(
        "WEB_SCENE_UNAVAILABLE",
        "no Chromium-based browser was found for Web Scene rendering",
    ))
}

/// A resolved renderer helper: the program to spawn, its arguments, and — only
/// for the embedded temp helper — the path that must be removed on every exit
/// path (success, helper error, timeout, early `?` return or panic unwind).
struct ResolvedHelper {
    program: PathBuf,
    args: Vec<OsString>,
    cleanup: Option<PathBuf>,
}

impl Drop for ResolvedHelper {
    fn drop(&mut self) {
        if let Some(path) = &self.cleanup {
            let trusted = path.starts_with(std::env::temp_dir())
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(TEMP_HELPER_PREFIX));
            if trusted {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

/// Resolve the renderer executable: an explicit `NLE_WEB_SCENE_RENDERER`
/// replacement, or the embedded helper written once to a fresh private temp file
/// (never inside the untrusted project tree).
fn resolve_helper() -> Result<ResolvedHelper> {
    if let Some(custom) = std::env::var_os("NLE_WEB_SCENE_RENDERER") {
        let path = PathBuf::from(custom);
        if path.to_str().is_some_and(|text| !text.is_empty()) {
            if !path.is_file() {
                return Err(fail(
                    "WEB_SCENE_UNAVAILABLE",
                    "configured NLE_WEB_SCENE_RENDERER helper is missing",
                ));
            }
            let node_script = matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("mjs") | Some("js")
            );
            if node_script {
                let node = node_executable()?;
                return Ok(ResolvedHelper {
                    program: node,
                    args: vec![path.into_os_string()],
                    cleanup: None,
                });
            }
            return Ok(ResolvedHelper {
                program: path,
                args: Vec::new(),
                cleanup: None,
            });
        }
    }
    require_chrome()?;
    let node = node_executable()?;
    let script = include_str!("../../../scripts/web-scene-render.mjs");
    static SCRIPT_SEQ: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "{TEMP_HELPER_PREFIX}{}-{}-{}.mjs",
        std::process::id(),
        SCRIPT_SEQ.fetch_add(1, Ordering::Relaxed),
        &digest(script.as_bytes())[..16]
    ));
    // Owner-only mode (SEC-M-01): the embedded renderer is never world-readable.
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&path)?;
    file.write_all(script.as_bytes())?;
    file.sync_all()?;
    drop(file);
    Ok(ResolvedHelper {
        program: node,
        args: vec![path.clone().into_os_string()],
        cleanup: Some(path),
    })
}

/// Owner-only temp file holding the vendored Three.js bytes for one WebGL render.
/// Dropping it removes the file on every exit path (success, error or panic).
struct TempVendorFile {
    path: PathBuf,
}

impl TempVendorFile {
    fn create(bytes: &[u8]) -> Result<Self> {
        static VENDOR_SEQ: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "{TEMP_VENDOR_PREFIX}{}-{}-{}.js",
            std::process::id(),
            VENDOR_SEQ.fetch_add(1, Ordering::Relaxed),
            &digest(bytes)[..16]
        ));
        let mut file = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        Ok(Self { path })
    }
}

impl Drop for TempVendorFile {
    fn drop(&mut self) {
        let trusted = self.path.starts_with(std::env::temp_dir())
            && self
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(TEMP_VENDOR_PREFIX));
        if trusted {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

struct HelperChild(Child);
impl HelperChild {
    fn kill_group(&self) {
        // The helper and every browser it spawned share one process group.
        unsafe {
            libc::kill(-(self.0.id() as libc::pid_t), libc::SIGKILL);
        }
    }
}
impl Drop for HelperChild {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            self.kill_group();
            let _ = self.0.wait();
        }
    }
}

fn read_bounded(
    mut stream: impl Read,
    limit: usize,
    overflow: Arc<AtomicBool>,
) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut buffer = [0u8; 65536];
    loop {
        let count = stream.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        if out.len() + count > limit {
            overflow.store(true, Ordering::Relaxed);
            break;
        }
        out.extend_from_slice(&buffer[..count]);
    }
    Ok(out)
}

/// Run the out-of-process helper with bounded output and a hard deadline.
fn run_helper(helper: &ResolvedHelper, request: &[u8], timeout: Duration) -> Result<Value> {
    let mut command = Command::new(&helper.program);
    command
        .args(&helper.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_clear();
    // Never inherit the full environment: only the locale, temp and model paths
    // the helper legitimately needs cross the process boundary.
    for key in [
        "PATH",
        "HOME",
        "TMPDIR",
        "LANG",
        "LC_ALL",
        "NLE_NODE",
        "NEXT_NLE_CHROME",
    ] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    command.process_group(0);
    let mut child = HelperChild(command.spawn().map_err(|error| {
        fail(
            "WEB_SCENE_UNAVAILABLE",
            format!("cannot start Web Scene renderer: {error}"),
        )
    })?);
    let mut stdin = child
        .0
        .stdin
        .take()
        .ok_or_else(|| fail("WEB_SCENE_FAILED", "helper stdin unavailable"))?;
    let stdout = child
        .0
        .stdout
        .take()
        .ok_or_else(|| fail("WEB_SCENE_FAILED", "helper stdout unavailable"))?;
    let stderr = child
        .0
        .stderr
        .take()
        .ok_or_else(|| fail("WEB_SCENE_FAILED", "helper stderr unavailable"))?;
    let overflow = Arc::new(AtomicBool::new(false));
    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let (out, err) = std::thread::scope(|scope| {
        let payload = request.to_vec();
        scope.spawn(move || {
            let _ = stdin.write_all(&payload);
            let _ = stdin.flush();
            drop(stdin);
        });
        let out_flag = overflow.clone();
        let out_reader = scope.spawn(move || read_bounded(stdout, HELPER_STDOUT_LIMIT, out_flag));
        let err_flag = overflow.clone();
        let err_reader = scope.spawn(move || read_bounded(stderr, HELPER_STDERR_LIMIT, err_flag));
        loop {
            match child.0.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) => {}
                Err(_) => break,
            }
            if Instant::now() >= deadline {
                timed_out = true;
                child.kill_group();
                let _ = child.0.wait();
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        (
            out_reader.join().unwrap_or_else(|_| Ok(Vec::new())),
            err_reader.join().unwrap_or_else(|_| Ok(Vec::new())),
        )
    });
    if timed_out {
        return Err(fail(
            "WEB_SCENE_TIMEOUT",
            format!("Web Scene renderer exceeded {}s", timeout.as_secs()),
        ));
    }
    let stderr_text = match &err {
        Ok(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        Err(_) => String::new(),
    };
    let snippet: String = stderr_text.chars().take(512).collect();
    if overflow.load(Ordering::Relaxed) {
        return Err(fail(
            "WEB_SCENE_FAILED",
            "Web Scene renderer output exceeded the bounded stdout/stderr budget",
        ));
    }
    let stdout = out.map_err(|error| {
        fail(
            "WEB_SCENE_FAILED",
            format!("helper output read failed: {error}"),
        )
    })?;
    let value: Value = serde_json::from_slice(&stdout).map_err(|_| {
        fail(
            "WEB_SCENE_FAILED",
            format!("Web Scene renderer emitted invalid JSON: {snippet}"),
        )
    })?;
    if value["ok"] == true {
        return Ok(value);
    }
    let raw_code = value["code"].as_str().unwrap_or("WEB_SCENE_FAILED");
    let code = if HELPER_CODES.contains(&raw_code) {
        raw_code
    } else {
        "WEB_SCENE_FAILED"
    };
    let message = value["message"]
        .as_str()
        .unwrap_or("Web Scene renderer failed");
    let detail = match &value["detail"] {
        Value::Null => String::new(),
        other => format!(" ({other})"),
    };
    Err(fail(code, format!("{message}{detail}")))
}

struct StagingDir {
    path: PathBuf,
    released: bool,
}
impl StagingDir {
    fn create(root: &ProjectRoot, locator: &str) -> Result<Self> {
        let path = root
            .output(&format!("{locator}/frames.rgba"))
            .map_err(|error| fail("WEB_SCENE_FAILED", error.message))?;
        let dir = path
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| fail("WEB_SCENE_FAILED", "staging directory has no parent"))?;
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
            std::fs::create_dir_all(&dir)?;
        }
        Ok(Self {
            path: dir,
            released: false,
        })
    }
    fn frames(&self) -> PathBuf {
        self.path.join("frames.rgba")
    }
}
impl Drop for StagingDir {
    fn drop(&mut self) {
        if !self.released {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

/// Verify the staged RGBA file against the helper frame hashes.
fn verify_staged_frames(
    file: &Path,
    frame_count: u64,
    frame_bytes: usize,
    expected: &[String],
    depth_layer: &str,
) -> Result<()> {
    let metadata = std::fs::metadata(file)?;
    let total = frame_count
        .checked_mul(frame_bytes as u64)
        .ok_or_else(|| fail("RESOURCE_LIMIT", "Web Scene frame budget overflow"))?;
    if metadata.len() != total {
        return Err(fail(
            "WEB_SCENE_FAILED",
            format!(
                "staged frames file is {} bytes, expected {total}",
                metadata.len()
            ),
        ));
    }
    let mut input = std::fs::File::open(file)?;
    let mut buffer = vec![0u8; frame_bytes];
    for (index, expected_hash) in expected.iter().enumerate() {
        input.read_exact(&mut buffer)?;
        let actual = format!("sha256:{}", digest(&buffer));
        if actual != *expected_hash {
            return Err(fail(
                "WEB_SCENE_FAILED",
                format!("staged frame {index} digest differs from helper frameHashes"),
            ));
        }
        if depth_layer == "behind_subject" {
            crate::render::validate_behind_subject_frame(&buffer, index as u64)?;
        }
    }
    Ok(())
}

/// Shared Web Scene context hash used by both snapshot pinning and rendering.
///
/// Legacy `dom` scenes without motion blur hash the exact same context object as
/// before (zero drift). `graphics != "dom"`, an enabled `motionBlur` and (for
/// WebGL) the vendored Three.js digest are added only when they apply.
fn web_scene_context_hash(
    snapshot: &RenderSnapshot,
    clip: &Value,
    canvas: &Value,
    subjects: &[Value],
    scene_sha256: &str,
    approved_subjects: &Value,
) -> Result<String> {
    let scene_path = clip["webScene"]["path"]
        .as_str()
        .ok_or_else(|| fail("WEB_SCENE_INVALID", "Web Scene path is missing"))?;
    validate_scene_path(scene_path)?;
    let (width, height) = crate::render::dimensions(canvas)?;
    let fps = snapshot.project["timebase"]["fps"].clone();
    let fps_numerator = fps["numerator"].as_i64().unwrap_or(0);
    let fps_denominator = fps["denominator"].as_i64().unwrap_or(0);
    if fps_numerator <= 0 || fps_denominator <= 0 {
        return Err(fail(
            "WEB_SCENE_INVALID",
            "project fps must be a positive rational",
        ));
    }
    let duration = nle_core::timeline::micros(&clip["durationMicros"])?;
    let clip_start = nle_core::timeline::micros(&clip["startMicros"])?;
    if duration <= 0 {
        return Err(fail(
            "WEB_SCENE_INVALID",
            "Web Scene clip duration must be positive",
        ));
    }
    let seed = clip["seed"]
        .as_u64()
        .filter(|value| *value <= u64::from(u32::MAX))
        .ok_or_else(|| fail("WEB_SCENE_INVALID", "Web Scene seed must fit u32"))?;
    let props = clip
        .get("props")
        .filter(|value| value.is_object())
        .cloned()
        .ok_or_else(|| {
            fail(
                "WEB_SCENE_INVALID",
                "Web Scene clip props must be an object",
            )
        })?;
    let overrides = match clip.get("overrides") {
        Some(Value::Array(items)) => items.clone(),
        Some(_) => return Err(fail("WEB_SCENE_INVALID", "overrides must be an array")),
        None => Vec::new(),
    };
    let depth_layer = clip
        .get("depthLayer")
        .and_then(Value::as_str)
        .unwrap_or("above_subject")
        .to_owned();
    let orientation = canvas["aspectRatio"]
        .as_str()
        .ok_or_else(|| fail("WEB_SCENE_INVALID", "canvas aspectRatio is missing"))?
        .to_owned();
    let safe_area = canvas["safeArea"].clone();
    let subjects_hash = format!(
        "sha256:{}",
        digest(&canonical_json(&Value::Array(subjects.to_vec()))?)
    );
    let graphics = clip["webScene"]
        .get("graphics")
        .and_then(Value::as_str)
        .unwrap_or("dom");
    let motion_blur = clip["webScene"].get("motionBlur");
    let motion_blur_enabled = motion_blur.is_some_and(|value| {
        value
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    });
    let mut context = json!({
        "version": 1,
        "sceneSha256": scene_sha256,
        "width": width,
        "height": height,
        "fps": fps,
        "durationMicros": duration.to_string(),
        "clipStartMicros": clip_start.to_string(),
        "seed": seed,
        "props": props,
        "overrides": overrides,
        "depthLayer": depth_layer,
        "orientation": orientation,
        "safeArea": safe_area,
        "approvedSubjects": approved_subjects,
        "subjectsHash": subjects_hash,
    });
    let context_map = context
        .as_object_mut()
        .ok_or_else(|| fail("WEB_SCENE_FAILED", "context is not a JSON object"))?;
    if graphics != "dom" {
        context_map.insert("graphics".to_owned(), json!(graphics));
    }
    if motion_blur_enabled {
        context_map.insert(
            "motionBlur".to_owned(),
            motion_blur.cloned().unwrap_or(Value::Null),
        );
    }
    if graphics == "webgl" {
        context_map.insert(
            "vendorThreeSha256".to_owned(),
            json!(format!("sha256:{}", digest(VENDOR_THREE_BYTES))),
        );
    }
    Ok(format!("sha256:{}", digest(&canonical_json(&context)?)))
}

/// Recompute the live scene identity (scene bytes, context, overrides) for a
/// bound Web Scene clip. Used by snapshot pinning so a modified HTML file, a
/// revoked approval, a moved clip or a changed depth layer cannot reuse stale frames.
pub fn expected_web_scene_identity(
    engine: &RenderEngine,
    root: &ProjectRoot,
    snapshot: &RenderSnapshot,
    clip: &Value,
    canvas: &Value,
) -> Result<(String, String, String)> {
    let scene_path = clip["webScene"]["path"]
        .as_str()
        .ok_or_else(|| fail("WEB_SCENE_INVALID", "Web Scene path is missing"))?;
    validate_scene_path(scene_path)?;
    let fps = snapshot.project["timebase"]["fps"].clone();
    let fps_numerator = fps["numerator"].as_i64().unwrap_or(0);
    let fps_denominator = fps["denominator"].as_i64().unwrap_or(0);
    if fps_numerator <= 0 || fps_denominator <= 0 {
        return Err(fail(
            "WEB_SCENE_INVALID",
            "project fps must be a positive rational",
        ));
    }
    let duration = nle_core::timeline::micros(&clip["durationMicros"])?;
    let clip_start = nle_core::timeline::micros(&clip["startMicros"])?;
    if duration <= 0 {
        return Err(fail(
            "WEB_SCENE_INVALID",
            "Web Scene clip duration must be positive",
        ));
    }
    let frame_count_i128 = (i128::from(duration) * i128::from(fps_numerator)
        + 1_000_000 * i128::from(fps_denominator)
        - 1)
        / (1_000_000 * i128::from(fps_denominator));
    let frame_count = u64::try_from(frame_count_i128)
        .map_err(|_| fail("WEB_SCENE_INVALID", "Web Scene frame count overflow"))?;
    if frame_count == 0 || frame_count > MAX_FRAMES {
        return Err(fail(
            "RESOURCE_LIMIT",
            "Web Scene clip must render between 1 and 600 frames",
        ));
    }
    let overrides = match clip.get("overrides") {
        Some(Value::Array(items)) => items.clone(),
        Some(_) => return Err(fail("WEB_SCENE_INVALID", "overrides must be an array")),
        None => Vec::new(),
    };
    let (_html, scene_sha256) = read_scene_html(root, scene_path)?;
    let overrides_hash = format!(
        "sha256:{}",
        digest(&canonical_json(&Value::Array(overrides))?)
    );
    let anchors = approved_anchors(engine, snapshot)?;
    let approved_subjects = if anchors.is_empty() {
        Value::Null
    } else {
        Value::Array(anchors.iter().map(|anchor| json!({
            "id": anchor.id, "label": anchor.label,
            "startMicros": anchor.start.to_string(), "endMicros": anchor.end.to_string(),
            "observationStartMicros": anchor.observation_start.to_string(),
            "observationEndMicros": anchor.observation_end.to_string(),
            "bbox": anchor.bbox, "confidence": anchor.confidence,
            "source": {"runId": anchor.run_id, "observationId": anchor.observation_id},
        })).collect())
    };
    let subjects: Vec<Value> = (0..frame_count)
        .map(|index| {
            let local = frame_micros(index, fps_numerator, fps_denominator);
            subject_at(&anchors, clip_start + local)
        })
        .collect();
    let context_hash = web_scene_context_hash(
        snapshot,
        clip,
        canvas,
        &subjects,
        &scene_sha256,
        &approved_subjects,
    )?;
    Ok((scene_sha256, context_hash, overrides_hash))
}

/// Render and admit one Web Scene MG clip against the pinned snapshot.
pub fn render_web_scene(
    engine: &RenderEngine,
    snapshot: &RenderSnapshot,
    clip: &Value,
    canvas: &Value,
) -> Result<WebSceneRenderOutcome> {
    if clip["type"] != "mg" {
        return Err(fail(
            "WEB_SCENE_INVALID",
            "Web Scene clip must be an MG clip",
        ));
    }
    if clip["shotId"] != "web-scene" {
        return Err(fail(
            "WEB_SCENE_INVALID",
            "Web Scene clip must use shotId web-scene",
        ));
    }
    let scene = clip
        .get("webScene")
        .filter(|value| value.is_object())
        .ok_or_else(|| {
            fail(
                "WEB_SCENE_INVALID",
                "Web Scene clip requires a webScene reference",
            )
        })?;
    let scene_path = scene["path"]
        .as_str()
        .ok_or_else(|| fail("WEB_SCENE_PATH_DENIED", "Web Scene path is missing"))?;
    validate_scene_path(scene_path)?;

    let project_schema = nle_core::schema::contract(nle_core::schema::Contract::Project);
    project_schema
        .definition("CanvasSpec", canvas)
        .map_err(|_| fail("WEB_SCENE_INVALID", "canvas is not a valid CanvasSpec"))?;
    if canvas["id"] != snapshot.canvas["id"] {
        return Err(fail(
            "WEB_SCENE_INVALID",
            "canvas does not belong to the pinned snapshot",
        ));
    }
    let (width, height) = crate::render::dimensions(canvas)?;
    if width > MAX_WIDTH || height > MAX_HEIGHT {
        return Err(fail(
            "RESOURCE_LIMIT",
            "Web Scene canvas must be at most 3840x2160",
        ));
    }
    let fps = snapshot.project["timebase"]["fps"].clone();
    let fps_numerator = fps["numerator"].as_i64().unwrap_or(0);
    let fps_denominator = fps["denominator"].as_i64().unwrap_or(0);
    if fps_numerator <= 0 || fps_denominator <= 0 {
        return Err(fail(
            "WEB_SCENE_INVALID",
            "project fps must be a positive rational",
        ));
    }
    let duration = nle_core::timeline::micros(&clip["durationMicros"])?;
    if duration <= 0 {
        return Err(fail(
            "WEB_SCENE_INVALID",
            "Web Scene clip duration must be positive",
        ));
    }
    let clip_start = nle_core::timeline::micros(&clip["startMicros"])?;
    let frame_count_i128 = (i128::from(duration) * i128::from(fps_numerator)
        + 1_000_000 * i128::from(fps_denominator)
        - 1)
        / (1_000_000 * i128::from(fps_denominator));
    let frame_count = u64::try_from(frame_count_i128)
        .map_err(|_| fail("WEB_SCENE_INVALID", "Web Scene frame count overflow"))?;
    if frame_count == 0 || frame_count > MAX_FRAMES {
        return Err(fail(
            "RESOURCE_LIMIT",
            "Web Scene clip must render between 1 and 600 frames",
        ));
    }
    let frame_bytes = crate::render::frame_bytes(width, height)?;
    if frame_count
        .checked_mul(frame_bytes as u64)
        .map_or(true, |total| total > MAX_TOTAL_BYTES)
    {
        return Err(fail(
            "RESOURCE_LIMIT",
            "Web Scene sequence exceeds the 1 GiB frame budget",
        ));
    }
    let clip_id = clip["id"]
        .as_str()
        .ok_or_else(|| fail("WEB_SCENE_INVALID", "Web Scene clip id is missing"))?
        .to_owned();
    let canvas_id = canvas["id"]
        .as_str()
        .ok_or_else(|| fail("WEB_SCENE_INVALID", "canvas id is missing"))?
        .to_owned();
    let revision = snapshot.project["revision"].as_u64().unwrap_or(0);
    let seed = clip["seed"]
        .as_u64()
        .filter(|value| *value <= u64::from(u32::MAX))
        .ok_or_else(|| fail("WEB_SCENE_INVALID", "Web Scene seed must fit u32"))?;
    let props = clip
        .get("props")
        .filter(|value| value.is_object())
        .cloned()
        .ok_or_else(|| {
            fail(
                "WEB_SCENE_INVALID",
                "Web Scene clip props must be an object",
            )
        })?;
    let overrides = match clip.get("overrides") {
        Some(Value::Array(items)) => items.clone(),
        Some(_) => return Err(fail("WEB_SCENE_INVALID", "overrides must be an array")),
        None => Vec::new(),
    };
    let depth_layer = clip
        .get("depthLayer")
        .and_then(Value::as_str)
        .unwrap_or("above_subject")
        .to_owned();
    if !matches!(depth_layer.as_str(), "above_subject" | "behind_subject") {
        return Err(fail("WEB_SCENE_INVALID", "invalid depthLayer"));
    }
    let orientation = canvas["aspectRatio"]
        .as_str()
        .ok_or_else(|| fail("WEB_SCENE_INVALID", "canvas aspectRatio is missing"))?
        .to_owned();
    let safe_area = canvas["safeArea"].clone();
    let handoff_in = clip
        .get("handoffIn")
        .or_else(|| clip.get("handoff"))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let handoff_out = clip.get("handoffOut").cloned().unwrap_or_else(|| json!({}));
    if !handoff_in.is_object() || !handoff_out.is_object() {
        return Err(fail(
            "WEB_SCENE_INVALID",
            "Web Scene handoff values must be objects",
        ));
    }

    let (html, scene_sha256) = read_scene_html(&engine.root, scene_path)?;
    let overrides_hash = format!(
        "sha256:{}",
        digest(&canonical_json(&Value::Array(overrides.clone()))?)
    );
    let anchors = approved_anchors(engine, snapshot)?;
    let approved_subjects = if anchors.is_empty() {
        Value::Null
    } else {
        Value::Array(
            anchors
                .iter()
                .map(|anchor| {
                    json!({
                        "id": anchor.id,
                        "label": anchor.label,
                        "startMicros": anchor.start.to_string(),
                        "endMicros": anchor.end.to_string(),
                        "observationStartMicros": anchor.observation_start.to_string(),
                        "observationEndMicros": anchor.observation_end.to_string(),
                        "bbox": anchor.bbox,
                        "confidence": anchor.confidence,
                        "source": {"runId": anchor.run_id, "observationId": anchor.observation_id},
                    })
                })
                .collect(),
        )
    };
    let subjects: Vec<Value> = (0..frame_count)
        .map(|index| {
            let local = frame_micros(index, fps_numerator, fps_denominator);
            subject_at(&anchors, clip_start + local)
        })
        .collect();
    let context_hash = web_scene_context_hash(
        snapshot,
        clip,
        canvas,
        &subjects,
        &scene_sha256,
        &approved_subjects,
    )?;
    let samples = sample_indices(frame_count);
    let graphics = match clip["webScene"].get("graphics") {
        None | Some(Value::Null) => "dom",
        Some(value) => match value.as_str() {
            Some(mode @ ("dom" | "canvas2d" | "webgl")) => mode,
            _ => {
                return Err(fail(
                    "WEB_SCENE_INVALID",
                    "webScene.graphics must be one of dom, canvas2d or webgl",
                ));
            }
        },
    };
    let motion_blur = clip["webScene"].get("motionBlur").cloned();
    let mut motion_blur_enabled = false;
    let mut effective_samples = 1u64;
    if let Some(mb) = motion_blur.as_ref().filter(|value| !value.is_null()) {
        let Some(enabled) = mb.get("enabled").and_then(Value::as_bool) else {
            return Err(fail(
                "WEB_SCENE_INVALID",
                "webScene.motionBlur.enabled must be a boolean",
            ));
        };
        let Some(samples_count) = mb
            .get("samples")
            .and_then(Value::as_u64)
            .filter(|n| (2..=16).contains(n))
        else {
            return Err(fail(
                "WEB_SCENE_INVALID",
                "webScene.motionBlur.samples must be an integer in 2..=16",
            ));
        };
        let Some(_shutter) = mb
            .get("shutterAngle")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && (0.0..=360.0).contains(v))
        else {
            return Err(fail(
                "WEB_SCENE_INVALID",
                "webScene.motionBlur.shutterAngle must be finite in 0..=360",
            ));
        };
        motion_blur_enabled = enabled;
        if enabled {
            effective_samples = samples_count;
        }
    }
    let total_subframes =
        (frame_count + 1 + 2 * samples.len() as u64).saturating_mul(effective_samples);
    if total_subframes > MAX_TOTAL_SUBFRAMES {
        return Err(fail(
            "RESOURCE_LIMIT",
            format!(
                "Web Scene sub-frame budget exceeded: {total_subframes} > {MAX_TOTAL_SUBFRAMES}"
            ),
        ));
    }
    let extended_timeout = graphics == "webgl" || motion_blur_enabled;
    let helper_timeout = Duration::from_secs(if extended_timeout {
        EXTENDED_HELPER_TIMEOUT_SECS
    } else {
        DEFAULT_HELPER_TIMEOUT_SECS
    });
    let budget_ms = if extended_timeout {
        EXTENDED_BUDGET_MS
    } else {
        DEFAULT_BUDGET_MS
    };
    let digest_key = json!({
        "version": 1,
        "sceneSha256": scene_sha256,
        "contextHash": context_hash,
        "overridesHash": overrides_hash,
        "clipId": clip_id,
        "canvasId": canvas_id,
        "revision": revision,
    });
    let key_digest = digest(&canonical_json(&digest_key)?);
    // Outer concurrency limit: fail closed before a helper process or a staging
    // directory exists. The slot is released on every exit path by `RenderSlot`.
    let _slot = acquire_render_slot()?;
    let staging_locator = format!(".web-scene/.staging-{key_digest}");
    let staging = StagingDir::create(&engine.root, &staging_locator)?;
    let staging_frames = staging.frames();
    let vendor_three = if graphics == "webgl" {
        Some(TempVendorFile::create(VENDOR_THREE_BYTES)?)
    } else {
        None
    };
    let vendor_three_path = match &vendor_three {
        Some(vendor) => Some(
            vendor
                .path
                .to_str()
                .ok_or_else(|| fail("WEB_SCENE_FAILED", "vendor path is not UTF-8"))?
                .to_owned(),
        ),
        None => None,
    };

    let mut request = json!({
        "htmlBase64": base64_encode(&html),
        "width": width,
        "height": height,
        "fps": {"numerator": fps_numerator, "denominator": fps_denominator},
        "frameCount": frame_count,
        "durationMicros": duration.to_string(),
        "orientation": orientation,
        "seed": seed,
        "props": props,
        "overrides": overrides,
        "depthLayer": depth_layer,
        "safeArea": safe_area,
        "scenePath": scene_path,
        "timeline": {"startMicros": clip_start.to_string()},
        "subjects": subjects,
        "samples": samples,
        "graphics": graphics,
        "motionBlur": motion_blur.clone().unwrap_or(Value::Null),
        "budgetMs": budget_ms,
        "outputPath": staging_frames
            .to_str()
            .ok_or_else(|| fail("WEB_SCENE_FAILED", "staging path is not UTF-8"))?,
    });
    if let Some(path) = vendor_three_path {
        request["vendorThreePath"] = json!(path);
    }
    let request_bytes = serde_json::to_vec(&request)?;
    // The temp helper file is removed by `ResolvedHelper::drop`, so the cleanup
    // also runs when `run_helper` fails, times out, overflows or panics
    // (SEC-M-01).
    let resolved = resolve_helper()?;
    let helper = run_helper(&resolved, &request_bytes, helper_timeout)?;

    if helper["frameCount"].as_u64() != Some(frame_count) {
        return Err(fail(
            "WEB_SCENE_FAILED",
            "helper frame count differs from the requested sequence",
        ));
    }
    if helper["width"].as_u64() != Some(u64::from(width))
        || helper["height"].as_u64() != Some(u64::from(height))
    {
        return Err(fail(
            "WEB_SCENE_FAILED",
            "helper canvas dimensions differ from the request",
        ));
    }
    let raw_hashes = helper["frameHashes"]
        .as_array()
        .filter(|items| items.len() as u64 == frame_count)
        .ok_or_else(|| fail("WEB_SCENE_FAILED", "helper frameHashes length mismatch"))?;
    let frame_hashes: Vec<String> = raw_hashes
        .iter()
        .enumerate()
        .map(|(index, value)| {
            value
                .as_str()
                .ok_or_else(|| fail("WEB_SCENE_FAILED", "helper frame hash is not a string"))
                .and_then(|text| prefixed_hex(text, &format!("frameHashes[{index}]")))
        })
        .collect::<Result<Vec<_>>>()?;

    let empty_list = |name: &str| -> Result<Vec<String>> {
        let items = helper[name].as_array().ok_or_else(|| {
            fail(
                "WEB_SCENE_FAILED",
                format!("helper {name} must be an array"),
            )
        })?;
        let mut values = Vec::new();
        for item in items {
            values.push(
                item.as_str()
                    .ok_or_else(|| {
                        fail(
                            "WEB_SCENE_FAILED",
                            format!("helper {name} entries must be strings"),
                        )
                    })?
                    .to_owned(),
            );
        }
        Ok(values)
    };
    let forbidden_apis = empty_list("forbiddenApis")?;
    let blocked_requests = empty_list("blockedRequests")?;
    let console_errors = empty_list("consoleErrors")?;
    let font_errors = empty_list("fontErrors")?;
    let text_overflows = empty_list("textOverflows")?;
    if !forbidden_apis.is_empty() {
        return Err(fail(
            "WEB_SCENE_NONDETERMINISTIC",
            format!("forbidden API calls: {}", forbidden_apis.join(", ")),
        ));
    }
    if !blocked_requests.is_empty() {
        return Err(fail(
            "WEB_SCENE_NETWORK_BLOCKED",
            format!("blocked requests: {}", blocked_requests.join(", ")),
        ));
    }
    if !console_errors.is_empty() {
        return Err(fail(
            "WEB_SCENE_CONSOLE_ERROR",
            format!("console errors: {}", console_errors.join(" | ")),
        ));
    }
    if !font_errors.is_empty() {
        return Err(fail(
            "WEB_SCENE_RESOURCE_MISSING",
            format!("font errors: {}", font_errors.join(" | ")),
        ));
    }
    if !text_overflows.is_empty() {
        return Err(fail(
            "WEB_SCENE_TEXT_OVERFLOW",
            format!("text overflow: {}", text_overflows.join(" | ")),
        ));
    }

    let order_a: Vec<u64> = helper["orderA"]
        .as_array()
        .ok_or_else(|| fail("WEB_SCENE_FAILED", "helper orderA must be an array"))?
        .iter()
        .map(|value| {
            value
                .as_u64()
                .filter(|index| *index < frame_count)
                .ok_or_else(|| fail("WEB_SCENE_FAILED", "helper orderA index is invalid"))
        })
        .collect::<Result<Vec<_>>>()?;
    let order_b: Vec<u64> = helper["orderB"]
        .as_array()
        .ok_or_else(|| fail("WEB_SCENE_FAILED", "helper orderB must be an array"))?
        .iter()
        .map(|value| {
            value
                .as_u64()
                .filter(|index| *index < frame_count)
                .ok_or_else(|| fail("WEB_SCENE_FAILED", "helper orderB index is invalid"))
        })
        .collect::<Result<Vec<_>>>()?;
    if order_a.is_empty()
        || order_a.len() > MAX_SAMPLES
        || order_b.is_empty()
        || order_b.len() > MAX_SAMPLES
        || order_a.len() != samples.len()
        || order_b.len() != samples.len()
    {
        return Err(fail(
            "WEB_SCENE_FAILED",
            "helper admission orders must cover the exact sample set",
        ));
    }
    let expected_order: BTreeSet<u64> = samples.iter().copied().collect();
    for order in [&order_a, &order_b] {
        let seen: BTreeSet<u64> = order.iter().copied().collect();
        if seen != expected_order || order.iter().any(|index| !samples.contains(index)) {
            return Err(fail(
                "WEB_SCENE_FAILED",
                "helper admission order does not match the sampled frames",
            ));
        }
    }
    if samples.len() >= 2 && order_a == order_b {
        return Err(fail(
            "WEB_SCENE_NONDETERMINISTIC",
            "helper admission orders must differ for multi-frame scenes",
        ));
    }
    let helper_samples = helper["samples"]
        .as_array()
        .filter(|items| items.len() == samples.len())
        .ok_or_else(|| fail("WEB_SCENE_FAILED", "helper sample count mismatch"))?;
    let mut admission_samples = Vec::new();
    let mut sampled_times = Vec::new();
    for (position, index) in samples.iter().enumerate() {
        let record = &helper_samples[position];
        let local_micros = frame_micros(*index, fps_numerator, fps_denominator);
        let time_text = record["timeMicros"]
            .as_str()
            .ok_or_else(|| fail("WEB_SCENE_FAILED", "helper sample time is missing"))?;
        if record["frameIndex"].as_u64() != Some(*index) || time_text != local_micros.to_string() {
            return Err(fail(
                "WEB_SCENE_FAILED",
                "helper sample identity differs from the requested sample set",
            ));
        }
        if record["equal"] != true {
            return Err(fail(
                "WEB_SCENE_NONDETERMINISTIC",
                format!("sample frame {index} differs across render order"),
            ));
        }
        let sha_a = prefixed_hex(
            record["sha256A"]
                .as_str()
                .ok_or_else(|| fail("WEB_SCENE_FAILED", "helper sha256A is missing"))?,
            "sha256A",
        )?;
        let sha_b = prefixed_hex(
            record["sha256B"]
                .as_str()
                .ok_or_else(|| fail("WEB_SCENE_FAILED", "helper sha256B is missing"))?,
            "sha256B",
        )?;
        if sha_a != frame_hashes[*index as usize] || sha_b != frame_hashes[*index as usize] {
            return Err(fail(
                "WEB_SCENE_NONDETERMINISTIC",
                format!("sample frame {index} re-render digest differs from natural order"),
            ));
        }
        sampled_times.push(time_text.to_owned());
        admission_samples.push(json!({
            "timeMicros": time_text,
            "frameIndex": index,
            "sha256A": sha_a,
            "sha256B": sha_b,
            "equal": true,
        }));
    }
    let helper_times = helper["sampledTimesMicros"]
        .as_array()
        .ok_or_else(|| fail("WEB_SCENE_FAILED", "helper sampledTimesMicros is missing"))?;
    if helper_times.len() != sampled_times.len()
        || helper_times
            .iter()
            .zip(&sampled_times)
            .any(|(value, expected)| value.as_str() != Some(expected.as_str()))
    {
        return Err(fail(
            "WEB_SCENE_FAILED",
            "helper sampledTimesMicros differs from the requested sample set",
        ));
    }

    verify_staged_frames(
        &staging_frames,
        frame_count,
        frame_bytes,
        &frame_hashes,
        &depth_layer,
    )?;

    let admission = json!({
        "status": "pass",
        "algorithm": "web-scene-admission-v1",
        "sampledTimesMicros": sampled_times,
        "orderA": order_a,
        "orderB": order_b,
        "samples": admission_samples,
        "forbiddenApis": forbidden_apis,
        "blockedRequests": blocked_requests,
        "consoleErrors": console_errors,
        "fontErrors": font_errors,
        "textOverflows": text_overflows,
    });
    nle_core::schema::contract(nle_core::schema::Contract::Rpc)
        .definition("WebSceneAdmission", &admission)
        .map_err(|error| {
            fail(
                "WEB_SCENE_FAILED",
                format!("admission document invalid: {}", error.message),
            )
        })?;

    // Outer cumulative disk budget: evict stale unprotected cache units or fail
    // closed before this sequence is published. On failure the staged frames are
    // removed by `StagingDir`'s drop. Both the staging directory and the target
    // unit stay protected.
    let frame_total_bytes = frame_count
        .checked_mul(frame_bytes as u64)
        .ok_or_else(|| fail("RESOURCE_LIMIT", "Web Scene frame budget overflow"))?;
    crate::cache::enforce_cache_quota(
        &engine.root,
        frame_total_bytes,
        &[staging_locator.clone(), format!(".web-scene/{key_digest}")],
    )?;

    // Publish the staged sequence atomically under its content determinant.
    let target_locator = format!(".web-scene/{key_digest}/frames.rgba");
    let target_path = engine
        .root
        .output(&target_locator)
        .map_err(|error| fail("WEB_SCENE_FAILED", error.message))?;
    let publish = if target_path.try_exists()? {
        verify_staged_frames(
            &target_path,
            frame_count,
            frame_bytes,
            &frame_hashes,
            &depth_layer,
        )
        .map_err(|_| {
            fail(
                "WEB_SCENE_NONDETERMINISTIC",
                "published Web Scene frames differ for identical determinants",
            )
        })
    } else {
        crate::cache::publish_new(&staging_frames, &target_path).map_err(|error| {
            fail(
                "WEB_SCENE_FAILED",
                format!("publish Web Scene frames failed: {error}"),
            )
        })
    };
    publish?;
    let source_hash = hash_file(&target_path)?;

    let mut key = json!({
        "shotId": "web-scene",
        "sourceHash": source_hash,
        "props": props,
        "viewport": canvas,
        "seed": seed,
        "handoffIn": handoff_in,
        "handoffOut": handoff_out,
        "codec": "ffv1",
        "fps": fps,
        "durationMicros": duration.to_string(),
        "webScene": {
            "path": scene_path,
            "sha256": scene_sha256,
            "contextHash": context_hash,
            "overridesHash": overrides_hash,
        },
    });
    if !overrides.is_empty() {
        key["overrides"] = Value::Array(overrides.clone());
    }

    let admission_document = json!({
        "clipId": clip_id,
        "canvasId": canvas_id,
        "revision": revision,
        "scenePath": scene_path,
        "sceneSha256": scene_sha256,
        "contextHash": context_hash,
        "overridesHash": overrides_hash,
        "locator": target_locator,
        "sourceHash": source_hash,
        "frameCount": frame_count,
        "frameHashes": frame_hashes,
        "key": key,
        "admission": admission,
    });
    let admission_locator = format!(".web-scene/{key_digest}/admission.json");
    let admission_path = engine
        .root
        .output(&admission_locator)
        .map_err(|error| fail("WEB_SCENE_FAILED", error.message))?;
    crate::cache::atomic_write(&admission_path, &serde_json::to_vec(&admission_document)?)?;

    let mut result = json!({
        "clipId": clip_id,
        "canvasId": canvas_id,
        "revision": revision,
        "scene": {"path": scene_path, "sha256": scene_sha256},
        "contextHash": context_hash,
        "overridesHash": overrides_hash,
        "admissionId": ADMISSION_PLACEHOLDER,
        "locator": target_locator,
        "sourceHash": source_hash,
        "frameCount": frame_count,
        "frameHashes": frame_hashes,
        "key": key,
        "admission": admission,
    });
    nle_core::schema::contract(nle_core::schema::Contract::Rpc)
        .definition("WebSceneRenderResult", &result)
        .map_err(|error| {
            fail(
                "WEB_SCENE_FAILED",
                format!(
                    "render result does not match WebSceneRenderResult: {}",
                    error.message
                ),
            )
        })?;
    result["admissionId"] = "".into();

    Ok(WebSceneRenderOutcome {
        clip_id: clip_id.clone(),
        canvas_id,
        revision,
        scene_path: scene_path.to_owned(),
        scene_sha256,
        context_hash,
        overrides_hash,
        locator: target_locator,
        source_hash,
        frame_count,
        frame_hashes,
        key,
        admission,
        result,
    })
}
