//! M3 Sprint 1 — deterministic, local perception analysis for `nle-media`.
//!
//! The only shipped backend is `rgba-edge-saliency-v1`. It is a *saliency* heuristic and
//! never a semantic/person model: its observations are `classification: saliency`, it never
//! reports a semantic class, and it can never clear a semantic subject requirement.
//!
//! Nothing here reads a clock, a random source, the network or any ambient state that is not
//! itself part of the declared, measured environment. A run is uniquely determined by the
//! immutable [`RenderSnapshot`], the sampled time, the tagged [`VariantSelection`], the
//! backend identity and the actual frame bytes.
//!
//! ## Fresh-process determinism evidence
//!
//! A `deterministic` claim needs payload hashes measured by real, separate OS processes.
//! [`probe_stdio`] is that measurement: a process started with [`PROBE_ENV`] set reads one
//! bounded frame (header + exact RGBA bytes) from stdin, runs the *same* analyzer and prints
//! one measurement line. It is installed as a macOS `__mod_init_func` constructor, so
//! re-executing the current binary is enough and no host has to cooperate. If a probe cannot
//! be measured the run is `unverified`; evidence is never fabricated from loop iterations.

use crate::{cache, Frame, MediaError, RenderEngine, RenderSnapshot, Result};
use next_nle_contracts::{
    ContractVersion, I64Micros, PerceptionBackend, PerceptionCacheHit, PerceptionCapabilities,
    PerceptionCapability, PerceptionClassification, PerceptionComputeUnit, PerceptionDeterminism,
    PerceptionDeterminismStatus, PerceptionEnvironment, PerceptionEvidenceDomain,
    PerceptionFallback, PerceptionObservation, PerceptionPlatform, PerceptionProvenance,
    PerceptionRect, PerceptionRun, PerceptionTrial, SemanticAnchorKind, VariantSelection,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// Algorithm identity of the local saliency analyzer. It has no ML model.
pub const ALGORITHM_ID: &str = "rgba-edge-saliency";
pub const ALGORITHM_VERSION: &str = "1.0.0";
/// Marker that turns a fresh process into a measurement probe (see [`probe_stdio`]).
pub const PROBE_ENV: &str = "NLE_MEDIA_PERCEPTION_PROBE";
/// Request header written to the probe child's stdin.
pub const PROBE_INPUT_TAG: &str = "NLE-PERCEPTION-PROBE-INPUT";
/// Measurement line written to the probe child's stdout.
pub const PROBE_OUTPUT_TAG: &str = "NLE-PERCEPTION-PROBE-OUTPUT";
/// Failure line written to the probe child's stdout.
pub const PROBE_ERROR_TAG: &str = "NLE-PERCEPTION-PROBE-ERROR";

/// Bounded probe payload: one RGBA frame, never more than the render budget.
const PROBE_MAX_BYTES: usize = 128 * 1024 * 1024;
const PROBE_HEADER_MAX: usize = 128;
const PROBE_OUTPUT_MAX: u64 = 4096;
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
/// After a measurement line, how long a child may keep stdout open before it is killed.
const PROBE_OUTPUT_GRACE: Duration = Duration::from_millis(250);
/// How long a child that printed a measurement may take to exit cleanly.
const PROBE_REAP_GRACE: Duration = Duration::from_millis(500);
/// How long a killed child may take to be reaped before the trial is failed.
const PROBE_KILL_REAP: Duration = Duration::from_millis(1000);
const PROBE_TRIALS: usize = 3;
const CACHE_VERSION: u64 = 1;
const CACHE_ROOT: &str = ".analysis/perception";

const VISION_FRAMEWORK: &str = "/System/Library/Frameworks/Vision.framework";
const COREML_FRAMEWORK: &str = "/System/Library/Frameworks/CoreML.framework";
/// Optional bundled Apple Vision helper. The environment override exists for
/// CLI/tests; a packaged `.app` resolves the sibling `Resources` binary.
pub const VISION_HELPER_ENV: &str = "NLE_VISION_HELPER";
pub const VISION_ALGORITHM_ID: &str = "apple-vision-human";
pub const VISION_ALGORITHM_VERSION: &str = "1.0.0";
const VISION_INPUT_MAX: u32 = 8192;

/// The platform this process is actually running on. The crate is macOS-only.
pub fn platform() -> PerceptionPlatform {
    if cfg!(target_arch = "aarch64") {
        PerceptionPlatform::MacosArm64
    } else {
        PerceptionPlatform::MacosX64
    }
}

/// Run one read-only system command and return its trimmed, single-line stdout.
fn measured(command: &str, args: &[&str]) -> Result<String> {
    let output = Command::new(command)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|error| {
            MediaError::new(
                "ENVIRONMENT_UNAVAILABLE",
                format!("{command} could not be executed: {error}"),
            )
        })?;
    if !output.status.success() {
        return Err(MediaError::new(
            "ENVIRONMENT_UNAVAILABLE",
            format!("{command} exited with {}", output.status),
        ));
    }
    let text = String::from_utf8(output.stdout).map_err(|_| {
        MediaError::new(
            "ENVIRONMENT_UNAVAILABLE",
            format!("{command} did not print UTF-8"),
        )
    })?;
    let text = text.trim();
    if text.is_empty()
        || text.len() > 256
        || text.lines().count() != 1
        || text.chars().any(|c| c.is_control())
    {
        return Err(MediaError::new(
            "ENVIRONMENT_UNAVAILABLE",
            format!("{command} printed no usable single-line value"),
        ));
    }
    Ok(text.to_owned())
}

fn measured_optional(command: &str, args: &[&str]) -> Option<String> {
    measured(command, args).ok()
}

fn measure_environment() -> Result<PerceptionEnvironment> {
    let os_version = measured("/usr/bin/sw_vers", &["-productVersion"])?;
    let os_build = measured("/usr/bin/sw_vers", &["-buildVersion"])?;
    let hardware = measured("/usr/sbin/sysctl", &["-n", "machdep.cpu.brand_string"])?;
    let sdk = measured_optional("/usr/bin/xcrun", &["--sdk", "macosx", "--show-sdk-version"]);
    Ok(PerceptionEnvironment {
        os_version,
        os_build,
        sdk,
        hardware,
        // The shipped analyzer is scalar Rust running on the CPU; no GPU/ANE path exists.
        compute_unit: PerceptionComputeUnit::Cpu,
    })
}

/// The macOS version/build, SDK, hardware and compute unit actually measured here.
///
/// A missing measurement is an explicit failure, never a placeholder: provenance has to name
/// the machine that really ran.
pub fn environment() -> Result<PerceptionEnvironment> {
    static CACHE: OnceLock<PerceptionEnvironment> = OnceLock::new();
    if let Some(cached) = CACHE.get() {
        return Ok(cached.clone());
    }
    let measured = measure_environment()?;
    Ok(CACHE.get_or_init(|| measured).clone())
}

/// SHA-256 of the binary that is actually executing this analyzer.
///
/// The algorithm ships as code, not as model bytes, so the content fingerprint of the
/// running executable *is* the backend identity that a run and a cache key bind to.
pub fn backend_fingerprint() -> Result<String> {
    static CACHE: OnceLock<std::result::Result<String, MediaError>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let executable = std::env::current_exe().map_err(|error| {
                MediaError::new(
                    "PERCEPTION_FINGERPRINT_FAILED",
                    format!("cannot resolve the executing binary: {error}"),
                )
            })?;
            crate::hash_file(&executable).map_err(|error| {
                MediaError::new(
                    "PERCEPTION_FINGERPRINT_FAILED",
                    format!("cannot hash the executing binary: {error}"),
                )
            })
        })
        .clone()
}

/// Resolve the optional Apple Vision helper without trusting an ambient PATH.
pub fn vision_helper_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(VISION_HELPER_ENV).map(PathBuf::from) {
        return path.is_file().then_some(path);
    }
    let exe = std::env::current_exe().ok()?;
    let local = exe.parent()?.join("nle-vision-helper");
    if local.is_file() {
        return Some(local);
    }
    for relative in [
        "../Resources/nle-vision-helper",
        "../Resources/resources/nle-vision-helper",
    ] {
        let bundled = exe.parent()?.join(relative);
        if bundled.is_file() {
            return Some(bundled);
        }
    }
    None
}

/// The helper bytes are the executable backend identity, just like the Rust analyzer binary.
pub fn vision_backend_fingerprint() -> Result<String> {
    let helper = vision_helper_path().ok_or_else(|| {
        MediaError::new(
            "PERCEPTION_BACKEND_UNAVAILABLE",
            "no Apple Vision helper is bundled or configured",
        )
    })?;
    crate::hash_file(&helper).map_err(|error| {
        MediaError::new(
            "PERCEPTION_FINGERPRINT_FAILED",
            format!("cannot hash the Apple Vision helper: {error}"),
        )
    })
}

struct VisionRun {
    payload: Value,
    process_id: String,
}

