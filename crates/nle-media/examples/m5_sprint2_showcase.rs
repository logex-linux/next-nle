//! M5 Sprint 2 Channel C — Real live-action showcase runner for the 4 Clean-room
//! Web Scene v2 recipes, film color grading, and deterministic motion blur.
//!
//! Runs the real `next-nle` `RenderEngine` + `render_web_scene` + Apple Vision
//! `behind_subject` compositing + single-path `color_grade` + FFmpeg encode.

use nle_media::{
    mg::{bake_rgba, MgKey},
    render::high_opacity_ratio,
    web_scene::render_web_scene,
    Ffmpeg, Frame, ProjectRoot, RenderEngine,
};
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Instant;

struct RecipeSpec {
    id: &'static str,
    file: &'static str,
    graphics: &'static str,
    depth_layer: &'static str,
    color_preset: &'static str,
    motion_blur_samples: Option<u32>,
    props: fn() -> Value,
}

fn recipes() -> Vec<RecipeSpec> {
    vec![
        RecipeSpec {
            id: "kinetic-spring-depth",
            file: "kinetic-spring-depth.html",
            graphics: "dom",
            depth_layer: "behind_subject",
            color_preset: "cine_warm",
            motion_blur_samples: Some(4),
            props: || {
                json!({
                    "kicker": "NEXT-NLE · MOTION V2",
                    "headline": "SPRING DEPTH",
                    "subline": "物理弹簧景深大字 · 180° 快门模糊"
                })
            },
        },
        RecipeSpec {
            id: "precision-ruler-metric",
            file: "precision-ruler-metric.html",
            graphics: "canvas2d",
            depth_layer: "above_subject",
            color_preset: "clean_editorial",
            motion_blur_samples: None,
            props: || {
                json!({
                    "label": "RENDER DETERMINISM",
                    "value": "99.98",
                    "unit": "%",
                    "delta": "+14.2 ms/f",
                    "progress": 0.86
                })
            },
        },
        RecipeSpec {
            id: "spotlight-parallax-stage",
            file: "spotlight-parallax-stage.html",
            graphics: "webgl",
            depth_layer: "behind_subject",
            color_preset: "teal_orange",
            motion_blur_samples: None,
            props: || {
                json!({
                    "caption": "WEBGL VOLUMETRIC STAGE",
                    "intensity": 1.15,
                    "accent": "APPLE VISION · DEPTH"
                })
            },
        },
        RecipeSpec {
            id: "terminal-code-callout",
            file: "terminal-code-callout.html",
            graphics: "canvas2d",
            depth_layer: "above_subject",
            color_preset: "kodak_2383",
            motion_blur_samples: None,
            props: || {
                json!({
                    "filename": "render_frame.rs",
                    "language": "RUST",
                    "callout": "Single-Path Film Grade",
                    "code": "let frame = engine.render_frame(&snap, t)?;\napply_color_grade(&mut rgba, w, h, &grade, t);\nassert_eq!(preview.hash(), export.hash());"
                })
            },
        },
    ]
}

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

fn write_mp4(ffmpeg: &Path, path: &Path, width: u32, height: u32, frames: &[Frame]) {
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
            &format!("{width}x{height}"),
            "-r",
            "30",
            "-i",
            "pipe:0",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-crf",
            "18",
            "-movflags",
            "+faststart",
            path.to_str().expect("utf8 mp4 path"),
        ])
        .stdin(Stdio::piped())
        .spawn()
        .expect("spawn ffmpeg mp4");
    {
        let stdin = child.stdin.as_mut().expect("stdin");
        for f in frames {
            stdin.write_all(&f.rgba).expect("write video frame");
        }
    }
    let status = child.wait().expect("wait ffmpeg mp4");
    assert!(status.success(), "ffmpeg mp4 failed for {}", path.display());
}

struct ProjectCfg<'a> {
    canvas_id: &'a str,
    aspect: &'a str,
    width: u32,
    height: u32,
    footage_rel: &'a str,
    footage_hash: &'a str,
    recipe: &'a RecipeSpec,
    duration_us: i64,
    color_grade: Option<Value>,
    blur_override: Option<Option<u32>>,
}

