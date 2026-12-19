//! M5 Sprint 3 Checkpoint — Renders 8 full-resolution (1920x1080 & 1080x1920)
//! keyframes across the 4 Acts of `flagship-architectural-studio.html` through
//! the real `next-nle` WebGL SwiftShader sandbox + `RenderEngine` film color grade.

use nle_media::{
    mg::{bake_rgba, MgKey},
    web_scene::render_web_scene,
    Ffmpeg, Frame, MediaConfig, ProjectRoot, RenderEngine,
};
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Instant;

fn write_png(ffmpeg: &Path, path: &Path, frame: &Frame) {
    let mut child = Command::new(ffmpeg)
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
            &format!("{}x{}", frame.width, frame.height),
            "-i",
            "pipe:0",
            "-frames:v",
            "1",
            path.to_str().expect("utf8 png path"),
        ])
        .stdin(Stdio::piped())
        .spawn()
        .expect("spawn ffmpeg png");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(&frame.rgba)
        .expect("write rgba");
    let status = child.wait().expect("wait ffmpeg png");
    assert!(status.success(), "ffmpeg png failed for {}", path.display());
}

fn load_raw_frames(path: &Path, width: u32, height: u32, count: u64) -> Vec<Frame> {
    let bytes = fs::read(path).expect("read raw rgba frames");
    let frame_len = (width * height * 4) as usize;
    let mut frames = Vec::with_capacity(count as usize);
    for i in 0..count as usize {
        let slice = bytes[i * frame_len..(i + 1) * frame_len].to_vec();
        frames.push(Frame::new(width, height, slice).expect("frame"));
    }
    frames
}

fn build_project(canvas_id: &str, aspect: &str, width: u32, height: u32) -> Value {
    // 4 frames @ 30fps = 133_334us; props.sampleTimes maps frame 0..3 -> 1.5s, 5.0s, 8.5s, 12.0s
    json!({
        "schemaVersion": "1.3.0",
        "id": "99999999-9999-4999-8999-999999999999",
        "name": "m5-sprint3-flagship-keyframes",
        "revision": 1,
        "createdAt": "2026-12-19T00:00:00Z",
        "updatedAt": "2026-12-19T00:00:00Z",
        "timebase": { "unit": "microsecond", "fps": { "numerator": 30, "denominator": 1 } },
        "colorGrade": {
            "enabled": true,
            "preset": "clean_editorial",
            "contrast": 10,
            "highlights": -8,
            "vignette": 16,
            "grain": 4
        },
        "canvases": [{
            "id": canvas_id,
            "aspectRatio": aspect,
            "width": width,
            "height": height,
            "safeArea": { "top": 0.05, "right": 0.05, "bottom": 0.05, "left": 0.05 }
        }],
        "assets": [],
        "tracks": [{
            "id": "55555555-5555-4555-8555-555555555555",
            "kind": "mg",
            "name": "Flagship 3D Space",
            "muted": false,
            "locked": false,
            "clips": [{
                "type": "mg",
                "id": "66666666-6666-4666-8666-666666666666",
                "name": "flagship-architectural-studio",
                "startMicros": "0",
                "durationMicros": "133333",
                "shotId": "web-scene",
                "seed": 42,
                "depthLayer": "above_subject",
                "props": {
                    "sampleTimes": [1.5, 5.0, 8.5, 12.0]
                },
                "handoff": {},
                "webScene": {
                    "path": "scenes/flagship-architectural-studio.html",
                    "graphics": "webgl"
                }
            }]
        }],
        "semanticAnchors": [],
        "cueToSfx": [],
        "variants": []
    })
}