/// Invoke the helper with one exact raw RGBA frame. The helper is a separate
/// process; no model, clock, random source or network is read by this process.
fn run_vision_helper(frame: &Frame) -> Result<VisionRun> {
    let helper = vision_helper_path().ok_or_else(|| {
        MediaError::new(
            "PERCEPTION_BACKEND_UNAVAILABLE",
            "no Apple Vision helper is bundled or configured",
        )
    })?;
    if frame.width == 0
        || frame.height == 0
        || frame.width > VISION_INPUT_MAX
        || frame.height > VISION_INPUT_MAX
    {
        return Err(MediaError::new(
            "INVALID_CANVAS",
            "frame dimensions are outside the Vision budget",
        ));
    }
    let mut child = Command::new(&helper)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            MediaError::new(
                "PERCEPTION_BACKEND_UNAVAILABLE",
                format!("Apple Vision helper could not start: {error}"),
            )
        })?;
    let process_id = child.id().to_string();
    if let Some(stdin) = child.stdin.as_mut() {
        stdin.write_all(
            format!(
                "{{\"width\":{},\"height\":{}}}\n",
                frame.width, frame.height
            )
            .as_bytes(),
        )?;
        stdin.write_all(&frame.rgba)?;
    }
    drop(child.stdin.take());
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match child.try_wait()? {
            Some(_) => break,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(MediaError::new(
                    "PERCEPTION_BACKEND_TIMEOUT",
                    "Apple Vision helper exceeded its deadline",
                ));
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err(MediaError::new(
            "PERCEPTION_BACKEND_FAILED",
            format!(
                "Apple Vision helper exited with {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    }
    let payload: Value = serde_json::from_slice(&output.stdout).map_err(|error| {
        MediaError::new(
            "PERCEPTION_PAYLOAD_INVALID",
            format!("Apple Vision output is not JSON: {error}"),
        )
    })?;
    if !payload.is_array() {
        return Err(MediaError::new(
            "PERCEPTION_PAYLOAD_INVALID",
            "Apple Vision output is not a detection array",
        ));
    }
    Ok(VisionRun {
        payload,
        process_id,
    })
}

fn vision_self_check() -> Result<()> {
    let health = Command::new(vision_helper_path().ok_or_else(|| {
        MediaError::new(
            "PERCEPTION_BACKEND_UNAVAILABLE",
            "no Apple Vision helper is bundled or configured",
        )
    })?)
    .arg("--health")
    .stdin(Stdio::null())
    .output()
    .map_err(|error| {
        MediaError::new(
            "PERCEPTION_BACKEND_UNAVAILABLE",
            format!("Apple Vision helper failed its health check: {error}"),
        )
    })?;
    if !health.status.success() {
        return Err(MediaError::new(
            "PERCEPTION_BACKEND_UNAVAILABLE",
            "Apple Vision helper health check failed",
        ));
    }
    let value: Value = serde_json::from_slice(&health.stdout).map_err(|_| {
        MediaError::new(
            "PERCEPTION_BACKEND_UNAVAILABLE",
            "Apple Vision helper health output is invalid",
        )
    })?;
    if value["ok"] != true || value["model"] != "VNDetectHumanRectangles" {
        return Err(MediaError::new(
            "PERCEPTION_BACKEND_UNAVAILABLE",
            "Apple Vision helper does not identify the approved model",
        ));
    }
    Ok(())
}

fn vision_observations(
    payload: &Value,
    start_micros: i64,
    end_micros: i64,
    seed: &str,
) -> Result<Vec<PerceptionObservation>> {
    if end_micros <= start_micros {
        return Err(MediaError::new(
            "INVALID_TIME",
            "observation interval must be positive",
        ));
    }
    let detections = payload.as_array().ok_or_else(|| {
        MediaError::new(
            "PERCEPTION_PAYLOAD_INVALID",
            "Vision detections are not an array",
        )
    })?;
    let mut observations = Vec::new();
    for (index, detection) in detections.iter().enumerate() {
        let confidence = detection["confidence"].as_f64().ok_or_else(|| {
            MediaError::new(
                "PERCEPTION_PAYLOAD_INVALID",
                "Vision confidence is not numeric",
            )
        })?;
        if !confidence.is_finite() || !(0.0..=1.0).contains(&confidence) {
            return Err(MediaError::new(
                "PERCEPTION_PAYLOAD_INVALID",
                "Vision confidence is outside [0, 1]",
            ));
        }
        let bbox = json!({
            "x": detection["x"], "y": detection["y"],
            "width": detection["width"], "height": detection["height"],
        });
        let rect = observation_rect(&bbox)?.ok_or_else(|| {
            MediaError::new("PERCEPTION_PAYLOAD_INVALID", "Vision bbox is missing")
        })?;
        observations.push(PerceptionObservation {
            observation_id: stable_uuid(&format!("perception-observation-vision:{seed}:{index}")),
            kind: SemanticAnchorKind::Subject,
            label: "person".into(),
            start_micros: I64Micros::from_i64(start_micros),
            end_micros: I64Micros::from_i64(end_micros),
            confidence,
            bbox: Some(rect),
            classification: PerceptionClassification::Semantic,
        });
    }
    Ok(observations)
}

/// Canonical SHA-256 of a measured analysis payload. Key order and numbers are canonical, so
/// two processes that measured the same thing print the same hash.
pub fn payload_hash(payload: &Value) -> Result<String> {
    Ok(format!(
        "sha256:{}",
        crate::digest(&crate::canonical_json(payload)?)
    ))
}

/// Payload hash of the analyzer's measurement of one exact frame. This is the value a fresh
/// process probe has to reproduce byte for byte.
pub fn analyze_frame_payload_hash(frame: &Frame) -> Result<String> {
    payload_hash(&crate::analysis::analyze_frame(frame))
}

/// The frozen, non-random fixture the Rust backend has to reproduce before it may claim
/// availability. Same bytes on every host and in every process.
fn fixture_frame() -> Result<Frame> {
    let (width, height) = (48u32, 32u32);
    let mut pixels = vec![0u8; crate::render::frame_bytes(width, height)?];
    for y in 0..height {
        for x in 0..width {
            let index = ((y * width + x) * 4) as usize;
            let inside = (width / 4..width * 3 / 4).contains(&x)
                && (height / 4..height * 3 / 4).contains(&y);
            pixels[index..index + 4].copy_from_slice(&[
                if inside { 220 } else { 16 },
                if inside { 40 + (x % 32) as u8 } else { 16 },
                if inside { 90 + (y % 32) as u8 } else { 24 },
                if (x + y) % 5 == 0 { 96 } else { 255 },
            ]);
        }
    }
    Frame::new(width, height, pixels)
}

/// Fixed-fixture self-check: repeated analysis of the same bytes must agree and must keep
/// declaring itself heuristic. Availability is only claimed after this passes.
fn rust_backend_self_check() -> Result<()> {
    let frame = fixture_frame()?;
    let first = crate::analysis::analyze_frame(&frame);
    let second = crate::analysis::analyze_frame(&frame);
    if first != second {
        return Err(MediaError::new(
            "PERCEPTION_SELF_CHECK_FAILED",
            "the fixed saliency fixture produced different payloads in one process",
        ));
    }
    if first["algorithm"] != "rgba-edge-saliency-v1"
        || first["rgbaHash"] != frame.hash()
        || first["subjectDetection"] != "heuristic-not-semantic"
        || !first["salientRegion"]["semanticClass"].is_null()
    {
        return Err(MediaError::new(
            "PERCEPTION_SELF_CHECK_FAILED",
            "the fixed saliency fixture no longer reports the approved heuristic shape",
        ));
    }
    Ok(())
}

fn framework_present(path: &str) -> bool {
    Path::new(path).is_dir()
}

fn unavailable_backend(
    backend: PerceptionBackend,
    framework: &str,
    missing: &str,
) -> PerceptionCapability {
    let detected = if framework_present(framework) {
        format!("{framework} is present")
    } else {
        format!("{framework} is absent")
    };
    PerceptionCapability {
        backend,
        available: false,
        reason: Some(format!(
            "{detected}, but {missing}; SDK detection is not availability"
        )),
        model_id: None,
        model_version: None,
        model_fingerprint: None,
        determinism: PerceptionDeterminismStatus::Unverified,
        platform: platform(),
        fallback: Some(PerceptionFallback {
            backend: PerceptionBackend::RgbaEdgeSaliencyV1,
            reason: "auto selection uses the deterministic local rgba-edge-saliency-v1 analyzer"
                .into(),
        }),
    }
}

fn vision_capability() -> PerceptionCapability {
    let available = vision_self_check().is_ok() && environment().is_ok();
    if available {
        return PerceptionCapability {
            backend: PerceptionBackend::AppleVision,
            available: true,
            reason: None,
            model_id: Some("VNDetectHumanRectangles".into()),
            model_version: environment().ok().map(|environment| environment.os_build),
            model_fingerprint: None,
            determinism: PerceptionDeterminismStatus::Unverified,
            platform: platform(),
            fallback: Some(PerceptionFallback {
                backend: PerceptionBackend::RgbaEdgeSaliencyV1,
                reason: "auto selection keeps the deterministic local fallback; explicit apple-vision requests use the semantic helper".into(),
            }),
        };
    }
    unavailable_backend(
        PerceptionBackend::AppleVision,
        VISION_FRAMEWORK,
        "no usable Apple Vision helper is bundled or configured",
    )
}

/// Read-only capability matrix measured on this machine.
///
/// Vision availability is the executable helper's measured health, not mere framework
/// presence. CoreML remains unavailable until a model and its content hash exist.
pub fn perception_capabilities() -> PerceptionCapabilities {
    let rust = match (rust_backend_self_check(), environment()) {
        (Ok(()), Ok(_)) => PerceptionCapability {
            backend: PerceptionBackend::RgbaEdgeSaliencyV1,
            available: true,
            reason: None,
            model_id: None,
            model_version: None,
            model_fingerprint: None,
            determinism: PerceptionDeterminismStatus::Deterministic,
            platform: platform(),
            fallback: None,
        },
        (Err(error), _) | (_, Err(error)) => PerceptionCapability {
            backend: PerceptionBackend::RgbaEdgeSaliencyV1,
            available: false,
            reason: Some(format!("{}: {}", error.code, error.message)),
            model_id: None,
            model_version: None,
            model_fingerprint: None,
            determinism: PerceptionDeterminismStatus::Unverified,
            platform: platform(),
            fallback: None,
        },
    };
    PerceptionCapabilities {
        contract_version: ContractVersion::V1_2_0,
        capabilities: vec![
            rust,
            vision_capability(),
            unavailable_backend(
                PerceptionBackend::CoreMl,
                COREML_FRAMEWORK,
                "no CoreML model or binding is shipped and model identity requires a content hash",
            ),
        ],
    }
}

/// Fail closed on a backend that is not shipped. A request for an unavailable backend is an
/// explicit error, never a silent substitution with the Rust fallback.
pub fn resolve_backend(requested: Option<PerceptionBackend>) -> Result<PerceptionBackend> {
    match requested {
        None | Some(PerceptionBackend::RgbaEdgeSaliencyV1) => {
            rust_backend_self_check()?;
            Ok(PerceptionBackend::RgbaEdgeSaliencyV1)
        }
        Some(PerceptionBackend::AppleVision) => {
            vision_self_check()?;
            Ok(PerceptionBackend::AppleVision)
        }
        Some(backend) => {
            let framework = match backend {
                PerceptionBackend::AppleVision => VISION_FRAMEWORK,
                _ => COREML_FRAMEWORK,
            };
            Err(MediaError::new(
                "PERCEPTION_BACKEND_UNAVAILABLE",
                format!(
                    "{backend:?} is not available on this build; {}",
                    unavailable_backend(backend, framework, "no binding or model is shipped")
                        .reason
                        .unwrap_or_default()
                ),
            ))
        }
    }
}

// ---------------------------------------------------------------------------------------
// Fresh-process probe
// ---------------------------------------------------------------------------------------

/// One deterministic UUID derived from a stable seed. No random source, no clock.
fn stable_uuid(seed: &str) -> String {
    let hex = crate::digest(seed.as_bytes());
    let mut chars: Vec<char> = hex.chars().take(32).collect();
    chars[12] = '4';
    chars[16] = match chars[16] {
        '0'..='3' => '8',
        '4'..='7' => '9',
        '8'..='b' => 'a',
        _ => 'b',
    };
    let text: String = chars.into_iter().collect();
    format!(
        "{}-{}-{}-{}-{}",
        &text[0..8],
        &text[8..12],
        &text[12..16],
        &text[16..20],
        &text[20..32]
    )
}

/// Wait until stdin is readable or the measurement deadline expires. The probe constructor
/// runs before `main`, so it must never block forever on a stdin that is not a real child pipe.
fn poll_readable(deadline: Instant) -> Result<()> {
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(MediaError::new(
                "PROBE_INPUT_TIMEOUT",
                "probe input did not arrive within the measurement budget",
            ));
        }
        let mut pollfd = libc::pollfd {
            fd: libc::STDIN_FILENO,
            events: libc::POLLIN,
            revents: 0,
        };
        let millis = remaining.as_millis().min(i32::MAX as u128) as i32;
        let ready = unsafe { libc::poll(&mut pollfd, 1, millis.max(1)) };
        if ready > 0 {
            return Ok(());
        }
        if ready == 0 {
            continue;
        }
        let error = std::io::Error::last_os_error();
        if error.kind() != std::io::ErrorKind::Interrupted {
            return Err(error.into());
        }
    }
}

fn read_bounded_line(input: &mut impl Read, deadline: Instant, max: usize) -> Result<String> {
    let mut bytes = Vec::new();
    loop {
        poll_readable(deadline)?;
        let mut byte = [0u8; 1];
        let count = input.read(&mut byte)?;
        if count == 0 || byte[0] == b'\n' {
            break;
        }
        bytes.push(byte[0]);
        if bytes.len() > max {
            return Err(MediaError::new(
                "PROBE_INPUT_INVALID",
                "probe header is too long",
            ));
        }
    }
    String::from_utf8(bytes)
        .map_err(|_| MediaError::new("PROBE_INPUT_INVALID", "probe header is not UTF-8"))
}

fn read_exact_deadline(input: &mut impl Read, deadline: Instant, buffer: &mut [u8]) -> Result<()> {
    let mut offset = 0;
    while offset < buffer.len() {
        poll_readable(deadline)?;
        let count = input.read(&mut buffer[offset..])?;
        if count == 0 {
            return Err(MediaError::new(
                "PROBE_INPUT_INVALID",
                "probe frame ended before the declared size",
            ));
        }
        offset += count;
    }
    Ok(())
}

/// The probe marker is an exact `1`, never mere presence: an ordinary host environment that
/// happens to carry the name must not turn into a measurement child.
fn probe_requested() -> bool {
    matches!(std::env::var_os(PROBE_ENV), Some(value) if value == "1")
}

/// A measurement child is designated by piped stdin *and* stdout. A regular TTY keeps the
/// ordinary main path and never reads from or writes probe data to the user's terminal.
fn probe_stdio_is_designated_child() -> bool {
    unsafe { libc::isatty(libc::STDIN_FILENO) == 0 && libc::isatty(libc::STDOUT_FILENO) == 0 }
}

/// Measure one frame in this process: read the bounded frame from stdin, run the real
/// analyzer and print one measurement line. Returns `None` when this process is not a probe.
pub fn probe_stdio() -> Option<i32> {
    if !probe_requested() || !probe_stdio_is_designated_child() {
        return None;
    }
    // Consume the marker first so a nested call can never re-enter probe mode.
    std::env::remove_var(PROBE_ENV);
    let code = match probe_measure() {
        Ok(line) => {
            let mut stdout = std::io::stdout();
            let _ = stdout.write_all(line.as_bytes());
            let _ = stdout.write_all(b"\n");
            let _ = stdout.flush();
            0
        }
        Err(error) => {
            let mut stdout = std::io::stdout();
            let _ = writeln!(stdout, "{PROBE_ERROR_TAG} {} {}", error.code, error.message);
            let _ = stdout.flush();
            1
        }
    };
    Some(code)
}

fn probe_measure() -> Result<String> {
    let deadline = Instant::now() + PROBE_TIMEOUT;
    let mut stdin = std::io::stdin().lock();
    let header = read_bounded_line(&mut stdin, deadline, PROBE_HEADER_MAX)?;
    let mut fields = header.split_whitespace();
    if fields.next() != Some(PROBE_INPUT_TAG) || fields.next() != Some("1") {
        return Err(MediaError::new(
            "PROBE_INPUT_INVALID",
            "unknown probe request header",
        ));
    }
    let dimension = |value: Option<&str>| -> Result<u32> {
        value
            .and_then(|text| text.parse::<u32>().ok())
            .ok_or_else(|| MediaError::new("PROBE_INPUT_INVALID", "probe dimensions missing"))
    };
    let width = dimension(fields.next())?;
    let height = dimension(fields.next())?;
    if fields.next().is_some() {
        return Err(MediaError::new(
            "PROBE_INPUT_INVALID",
            "probe header carries extra fields",
        ));
    }
    let bytes = crate::render::frame_bytes(width, height)?;
    if bytes > PROBE_MAX_BYTES {
        return Err(MediaError::new(
            "PROBE_INPUT_INVALID",
            "probe frame exceeds the analysis budget",
        ));
    }
    let mut pixels = vec![0u8; bytes];
    read_exact_deadline(&mut stdin, deadline, &mut pixels)?;
    let frame = Frame::new(width, height, pixels)?;
    let payload = crate::analysis::analyze_frame(&frame);
    let measurement = json!({
        "algorithm": payload["algorithm"],
        "frameHash": frame.hash(),
        "payloadHash": payload_hash(&payload)?,
    });
    Ok(format!("{PROBE_OUTPUT_TAG} {measurement}"))
}

/// Installed before `main`, so re-executing any binary that links `nle-media` with
/// [`PROBE_ENV`] set performs the measurement and exits without running the host program.
#[used]
#[link_section = "__DATA,__mod_init_func"]
static PROBE_ENTRY: extern "C" fn() = probe_entry;

extern "C" fn probe_entry() {
    if let Some(code) = probe_stdio() {
        // The measurement has been flushed; skip every host initializer and exit code path.
        unsafe { libc::_exit(code) }
    }
}

struct ProbeMeasurement {
    process_id: String,
    frame_hash: String,
    payload_hash: String,
}

enum ProbeOutput {
    Line(String),
    Eof,
    Error(String),
}

fn read_probe_lines(
    mut stdout: impl Read + AsRawFd,
    sender: mpsc::Sender<ProbeOutput>,
    stop: Arc<AtomicBool>,
) {
    let fd = stdout.as_raw_fd();
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags >= 0 {
        unsafe {
            libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }
    let mut total = 0u64;
    let mut pending = Vec::new();
    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let mut pollfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut pollfd, 1, 50) };
        if ready == 0 {
            continue;
        }
        if ready < 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            let _ = sender.send(ProbeOutput::Error(format!(
                "probe stdout could not be polled: {error}"
            )));
            break;
        }
        let mut chunk = [0u8; 1024];
        match stdout.read(&mut chunk) {
            Ok(0) => {
                if !pending.is_empty() {
                    let text = String::from_utf8_lossy(&pending)
                        .trim_end_matches(['\n', '\r'])
                        .to_owned();
                    let _ = sender.send(ProbeOutput::Line(text));
                }
                let _ = sender.send(ProbeOutput::Eof);
                break;
            }
            Ok(count) => {
                total += count as u64;
                pending.extend_from_slice(&chunk[..count]);
                if total > PROBE_OUTPUT_MAX {
                    let _ = sender.send(ProbeOutput::Error(
                        "probe child printed more than the output budget".into(),
                    ));
                    break;
                }
                while let Some(position) = pending.iter().position(|byte| *byte == b'\n') {
                    let line: Vec<u8> = pending.drain(..=position).collect();
                    let text = String::from_utf8_lossy(&line)
                        .trim_end_matches(['\n', '\r'])
                        .to_owned();
                    if sender.send(ProbeOutput::Line(text)).is_err() {
                        return;
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => continue,
            Err(error) => {
                let _ = sender.send(ProbeOutput::Error(format!(
                    "probe stdout could not be read: {error}"
                )));
                break;
            }
        }
    }
}

/// Reap a child within a fixed deadline. `try_wait` is the only wait used here, so a child
/// that ignores its measurement and sleeps can never hold the parent forever.
fn reap_within(
    child: &mut std::process::Child,
    deadline: Instant,
) -> Option<std::process::ExitStatus> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(_) => return None,
        }
    }
}