fn build_project(cfg: ProjectCfg<'_>) -> Value {
    let ProjectCfg {
        canvas_id,
        aspect,
        width,
        height,
        footage_rel,
        footage_hash,
        recipe,
        duration_us,
        color_grade,
        blur_override,
    } = cfg;
    let blur_samples = blur_override.unwrap_or(recipe.motion_blur_samples);
    let mut web_scene = json!({
        "path": format!("scenes/{}", recipe.file),
        "graphics": recipe.graphics,
    });
    if let Some(samples) = blur_samples {
        web_scene["motionBlur"] = json!({
            "enabled": true,
            "samples": samples,
            "shutterAngle": 180
        });
    }
    let mut project = json!({
        "schemaVersion": "1.3.0",
        "id": "11111111-1111-4111-8111-111111111111",
        "name": format!("m5-showcase-{}", recipe.id),
        "revision": 1,
        "createdAt": "2026-12-18T00:00:00Z",
        "updatedAt": "2026-12-18T00:00:00Z",
        "timebase": { "unit": "microsecond", "fps": { "numerator": 30, "denominator": 1 } },
        "canvases": [{
            "id": canvas_id,
            "aspectRatio": aspect,
            "width": width,
            "height": height,
            "safeArea": { "top": 0.05, "right": 0.05, "bottom": 0.05, "left": 0.05 }
        }],
        "assets": [{
            "id": "22222222-2222-4222-8222-222222222222",
            "kind": "footage",
            "relativePath": footage_rel,
            "contentHash": footage_hash,
            "probe": {
                "container": "mp4",
                "durationMicros": "8500000",
                "streams": [{
                    "index": 0,
                    "kind": "video",
                    "codec": "h264",
                    "width": if aspect == "16:9" { 1920 } else { 1080 },
                    "height": if aspect == "16:9" { 1080 } else { 1920 }
                }]
            }
        }],
        "tracks": [
            {
                "id": "33333333-3333-4333-8333-333333333333",
                "kind": "video",
                "name": "A-Roll",
                "muted": false,
                "locked": false,
                "clips": [{
                    "type": "footage",
                    "id": "44444444-4444-4444-8444-444444444444",
                    "name": "Speaker",
                    "assetId": "22222222-2222-4222-8222-222222222222",
                    "startMicros": "0",
                    "durationMicros": duration_us.to_string(),
                    "sourceInMicros": "500000",
                    "playbackRate": { "numerator": 1, "denominator": 1 }
                }]
            },
            {
                "id": "55555555-5555-4555-8555-555555555555",
                "kind": "mg",
                "name": "Motion",
                "muted": false,
                "locked": false,
                "clips": [{
                    "type": "mg",
                    "id": "66666666-6666-4666-8666-666666666666",
                    "name": recipe.id,
                    "startMicros": "0",
                    "durationMicros": duration_us.to_string(),
                    "shotId": "web-scene",
                    "seed": 42,
                    "depthLayer": recipe.depth_layer,
                    "props": (recipe.props)(),
                    "handoff": {},
                    "webScene": web_scene
                }]
            }
        ],
        "semanticAnchors": [],
        "cueToSfx": [],
        "variants": []
    });
    if let Some(grade) = color_grade {
        project["colorGrade"] = grade;
    }
    project
}

