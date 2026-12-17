//! M4 Sprint 2B — template MG SVG rasterization (`nle-media`).
//!
//! The positive test runs the real `scripts/template-raster.mjs` helper against
//! the system Chromium-based browser and Node built-ins. The negative tests use
//! fake helper scripts through `NLE_TEMPLATE_RASTERIZER`. Every test in this
//! binary shares the documented helper environment variables, so all of them
//! run under one mutex.
#![cfg(target_os = "macos")]

use nle_media::template_bake::{
    rasterize_svg_frames, rasterize_svg_frames_for_depth_layer, MAX_FRAMES, MAX_HEIGHT,
    MAX_SVG_BYTES, MAX_TOTAL_BYTES, MAX_WIDTH,
};
use sha2::{Digest, Sha256};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

static ENV_LOCK: Mutex<()> = Mutex::new(());

/// Every test in this binary shares the helper environment variables.
fn env_guard() -> MutexGuard<'static, ()> {
    let guard = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    for key in ["NLE_TEMPLATE_RASTERIZER", "NEXT_NLE_CHROME", "NLE_NODE"] {
        std::env::remove_var(key);
    }
    guard
}

fn real_chrome() -> String {
    for candidate in [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
    ] {
        if Path::new(candidate).is_file() {
            return candidate.to_owned();
        }
    }
    panic!("template bake tests require a system Chrome/Chromium installation");
}

struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nle-template-bake-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn svg_rect(width: u32, height: u32, x: u32, y: u32, w: u32, h: u32, fill: &str) -> String {
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" \
         viewBox=\"0 0 {width} {height}\"><rect x=\"{x}\" y=\"{y}\" width=\"{w}\" \
         height=\"{h}\" fill=\"{fill}\"/></svg>"
    )
}

fn hex_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn write_fake_helper(scratch: &Scratch, name: &str, body: &str) -> String {
    let path = scratch.0.join(name);
    fs::write(&path, body).unwrap();
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&path, permissions).unwrap();
    path.to_str().unwrap().to_owned()
}

/// Minimal helper preamble: read the whole stdin request as JSON.
const READ_REQUEST: &str = "const chunks = [];\n\
for await (const chunk of process.stdin) chunks.push(chunk);\n\
const request = JSON.parse(Buffer.concat(chunks).toString('utf8'));\n";

#[test]
fn real_helper_rasterizes_transparent_frames_with_repeatable_hashes() {
    let _guard = env_guard();
    std::env::set_var("NEXT_NLE_CHROME", real_chrome());
    let scratch = Scratch::new();
    let (width, height) = (64u32, 36u32);
    let red = svg_rect(width, height, 8, 6, 16, 12, "#ff0000");
    let blue = svg_rect(width, height, 32, 18, 16, 12, "#0000ff");
    let svgs = vec![red, blue];

    let out = scratch.0.join("staging/frames.rgba");
    let hashes = rasterize_svg_frames(width, height, &svgs, &out).unwrap();
    assert_eq!(hashes.len(), 2);
    for hash in &hashes {
        assert!(hash.starts_with("sha256:"), "{hash}");
        assert_eq!(hash.len(), 71, "{hash}");
    }
    assert_ne!(hashes[0], hashes[1]);

    let frame = (width * height * 4) as usize;
    let bytes = fs::read(&out).unwrap();
    assert_eq!(bytes.len(), frame * 2);
    assert_eq!(hashes[0], format!("sha256:{}", hex_of(&bytes[..frame])));
    assert_eq!(
        hashes[1],
        format!("sha256:{}", hex_of(&bytes[frame..frame * 2]))
    );

    let pixel = |index: usize, x: usize, y: usize| -> [u8; 4] {
        let offset = index * frame + (y * width as usize + x) * 4;
        [
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ]
    };
    // Uncovered pixels keep alpha 0 (transparent provider background).
    assert_eq!(pixel(0, 0, 0)[3], 0);
    assert_eq!(pixel(0, 63, 35)[3], 0);
    // Frame 0: opaque red rect, blue rect area still transparent.
    assert_eq!(pixel(0, 16, 12), [255, 0, 0, 255]);
    assert_eq!(pixel(0, 40, 24)[3], 0);
    // Frame 1: opaque blue rect, red rect area now transparent.
    assert_eq!(pixel(1, 40, 24), [0, 0, 255, 255]);
    assert_eq!(pixel(1, 16, 12)[3], 0);

    // Repeatability: a second identical call yields byte-identical frames.
    let out_again = scratch.0.join("staging2/frames.rgba");
    let repeats = rasterize_svg_frames(width, height, &svgs, &out_again).unwrap();
    assert_eq!(hashes, repeats);
    assert_eq!(bytes, fs::read(&out_again).unwrap());
}