fn parse_probe_measurement(text: &str) -> std::result::Result<(String, String), String> {
    let measurement: Value = serde_json::from_str(text)
        .map_err(|error| format!("probe measurement is not JSON: {error}"))?;
    let field = |name: &str| -> std::result::Result<String, String> {
        measurement[name]
            .as_str()
            .filter(|value| value.starts_with("sha256:") && value.len() == 71)
            .map(str::to_owned)
            .ok_or_else(|| format!("probe measurement is missing a valid {name}"))
    };
    Ok((field("frameHash")?, field("payloadHash")?))
}

/// Kill the probe child and every process it left holding the stdout pipe. A shell script can
/// outlive its parent (`sleep 30`), so killing only the direct child would leave the reader
/// blocked on an inherited descriptor.
fn kill_probe_child(child: &mut std::process::Child) {
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
}

fn measure_probe_command(
    mut command: Command,
    frame: &Frame,
) -> std::result::Result<ProbeMeasurement, String> {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        // One process group per trial, so a descendant cannot keep the pipe open after the
        // direct child is killed.
        .process_group(0);
    let mut child = command
        .spawn()
        .map_err(|error| format!("probe child could not be started: {error}"))?;
    let process_id = child.id().to_string();
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "probe child has no stdin".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "probe child has no stdout".to_string())?;
    let header = format!("{PROBE_INPUT_TAG} 1 {} {}\n", frame.width, frame.height);
    let pixels = frame.rgba.clone();
    let writer = std::thread::spawn(move || -> std::io::Result<()> {
        let result = stdin
            .write_all(header.as_bytes())
            .and_then(|()| stdin.write_all(&pixels))
            .and_then(|()| stdin.flush());
        drop(stdin);
        result
    });
    let (sender, receiver) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let reader_stop = stop.clone();
    let reader = std::thread::spawn(move || read_probe_lines(stdout, sender, reader_stop));
    let deadline = Instant::now() + PROBE_TIMEOUT;
    let mut output_deadline = deadline;
    let mut measurement: Option<ProbeMeasurement> = None;
    let mut failure: Option<String> = None;
    loop {
        let remaining = output_deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            if measurement.is_none() {
                failure = Some("probe child did not answer within the measurement budget".into());
            }
            break;
        }
        match receiver.recv_timeout(remaining) {
            Ok(ProbeOutput::Line(line)) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Some(rest) = trimmed.strip_prefix(PROBE_OUTPUT_TAG) {
                    if measurement.is_some() {
                        failure = Some("probe child printed more than one measurement".into());
                        break;
                    }
                    match parse_probe_measurement(rest.trim()) {
                        Ok((frame_hash, payload_hash)) => {
                            measurement = Some(ProbeMeasurement {
                                process_id: process_id.clone(),
                                frame_hash,
                                payload_hash,
                            });
                            // Give a well-behaved child a short, fixed window to close stdout.
                            output_deadline = Instant::now() + PROBE_OUTPUT_GRACE;
                        }
                        Err(error) => {
                            failure = Some(error);
                            break;
                        }
                    }
                } else if let Some(rest) = trimmed.strip_prefix(PROBE_ERROR_TAG) {
                    failure = Some(format!("probe child reported {}", rest.trim()));
                    break;
                } else {
                    let shown: String = trimmed.chars().take(120).collect();
                    failure = Some(format!("probe child printed unexpected stdout: {shown}"));
                    break;
                }
            }
            Ok(ProbeOutput::Eof) => break,
            Ok(ProbeOutput::Error(error)) => {
                failure = Some(error);
                break;
            }
            Err(RecvTimeoutError::Timeout) => {
                if measurement.is_none() {
                    failure =
                        Some("probe child did not answer within the measurement budget".into());
                }
                break;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    // Every non-conforming child is killed immediately; every child is reaped by deadline.
    let status = if failure.is_some() {
        kill_probe_child(&mut child);
        let _ = reap_within(&mut child, Instant::now() + PROBE_KILL_REAP);
        None
    } else if measurement.is_some() {
        let mut status = reap_within(&mut child, Instant::now() + PROBE_REAP_GRACE);
        if status.is_none() {
            kill_probe_child(&mut child);
            status = reap_within(&mut child, Instant::now() + PROBE_KILL_REAP);
            failure = Some("probe child did not exit after its measurement".into());
        }
        status
    } else {
        kill_probe_child(&mut child);
        let _ = reap_within(&mut child, Instant::now() + PROBE_KILL_REAP);
        failure = Some("probe child printed no measurement".into());
        None
    };
    stop.store(true, Ordering::Relaxed);
    let writer_result = writer.join();
    let _ = reader.join();
    if failure.is_none() {
        match status {
            Some(status) if status.success() => {}
            Some(status) => failure = Some(format!("probe child exited with {status}")),
            None => failure = Some("probe child was not reaped within the budget".into()),
        }
    }
    if failure.is_none() {
        if let Ok(Err(error)) = writer_result {
            failure = Some(format!(
                "probe child did not consume the frame bytes: {error}"
            ));
        }
    }
    match (measurement, failure) {
        (Some(measurement), None) => Ok(measurement),
        (_, Some(failure)) => Err(failure),
        (None, None) => Err("probe child printed no measurement".into()),
    }
}

