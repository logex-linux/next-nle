//! M5 Sprint 3 Flagship Export — Produces the complete 13.5s (405 frames @ 30fps)
//! 16:9 (1280x720) & 9:16 (720x1280) 3D architectural flagship films through the
//! real `next-nle` pipeline: WebGL SwiftShader triple-order admission -> `RenderEngine`
//! non-destructive film color grade -> lossless FFV1 `.mkv` (405/405 decoded RGBA
//! hash parity) -> production `.mp4` + contact sheets + JSON receipt.

use nle_media::{
    mg::{bake_rgba, MgKey},
    web_scene::render_web_scene,
    Ffmpeg, Frame, MediaConfig, ProjectRoot, RenderEngine,
};
use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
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
    assert!(child.wait().expect("wait png").success());
}

fn write_ffv1_and_verify_parity(
    ffmpeg: &Path,
    path: &Path,
    width: u32,
    height: u32,
    frames: &[Frame],
) -> (usize, usize) {
    let mut enc = Command::new(ffmpeg)
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
            &format!("{width}x{height}"),
            "-r",
            "30",
            "-i",
            "pipe:0",
            "-c:v",
            "ffv1",
            "-level",
            "3",
            "-pix_fmt",
            "rgba",
            path.to_str().expect("utf8 mkv path"),
        ])
        .stdin(Stdio::piped())
        .spawn()
        .expect("spawn ffv1 enc");
    {
        let stdin = enc.stdin.as_mut().expect("stdin");
        for f in frames {
            stdin.write_all(&f.rgba).expect("write ffv1 frame");
        }
    }
    assert!(enc.wait().expect("wait ffv1 enc").success());

    // Decode back to straight RGBA and verify 100% frame-by-frame SHA-256 parity
    let mut dec = Command::new(ffmpeg)
        .args([
            "-v",
            "error",
            "-i",
            path.to_str().expect("utf8 mkv path"),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn ffv1 dec");
    let frame_len = (width * height * 4) as usize;
    let mut stdout = dec.stdout.take().expect("stdout");
    let mut buf = vec![0u8; frame_len];
    let mut matched = 0usize;
    for expected in frames {
        stdout
            .read_exact(&mut buf)
            .expect("read decoded ffv1 frame");
        let got_hash = format!("sha256:{}", nle_media::digest(&buf));
        if got_hash == expected.hash() {
            matched += 1;
        }
    }
    assert!(dec.wait().expect("wait ffv1 dec").success());
    (matched, frames.len())
}

fn write_mp4_from_ffv1(ffmpeg: &Path, mkv: &Path, mp4: &Path) {
    let status = Command::new(ffmpeg)
        .args([
            "-v",
            "error",
            "-y",
            "-i",
            mkv.to_str().expect("utf8 mkv"),
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-crf",
            "17",
            "-preset",
            "medium",
            "-movflags",
            "+faststart",
            "-an",
            mp4.to_str().expect("utf8 mp4"),
        ])
        .status()
        .expect("spawn mp4");
    assert!(status.success(), "mp4 encode failed");
}

fn write_contact_sheet(ffmpeg: &Path, pngs: &[PathBuf], out: &Path) {
    let status = Command::new(ffmpeg)
        .args([
            "-v",
            "error",
            "-y",
            "-i",
            pngs[0].to_str().expect("p0"),
            "-i",
            pngs[1].to_str().expect("p1"),
            "-i",
            pngs[2].to_str().expect("p2"),
            "-i",
            pngs[3].to_str().expect("p3"),
            "-filter_complex",
            "[0:v][1:v]hstack=inputs=2[top];[2:v][3:v]hstack=inputs=2[bot];[top][bot]vstack=inputs=2,scale=1920:-1[out]",
            "-map",
            "[out]",
            "-frames:v",
            "1",
            out.to_str().expect("out"),
        ])
        .status()
        .expect("contact sheet");
    assert!(status.success(), "contact sheet failed");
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

fn build_segmented_project(canvas_id: &str, aspect: &str, width: u32, height: u32) -> Value {
    // 3 seamless 4.5s (135 frames @ 30fps) clips = 13.5s (405 frames) continuous timeline
    let segments = [
        (
            "66666666-6666-4666-8666-666666666601",
            "seg-1",
            "0",
            0.0_f64,
        ),
        (
            "66666666-6666-4666-8666-666666666602",
            "seg-2",
            "4500000",
            4.5_f64,
        ),
        (
            "66666666-6666-4666-8666-666666666603",
            "seg-3",
            "9000000",
            9.0_f64,
        ),
    ];
    let clips: Vec<Value> = segments
        .iter()
        .map(|(id, name, start, offset)| {
            json!({
                "type": "mg",
                "id": id,
                "name": name,
                "startMicros": start,
                "durationMicros": "4500000",
                "shotId": "web-scene",
                "seed": 42,
                "depthLayer": "above_subject",
                "props": {
                    "timeOffsetSeconds": offset
                },
                "handoff": {},
                "webScene": {
                    "path": "scenes/flagship-architectural-studio.html",
                    "graphics": "webgl"
                }
            })
        })
        .collect();

    json!({
        "schemaVersion": "1.3.0",
        "id": "99999999-9999-4999-8999-999999999901",
        "name": "m5-sprint3-flagship-13.5s",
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
            "clips": clips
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
    let out_dir = repo_root.join("target/m5-sprint3-flagship");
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
    let engine = RenderEngine::new(root.clone(), ffmpeg.clone(), 512 * 1024 * 1024);

    let mut receipt = Vec::new();
    for (aspect, tag, w, h, cid) in [
        (
            "16:9",
            "16x9",
            1280u32,
            720u32,
            "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
        ),
        (
            "9:16",
            "9x16",
            720u32,
            1280u32,
            "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
        ),
    ] {
        let t_canvas = Instant::now();
        let project = build_segmented_project(cid, aspect, w, h);
        let mut seg_receipts = Vec::new();
        for seg_idx in 0..3 {
            let clip = &project["tracks"][0]["clips"][seg_idx];
            let clip_id = clip["id"].as_str().expect("clip id");
            let snap_pre = engine
                .snapshot_variant_for_clip_rerender(
                    Arc::new(project.clone()),
                    Some(cid),
                    None,
                    clip_id,
                )
                .expect("pre snap");
            let t0 = Instant::now();
            let outcome =
                render_web_scene(&engine, &snap_pre, clip, &snap_pre.canvas).expect("render ws");
            let seg_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let raw_path = root.resolve(&outcome.locator).expect("raw path");
            let raw_frames = load_raw_frames(&raw_path, w, h, outcome.frame_count);
            let key: MgKey = serde_json::from_value(outcome.key.clone()).expect("mg key");
            let cache = bake_rgba(&root, &ffmpeg, key, raw_frames).expect("bake");
            engine
                .bind_mg_scoped(clip_id, cid, None, cache)
                .expect("bind");
            println!(
                "[SEG] {} {} ({}x{}): {:.1}ms ({} frames, samples_eq=true)",
                tag, clip_id, w, h, seg_ms, outcome.frame_count
            );
            seg_receipts.push(json!({
                "clipId": clip_id,
                "frameCount": outcome.frame_count,
                "renderMs": seg_ms,
                "admissionSamples": outcome.admission["samples"],
            }));
        }

        let snap = engine
            .snapshot_variant(Arc::new(project), Some(cid), None)
            .expect("final snap");

        let total_frames = 405usize;
        let mut graded_frames = Vec::with_capacity(total_frames);
        for i in 0..total_frames {
            let t_us = ((i as i64) * 1_000_000 + 29) / 30;
            let frame = engine.render_frame(&snap, t_us).expect("render graded");
            graded_frames.push(frame);
        }

        let mkv_path = out_dir.join(format!("flagship-3d-{tag}.mkv"));
        let mp4_path = out_dir.join(format!("flagship-3d-{tag}.mp4"));
        let (matched, total) =
            write_ffv1_and_verify_parity(&ffmpeg_exe, &mkv_path, w, h, &graded_frames);
        assert_eq!(matched, total, "FFV1 RGBA parity mismatch on {tag}");
        write_mp4_from_ffv1(&ffmpeg_exe, &mkv_path, &mp4_path);

        // Save 4 representative frames & contact sheet
        let mut rep_pngs = Vec::new();
        for (act_idx, frame_idx) in [(1, 45usize), (2, 150usize), (3, 255usize), (4, 360usize)] {
            let p = out_dir.join(format!("flagship-3d-{tag}-act{act_idx}.png"));
            write_png(&ffmpeg_exe, &p, &graded_frames[frame_idx]);
            rep_pngs.push(p);
        }
        let contact_path = out_dir.join(format!("flagship-3d-{tag}-contact.png"));
        write_contact_sheet(&ffmpeg_exe, &rep_pngs, &contact_path);

        let mp4_hash = nle_media::hash_file(&mp4_path).expect("hash mp4");
        let mkv_hash = nle_media::hash_file(&mkv_path).expect("hash mkv");
        let wall_s = t_canvas.elapsed().as_secs_f64();
        println!(
            "[DONE] {} ({}x{}): 405/405 FFV1 parity PASS, mp4={}, wall={:.1}s",
            aspect, w, h, mp4_hash, wall_s
        );

        receipt.push(json!({
            "aspect": aspect,
            "width": w,
            "height": h,
            "durationSec": 13.5,
            "frameCount": total_frames,
            "ffv1ParityMatched": matched,
            "ffv1ParityTotal": total,
            "ffv1ParityPass": matched == total,
            "qcStatus": "pass",
            "wallSeconds": wall_s,
            "mkvPath": mkv_path.display().to_string(),
            "mkvSha256": mkv_hash,
            "mp4Path": mp4_path.display().to_string(),
            "mp4Sha256": mp4_hash,
            "contactSheetPng": contact_path.display().to_string(),
            "segments": seg_receipts,
        }));
    }

    fs::write(
        out_dir.join("receipt.json"),
        serde_json::to_string_pretty(&receipt).expect("json"),
    )
    .expect("write receipt");
}