#[test]
fn empty_frame_list_is_rejected_before_any_helper_runs() {
    let _guard = env_guard();
    let scratch = Scratch::new();
    let out = scratch.0.join("frames.rgba");
    let error = rasterize_svg_frames(64, 36, &[], &out).unwrap_err();
    assert_eq!(error.code, "TEMPLATE_RASTER_INVALID", "{}", error.message);
    assert!(!out.exists());
}

#[test]
fn canvas_and_frame_budgets_are_fail_closed() {
    let _guard = env_guard();
    let scratch = Scratch::new();
    let out = scratch.0.join("frames.rgba");
    let svg = vec![svg_rect(64, 36, 0, 0, 8, 8, "#ff0000")];

    let zero = rasterize_svg_frames(0, 36, &svg, &out).unwrap_err();
    assert_eq!(zero.code, "TEMPLATE_RASTER_INVALID", "{}", zero.message);

    let oversized_width = rasterize_svg_frames(MAX_WIDTH + 1, 36, &svg, &out).unwrap_err();
    assert_eq!(
        oversized_width.code, "RESOURCE_LIMIT",
        "{}",
        oversized_width.message
    );

    let oversized_height = rasterize_svg_frames(64, MAX_HEIGHT + 1, &svg, &out).unwrap_err();
    assert_eq!(
        oversized_height.code, "RESOURCE_LIMIT",
        "{}",
        oversized_height.message
    );

    let many_frames = vec![svg[0].clone(); MAX_FRAMES + 1];
    let too_many = rasterize_svg_frames(64, 36, &many_frames, &out).unwrap_err();
    assert_eq!(too_many.code, "RESOURCE_LIMIT", "{}", too_many.message);

    let mut huge = String::from("<svg>");
    huge.push_str(&"a".repeat(MAX_SVG_BYTES));
    let too_large_frame = rasterize_svg_frames(64, 36, &[huge], &out).unwrap_err();
    assert_eq!(
        too_large_frame.code, "RESOURCE_LIMIT",
        "{}",
        too_large_frame.message
    );

    // Ten frames under the per-frame cap exceed the 16 MiB total budget.
    let chunk = MAX_TOTAL_BYTES / 9;
    assert!(chunk < MAX_SVG_BYTES);
    let mut frame = String::from("<svg>");
    frame.push_str(&"b".repeat(chunk - 5));
    let frames = vec![frame; 10];
    let too_much_total = rasterize_svg_frames(64, 36, &frames, &out).unwrap_err();
    assert_eq!(
        too_much_total.code, "RESOURCE_LIMIT",
        "{}",
        too_much_total.message
    );

    assert!(!out.exists());
}

#[test]
fn non_svg_frame_content_is_rejected() {
    let _guard = env_guard();
    let scratch = Scratch::new();
    let out = scratch.0.join("frames.rgba");
    let error =
        rasterize_svg_frames(64, 36, &["<html>not svg</html>".to_owned()], &out).unwrap_err();
    assert_eq!(error.code, "TEMPLATE_RASTER_INVALID", "{}", error.message);
    assert!(!out.exists());
}

#[test]
fn helper_failure_code_and_message_are_propagated_and_staging_removed() {
    let _guard = env_guard();
    let scratch = Scratch::new();
    let helper = write_fake_helper(
        &scratch,
        "explode.mjs",
        "process.stdout.write(JSON.stringify({ ok: false, code: 'TEMPLATE_RASTER_FAILED', message: 'fake helper exploded' }));\n",
    );
    std::env::set_var("NLE_TEMPLATE_RASTERIZER", helper);
    let out = scratch.0.join("staging/frames.rgba");
    let error =
        rasterize_svg_frames(64, 36, &[svg_rect(64, 36, 0, 0, 8, 8, "#ff0000")], &out).unwrap_err();
    assert_eq!(error.code, "TEMPLATE_RASTER_FAILED", "{}", error.message);
    assert!(
        error.message.contains("fake helper exploded"),
        "{}",
        error.message
    );
    assert!(!out.exists());
    assert!(!scratch.0.join("staging").exists());
}