fn spawn_probe(executable: &Path, frame: &Frame) -> std::result::Result<ProbeMeasurement, String> {
    let mut command = Command::new(executable);
    command.env(PROBE_ENV, "1");
    measure_probe_command(command, frame)
}

/// What real subprocesses measured. An empty trial list with a `failure` reason is the honest
/// degraded result: it can never become a determinism claim.
#[derive(Debug, Clone)]
pub struct FreshProcessEvidence {
    pub trials: Vec<PerceptionTrial>,
    pub failure: Option<String>,
}

/// Measure one exact frame in `PROBE_TRIALS` fresh OS processes started from `executable`.
///
/// Each child runs the real analyzer over the frame bytes on stdin. A child that does not
/// answer with a measurement is recorded as a failure, never as agreement.
pub fn measure_fresh_processes(
    executable: &Path,
    frame: &Frame,
    local_hash: &str,
) -> FreshProcessEvidence {
    let mut evidence = FreshProcessEvidence {
        trials: Vec::new(),
        failure: None,
    };
    if std::env::var_os(PROBE_ENV).is_some() {
        evidence.failure = Some("already inside a probe child; refusing nested measurement".into());
        return evidence;
    }
    for index in 0..PROBE_TRIALS {
        match spawn_probe(executable, frame) {
            Ok(measurement) => {
                if measurement.frame_hash != frame.hash() {
                    evidence.failure = Some(format!(
                        "probe trial {} measured different frame bytes",
                        index + 1
                    ));
                }
                if measurement.payload_hash != local_hash && evidence.failure.is_none() {
                    evidence.failure = Some(format!(
                        "probe trial {} measured a different payload",
                        index + 1
                    ));
                }
                evidence.trials.push(PerceptionTrial {
                    trial_id: format!("fresh-process-{}", index + 1),
                    process_id: measurement.process_id,
                    payload_hash: measurement.payload_hash,
                });
            }
            Err(failure) => {
                if evidence.failure.is_none() {
                    evidence.failure = Some(failure);
                }
            }
        }
    }
    evidence
}

/// Classify measured evidence. `deterministic` needs three distinct processes that all
/// reproduced the local payload hash plus a verified cache-hit comparison.
pub fn determinism_of(
    evidence: FreshProcessEvidence,
    local_hash: &str,
    cache_hit: PerceptionCacheHit,
) -> PerceptionDeterminism {
    let processes: BTreeSet<&str> = evidence
        .trials
        .iter()
        .map(|trial| trial.process_id.as_str())
        .collect();
    let distinct = processes.len() == evidence.trials.len();
    let agree = evidence
        .trials
        .iter()
        .all(|trial| trial.payload_hash == local_hash);
    let status = if evidence
        .trials
        .iter()
        .any(|trial| trial.payload_hash != local_hash)
    {
        PerceptionDeterminismStatus::NonDeterministic
    } else if evidence.failure.is_none()
        && evidence.trials.len() >= PROBE_TRIALS
        && distinct
        && agree
        && cache_hit.matched
    {
        PerceptionDeterminismStatus::Deterministic
    } else {
        PerceptionDeterminismStatus::Unverified
    };
    PerceptionDeterminism {
        status,
        trials: evidence.trials,
        cache_hit: Some(cache_hit),
    }
}

// ---------------------------------------------------------------------------------------
// Run analysis
// ---------------------------------------------------------------------------------------

/// One measured run plus the payload it was derived from.
#[derive(Debug, Clone)]
pub struct PerceptionAnalysis {
    pub run: PerceptionRun,
    pub payload: Value,
    /// `true` when an immutable, verified run receipt was reused instead of re-measured.
    pub cache_hit: bool,
}

#[derive(Debug, Clone)]
struct Scope {
    project_id: String,
    source_revision: u64,
    canvas_id: String,
    selection: VariantSelection,
    analysis_micros: i64,
    snapshot: String,
    input_fingerprint: String,
    evidence_domain: PerceptionEvidenceDomain,
}

fn recorded_evidence_domain(
    evidence_domain: PerceptionEvidenceDomain,
) -> Option<PerceptionEvidenceDomain> {
    match evidence_domain {
        PerceptionEvidenceDomain::Picture => None,
        PerceptionEvidenceDomain::Plate => Some(PerceptionEvidenceDomain::Plate),
    }
}

fn scope_snapshot_determinant(
    snapshot: &RenderSnapshot,
    evidence_domain: PerceptionEvidenceDomain,
) -> Result<String> {
    match evidence_domain {
        PerceptionEvidenceDomain::Picture => Ok(snapshot.picture_determinant.clone()),
        PerceptionEvidenceDomain::Plate => crate::render::plate_picture_determinant(snapshot),
    }
}

fn text(value: &Value, key: &str) -> Result<String> {
    value[key]
        .as_str()
        .filter(|text| !text.is_empty() && text.len() <= 128 && !text.chars().any(char::is_control))
        .map(str::to_owned)
        .ok_or_else(|| MediaError::new("INVALID_SNAPSHOT", format!("snapshot {key} is invalid")))
}

fn validate_selection(selection: &VariantSelection) -> Result<()> {
    let check_id = |id: &str| -> Result<()> {
        let bytes = id.as_bytes();
        let shaped = bytes.len() == 36
            && bytes.iter().enumerate().all(|(index, byte)| {
                if matches!(index, 8 | 13 | 18 | 23) {
                    *byte == b'-'
                } else {
                    byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase()
                }
            });
        if shaped {
            Ok(())
        } else {
            Err(MediaError::new(
                "INVALID_SELECTION",
                "variant selection carries a non-canonical UUID",
            ))
        }
    };
    match selection {
        VariantSelection::Base => Ok(()),
        VariantSelection::Single { variant_id } => check_id(variant_id),
        VariantSelection::Matrix { variant_ids } => {
            if variant_ids.is_empty() {
                return Err(MediaError::new(
                    "INVALID_SELECTION",
                    "an empty matrix is not another spelling of base",
                ));
            }
            let unique: BTreeSet<&String> = variant_ids.iter().collect();
            if unique.len() != variant_ids.len() {
                return Err(MediaError::new(
                    "INVALID_SELECTION",
                    "matrix selections must not repeat a variant",
                ));
            }
            for id in variant_ids {
                check_id(id)?;
            }
            Ok(())
        }
    }
}

fn window_step_valid(step: i64, frame_duration: i64, snapshot: &RenderSnapshot) -> bool {
    let fps = &snapshot.project["timebase"]["fps"];
    let numerator = fps["numerator"].as_i64().unwrap_or(0);
    let denominator = fps["denominator"].as_i64().unwrap_or(0);
    if numerator <= 0 || denominator <= 0 {
        return false;
    }
    let floor = (1_000_000i128 * i128::from(denominator) / i128::from(numerator)) as i64;
    step == frame_duration || step == floor
}

fn frame_micros(snapshot: &RenderSnapshot) -> Result<i64> {
    let fps = &snapshot.project["timebase"]["fps"];
    let numerator = fps["numerator"]
        .as_i64()
        .filter(|value| *value > 0)
        .ok_or_else(|| MediaError::new("INVALID_CANVAS", "fps numerator is invalid"))?;
    let denominator = fps["denominator"]
        .as_i64()
        .filter(|value| *value > 0)
        .ok_or_else(|| MediaError::new("INVALID_CANVAS", "fps denominator is invalid"))?;
    let micros = (1_000_000i128 * i128::from(denominator) + i128::from(numerator) - 1)
        / i128::from(numerator);
    i64::try_from(micros.max(1))
        .map_err(|_| MediaError::new("INVALID_TIME", "frame duration overflow"))
}

fn observation_rect(bbox: &Value) -> Result<Option<PerceptionRect>> {
    if bbox.is_null() {
        return Ok(None);
    }
    let field = |name: &str| {
        bbox[name]
            .as_f64()
            .ok_or_else(|| MediaError::new("PERCEPTION_RECT_INVALID", "bbox is not numeric"))
    };
    let (x, y, width, height) = (field("x")?, field("y")?, field("width")?, field("height")?);
    if !(x.is_finite() && y.is_finite() && width.is_finite() && height.is_finite()) {
        return Err(MediaError::new(
            "PERCEPTION_RECT_INVALID",
            "bbox must be finite",
        ));
    }
    // Allow only floating-point rounding at the frame edge, never a real overflow.
    const EDGE_EPSILON: f64 = 1e-3;
    if width <= 0.0 || height <= 0.0 {
        return Err(MediaError::new(
            "PERCEPTION_RECT_INVALID",
            "bbox must have a positive size",
        ));
    }
    let right = x + width;
    let bottom = y + height;
    if x < -EDGE_EPSILON
        || y < -EDGE_EPSILON
        || right > 1.0 + EDGE_EPSILON
        || bottom > 1.0 + EDGE_EPSILON
    {
        return Err(MediaError::new(
            "PERCEPTION_RECT_INVALID",
            "bbox must stay inside the normalized frame",
        ));
    }
    let x = x.max(0.0);
    let y = y.max(0.0);
    let width = right.min(1.0) - x;
    let height = bottom.min(1.0) - y;
    if width <= 0.0 || height <= 0.0 {
        return Err(MediaError::new(
            "PERCEPTION_RECT_INVALID",
            "bbox must have a positive size",
        ));
    }
    PerceptionRect::new(x, y, width, height)
        .map(Some)
        .map_err(|error| MediaError::new("PERCEPTION_RECT_INVALID", error.to_string()))
}

/// Map one measured saliency payload to typed observations.
///
/// The result is always `classification: saliency` with kind `scene` and the payload's own
/// confidence: a heuristic measurement is never relabelled as a semantic subject. A frame
/// without a measured region yields no observation at all.
pub fn saliency_observations(
    payload: &Value,
    start_micros: i64,
    end_micros: i64,
    seed: &str,
) -> Result<Vec<PerceptionObservation>> {
    let region = &payload["salientRegion"];
    let Some(rect) = observation_rect(&region["bbox"])? else {
        // A frame with no measured region yields no observation. Nothing is invented.
        return Ok(Vec::new());
    };
    let confidence = region["confidence"].as_f64().ok_or_else(|| {
        MediaError::new("PERCEPTION_PAYLOAD_INVALID", "confidence is not numeric")
    })?;
    if !confidence.is_finite() || !(0.0..=1.0).contains(&confidence) {
        return Err(MediaError::new(
            "PERCEPTION_PAYLOAD_INVALID",
            "confidence must be finite and inside [0, 1]",
        ));
    }
    if end_micros <= start_micros {
        return Err(MediaError::new(
            "INVALID_TIME",
            "observation interval must be positive",
        ));
    }
    Ok(vec![PerceptionObservation {
        observation_id: stable_uuid(&format!("perception-observation-0:{seed}")),
        kind: SemanticAnchorKind::Scene,
        label: "salient region".into(),
        start_micros: I64Micros::from_i64(start_micros),
        end_micros: I64Micros::from_i64(end_micros),
        confidence,
        bbox: Some(rect),
        classification: PerceptionClassification::Saliency,
    }])
}

