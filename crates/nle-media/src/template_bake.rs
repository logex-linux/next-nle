//! M4 Sprint 2B — template MG auto-bake: offline rasterization of template SVG
//! frames into one straight-RGBA provider sequence.
//!
//! The native command `motion_template_bake` receives the template SVG frames
//! from the front end and needs a transparent RGBA provider that the existing
//! `Service::bake_motion` lane can bind. This module never decodes or renders
//! SVG in-process: it hands the bounded frame list to an out-of-process Node
//! helper (`scripts/template-raster.mjs`) that drives headless Chrome over a
//! single transparent shell page and writes raw straight-RGBA frames.
//!
//! # Helper protocol (stdin JSON -> stdout JSON)
//!
//! Request (written by `rasterize_svg_frames`, read by the helper):
//! ```json
//! {
//!   "width": 1920, "height": 1080,
//!   "svgs": ["<svg ...>...</svg>", ...],
//!   "outputPath": "<absolute staging path>/frames.rgba"
//! }
//! ```
//!
//! Success stdout:
//! ```json
//! { "ok": true, "frameCount": 60, "frameHashes": ["<64 lowercase hex>", ...] }
//! ```
//! `frameCount` must equal `svgs.length`; `frameHashes[i]` is the SHA-256 of
//! frame `i`'s `width * height * 4` straight RGBA bytes in file order.
//!
//! Failure stdout: `{ "ok": false, "code": "...", "message": "..." }` where
//! `code` is one of `TEMPLATE_RASTER_UNAVAILABLE`, `TEMPLATE_RASTER_INVALID`,
//! `TEMPLATE_RASTER_FAILED`, `TEMPLATE_RASTER_TIMEOUT` or `RESOURCE_LIMIT`;
//! anything else is mapped to `TEMPLATE_RASTER_FAILED`.
//!
//! # Fail-closed limits
//!
//! Canvas `1..=3840 x 1..=2160`, frames `1..=600`, each SVG `<= 2 MiB` and all
//! SVGs `<= 16 MiB` total. Every SVG must be a string containing `<svg`. The
//! helper runs with a 120 s deadline, a 2 MiB stdout budget, a 256 KiB stderr
//! budget and its whole process group (helper plus Chrome) is killed on
//! timeout, overflow or drop. The embedded helper is written once with
//! `create_new` to a private (`0600`) unique file in the system temp directory
//! and removed after use; it is never written inside the project tree.
//! `NLE_TEMPLATE_RASTERIZER` is the explicit test override (`.mjs`/`.js` run
//! through Node, anything else is executed directly).
//!
//! # Output
//!
//! `rasterize_svg_frames` writes the raw frames to the caller-provided staging
//! path, verifies the staged file size (`frameCount * width * height * 4`) and
//! re-computes every frame digest against the helper hashes before returning
//! the contract `sha256:<hex>` list. A failing call deletes the staging output;
//! a successful call keeps it for the caller to publish.

use crate::{digest, MediaError, Result};
use serde_json::{json, Value};
use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const MAX_WIDTH: u32 = 3840;
pub const MAX_HEIGHT: u32 = 2160;
pub const MAX_FRAMES: usize = 600;
pub const MAX_SVG_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_TOTAL_BYTES: usize = 16 * 1024 * 1024;
const HELPER_TIMEOUT: Duration = Duration::from_secs(120);
const HELPER_STDOUT_LIMIT: usize = 2 * 1024 * 1024;
const HELPER_STDERR_LIMIT: usize = 256 * 1024;
const TEMP_HELPER_PREFIX: &str = "next-nle-template-raster-";
const OVERRIDE_ENV: &str = "NLE_TEMPLATE_RASTERIZER";
const HELPER_CODES: [&str; 5] = [
    "TEMPLATE_RASTER_UNAVAILABLE",
    "TEMPLATE_RASTER_INVALID",
    "TEMPLATE_RASTER_FAILED",
    "TEMPLATE_RASTER_TIMEOUT",
    "RESOURCE_LIMIT",
];

/// One bounded request: template canvas dimensions, the SVG frame list in clip
/// order and the caller-owned staging output path.
#[derive(Debug, Clone)]
pub struct TemplateBakeRequest<'a> {
    pub width: u32,
    pub height: u32,
    pub svgs: &'a [String],
    pub output_path: &'a Path,
}