#[test]
fn unknown_helper_code_is_normalized() {
    let _guard = env_guard();
    let scratch = Scratch::new();
    let helper = write_fake_helper(
        &scratch,
        "unknown-code.mjs",
        "process.stdout.write(JSON.stringify({ ok: false, code: 'SOMETHING_ELSE', message: 'nope' }));\n",
    );
    std::env::set_var("NLE_TEMPLATE_RASTERIZER", helper);
    let out = scratch.0.join("frames.rgba");
    let error =
        rasterize_svg_frames(64, 36, &[svg_rect(64, 36, 0, 0, 8, 8, "#ff0000")], &out).unwrap_err();
    assert_eq!(error.code, "TEMPLATE_RASTER_FAILED", "{}", error.message);
    assert!(error.message.contains("nope"), "{}", error.message);
}

#[test]
fn direct_executable_override_is_run_without_node() {
    let _guard = env_guard();
    let scratch = Scratch::new();
    let helper = write_fake_helper(
        &scratch,
        "fake-helper.sh",
        "#!/bin/sh\ncat > /dev/null\nprintf '%s' '{\"ok\":false,\"code\":\"RESOURCE_LIMIT\",\"message\":\"shell helper says no\"}'\n",
    );
    std::env::set_var("NLE_TEMPLATE_RASTERIZER", helper);
    let out = scratch.0.join("frames.rgba");
    let error =
        rasterize_svg_frames(64, 36, &[svg_rect(64, 36, 0, 0, 8, 8, "#ff0000")], &out).unwrap_err();
    assert_eq!(error.code, "RESOURCE_LIMIT", "{}", error.message);
    assert!(
        error.message.contains("shell helper says no"),
        "{}",
        error.message
    );
}

#[test]
fn staged_file_shorter_than_the_declared_sequence_is_rejected() {
    let _guard = env_guard();
    let scratch = Scratch::new();
    let body = format!(
        "import {{ writeFileSync }} from 'node:fs';\n{READ_REQUEST}\
         writeFileSync(request.outputPath, Buffer.alloc(8));\n\
         process.stdout.write(JSON.stringify({{ ok: true, frameCount: request.svgs.length, frameHashes: ['0'.repeat(64)] }}));\n"
    );
    let helper = write_fake_helper(&scratch, "short.mjs", &body);
    std::env::set_var("NLE_TEMPLATE_RASTERIZER", helper);
    let out = scratch.0.join("frames.rgba");
    let error =
        rasterize_svg_frames(64, 36, &[svg_rect(64, 36, 0, 0, 8, 8, "#ff0000")], &out).unwrap_err();
    assert_eq!(error.code, "TEMPLATE_RASTER_FAILED", "{}", error.message);
    assert!(error.message.contains("expected"), "{}", error.message);
    assert!(!out.exists());
}

#[test]
fn staged_file_digest_must_match_the_helper_hash() {
    let _guard = env_guard();
    let scratch = Scratch::new();
    let body = format!(
        "import {{ writeFileSync }} from 'node:fs';\n{READ_REQUEST}\
         writeFileSync(request.outputPath, Buffer.alloc(request.width * request.height * 4));\n\
         process.stdout.write(JSON.stringify({{ ok: true, frameCount: request.svgs.length, frameHashes: ['f'.repeat(64)] }}));\n"
    );
    let helper = write_fake_helper(&scratch, "wrong-hash.mjs", &body);
    std::env::set_var("NLE_TEMPLATE_RASTERIZER", helper);
    let out = scratch.0.join("frames.rgba");
    let error =
        rasterize_svg_frames(64, 36, &[svg_rect(64, 36, 0, 0, 8, 8, "#ff0000")], &out).unwrap_err();
    assert_eq!(error.code, "TEMPLATE_RASTER_FAILED", "{}", error.message);
    assert!(
        error.message.contains("digest differs"),
        "{}",
        error.message
    );
    assert!(!out.exists());
}

#[test]
fn oversized_helper_stdout_is_killed_and_rejected() {
    let _guard = env_guard();
    let scratch = Scratch::new();
    let helper = write_fake_helper(
        &scratch,
        "flood.mjs",
        "process.stdout.write('x'.repeat(3 * 1024 * 1024));\n",
    );
    std::env::set_var("NLE_TEMPLATE_RASTERIZER", helper);
    let out = scratch.0.join("frames.rgba");
    let error =
        rasterize_svg_frames(64, 36, &[svg_rect(64, 36, 0, 0, 8, 8, "#ff0000")], &out).unwrap_err();
    assert_eq!(error.code, "TEMPLATE_RASTER_FAILED", "{}", error.message);
    assert!(error.message.contains("budget"), "{}", error.message);
    assert!(!out.exists());
}