struct FingerprintIdentity<'a> {
    project_id: &'a str,
    source_revision: u64,
    picture_snapshot: &'a str,
    canvas_id: &'a str,
    selection: &'a VariantSelection,
    analysis_micros: i64,
}

struct FingerprintBackend<'a> {
    backend: PerceptionBackend,
    algorithm_id: &'a str,
    algorithm_version: &'a str,
    backend_fingerprint: &'a str,
}

fn input_fingerprint_value(
    identity: &FingerprintIdentity<'_>,
    backend: &FingerprintBackend<'_>,
    frame: &Frame,
) -> Result<String> {
    let value = json!({
        "schema": 2,
        "projectId": identity.project_id,
        "sourceRevision": identity.source_revision,
        "snapshot": identity.picture_snapshot,
        "canvasId": identity.canvas_id,
        "selection": identity.selection,
        "analysisMicros": identity.analysis_micros.to_string(),
        "backend": backend.backend,
        "algorithmId": backend.algorithm_id,
        "algorithmVersion": backend.algorithm_version,
        "backendFingerprint": backend.backend_fingerprint,
        "frame": {
            "width": frame.width,
            "height": frame.height,
            "contentHash": frame.hash(),
        },
    });
    Ok(format!(
        "sha256:{}",
        crate::digest(&crate::canonical_json(&value)?)
    ))
}

fn window_input_fingerprint_value(
    identity: &FingerprintIdentity<'_>,
    backend: &FingerprintBackend<'_>,
    frames: &[(i64, &Frame)],
) -> Result<String> {
    if frames.len() < 2 {
        return Err(MediaError::new(
            "INVALID_ARGUMENTS",
            "a window fingerprint needs at least two frames",
        ));
    }
    let mut times = Vec::with_capacity(frames.len());
    let mut frame_values = Vec::with_capacity(frames.len());
    for (time, frame) in frames {
        times.push(time.to_string());
        frame_values.push(json!({
            "time": time.to_string(),
            "width": frame.width,
            "height": frame.height,
            "contentHash": frame.hash(),
        }));
    }
    let value = json!({
        "schema": 3,
        "projectId": identity.project_id,
        "sourceRevision": identity.source_revision,
        "snapshot": identity.picture_snapshot,
        "canvasId": identity.canvas_id,
        "selection": identity.selection,
        "analysisMicros": identity.analysis_micros.to_string(),
        "windowTimesMicros": times,
        "backend": backend.backend,
        "algorithmId": backend.algorithm_id,
        "algorithmVersion": backend.algorithm_version,
        "backendFingerprint": backend.backend_fingerprint,
        "frames": frame_values,
    });
    Ok(format!(
        "sha256:{}",
        crate::digest(&crate::canonical_json(&value)?)
    ))
}

/// Plate-domain single-frame fingerprint. The `snapshot` term is the live-action plate
/// determinant and the explicit `evidenceDomain` label keeps plate and picture identities
/// disjoint even when both render identical bytes. The legacy picture formula above is
/// untouched, so old runs keep their exact bytes and hashes.
fn plate_input_fingerprint_value(
    identity: &FingerprintIdentity<'_>,
    backend: &FingerprintBackend<'_>,
    frame: &Frame,
) -> Result<String> {
    let value = json!({
        "schema": 2,
        "evidenceDomain": "plate",
        "projectId": identity.project_id,
        "sourceRevision": identity.source_revision,
        "snapshot": identity.picture_snapshot,
        "canvasId": identity.canvas_id,
        "selection": identity.selection,
        "analysisMicros": identity.analysis_micros.to_string(),
        "backend": backend.backend,
        "algorithmId": backend.algorithm_id,
        "algorithmVersion": backend.algorithm_version,
        "backendFingerprint": backend.backend_fingerprint,
        "frame": {
            "width": frame.width,
            "height": frame.height,
            "contentHash": frame.hash(),
        },
    });
    Ok(format!(
        "sha256:{}",
        crate::digest(&crate::canonical_json(&value)?)
    ))
}

/// Plate-domain window fingerprint: every window frame hash plus the plate determinant and
/// explicit domain label. The legacy picture window formula stays byte-identical.
fn plate_window_input_fingerprint_value(
    identity: &FingerprintIdentity<'_>,
    backend: &FingerprintBackend<'_>,
    frames: &[(i64, &Frame)],
) -> Result<String> {
    if frames.len() < 2 {
        return Err(MediaError::new(
            "INVALID_ARGUMENTS",
            "a window fingerprint needs at least two frames",
        ));
    }
    let mut times = Vec::with_capacity(frames.len());
    let mut frame_values = Vec::with_capacity(frames.len());
    for (time, frame) in frames {
        times.push(time.to_string());
        frame_values.push(json!({
            "time": time.to_string(),
            "width": frame.width,
            "height": frame.height,
            "contentHash": frame.hash(),
        }));
    }
    let value = json!({
        "schema": 3,
        "evidenceDomain": "plate",
        "projectId": identity.project_id,
        "sourceRevision": identity.source_revision,
        "snapshot": identity.picture_snapshot,
        "canvasId": identity.canvas_id,
        "selection": identity.selection,
        "analysisMicros": identity.analysis_micros.to_string(),
        "windowTimesMicros": times,
        "backend": backend.backend,
        "algorithmId": backend.algorithm_id,
        "algorithmVersion": backend.algorithm_version,
        "backendFingerprint": backend.backend_fingerprint,
        "frames": frame_values,
    });
    Ok(format!(
        "sha256:{}",
        crate::digest(&crate::canonical_json(&value)?)
    ))
}

impl Scope {
    /// Bound into every derived identity: never a clock, never a random source. The snapshot
    /// term is the picture-only determinant, so recording truth or approving an anchor does
    /// not change the picture a run was measured from.
    fn input_fingerprint(
        &self,
        frame: &Frame,
        backend: PerceptionBackend,
        backend_fingerprint: &str,
    ) -> Result<String> {
        self.input_fingerprint_for(
            frame,
            backend,
            ALGORITHM_ID,
            ALGORITHM_VERSION,
            backend_fingerprint,
        )
    }

    fn input_fingerprint_for(
        &self,
        frame: &Frame,
        backend: PerceptionBackend,
        algorithm_id: &str,
        algorithm_version: &str,
        backend_fingerprint: &str,
    ) -> Result<String> {
        let identity = FingerprintIdentity {
            project_id: &self.project_id,
            source_revision: self.source_revision,
            picture_snapshot: &self.snapshot,
            canvas_id: &self.canvas_id,
            selection: &self.selection,
            analysis_micros: self.analysis_micros,
        };
        let backend_identity = FingerprintBackend {
            backend,
            algorithm_id,
            algorithm_version,
            backend_fingerprint,
        };
        match self.evidence_domain {
            PerceptionEvidenceDomain::Picture => {
                input_fingerprint_value(&identity, &backend_identity, frame)
            }
            PerceptionEvidenceDomain::Plate => {
                plate_input_fingerprint_value(&identity, &backend_identity, frame)
            }
        }
    }

    fn window_input_fingerprint(
        &self,
        backend: PerceptionBackend,
        algorithm_id: &str,
        algorithm_version: &str,
        backend_fingerprint: &str,
        frames: &[(i64, &Frame)],
    ) -> Result<String> {
        let identity = FingerprintIdentity {
            project_id: &self.project_id,
            source_revision: self.source_revision,
            picture_snapshot: &self.snapshot,
            canvas_id: &self.canvas_id,
            selection: &self.selection,
            analysis_micros: self.analysis_micros,
        };
        let backend_identity = FingerprintBackend {
            backend,
            algorithm_id,
            algorithm_version,
            backend_fingerprint,
        };
        match self.evidence_domain {
            PerceptionEvidenceDomain::Picture => {
                window_input_fingerprint_value(&identity, &backend_identity, frames)
            }
            PerceptionEvidenceDomain::Plate => {
                plate_window_input_fingerprint_value(&identity, &backend_identity, frames)
            }
        }
    }
}

/// Recompute the fingerprint a recorded run must carry for this exact picture snapshot.
///
/// `approved_subject` uses this to bind review evidence to the actual rendered frame instead
/// of trusting project/canvas/selection/time alone. A changed MG source changes the picture
/// determinant and therefore cannot borrow another snapshot's approved anchor.
pub fn recorded_run_input_fingerprint(
    snapshot: &RenderSnapshot,
    run: &Value,
    frame: &Frame,
) -> Result<String> {
    let invalid = |field: &str| {
        MediaError::new(
            "PERCEPTION_RUN_INVALID",
            format!("recorded run {field} is invalid"),
        )
    };
    let project_id = run["projectId"]
        .as_str()
        .ok_or_else(|| invalid("projectId"))?;
    let source_revision = run["sourceRevision"]
        .as_u64()
        .ok_or_else(|| invalid("sourceRevision"))?;
    let canvas_id = run["canvasId"]
        .as_str()
        .ok_or_else(|| invalid("canvasId"))?;
    let selection: VariantSelection =
        serde_json::from_value(run["selection"].clone()).map_err(|_| invalid("selection"))?;
    let analysis_micros = run["analysisMicros"]
        .as_str()
        .and_then(|text| text.parse::<i64>().ok())
        .ok_or_else(|| invalid("analysisMicros"))?;
    let backend: PerceptionBackend =
        serde_json::from_value(run["backend"].clone()).map_err(|_| invalid("backend"))?;
    let algorithm_id = run["algorithmId"]
        .as_str()
        .ok_or_else(|| invalid("algorithmId"))?;
    let algorithm_version = run["algorithmVersion"]
        .as_str()
        .ok_or_else(|| invalid("algorithmVersion"))?;
    let backend_fingerprint = run["backendFingerprint"]
        .as_str()
        .ok_or_else(|| invalid("backendFingerprint"))?;
    input_fingerprint_value(
        &FingerprintIdentity {
            project_id,
            source_revision,
            picture_snapshot: &snapshot.picture_determinant,
            canvas_id,
            selection: &selection,
            analysis_micros,
        },
        &FingerprintBackend {
            backend,
            algorithm_id,
            algorithm_version,
            backend_fingerprint,
        },
        frame,
    )
}

/// Recompute the input fingerprint a recorded run must carry, including a full Vision window
/// when the run carries `windowTimesMicros`. Every window frame is re-rendered and re-hashed.
pub fn recorded_run_input_fingerprint_with_engine(
    engine: &RenderEngine,
    snapshot: &RenderSnapshot,
    run: &Value,
) -> Result<String> {
    recorded_run_fingerprint_with_engine(engine, snapshot, run, PerceptionEvidenceDomain::Picture)
}