impl TemplateBakeRequest<'_> {
    /// Reject anything outside the documented budgets before a helper runs.
    pub fn validate(&self) -> Result<()> {
        if self.width == 0 || self.height == 0 {
            return Err(fail(
                "TEMPLATE_RASTER_INVALID",
                "template canvas dimensions must be positive",
            ));
        }
        if self.width > MAX_WIDTH || self.height > MAX_HEIGHT {
            return Err(fail(
                "RESOURCE_LIMIT",
                format!("template canvas exceeds {MAX_WIDTH}x{MAX_HEIGHT}"),
            ));
        }
        if self.svgs.is_empty() {
            return Err(fail(
                "TEMPLATE_RASTER_INVALID",
                "at least one template SVG frame is required",
            ));
        }
        if self.svgs.len() > MAX_FRAMES {
            return Err(fail(
                "RESOURCE_LIMIT",
                format!(
                    "template frame count {} exceeds {MAX_FRAMES}",
                    self.svgs.len()
                ),
            ));
        }
        let mut total: u64 = 0;
        for (index, svg) in self.svgs.iter().enumerate() {
            if svg.len() > MAX_SVG_BYTES {
                return Err(fail(
                    "RESOURCE_LIMIT",
                    format!("template frame {index} exceeds {MAX_SVG_BYTES} bytes"),
                ));
            }
            if !svg.contains("<svg") {
                return Err(fail(
                    "TEMPLATE_RASTER_INVALID",
                    format!("template frame {index} is not an SVG document"),
                ));
            }
            total = total
                .checked_add(svg.len() as u64)
                .ok_or_else(|| fail("RESOURCE_LIMIT", "template frame budget overflow"))?;
            if total > MAX_TOTAL_BYTES as u64 {
                return Err(fail(
                    "RESOURCE_LIMIT",
                    format!("template SVG frames exceed {MAX_TOTAL_BYTES} total bytes"),
                ));
            }
        }
        if self.output_path.to_str().is_none() {
            return Err(fail(
                "TEMPLATE_RASTER_FAILED",
                "staging output path is not UTF-8",
            ));
        }
        if !self.output_path.is_absolute() {
            return Err(fail(
                "TEMPLATE_RASTER_FAILED",
                "staging output path must be absolute",
            ));
        }
        Ok(())
    }
}

fn fail(code: &str, message: impl Into<String>) -> MediaError {
    MediaError::new(code, message)
}

fn frame_bytes(width: u32, height: u32) -> Result<usize> {
    let bytes = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| fail("RESOURCE_LIMIT", "template frame budget overflow"))?;
    usize::try_from(bytes).map_err(|_| fail("RESOURCE_LIMIT", "template frame budget overflow"))
}

/// Delete the staging output when rasterization fails; keep it on success for
/// the caller to publish.
struct StagingOutput {
    path: PathBuf,
    created_dir: Option<PathBuf>,
    keep: bool,
}

impl StagingOutput {
    fn prepare(path: &Path) -> Result<Self> {
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .ok_or_else(|| fail("TEMPLATE_RASTER_FAILED", "staging output has no parent"))?;
        let created_dir = if parent.exists() {
            None
        } else {
            std::fs::create_dir_all(parent).map_err(|error| {
                fail(
                    "TEMPLATE_RASTER_FAILED",
                    format!("staging directory unavailable: {error}"),
                )
            })?;
            Some(parent.to_path_buf())
        };
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(fail(
                    "TEMPLATE_RASTER_FAILED",
                    format!("stale staging output cannot be replaced: {error}"),
                ))
            }
        }
        Ok(Self {
            path: path.to_path_buf(),
            created_dir,
            keep: false,
        })
    }
}

impl Drop for StagingOutput {
    fn drop(&mut self) {
        if self.keep {
            return;
        }
        let _ = std::fs::remove_file(&self.path);
        if let Some(dir) = &self.created_dir {
            let _ = std::fs::remove_dir(dir);
        }
    }
}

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