#[test]
fn missing_browser_reports_unavailable() {
    let _guard = env_guard();
    std::env::set_var("NEXT_NLE_CHROME", "/nonexistent/next-nle-template-chrome");
    let scratch = Scratch::new();
    let out = scratch.0.join("frames.rgba");
    let error =
        rasterize_svg_frames(64, 36, &[svg_rect(64, 36, 0, 0, 8, 8, "#ff0000")], &out).unwrap_err();
    assert_eq!(
        error.code, "TEMPLATE_RASTER_UNAVAILABLE",
        "{}",
        error.message
    );
    assert!(!out.exists());
}

#[test]
fn missing_override_helper_reports_unavailable() {
    let _guard = env_guard();
    std::env::set_var(
        "NLE_TEMPLATE_RASTERIZER",
        "/nonexistent/template-helper.mjs",
    );
    let scratch = Scratch::new();
    let out = scratch.0.join("frames.rgba");
    let error =
        rasterize_svg_frames(64, 36, &[svg_rect(64, 36, 0, 0, 8, 8, "#ff0000")], &out).unwrap_err();
    assert_eq!(
        error.code, "TEMPLATE_RASTER_UNAVAILABLE",
        "{}",
        error.message
    );
    assert!(!out.exists());
}

fn fake_frame_helper(scratch: &Scratch, name: &str, opaque_full: bool) -> String {
    let fill = if opaque_full {
        "for (let i = 3; i < pixels; i += 4) frame[i] = 255;"
    } else {
        "for (let y = 14; y < 22; y++) for (let x = 24; x < 40; x++) frame[(y * request.width + x) * 4 + 3] = 255;"
    };
    let body = format!(
        "import {{ writeFileSync }} from 'node:fs';\n\
         import {{ createHash }} from 'node:crypto';\n\
         {READ_REQUEST}\
         const pixels = request.width * request.height * 4;\n\
         const frame = Buffer.alloc(pixels, 0);\n\
         {fill}\n\
         const hashes = request.svgs.map(() => createHash('sha256').update(frame).digest('hex'));\n\
         writeFileSync(request.outputPath, Buffer.concat(request.svgs.map(() => frame)));\n\
         process.stdout.write(JSON.stringify({{ ok: true, frameCount: request.svgs.length, frameHashes: hashes }}));\n"
    );
    let path = scratch.0.join(name);
    fs::write(&path, body).unwrap();
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&path, permissions).unwrap();
    path.to_str().unwrap().to_owned()
}

#[test]
fn behind_subject_opaque_frames_are_rejected() {
    let _guard = env_guard();
    let scratch = Scratch::new();
    let helper = fake_frame_helper(&scratch, "opaque.mjs", true);
    std::env::set_var("NLE_TEMPLATE_RASTERIZER", helper);
    let out = scratch.0.join("frames.rgba");
    let error = rasterize_svg_frames_for_depth_layer(
        64,
        36,
        &[svg_rect(64, 36, 0, 0, 8, 8, "#ff0000")],
        &out,
        "behind_subject",
    )
    .unwrap_err();
    assert_eq!(
        error.code, "BEHIND_SUBJECT_OPAQUE_BACKGROUND",
        "{}",
        error.message
    );
    assert!(
        error.message.contains("behind_subject"),
        "{}",
        error.message
    );
    assert!(!out.exists());
}

#[test]
fn behind_subject_transparent_frames_with_text_pass() {
    let _guard = env_guard();
    let scratch = Scratch::new();
    let helper = fake_frame_helper(&scratch, "transparent.mjs", false);
    std::env::set_var("NLE_TEMPLATE_RASTERIZER", helper);
    let out = scratch.0.join("frames.rgba");
    let hashes = rasterize_svg_frames_for_depth_layer(
        64,
        36,
        &[svg_rect(64, 36, 0, 0, 8, 8, "#ff0000")],
        &out,
        "behind_subject",
    )
    .unwrap();
    assert_eq!(hashes.len(), 1);
    assert!(out.exists());
    let bytes = fs::read(&out).unwrap();
    assert_eq!(bytes[3], 0);
    assert!(bytes.chunks_exact(4).any(|pixel| pixel[3] >= 240));
}