/// Recompute the plate-domain input fingerprint for a recorded run. The identity uses the
/// live-action plate determinant and every frame is re-rendered with `plate_frame`, so the
/// fingerprint is unaffected by MG clips/bindings while any plate asset, transform, canvas,
/// variant, timebase or frame time change invalidates it.
pub fn recorded_run_plate_input_fingerprint_with_engine(
    engine: &RenderEngine,
    snapshot: &RenderSnapshot,
    run: &Value,
) -> Result<String> {
    recorded_run_fingerprint_with_engine(engine, snapshot, run, PerceptionEvidenceDomain::Plate)
}

fn recorded_run_fingerprint_with_engine(
    engine: &RenderEngine,
    snapshot: &RenderSnapshot,
    run: &Value,
    evidence_domain: PerceptionEvidenceDomain,
) -> Result<String> {
    let invalid = |field: &str| {
        MediaError::new(
            "PERCEPTION_RUN_INVALID",
            format!("recorded run {field} is invalid"),
        )
    };
    let project_id = run["projectId"]
        .as_str()
        .ok_or_else(|| invalid("projectId"))?;
    let source_revision = run["sourceRevision"]
        .as_u64()
        .ok_or_else(|| invalid("sourceRevision"))?;
    let canvas_id = run["canvasId"]
        .as_str()
        .ok_or_else(|| invalid("canvasId"))?;
    let selection: VariantSelection =
        serde_json::from_value(run["selection"].clone()).map_err(|_| invalid("selection"))?;
    let analysis_micros = run["analysisMicros"]
        .as_str()
        .and_then(|text| text.parse::<i64>().ok())
        .ok_or_else(|| invalid("analysisMicros"))?;
    let backend: PerceptionBackend =
        serde_json::from_value(run["backend"].clone()).map_err(|_| invalid("backend"))?;
    let algorithm_id = run["algorithmId"]
        .as_str()
        .ok_or_else(|| invalid("algorithmId"))?;
    let algorithm_version = run["algorithmVersion"]
        .as_str()
        .ok_or_else(|| invalid("algorithmVersion"))?;
    let backend_fingerprint = run["backendFingerprint"]
        .as_str()
        .ok_or_else(|| invalid("backendFingerprint"))?;
    // A plate-domain run is bound to the live-action plate only: the fingerprint is
    // recomputed on the non-MG plate snapshot, so MG clips/bindings can neither fail nor
    // change it.
    let plate = match evidence_domain {
        PerceptionEvidenceDomain::Plate => Some(engine.plate_snapshot(snapshot)?),
        PerceptionEvidenceDomain::Picture => None,
    };
    let snapshot = plate.as_ref().unwrap_or(snapshot);
    let snapshot_determinant = scope_snapshot_determinant(snapshot, evidence_domain)?;
    let identity = FingerprintIdentity {
        project_id,
        source_revision,
        picture_snapshot: &snapshot_determinant,
        canvas_id,
        selection: &selection,
        analysis_micros,
    };
    let backend_identity = FingerprintBackend {
        backend,
        algorithm_id,
        algorithm_version,
        backend_fingerprint,
    };
    let frame_at = |time: i64| match evidence_domain {
        PerceptionEvidenceDomain::Picture => engine.render_frame(snapshot, time),
        PerceptionEvidenceDomain::Plate => engine.plate_frame(snapshot, time),
    };
    match run.get("windowTimesMicros") {
        None => {
            let frame = frame_at(analysis_micros)?;
            match evidence_domain {
                PerceptionEvidenceDomain::Picture => {
                    input_fingerprint_value(&identity, &backend_identity, &frame)
                }
                PerceptionEvidenceDomain::Plate => {
                    plate_input_fingerprint_value(&identity, &backend_identity, &frame)
                }
            }
        }
        Some(Value::Array(items)) => {
            let frame_duration = frame_micros(snapshot)?;
            let mut times = Vec::with_capacity(items.len());
            for item in items {
                let time = item
                    .as_str()
                    .and_then(|text| text.parse::<i64>().ok())
                    .ok_or_else(|| invalid("windowTimesMicros"))?;
                times.push(time);
            }
            if times.len() < 2 || times.first() != Some(&analysis_micros) {
                return Err(invalid("windowTimesMicros"));
            }
            for pair in times.windows(2) {
                if pair[1] <= pair[0]
                    || !window_step_valid(pair[1] - pair[0], frame_duration, snapshot)
                {
                    return Err(invalid("windowTimesMicros"));
                }
            }
            let mut frames = Vec::with_capacity(times.len());
            for time in &times {
                frames.push((*time, frame_at(*time)?));
            }
            let timed: Vec<(i64, &Frame)> =
                frames.iter().map(|(time, frame)| (*time, frame)).collect();
            match evidence_domain {
                PerceptionEvidenceDomain::Picture => {
                    window_input_fingerprint_value(&identity, &backend_identity, &timed)
                }
                PerceptionEvidenceDomain::Plate => {
                    plate_window_input_fingerprint_value(&identity, &backend_identity, &timed)
                }
            }
        }
        Some(_) => Err(invalid("windowTimesMicros")),
    }
}

fn cache_key(
    scope: &Scope,
    backend: PerceptionBackend,
    backend_fingerprint: &str,
) -> Result<String> {
    Ok(crate::digest(&crate::canonical_json(&json!({
        "cacheVersion": CACHE_VERSION,
        "inputFingerprint": scope.input_fingerprint,
        "backend": backend,
        "algorithmId": ALGORITHM_ID,
        "algorithmVersion": ALGORITHM_VERSION,
        "backendFingerprint": backend_fingerprint,
    }))?))
}

fn cached_run(
    receipt: &Value,
    scope: &Scope,
    backend: PerceptionBackend,
    key: &str,
    payload_hash: &str,
) -> Result<PerceptionRun> {
    let corrupt = || {
        MediaError::new(
            "CACHE_CORRUPT",
            "perception run cache receipt structure, schema or identity differs",
        )
    };
    if receipt["cacheVersion"] != json!(CACHE_VERSION)
        || receipt["key"] != key
        || receipt["backend"] != json!(backend)
        || receipt["inputFingerprint"] != scope.input_fingerprint
        || receipt["payloadHash"] != payload_hash
    {
        return Err(corrupt());
    }
    nle_core::schema::contract(nle_core::schema::Contract::Rpc)
        .definition("PerceptionRun", &receipt["run"])
        .map_err(|_| corrupt())?;
    let run: PerceptionRun =
        serde_json::from_value(receipt["run"].clone()).map_err(|_| corrupt())?;
    if run.input_fingerprint != scope.input_fingerprint
        || run.project_id != scope.project_id
        || run.source_revision != scope.source_revision
        || run.canvas_id != scope.canvas_id
        || run.selection != scope.selection
        || run.analysis_micros.as_i64() != scope.analysis_micros
        || run.backend != backend
        || run.evidence_domain != recorded_evidence_domain(scope.evidence_domain)
        || run.id != stable_uuid(&format!("perception-run:{}", scope.input_fingerprint))
    {
        return Err(corrupt());
    }
    Ok(run)
}

fn verify_payload_cache(
    stored: &Value,
    key: &str,
    scope: &Scope,
    measured_hash: &str,
) -> Result<()> {
    if stored["cacheVersion"] != json!(CACHE_VERSION)
        || stored["key"] != key
        || stored["inputFingerprint"] != scope.input_fingerprint
        || stored["payloadHash"] != measured_hash
        || payload_hash(&stored["payload"])? != measured_hash
    {
        return Err(MediaError::new(
            "CACHE_CONFLICT",
            "the same perception input produced different payload bytes",
        ));
    }
    Ok(())
}

/// Establish the payload cache and report whether a verified payload already existed *before*
/// this analysis. Publishing and reading back our own fresh payload is not a cache hit.
fn payload_cache_state(
    root: &crate::ProjectRoot,
    key: &str,
    scope: &Scope,
    payload: &Value,
    measured_hash: &str,
) -> Result<bool> {
    let path = root.output(&format!("{CACHE_ROOT}/{key}.payload.json"))?;
    let receipt = json!({
        "cacheVersion": CACHE_VERSION,
        "key": key,
        "inputFingerprint": scope.input_fingerprint,
        "payloadHash": measured_hash,
        "payload": payload,
    });
    if path.try_exists()? {
        let stored = cache::read_receipt(&path)?;
        verify_payload_cache(&stored, key, scope, measured_hash)?;
        return Ok(true);
    }
    if let Some(winner) = cache::publish_receipt(&path, &receipt)? {
        // Another process won the publish race. It was not present when this analysis began.
        verify_payload_cache(&winner, key, scope, measured_hash)?;
        return Ok(false);
    }
    // Independent read-back proves the bytes we published are the bytes on disk.
    let stored = cache::read_receipt(&path)?;
    verify_payload_cache(&stored, key, scope, measured_hash)?;
    Ok(false)
}

fn fresh_determinism(
    frame: &Frame,
    measured_hash: &str,
    cache_matched: bool,
) -> PerceptionDeterminism {
    let evidence = match std::env::current_exe() {
        Ok(executable) => measure_fresh_processes(&executable, frame, measured_hash),
        Err(error) => FreshProcessEvidence {
            trials: Vec::new(),
            failure: Some(format!("cannot resolve the executing binary: {error}")),
        },
    };
    determinism_of(
        evidence,
        measured_hash,
        PerceptionCacheHit {
            payload_hash: measured_hash.to_owned(),
            matched: cache_matched,
        },
    )
}

fn window_iou(a: &PerceptionRect, b: &PerceptionRect) -> f64 {
    let left = a.x().max(b.x());
    let top = a.y().max(b.y());
    let right = (a.x() + a.width()).min(b.x() + b.width());
    let bottom = (a.y() + a.height()).min(b.y() + b.height());
    let inter = (right - left).max(0.0) * (bottom - top).max(0.0);
    let union = a.width() * a.height() + b.width() * b.height() - inter;
    if union <= 0.0 {
        0.0
    } else {
        inter / union
    }
}

struct WindowTrack {
    last: PerceptionRect,
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
    confidence: f64,
    alive: bool,
}