fn node_executable() -> Result<PathBuf> {
    if let Some(configured) = std::env::var_os("NLE_NODE") {
        let path = PathBuf::from(configured);
        if path.is_file() {
            return Ok(path);
        }
        return Err(fail(
            "TEMPLATE_RASTER_UNAVAILABLE",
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
        "TEMPLATE_RASTER_UNAVAILABLE",
        "node executable is unavailable for template rasterization",
    ))
}

fn require_chrome() -> Result<()> {
    if let Some(configured) = std::env::var_os("NEXT_NLE_CHROME") {
        if PathBuf::from(configured).is_file() {
            return Ok(());
        }
        return Err(fail(
            "TEMPLATE_RASTER_UNAVAILABLE",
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
        "TEMPLATE_RASTER_UNAVAILABLE",
        "no Chromium-based browser was found for template rasterization",
    ))
}

/// Resolve the rasterizer: an explicit `NLE_TEMPLATE_RASTERIZER` replacement,
/// or the embedded helper written once to a fresh private temp file (never
/// inside the untrusted project tree).
fn resolve_helper() -> Result<ResolvedHelper> {
    if let Some(custom) = std::env::var_os(OVERRIDE_ENV) {
        let path = PathBuf::from(custom);
        if path.to_str().is_some_and(|text| !text.is_empty()) {
            if !path.is_file() {
                return Err(fail(
                    "TEMPLATE_RASTER_UNAVAILABLE",
                    "configured NLE_TEMPLATE_RASTERIZER helper is missing",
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
    let script = include_str!("../../../scripts/template-raster.mjs");
    static SCRIPT_SEQ: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "{TEMP_HELPER_PREFIX}{}-{}-{}.mjs",
        std::process::id(),
        SCRIPT_SEQ.fetch_add(1, Ordering::Relaxed),
        &digest(script.as_bytes())[..16]
    ));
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
fn run_helper(helper: &ResolvedHelper, request: &[u8]) -> Result<Value> {
    let mut command = Command::new(&helper.program);
    command
        .args(&helper.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_clear();
    // Never inherit the full environment: only the locale, temp and tool paths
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
            "TEMPLATE_RASTER_UNAVAILABLE",
            format!("cannot start template rasterizer: {error}"),
        )
    })?);
    let mut stdin = child
        .0
        .stdin
        .take()
        .ok_or_else(|| fail("TEMPLATE_RASTER_FAILED", "helper stdin unavailable"))?;
    let stdout = child
        .0
        .stdout
        .take()
        .ok_or_else(|| fail("TEMPLATE_RASTER_FAILED", "helper stdout unavailable"))?;
    let stderr = child
        .0
        .stderr
        .take()
        .ok_or_else(|| fail("TEMPLATE_RASTER_FAILED", "helper stderr unavailable"))?;
    let overflow = Arc::new(AtomicBool::new(false));
    let deadline = Instant::now() + HELPER_TIMEOUT;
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
            "TEMPLATE_RASTER_TIMEOUT",
            format!("template rasterizer exceeded {}s", HELPER_TIMEOUT.as_secs()),
        ));
    }
    let stderr_text = match &err {
        Ok(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        Err(_) => String::new(),
    };
    let snippet: String = stderr_text.chars().take(512).collect();
    if overflow.load(Ordering::Relaxed) {
        return Err(fail(
            "TEMPLATE_RASTER_FAILED",
            "template rasterizer output exceeded the bounded stdout/stderr budget",
        ));
    }
    let stdout = out.map_err(|error| {
        fail(
            "TEMPLATE_RASTER_FAILED",
            format!("template rasterizer output read failed: {error}"),
        )
    })?;
    let value: Value = serde_json::from_slice(&stdout).map_err(|_| {
        fail(
            "TEMPLATE_RASTER_FAILED",
            format!("template rasterizer emitted invalid JSON: {snippet}"),
        )
    })?;
    if value["ok"] == true {
        return Ok(value);
    }
    let raw_code = value["code"].as_str().unwrap_or("TEMPLATE_RASTER_FAILED");
    let code = if HELPER_CODES.contains(&raw_code) {
        raw_code
    } else {
        "TEMPLATE_RASTER_FAILED"
    };
    let message = value["message"]
        .as_str()
        .unwrap_or("template rasterizer failed");
    Err(fail(code, message))
}

/// Verify the staged RGBA file against the helper frame hashes.
fn verify_staged(
    file: &Path,
    frame_count: u64,
    frame_bytes: usize,
    expected: &[String],
) -> Result<()> {
    let metadata = std::fs::metadata(file).map_err(|error| {
        fail(
            "TEMPLATE_RASTER_FAILED",
            format!("staged template frames are missing: {error}"),
        )
    })?;
    let total = frame_count
        .checked_mul(frame_bytes as u64)
        .ok_or_else(|| fail("RESOURCE_LIMIT", "template frame budget overflow"))?;
    if metadata.len() != total {
        return Err(fail(
            "TEMPLATE_RASTER_FAILED",
            format!(
                "staged template frames are {} bytes, expected {total}",
                metadata.len()
            ),
        ));
    }
    let mut input = std::fs::File::open(file)?;
    let mut buffer = vec![0u8; frame_bytes];
    for (index, expected_hex) in expected.iter().enumerate() {
        input.read_exact(&mut buffer)?;
        let actual = digest(&buffer);
        if actual != *expected_hex {
            return Err(fail(
                "TEMPLATE_RASTER_FAILED",
                format!("staged frame {index} digest differs from helper frameHashes"),
            ));
        }
    }
    Ok(())
}

/// `behind_subject` templates must keep a transparent background; reject any
/// frame whose high-opacity pixels exceed the shared 45% budget.
fn verify_behind_subject_transparency(
    file: &Path,
    frame_count: u64,
    frame_bytes: usize,
    depth_layer: &str,
) -> Result<()> {
    if depth_layer != "behind_subject" {
        return Ok(());
    }
    let mut input = std::fs::File::open(file)?;
    let mut buffer = vec![0u8; frame_bytes];
    for index in 0..frame_count {
        input.read_exact(&mut buffer)?;
        crate::render::validate_behind_subject_frame(&buffer, index)?;
    }
    Ok(())
}

fn lowercase_hex64(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

/// Rasterize template SVG frames into one straight-RGBA provider sequence at
/// `output_path` and return each frame's `sha256:<hex>` digest.
///
/// The helper protocol and every fail-closed limit are documented in the module
/// header. The staging file is removed on failure and kept on success.
pub fn rasterize_svg_frames(
    width: u32,
    height: u32,
    svgs: &[String],
    output_path: &Path,
) -> Result<Vec<String>> {
    rasterize_svg_frames_for_depth_layer(width, height, svgs, output_path, "above_subject")
}

/// Rasterize template SVG frames and enforce the transparent-background guard
/// when the target MG clip uses `depthLayer == "behind_subject"`.
pub fn rasterize_svg_frames_for_depth_layer(
    width: u32,
    height: u32,
    svgs: &[String],
    output_path: &Path,
    depth_layer: &str,
) -> Result<Vec<String>> {
    TemplateBakeRequest {
        width,
        height,
        svgs,
        output_path,
    }
    .validate()?;
    let frame_bytes = frame_bytes(width, height)?;
    let mut staging = StagingOutput::prepare(output_path)?;
    let output_text = output_path
        .to_str()
        .ok_or_else(|| fail("TEMPLATE_RASTER_FAILED", "staging output path is not UTF-8"))?;
    let request = json!({
        "width": width,
        "height": height,
        "svgs": svgs,
        "outputPath": output_text,
    });
    let request_bytes = serde_json::to_vec(&request)?;
    let helper = resolve_helper()?;
    let value = run_helper(&helper, &request_bytes)?;
    drop(helper);

    let frame_count = svgs.len() as u64;
    if value["frameCount"].as_u64() != Some(frame_count) {
        return Err(fail(
            "TEMPLATE_RASTER_FAILED",
            "helper frame count differs from the requested sequence",
        ));
    }
    let raw_hashes = value["frameHashes"]
        .as_array()
        .filter(|items| items.len() as u64 == frame_count)
        .ok_or_else(|| {
            fail(
                "TEMPLATE_RASTER_FAILED",
                "helper frameHashes does not cover every frame",
            )
        })?;
    let mut expected = Vec::with_capacity(raw_hashes.len());
    for (index, item) in raw_hashes.iter().enumerate() {
        let text = item
            .as_str()
            .filter(|text| lowercase_hex64(text))
            .ok_or_else(|| {
                fail(
                    "TEMPLATE_RASTER_FAILED",
                    format!("helper frameHashes[{index}] is not a lowercase sha256 digest"),
                )
            })?;
        expected.push(text.to_owned());
    }
    verify_staged(output_path, frame_count, frame_bytes, &expected)?;
    verify_behind_subject_transparency(output_path, frame_count, frame_bytes, depth_layer)?;
    staging.keep = true;
    Ok(expected
        .into_iter()
        .map(|hex| format!("sha256:{hex}"))
        .collect())
}