fn peak_rss_bytes() -> u64 {
    #[repr(C)]
    struct Rusage {
        ru_utime: [i64; 2],
        ru_stime: [i64; 2],
        ru_maxrss: i64,
        _pad: [i64; 13],
    }
    extern "C" {
        fn getrusage(who: i32, usage: *mut Rusage) -> i32;
    }
    let mut usage = Rusage {
        ru_utime: [0; 2],
        ru_stime: [0; 2],
        ru_maxrss: 0,
        _pad: [0; 13],
    };
    let rc = unsafe { getrusage(0, &mut usage) };
    if rc == 0 && usage.ru_maxrss > 0 {
        usage.ru_maxrss as u64
    } else {
        0
    }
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

fn main() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repo root")
        .to_path_buf();
    let out_dir = repo_root.join("target/m5-sprint2-demos");
    let work_root_dir = out_dir.join("workspace");
    let kf_dir = out_dir.join("keyframes");
    let vid_dir = out_dir.join("videos");
    let cmp_dir = out_dir.join("compare");
    for d in [&work_root_dir, &kf_dir, &vid_dir, &cmp_dir] {
        fs::create_dir_all(d).expect("mkdir");
    }
    fs::create_dir_all(work_root_dir.join("media")).expect("mkdir media");
    fs::create_dir_all(work_root_dir.join("scenes")).expect("mkdir scenes");

    let src_169 = repo_root.join("target/m4-sprint2b/app-accept/m1-root/media/human-16x9.mp4");
    let src_916 = repo_root.join("target/m4-sprint2b/app-accept/m1-root/media/human-9x16.mp4");
    let dst_169 = work_root_dir.join("media/human-16x9.mp4");
    let dst_916 = work_root_dir.join("media/human-9x16.mp4");
    fs::copy(&src_169, &dst_169).expect("copy 16x9 footage");
    fs::copy(&src_916, &dst_916).expect("copy 9x16 footage");
    let hash_169 = nle_media::hash_file(&dst_169).expect("hash 16x9");
    let hash_916 = nle_media::hash_file(&dst_916).expect("hash 9x16");

    let scenes_src = repo_root.join("packages/shot-library/web-scenes");
    for recipe in recipes() {
        fs::copy(
            scenes_src.join(recipe.file),
            work_root_dir.join("scenes").join(recipe.file),
        )
        .expect("copy recipe html");
    }

    let root = ProjectRoot::new(&work_root_dir).expect("project root");
    let ffmpeg = Ffmpeg::discover(nle_media::MediaConfig::default()).expect("discover ffmpeg");
    let ffmpeg_exe = ffmpeg.executable.clone();
    let engine = RenderEngine::new(root.clone(), ffmpeg.clone(), 256 * 1024 * 1024);

    let duration_us: i64 = 3_000_000; // 3.0s = 90 frames @ 30fps
    let frame_count: u64 = 90;
    let mut receipt_items = Vec::new();

    for recipe in recipes() {
        for (aspect, w, h, cid, media_rel, media_hash) in [
            (
                "16:9",
                1280u32,
                720u32,
                "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
                "media/human-16x9.mp4",
                hash_169.as_str(),
            ),
            (
                "9:16",
                720u32,
                1280u32,
                "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
                "media/human-9x16.mp4",
                hash_916.as_str(),
            ),
        ] {
            let tag = if aspect == "16:9" { "16x9" } else { "9x16" };
            let grade = json!({ "enabled": true, "preset": recipe.color_preset });
            let project = build_project(ProjectCfg {
                canvas_id: cid,
                aspect,
                width: w,
                height: h,
                footage_rel: media_rel,
                footage_hash: media_hash,
                recipe: &recipe,
                duration_us,
                color_grade: Some(grade),
                blur_override: None,
            });
            let snap_pre = engine
                .snapshot_variant_for_clip_rerender(
                    Arc::new(project.clone()),
                    Some(cid),
                    None,
                    "66666666-6666-4666-8666-666666666666",
                )
                .expect("pre snapshot");
            let clip = &project["tracks"][1]["clips"][0];
            let t0 = Instant::now();
            let outcome = render_web_scene(&engine, &snap_pre, clip, &snap_pre.canvas)
                .expect("render web scene");
            let ws_ms = t0.elapsed().as_secs_f64() * 1000.0;

            let raw_path = root.resolve(&outcome.locator).expect("raw path");
            let raw_frames = load_raw_frames(&raw_path, w, h, outcome.frame_count);
            let mid_opaque_ratio = high_opacity_ratio(&raw_frames[30].rgba);
            let key: MgKey = serde_json::from_value(outcome.key.clone()).expect("mg key");
            let cache = bake_rgba(&root, &ffmpeg, key, raw_frames).expect("bake rgba");
            engine
                .bind_mg_scoped("66666666-6666-4666-8666-666666666666", cid, None, cache)
                .expect("bind mg");

            let snap = engine
                .snapshot_variant(Arc::new(project.clone()), Some(cid), None)
                .expect("final snapshot");

            let mut composed = Vec::with_capacity(frame_count as usize);
            let c0 = Instant::now();
            for i in 0..frame_count {
                let t_us = (i as i64) * 1_000_000 / 30;
                let frame = engine.render_frame(&snap, t_us).expect("render frame");
                composed.push(frame);
            }
            let comp_ms = c0.elapsed().as_secs_f64() * 1000.0;

            let kf_path = kf_dir.join(format!("{}-{tag}.png", recipe.id));
            write_png(&ffmpeg_exe, &kf_path, &composed[36]);
            let mp4_path = vid_dir.join(format!("{}-{tag}.mp4", recipe.id));
            write_mp4(&ffmpeg_exe, &mp4_path, w, h, &composed);

            // Color grade A/B comparison on kinetic-spring-depth 16:9
            if recipe.id == "kinetic-spring-depth" && aspect == "16:9" {
                write_png(
                    &ffmpeg_exe,
                    &cmp_dir.join("compare-grade-cine_warm.png"),
                    &composed[36],
                );
                let project_off = build_project(ProjectCfg {
                    canvas_id: cid,
                    aspect,
                    width: w,
                    height: h,
                    footage_rel: media_rel,
                    footage_hash: media_hash,
                    recipe: &recipe,
                    duration_us,
                    color_grade: None,
                    blur_override: None,
                });
                let snap_off = engine
                    .snapshot_variant(Arc::new(project_off), Some(cid), None)
                    .expect("snap off");
                let frame_off = engine
                    .render_frame(&snap_off, 36 * 1_000_000 / 30)
                    .expect("off");
                write_png(
                    &ffmpeg_exe,
                    &cmp_dir.join("compare-grade-off.png"),
                    &frame_off,
                );

                let project_to = build_project(ProjectCfg {
                    canvas_id: cid,
                    aspect,
                    width: w,
                    height: h,
                    footage_rel: media_rel,
                    footage_hash: media_hash,
                    recipe: &recipe,
                    duration_us,
                    color_grade: Some(json!({ "enabled": true, "preset": "teal_orange" })),
                    blur_override: None,
                });
                let snap_to = engine
                    .snapshot_variant(Arc::new(project_to), Some(cid), None)
                    .expect("snap teal_orange");
                let frame_to = engine
                    .render_frame(&snap_to, 36 * 1_000_000 / 30)
                    .expect("to");
                write_png(
                    &ffmpeg_exe,
                    &cmp_dir.join("compare-grade-teal_orange.png"),
                    &frame_to,
                );
            }

            println!(
                "[OK] {} {} ({}x{}): webscene={:.1}ms ({:.1}ms/f), compose={:.1}ms ({:.1}ms/f), midOpaque={:.2}%",
                recipe.id,
                aspect,
                w,
                h,
                ws_ms,
                ws_ms / frame_count as f64,
                comp_ms,
                comp_ms / frame_count as f64,
                mid_opaque_ratio * 100.0
            );

            receipt_items.push(json!({
                "recipe": recipe.id,
                "aspect": aspect,
                "graphics": recipe.graphics,
                "depthLayer": recipe.depth_layer,
                "colorPreset": recipe.color_preset,
                "motionBlurSamples": recipe.motion_blur_samples,
                "webSceneTotalMs": ws_ms,
                "webScenePerFrameMs": ws_ms / frame_count as f64,
                "composeTotalMs": comp_ms,
                "composePerFrameMs": comp_ms / frame_count as f64,
                "midFrameOpaqueRatio": mid_opaque_ratio,
                "admissionSamples": outcome.admission["samples"],
                "keyframePng": kf_path.display().to_string(),
                "demoMp4": mp4_path.display().to_string(),
            }));
        }
    }

    // Motion blur A/B comparison (no blur vs 8-sample 180 deg shutter on kinetic-spring-depth, 16:9, frame 6)
    let ksd = &recipes()[0];
    let cid = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    let mut blur_compare = json!({});
    for (label, blur_opt) in [("off", Some(None)), ("8x180", Some(Some(8u32)))] {
        let project = build_project(ProjectCfg {
            canvas_id: cid,
            aspect: "16:9",
            width: 1280,
            height: 720,
            footage_rel: "media/human-16x9.mp4",
            footage_hash: hash_169.as_str(),
            recipe: ksd,
            duration_us: 1_000_000,
            color_grade: Some(json!({ "enabled": true, "preset": "cine_warm" })),
            blur_override: blur_opt,
        });
        let snap_pre = engine
            .snapshot_variant_for_clip_rerender(
                Arc::new(project.clone()),
                Some(cid),
                None,
                "66666666-6666-4666-8666-666666666666",
            )
            .expect("blur pre");
        let clip = &project["tracks"][1]["clips"][0];
        let t0 = Instant::now();
        let outcome =
            render_web_scene(&engine, &snap_pre, clip, &snap_pre.canvas).expect("blur ws");
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        let raw_path = root.resolve(&outcome.locator).expect("raw path");
        let raw_frames = load_raw_frames(&raw_path, 1280, 720, outcome.frame_count);
        let key: MgKey = serde_json::from_value(outcome.key.clone()).expect("key");
        let cache = bake_rgba(&root, &ffmpeg, key, raw_frames).expect("bake");
        engine
            .bind_mg_scoped("66666666-6666-4666-8666-666666666666", cid, None, cache)
            .expect("bind");
        let snap = engine
            .snapshot_variant(Arc::new(project), Some(cid), None)
            .expect("blur snap");
        let frame = engine
            .render_frame(&snap, 6 * 1_000_000 / 30)
            .expect("blur frame");
        let out_png = cmp_dir.join(format!("compare-blur-{label}.png"));
        write_png(&ffmpeg_exe, &out_png, &frame);
        blur_compare[label] = json!({
            "totalMs": ms,
            "perFrameMs": ms / 30.0,
            "frame6Hash": frame.hash(),
            "admissionSamples": outcome.admission["samples"],
            "png": out_png.display().to_string(),
        });
    }

    let receipt = json!({
        "peakRssBytes": peak_rss_bytes(),
        "items": receipt_items,
        "blurCompare": blur_compare,
    });
    fs::write(
        out_dir.join("receipt.json"),
        serde_json::to_string_pretty(&receipt).expect("json"),
    )
    .expect("write receipt");
    println!(
        "DONE! Peak RSS: {} MiB",
        peak_rss_bytes() as f64 / (1024.0 * 1024.0)
    );
}