/// Merge per-frame Vision detections into subject tracks that are present in every sampled
/// frame. A track is emitted only when every frame in the window contains a matched subject;
/// its observation interval spans the complete window and its bbox is the measured union.
fn vision_window_observations(
    payloads: &[Value],
    times: &[i64],
    frame_duration: i64,
    seed: &str,
) -> Result<Vec<PerceptionObservation>> {
    if payloads.len() < 2 || payloads.len() != times.len() || frame_duration <= 0 {
        return Err(MediaError::new(
            "PERCEPTION_PAYLOAD_INVALID",
            "a perception window needs at least two measured frames",
        ));
    }
    let first_end = times[0]
        .checked_add(frame_duration)
        .ok_or_else(|| MediaError::new("INVALID_TIME", "observation interval overflow"))?;
    let first_observations =
        vision_observations(&payloads[0], times[0], first_end, "window-probe")?;
    let mut tracks: Vec<WindowTrack> = first_observations
        .into_iter()
        .filter_map(|observation| {
            let rect = observation.bbox?;
            Some(WindowTrack {
                last: rect,
                min_x: rect.x(),
                min_y: rect.y(),
                max_x: rect.x() + rect.width(),
                max_y: rect.y() + rect.height(),
                confidence: observation.confidence,
                alive: true,
            })
        })
        .collect();
    for frame_index in 1..payloads.len() {
        let end = times[frame_index]
            .checked_add(frame_duration)
            .ok_or_else(|| MediaError::new("INVALID_TIME", "observation interval overflow"))?;
        let observations = vision_observations(
            &payloads[frame_index],
            times[frame_index],
            end,
            "window-probe",
        )?;
        let mut used = vec![false; observations.len()];
        for track in &mut tracks {
            if !track.alive {
                continue;
            }
            let mut best: Option<(usize, f64)> = None;
            for (index, observation) in observations.iter().enumerate() {
                if used[index] {
                    continue;
                }
                let Some(rect) = observation.bbox else {
                    continue;
                };
                let score = window_iou(&track.last, &rect);
                if score > 0.2 && best.map_or(true, |(_, previous)| score > previous) {
                    best = Some((index, score));
                }
            }
            if let Some((index, _)) = best {
                used[index] = true;
                let rect = observations[index]
                    .bbox
                    .expect("matched observation has a bbox");
                track.last = rect;
                track.min_x = track.min_x.min(rect.x());
                track.min_y = track.min_y.min(rect.y());
                track.max_x = track.max_x.max(rect.x() + rect.width());
                track.max_y = track.max_y.max(rect.y() + rect.height());
                track.confidence = track.confidence.min(observations[index].confidence);
            } else {
                track.alive = false;
            }
        }
    }
    let start = times[0];
    let end = times[times.len() - 1]
        .checked_add(frame_duration)
        .ok_or_else(|| MediaError::new("INVALID_TIME", "observation interval overflow"))?;
    if end <= start {
        return Err(MediaError::new(
            "INVALID_TIME",
            "observation interval must be positive",
        ));
    }
    let mut output = Vec::new();
    for (index, track) in tracks.into_iter().enumerate() {
        if !track.alive {
            continue;
        }
        let bbox = json!({
            "x": track.min_x, "y": track.min_y,
            "width": track.max_x - track.min_x, "height": track.max_y - track.min_y,
        });
        let Some(rect) = observation_rect(&bbox)? else {
            continue;
        };
        output.push(PerceptionObservation {
            observation_id: stable_uuid(&format!(
                "perception-observation-vision-window:{seed}:{index}"
            )),
            kind: SemanticAnchorKind::Subject,
            label: "person".into(),
            start_micros: I64Micros::from_i64(start),
            end_micros: I64Micros::from_i64(end),
            confidence: track.confidence,
            bbox: Some(rect),
            classification: PerceptionClassification::Semantic,
        });
    }
    Ok(output)
}

impl RenderEngine {
    /// Analyze one immutable snapshot sample with a local backend.
    ///
    /// The result is a typed `PerceptionRun` plus the measured payload. Nothing is written to
    /// the project: recording a run stays an explicit `EditorCommand`.
    pub fn analyze_perception_run(
        &self,
        snapshot: &RenderSnapshot,
        time_us: i64,
        backend: Option<PerceptionBackend>,
        selection: &VariantSelection,
    ) -> Result<PerceptionAnalysis> {
        self.analyze_perception_run_in_domain(snapshot, time_us, backend, selection, None)
    }

    /// Analyze one snapshot sample in an explicit evidence domain. `None`/`picture` keeps the
    /// legacy full-picture behaviour; `plate` renders and fingerprints the live-action plate
    /// (non-MG layers) so MG insertion cannot invalidate recorded evidence.
    pub fn analyze_perception_run_in_domain(
        &self,
        snapshot: &RenderSnapshot,
        time_us: i64,
        backend: Option<PerceptionBackend>,
        selection: &VariantSelection,
        evidence_domain: Option<PerceptionEvidenceDomain>,
    ) -> Result<PerceptionAnalysis> {
        if time_us < 0 {
            return Err(MediaError::new("INVALID_TIME", "negative analysis time"));
        }
        validate_selection(selection)?;
        let evidence_domain = evidence_domain.unwrap_or(PerceptionEvidenceDomain::Picture);
        let backend = resolve_backend(backend)?;
        // A plate-domain analysis renders, fingerprints and caches against the non-MG
        // live-action plate snapshot only; MG clips/bindings never enter its evidence.
        let plate = match evidence_domain {
            PerceptionEvidenceDomain::Plate => Some(self.plate_snapshot(snapshot)?),
            PerceptionEvidenceDomain::Picture => None,
        };
        let snapshot = plate.as_ref().unwrap_or(snapshot);
        let frame = match evidence_domain {
            PerceptionEvidenceDomain::Picture => self.render_frame(snapshot, time_us)?,
            PerceptionEvidenceDomain::Plate => self.plate_frame(snapshot, time_us)?,
        };
        if backend == PerceptionBackend::AppleVision {
            return self.analyze_vision_perception_run(
                snapshot,
                time_us,
                selection,
                frame,
                evidence_domain,
            );
        }
        let payload = crate::analysis::analyze_frame(&frame);
        let measured_hash = payload_hash(&payload)?;
        let environment = environment()?;
        let backend_fingerprint = backend_fingerprint()?;
        let mut scope = Scope {
            project_id: text(&snapshot.project, "id")?,
            source_revision: snapshot.project["revision"]
                .as_u64()
                .ok_or_else(|| MediaError::new("INVALID_SNAPSHOT", "revision is invalid"))?,
            canvas_id: text(&snapshot.canvas, "id")?,
            selection: selection.clone(),
            analysis_micros: time_us,
            snapshot: scope_snapshot_determinant(snapshot, evidence_domain)?,
            input_fingerprint: String::new(),
            evidence_domain,
        };
        scope.input_fingerprint = scope.input_fingerprint(&frame, backend, &backend_fingerprint)?;
        let key = cache_key(&scope, backend, &backend_fingerprint)?;
        // A cache hit requires a verified payload that existed before this analysis. A fresh
        // publish plus read-back establishes the cache but is not itself a warm hit.
        let payload_preexisting =
            payload_cache_state(&self.root, &key, &scope, &payload, &measured_hash)?;
        let path = self.root.output(&format!("{CACHE_ROOT}/{key}.run.json"))?;
        if path.try_exists()? {
            let receipt = cache::read_receipt(&path)?;
            let mut run = cached_run(&receipt, &scope, backend, &key, &measured_hash)?;
            if run.determinism.status != PerceptionDeterminismStatus::Deterministic {
                // The run receipt was admitted cold. Re-measure the fresh-process evidence now
                // that the payload cache is established, without pretending the cold run was warm.
                run.determinism = fresh_determinism(&frame, &measured_hash, payload_preexisting);
            }
            return Ok(PerceptionAnalysis {
                run,
                payload,
                cache_hit: true,
            });
        }
        let determinism = fresh_determinism(&frame, &measured_hash, payload_preexisting);
        let run = PerceptionRun {
            id: stable_uuid(&format!("perception-run:{}", scope.input_fingerprint)),
            project_id: scope.project_id.clone(),
            backend,
            algorithm_id: ALGORITHM_ID.into(),
            algorithm_version: ALGORITHM_VERSION.into(),
            model_id: None,
            model_version: None,
            model_fingerprint: None,
            backend_fingerprint,
            input_fingerprint: scope.input_fingerprint.clone(),
            source_revision: scope.source_revision,
            canvas_id: scope.canvas_id.clone(),
            analysis_micros: I64Micros::from_i64(scope.analysis_micros),
            window_times_micros: None,
            selection: scope.selection.clone(),
            evidence_domain: recorded_evidence_domain(scope.evidence_domain),
            provenance: PerceptionProvenance {
                platform: platform(),
                environment,
            },
            determinism,
            observations: saliency_observations(
                &payload,
                scope.analysis_micros,
                scope
                    .analysis_micros
                    .checked_add(frame_micros(snapshot)?)
                    .ok_or_else(|| {
                        MediaError::new("INVALID_TIME", "observation interval overflow")
                    })?,
                &scope.input_fingerprint,
            )?,
        };
        let receipt = json!({
            "cacheVersion": CACHE_VERSION,
            "key": key,
            "inputFingerprint": scope.input_fingerprint,
            "backend": backend,
            "payloadHash": measured_hash,
            "run": run,
        });
        nle_core::schema::contract(nle_core::schema::Contract::Rpc)
            .definition("PerceptionRun", &receipt["run"])?;
        if let Some(winner) = cache::publish_receipt(&path, &receipt)? {
            // Another process admitted this exact input first; its immutable evidence wins.
            let mut run = cached_run(&winner, &scope, backend, &key, &measured_hash)?;
            if run.determinism.status != PerceptionDeterminismStatus::Deterministic {
                run.determinism = fresh_determinism(&frame, &measured_hash, payload_preexisting);
            }
            return Ok(PerceptionAnalysis {
                run,
                payload,
                cache_hit: true,
            });
        }
        Ok(PerceptionAnalysis {
            run,
            payload,
            cache_hit: false,
        })
    }

    /// Multi-frame Apple Vision semantic run over one contiguous global frame window.
    /// Every window frame is rendered and measured; a subject observation is emitted only
    /// when the same track is measured in every frame, with the union bbox and minimum
    /// confidence. Single-frame requests keep using [`Self::analyze_perception_run`].
    pub fn analyze_perception_window(
        &self,
        snapshot: &RenderSnapshot,
        times: &[i64],
        backend: Option<PerceptionBackend>,
        selection: &VariantSelection,
    ) -> Result<PerceptionAnalysis> {
        self.analyze_perception_window_in_domain(snapshot, times, backend, selection, None)
    }