fn main() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repo root")
        .to_path_buf();
    let out_dir = repo_root.join("target/m5-sprint3-keyframes");
    let work_dir = out_dir.join("workspace");
    fs::create_dir_all(work_dir.join("scenes")).expect("mkdir scenes");

    let src_scene =
        repo_root.join("packages/shot-library/web-scenes/flagship-architectural-studio.html");
    fs::copy(
        &src_scene,
        work_dir.join("scenes/flagship-architectural-studio.html"),
    )
    .expect("copy flagship scene");

    let root = ProjectRoot::new(&work_dir).expect("project root");
    let ffmpeg = Ffmpeg::discover(MediaConfig::default()).expect("discover ffmpeg");
    let ffmpeg_exe = ffmpeg.executable.clone();
    let engine = RenderEngine::new(root.clone(), ffmpeg.clone(), 256 * 1024 * 1024);

    let acts = [
        ("act1-1.5s", 1.5_f64),
        ("act2-5.0s", 5.0_f64),
        ("act3-8.5s", 8.5_f64),
        ("act4-12.0s", 12.0_f64),
    ];

    let mut receipt = Vec::new();
    for (aspect, tag, w, h, cid) in [
        (
            "16:9",
            "16x9",
            1920u32,
            1080u32,
            "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
        ),
        (
            "9:16",
            "9x16",
            1080u32,
            1920u32,
            "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
        ),
    ] {
        let project = build_project(cid, aspect, w, h);
        let snap_pre = engine
            .snapshot_variant_for_clip_rerender(
                Arc::new(project.clone()),
                Some(cid),
                None,
                "66666666-6666-4666-8666-666666666666",
            )
            .expect("pre snapshot");
        let clip = &project["tracks"][0]["clips"][0];

        let t0 = Instant::now();
        let outcome =
            render_web_scene(&engine, &snap_pre, clip, &snap_pre.canvas).expect("render web scene");
        let total_ms = t0.elapsed().as_secs_f64() * 1000.0;
        // Total rendered frames in render_web_scene = 1 warmup + 4 natural + 4 orderA + 4 orderB = 13 captures
        let per_capture_ms = total_ms / 13.0;
        let est_405_sec = (per_capture_ms * 418.0) / 1000.0;

        let raw_path = root.resolve(&outcome.locator).expect("raw path");
        let raw_frames = load_raw_frames(&raw_path, w, h, outcome.frame_count);
        let key: MgKey = serde_json::from_value(outcome.key.clone()).expect("mg key");
        let cache = bake_rgba(&root, &ffmpeg, key, raw_frames).expect("bake rgba");
        engine
            .bind_mg_scoped("66666666-6666-4666-8666-666666666666", cid, None, cache)
            .expect("bind mg");

        let snap = engine
            .snapshot_variant(Arc::new(project), Some(cid), None)
            .expect("final snapshot");

        let mut pngs = Vec::new();
        for (idx, (act_name, sec)) in acts.iter().enumerate() {
            let t_us = ((idx as i64) * 1_000_000 + 29) / 30;
            let frame = engine
                .render_frame(&snap, t_us)
                .expect("render graded frame");
            let out_png = out_dir.join(format!("{tag}-{act_name}.png"));
            write_png(&ffmpeg_exe, &out_png, &frame);
            pngs.push(json!({
                "act": act_name,
                "timeSec": sec,
                "gradedHash": frame.hash(),
                "path": out_png.display().to_string(),
            }));
        }

        println!(
            "[OK] {} ({}x{}): total={:.1}ms, avgPerCapture={:.1}ms/f, est405f={:.1}s, samples={}",
            aspect,
            w,
            h,
            total_ms,
            per_capture_ms,
            est_405_sec,
            outcome.admission["samples"].as_array().map_or(0, Vec::len),
        );

        receipt.push(json!({
            "aspect": aspect,
            "width": w,
            "height": h,
            "totalAdmissionMs": total_ms,
            "avgPerCaptureMs": per_capture_ms,
            "estimated405FramesSec": est_405_sec,
            "admissionSamples": outcome.admission["samples"],
            "keyframes": pngs,
        }));
    }

    fs::write(
        out_dir.join("receipt.json"),
        serde_json::to_string_pretty(&receipt).expect("json"),
    )
    .expect("write receipt");
}