    /// Multi-frame window analysis in an explicit evidence domain. Every window frame is
    /// rendered through the selected domain (`plate_frame` for plate) before hashing.
    pub fn analyze_perception_window_in_domain(
        &self,
        snapshot: &RenderSnapshot,
        times: &[i64],
        backend: Option<PerceptionBackend>,
        selection: &VariantSelection,
        evidence_domain: Option<PerceptionEvidenceDomain>,
    ) -> Result<PerceptionAnalysis> {
        validate_selection(selection)?;
        if times.len() < 2 {
            return Err(MediaError::new(
                "INVALID_ARGUMENTS",
                "a perception window needs at least two frame times",
            ));
        }
        if times[0] < 0 {
            return Err(MediaError::new("INVALID_TIME", "negative analysis time"));
        }
        let frame_duration = frame_micros(snapshot)?;
        for pair in times.windows(2) {
            if pair[1] <= pair[0] || !window_step_valid(pair[1] - pair[0], frame_duration, snapshot)
            {
                return Err(MediaError::new(
                    "INVALID_ARGUMENTS",
                    "window times must be strictly increasing contiguous frame-grid times",
                ));
            }
        }
        let evidence_domain = evidence_domain.unwrap_or(PerceptionEvidenceDomain::Picture);
        let backend = resolve_backend(backend)?;
        // Every plate-domain window frame is rendered, hashed and cached from the non-MG
        // plate snapshot, so stale/missing MG bindings cannot block or pollute it.
        let plate = match evidence_domain {
            PerceptionEvidenceDomain::Plate => Some(self.plate_snapshot(snapshot)?),
            PerceptionEvidenceDomain::Picture => None,
        };
        let snapshot = plate.as_ref().unwrap_or(snapshot);
        if backend != PerceptionBackend::AppleVision {
            return Err(MediaError::new(
                "PERCEPTION_WINDOW_UNSUPPORTED",
                "multi-frame perception windows are supported only by the Apple Vision semantic backend",
            ));
        }
        let environment = environment()?;
        let backend_fingerprint = vision_backend_fingerprint()?;
        let mut frames = Vec::with_capacity(times.len());
        for time in times {
            frames.push(match evidence_domain {
                PerceptionEvidenceDomain::Picture => self.render_frame(snapshot, *time)?,
                PerceptionEvidenceDomain::Plate => self.plate_frame(snapshot, *time)?,
            });
        }
        let mut scope = Scope {
            project_id: text(&snapshot.project, "id")?,
            source_revision: snapshot.project["revision"]
                .as_u64()
                .ok_or_else(|| MediaError::new("INVALID_SNAPSHOT", "revision is invalid"))?,
            canvas_id: text(&snapshot.canvas, "id")?,
            selection: selection.clone(),
            analysis_micros: times[0],
            snapshot: scope_snapshot_determinant(snapshot, evidence_domain)?,
            input_fingerprint: String::new(),
            evidence_domain,
        };
        let timed_frames: Vec<(i64, &Frame)> = times.iter().copied().zip(frames.iter()).collect();
        scope.input_fingerprint = scope.window_input_fingerprint(
            PerceptionBackend::AppleVision,
            VISION_ALGORITHM_ID,
            VISION_ALGORITHM_VERSION,
            &backend_fingerprint,
            &timed_frames,
        )?;
        let first = run_vision_helper(&frames[0])?;
        let measured_hash = payload_hash(&first.payload)?;
        let mut trials = vec![PerceptionTrial {
            trial_id: "vision-window-1".into(),
            process_id: first.process_id.clone(),
            payload_hash: measured_hash.clone(),
        }];
        for index in 2..=3 {
            let trial = run_vision_helper(&frames[0])?;
            trials.push(PerceptionTrial {
                trial_id: format!("vision-window-{index}"),
                process_id: trial.process_id,
                payload_hash: payload_hash(&trial.payload)?,
            });
        }
        let status = if trials
            .iter()
            .any(|trial| trial.payload_hash != measured_hash)
        {
            PerceptionDeterminismStatus::NonDeterministic
        } else {
            PerceptionDeterminismStatus::Unverified
        };
        let mut payloads = vec![first.payload];
        for frame in frames.iter().skip(1) {
            payloads.push(run_vision_helper(frame)?.payload);
        }
        let observations =
            vision_window_observations(&payloads, times, frame_duration, &scope.input_fingerprint)?;
        let window_seed = serde_json::to_value(times)
            .map_err(|error| MediaError::new("INTERNAL", error.to_string()))?;
        let run_id_seed = format!(
            "perception-run-window:{}:{}",
            scope.input_fingerprint,
            crate::digest(&crate::canonical_json(&window_seed)?)
        );
        let run = PerceptionRun {
            id: stable_uuid(&run_id_seed),
            project_id: scope.project_id.clone(),
            backend: PerceptionBackend::AppleVision,
            algorithm_id: VISION_ALGORITHM_ID.into(),
            algorithm_version: VISION_ALGORITHM_VERSION.into(),
            model_id: Some("VNDetectHumanRectangles".into()),
            model_version: Some(environment.os_build.clone()),
            model_fingerprint: None,
            backend_fingerprint,
            input_fingerprint: scope.input_fingerprint,
            source_revision: scope.source_revision,
            canvas_id: scope.canvas_id,
            analysis_micros: I64Micros::from_i64(scope.analysis_micros),
            window_times_micros: Some(
                times
                    .iter()
                    .map(|time| I64Micros::from_i64(*time))
                    .collect(),
            ),
            selection: scope.selection,
            evidence_domain: recorded_evidence_domain(scope.evidence_domain),
            provenance: PerceptionProvenance {
                platform: platform(),
                environment,
            },
            determinism: PerceptionDeterminism {
                status,
                trials,
                cache_hit: None,
            },
            observations,
        };
        nle_core::schema::contract(nle_core::schema::Contract::Rpc)
            .definition("PerceptionRun", &serde_json::to_value(&run)?)?;
        Ok(PerceptionAnalysis {
            run,
            payload: json!({"windowTimesMicros": times, "frames": payloads}),
            cache_hit: false,
        })
    }

    /// Apple Vision semantic run: a fresh helper process measures the exact frame.
    /// The run stays `unverified` unless all fresh trials agree; without a cache-hit
    /// comparison it never claims deterministic status.
    fn analyze_vision_perception_run(
        &self,
        snapshot: &RenderSnapshot,
        time_us: i64,
        selection: &VariantSelection,
        frame: Frame,
        evidence_domain: PerceptionEvidenceDomain,
    ) -> Result<PerceptionAnalysis> {
        let environment = environment()?;
        let backend_fingerprint = vision_backend_fingerprint()?;
        let mut scope = Scope {
            project_id: text(&snapshot.project, "id")?,
            source_revision: snapshot.project["revision"]
                .as_u64()
                .ok_or_else(|| MediaError::new("INVALID_SNAPSHOT", "revision is invalid"))?,
            canvas_id: text(&snapshot.canvas, "id")?,
            selection: selection.clone(),
            analysis_micros: time_us,
            snapshot: scope_snapshot_determinant(snapshot, evidence_domain)?,
            input_fingerprint: String::new(),
            evidence_domain,
        };
        scope.input_fingerprint = scope.input_fingerprint_for(
            &frame,
            PerceptionBackend::AppleVision,
            VISION_ALGORITHM_ID,
            VISION_ALGORITHM_VERSION,
            &backend_fingerprint,
        )?;
        let first = run_vision_helper(&frame)?;
        let measured_hash = payload_hash(&first.payload)?;
        let mut trials = vec![PerceptionTrial {
            trial_id: "vision-1".into(),
            process_id: first.process_id.clone(),
            payload_hash: measured_hash.clone(),
        }];
        for index in 2..=3 {
            let trial = run_vision_helper(&frame)?;
            trials.push(PerceptionTrial {
                trial_id: format!("vision-{index}"),
                process_id: trial.process_id,
                payload_hash: payload_hash(&trial.payload)?,
            });
        }
        let status = if trials
            .iter()
            .any(|trial| trial.payload_hash != measured_hash)
        {
            PerceptionDeterminismStatus::NonDeterministic
        } else {
            PerceptionDeterminismStatus::Unverified
        };
        let end = time_us
            .checked_add(frame_micros(snapshot)?)
            .ok_or_else(|| MediaError::new("INVALID_TIME", "observation interval overflow"))?;
        let observations =
            vision_observations(&first.payload, time_us, end, &scope.input_fingerprint)?;
        let run = PerceptionRun {
            id: stable_uuid(&format!("perception-run:{}", scope.input_fingerprint)),
            project_id: scope.project_id.clone(),
            backend: PerceptionBackend::AppleVision,
            algorithm_id: VISION_ALGORITHM_ID.into(),
            algorithm_version: VISION_ALGORITHM_VERSION.into(),
            model_id: Some("VNDetectHumanRectangles".into()),
            model_version: Some(environment.os_build.clone()),
            model_fingerprint: None,
            backend_fingerprint,
            input_fingerprint: scope.input_fingerprint,
            source_revision: scope.source_revision,
            canvas_id: scope.canvas_id,
            analysis_micros: I64Micros::from_i64(scope.analysis_micros),
            window_times_micros: None,
            selection: scope.selection,
            evidence_domain: recorded_evidence_domain(scope.evidence_domain),
            provenance: PerceptionProvenance {
                platform: platform(),
                environment,
            },
            determinism: PerceptionDeterminism {
                status,
                trials,
                cache_hit: None,
            },
            observations,
        };
        nle_core::schema::contract(nle_core::schema::Contract::Rpc)
            .definition("PerceptionRun", &serde_json::to_value(&run)?)?;
        Ok(PerceptionAnalysis {
            run,
            payload: first.payload,
            cache_hit: false,
        })
    }
}

#[cfg(test)]
mod window_perception_tests {
    use super::*;

    fn frame_detection(x: f64, confidence: f64) -> Value {
        json!([{"x": x, "y": 0.2, "width": 0.2, "height": 0.3, "confidence": confidence}])
    }

    #[test]
    fn a_window_track_requires_every_frame_and_spans_the_whole_interval() {
        let payloads = vec![
            frame_detection(0.10, 0.9),
            frame_detection(0.12, 0.8),
            frame_detection(0.14, 0.7),
        ];
        let times = [0, 2_000_000, 4_000_000];
        let observations =
            vision_window_observations(&payloads, &times, 2_000_000, "sha256:seed").unwrap();
        assert_eq!(observations.len(), 1);
        let observation = &observations[0];
        assert_eq!(observation.kind, SemanticAnchorKind::Subject);
        assert_eq!(observation.start_micros.as_i64(), 0);
        assert_eq!(observation.end_micros.as_i64(), 6_000_000);
        assert_eq!(observation.confidence, 0.7);
        let bbox = observation.bbox.unwrap();
        assert!((bbox.x() - 0.10).abs() < 1e-9);
        assert!((bbox.width() - 0.24).abs() < 1e-9);
    }

    #[test]
    fn a_subject_missing_from_one_sampled_frame_is_never_claimed_for_the_window() {
        let payloads = vec![
            frame_detection(0.10, 0.9),
            json!([]),
            frame_detection(0.14, 0.7),
        ];
        let times = [0, 2_000_000, 4_000_000];
        let observations =
            vision_window_observations(&payloads, &times, 2_000_000, "sha256:seed").unwrap();
        assert!(observations.is_empty());
    }
    #[test]
    fn window_fingerprint_binds_every_frame_and_the_window_times() {
        let identity = FingerprintIdentity {
            project_id: "11111111-0000-4000-8000-000000000001",
            source_revision: 1,
            picture_snapshot: "sha256:snapshot",
            canvas_id: "22222222-0000-4000-8000-000000000001",
            selection: &VariantSelection::Base,
            analysis_micros: 0,
        };
        let backend = FingerprintBackend {
            backend: PerceptionBackend::AppleVision,
            algorithm_id: VISION_ALGORITHM_ID,
            algorithm_version: VISION_ALGORITHM_VERSION,
            backend_fingerprint: "sha256:helper",
        };
        let first = Frame::new(2, 1, vec![0, 0, 0, 255, 10, 20, 30, 255]).unwrap();
        let second = Frame::new(2, 1, vec![0, 0, 0, 255, 40, 50, 60, 255]).unwrap();
        let changed = Frame::new(2, 1, vec![0, 0, 0, 255, 90, 50, 60, 255]).unwrap();
        let a = window_input_fingerprint_value(
            &identity,
            &backend,
            &[(0, &first), (2_000_000, &second)],
        )
        .unwrap();
        let b = window_input_fingerprint_value(
            &identity,
            &backend,
            &[(0, &first), (2_000_000, &changed)],
        )
        .unwrap();
        let c = window_input_fingerprint_value(
            &identity,
            &backend,
            &[(0, &first), (4_000_000, &second)],
        )
        .unwrap();
        assert_ne!(a, b, "later frame content must change the fingerprint");
        assert_ne!(a, c, "window times must change the fingerprint");
    }
}
