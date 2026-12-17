//! M4 Visual Flagship v3 — Checkpoint Stills (3 keyframes × 16:9 + 9:16).
//!
//! Renders 3 full-resolution composite PNGs per aspect ratio using the real
//! `next-nle` pipeline (`Service` + Apple Vision + `motion.webscene.render` +
//! `media.cache.ingest` + `RenderEngine::render_frame`) so visual composition,
//! aspect-ratio fit (`Fit::Cover`), `behind_subject` depth layering, and beat-synced
//! typography can be inspected before running a full multi-minute export.

use nle_bridge::{request, Service, ToolTier};
use nle_media::{MediaConfig, ProjectRoot};
use serde_json::{json, Value};
use std::path::PathBuf;

const CANVAS_16_9: &str = "22222222-2222-4222-8222-222222222221";
const CANVAS_9_16: &str = "22222222-2222-4222-8222-222222222222";
const TRACK_V1: &str = "44444444-4444-4444-8444-444444444441";
const TRACK_A1: &str = "44444444-4444-4444-8444-444444444442";
const TRACK_MG_BEHIND: &str = "44444444-4444-4444-8444-444444444443";
const TRACK_MG_FG: &str = "44444444-4444-4444-8444-444444444444";
const FOOTAGE_CLIP: &str = "55555555-5555-4555-8555-555555555551";
const AUDIO_CLIP: &str = "55555555-5555-4555-8555-555555555552";
const BEHIND_CLIPS: [(&str, &str, &str, &str); 4] = [
    (
        "55555555-5555-4555-8555-555555555561",
        "0",
        "2070000",
        "qiuzhao",
    ),
    (
        "55555555-5555-4555-8555-555555555562",
        "2070000",
        "2380000",
        "chunzhao",
    ),
    (
        "55555555-5555-4555-8555-555555555563",
        "4450000",
        "2250000",
        "offer",
    ),
    (
        "55555555-5555-4555-8555-555555555564",
        "6700000",
        "3500000",
        "ruzhi",
    ),
];
const FG_CLIPS: [(&str, &str, &str, f64); 4] = [
    ("55555555-5555-4555-8555-555555555571", "0", "2070000", 0.0),
    (
        "55555555-5555-4555-8555-555555555572",
        "2070000",
        "2380000",
        2.07,
    ),
    (
        "55555555-5555-4555-8555-555555555573",
        "4450000",
        "2250000",
        4.45,
    ),
    (
        "55555555-5555-4555-8555-555555555574",
        "6700000",
        "3500000",
        6.70,
    ),
];
const ANCHOR_16_9: &str = "66666666-6666-4666-8666-6666666666a1";
const ANCHOR_9_16: &str = "66666666-6666-4666-8666-6666666666a2";

const DURATION_US: i64 = 10_200_000;

fn call(service: &Service, method: &str, params: Value) -> Value {
    let mut req = request(json!(1), method, params);
    req["contractVersion"] = json!("1.3.0");
    service.handle(req)
}

fn apply(service: &Service, cmd_id: &str, expected_revision: u64, body: Value) -> Value {
    call(
        service,
        "core.command.apply",
        json!({"command": {"commandId": cmd_id, "expectedRevision": expected_revision, "body": body}}),
    )
}

fn write_json(path: &std::path::Path, value: &Value) {
    std::fs::write(path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
}

struct CanvasCtx {
    id: &'static str,
    tag: &'static str,
    anchor_id: &'static str,
}

fn main() {
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let work = workspace.join("target/m4-flagship-v3");
    let root = work.join("root");
    let stills_dir = work.join("stills");
    let _ = std::fs::remove_dir_all(root.join(".analysis"));
    let _ = std::fs::remove_dir_all(&stills_dir);
    std::fs::create_dir_all(&stills_dir).unwrap();
    std::fs::create_dir_all(root.join(".analysis/masks")).unwrap();
    std::fs::create_dir_all(root.join("stills")).unwrap();

    let footage_path = root.join("media/aroll-v3.mp4");
    let audio_path = root.join("media/aroll-v3.wav");
    assert!(footage_path.is_file(), "missing {}", footage_path.display());
    assert!(audio_path.is_file(), "missing {}", audio_path.display());
    assert!(root.join("scenes/v3-behind.html").is_file());
    assert!(root.join("scenes/v3-fg.html").is_file());

    let helper = workspace.join("apps/desktop/src-tauri/resources/nle-vision-helper");
    if helper.is_file() && std::env::var_os("NLE_VISION_HELPER").is_none() {
        std::env::set_var("NLE_VISION_HELPER", &helper);
    }

    let footage_hash = nle_media::hash_file(&footage_path).unwrap();
    let audio_hash = nle_media::hash_file(&audio_path).unwrap();

    let mut project: Value = serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project.valid.json"
    ))
    .unwrap();
    for (key, value) in project.as_object_mut().unwrap().iter_mut() {
        if value.is_array() && !matches!(key.as_str(), "canvases" | "assets" | "tracks") {
            *value = json!([]);
        }
    }
    project["schemaVersion"] = json!("1.3.0");
    project["id"] = json!("11111111-1111-4111-8111-11111111113f");
    project["name"] = json!("M4 Visual Flagship v3 (Unified Timeline)");
    project["revision"] = json!(0);
    project["createdAt"] = json!("2026-12-17T00:00:00Z");
    project["updatedAt"] = json!("2026-12-17T00:00:00Z");
    project["timebase"] =
        json!({"unit": "microsecond", "fps": {"numerator": 30, "denominator": 1}});
    project["canvases"] = json!([
        {"id": CANVAS_16_9, "aspectRatio": "16:9", "width": 1920, "height": 1080,
         "safeArea": {"top": 0.05, "right": 0.05, "bottom": 0.05, "left": 0.05}},
        {"id": CANVAS_9_16, "aspectRatio": "9:16", "width": 1080, "height": 1920,
         "safeArea": {"top": 0.05, "right": 0.05, "bottom": 0.05, "left": 0.05}}
    ]);
    project["assets"] = json!([
        {"id": "33333333-3333-4333-8333-333333333331", "kind": "footage",
         "relativePath": "media/aroll-v3.mp4", "contentHash": footage_hash},
        {"id": "33333333-3333-4333-8333-333333333332", "kind": "audio",
         "relativePath": "media/aroll-v3.wav", "contentHash": audio_hash}
    ]);
    project["tracks"] = json!([
        {"id": TRACK_V1, "kind": "video", "name": "V1 real A-roll plate (10.2s)",
         "muted": false, "locked": false,
         "clips": [{"type": "footage", "id": FOOTAGE_CLIP, "name": "aroll-v3",
                    "startMicros": "0", "durationMicros": DURATION_US.to_string(), "sourceInMicros": "0",
                    "assetId": "33333333-3333-4333-8333-333333333331",
                    "playbackRate": {"numerator": 1, "denominator": 1}}]},
        {"id": TRACK_A1, "kind": "audio", "name": "A1 native spoken audio",
         "muted": false, "locked": false,
         "clips": [{"type": "audio", "id": AUDIO_CLIP, "name": "aroll-v3 native audio",
                    "startMicros": "0", "durationMicros": DURATION_US.to_string(), "sourceInMicros": "0",
                    "assetId": "33333333-3333-4333-8333-333333333332", "gainDb": 0}]},
        {"id": TRACK_MG_BEHIND, "kind": "mg", "name": "MG behind-subject web scene",
         "muted": false, "locked": false, "clips": []},
        {"id": TRACK_MG_FG, "kind": "mg", "name": "MG above-subject web scene",
         "muted": false, "locked": false, "clips": []}
    ]);
    project["perceptionRuns"] = json!([]);
    write_json(&root.join("project.json"), &project);

    let service = Service::new(
        ProjectRoot::new(&root).unwrap(),
        ToolTier::Full,
        MediaConfig::default(),
    );
    let opened = call(
        &service,
        "core.project.open",
        json!({"locator": "project.json"}),
    );
    assert!(opened.get("result").is_some(), "open failed: {opened}");

    let canvases = [
        CanvasCtx {
            id: CANVAS_16_9,
            tag: "169",
            anchor_id: ANCHOR_16_9,
        },
        CanvasCtx {
            id: CANVAS_9_16,
            tag: "916",
            anchor_id: ANCHOR_9_16,
        },
    ];

    // Quick 1-second plate sanity check (verifies Fit::ContainBlur + ffmpeg decode before 2m40s webscene render)
    {
        let engine = service.engine().unwrap();
        let snap0 = service.project_snapshot(None).unwrap();
        for cid in [CANVAS_16_9, CANVAS_9_16] {
            let s = engine.snapshot(snap0.clone(), Some(cid)).unwrap();
            engine.render_frame(&s, 800_000).unwrap_or_else(|e| {
                panic!("plate render_frame {cid} failed: {e:?}");
            });
        }
        println!("[v3-stills] plate sanity check passed for 16:9 & 9:16");
    }

    let frame_duration = ((1_000_000i128 + 29) / 30) as i64;

    // 1. Apple Vision analysis on both canvases so behind_subject matting uses real subject masks.
    let mut tx_cmds: Vec<Value> = Vec::new();
    for canvas in canvases.iter() {
        let candidate = 800_000i64;
        let window_times = [
            candidate.to_string(),
            (candidate + frame_duration).to_string(),
            (candidate + 2 * frame_duration).to_string(),
        ];
        let analyzed = call(
            &service,
            "perception.runs.analyze",
            json!({
                "expectedRevision": 0,
                "analysisMicros": candidate.to_string(),
                "windowTimesMicros": window_times,
                "canvasId": canvas.id,
                "backend": "apple-vision",
                "selection": {"kind": "base"},
                "evidenceDomain": "plate"
            }),
        );
        assert!(analyzed.get("error").is_none(), "vision failed: {analyzed}");
        let run = analyzed["result"]["run"].clone();
        println!(
            "[v3-stills] {} observations: {}",
            canvas.tag, run["observations"]
        );
        if let Some(obs) = run["observations"]
            .as_array()
            .and_then(|items| {
                items
                    .iter()
                    .find(|o| {
                        o["classification"] == "semantic"
                            && o["bbox"]["width"].as_f64().unwrap_or(0.0) > 0.0
                    })
                    .or_else(|| {
                        items
                            .iter()
                            .find(|o| o["bbox"]["width"].as_f64().unwrap_or(0.0) > 0.0)
                    })
            })
            .cloned()
        {
            let obs_id = obs["observationId"].as_str().unwrap().to_owned();
            let handle = analyzed["result"]["runHandle"].as_str().unwrap().to_owned();
            tx_cmds
                .push(json!({"type": "perception.runs.record", "run": run, "runHandle": handle}));
            tx_cmds.push(json!({
                "type": "anchors.propose", "runId": run["id"], "observationId": obs_id,
                "actor": "editor", "anchorId": canvas.anchor_id
            }));
            tx_cmds.push(json!({
                "type": "anchors.review", "anchorId": canvas.anchor_id, "actor": "editor",
                "status": "approved", "rationale": "approved real-footage speaker anchor"
            }));
            println!("[v3-stills] {} vision bbox: {}", canvas.tag, obs["bbox"]);
        } else {
            println!(
                "[v3-stills] {} has no vision bbox, continuing without anchor",
                canvas.tag
            );
        }
    }

    // Insert beat-split Web Scene clips on separate MG tracks (stays under 1 GiB per-clip budget).
    for (cid, start, dur, beat) in BEHIND_CLIPS {
        tx_cmds.push(json!({
            "type": "timeline.insert_clip",
            "trackId": TRACK_MG_BEHIND,
            "clip": {
                "type": "mg",
                "id": cid,
                "name": format!("v3 Behind ({beat})"),
                "startMicros": start,
                "durationMicros": dur,
                "shotId": "web-scene",
                "seed": 11,
                "depthLayer": "behind_subject",
                "props": {"palette": "editorial", "beat": beat},
                "handoff": {"focusX": 0.5, "focusY": 0.5, "momentum": 0.5},
                "webScene": {"path": "scenes/v3-behind.html"}
            }
        }));
    }
    for (cid, start, dur, offset_sec) in FG_CLIPS {
        tx_cmds.push(json!({
            "type": "timeline.insert_clip",
            "trackId": TRACK_MG_FG,
            "clip": {
                "type": "mg",
                "id": cid,
                "name": format!("v3 FG ({offset_sec:.2}s)"),
                "startMicros": start,
                "durationMicros": dur,
                "shotId": "web-scene",
                "seed": 11,
                "depthLayer": "above_subject",
                "props": {"palette": "editorial", "offsetSec": offset_sec},
                "handoff": {"focusX": 0.5, "focusY": 0.5, "momentum": 0.5},
                "webScene": {"path": "scenes/v3-fg.html"}
            }
        }));
    }

    let recorded = apply(
        &service,
        "99999999-9999-4999-8999-999999999901",
        0,
        json!({"type": "transaction.apply", "mode": "all_or_nothing", "commands": tx_cmds}),
    );
    assert!(recorded.get("error").is_none(), "tx failed: {recorded}");
    let rev = recorded["result"]["revision"].as_u64().unwrap();

    // 2. Per-canvas render + ingest + keyframe stills (keeps .mg-cache well below 4 GiB quota).
    let active_clips = [
        BEHIND_CLIPS[0].0,
        BEHIND_CLIPS[1].0,
        BEHIND_CLIPS[3].0,
        FG_CLIPS[0].0,
        FG_CLIPS[1].0,
        FG_CLIPS[3].0,
    ];
    let keyframes = [
        ("1-qiuzhao", 800_000i64),
        ("2-chunzhao", 2_600_000i64),
        ("3-ruzhi", 7_000_000i64),
    ];
    for canvas in canvases.iter() {
        for clip_id in active_clips {
            let rendered = call(
                &service,
                "motion.webscene.render",
                json!({"clipId": clip_id, "canvasId": canvas.id, "expectedRevision": rev}),
            );
            assert!(
                rendered.get("error").is_none(),
                "webscene.render {clip_id}/{} failed: {rendered}",
                canvas.tag
            );
            let res = &rendered["result"];
            assert_eq!(
                res["admission"]["status"], "pass",
                "admission failed: {res}"
            );
            let ingested = call(
                &service,
                "media.cache.ingest",
                json!({
                    "clipId": clip_id,
                    "key": res["key"],
                    "locator": res["locator"],
                    "expectedRevision": rev,
                    "video": false,
                    "admissionId": res["admissionId"]
                }),
            );
            assert!(
                ingested.get("error").is_none(),
                "ingest {clip_id}/{} failed: {ingested}",
                canvas.tag
            );
            println!("[v3-stills] admitted & ingested {clip_id} ({})", canvas.tag);
        }

        let engine = service.engine().unwrap();
        let project_snapshot = service.project_snapshot(None).unwrap();
        let snapshot = engine.snapshot(project_snapshot, Some(canvas.id)).unwrap();
        for (label, t_us) in keyframes {
            let frame = engine.render_frame(&snapshot, t_us).unwrap_or_else(|e| {
                panic!("render_frame {} {label} ({t_us}) failed: {e:?}", canvas.tag);
            });
            let rel_locator = format!("still-{}-{label}.png", canvas.tag);
            let src_png = root.join(&rel_locator);
            let _ = std::fs::remove_file(&src_png);
            engine
                .write_png(&frame, &rel_locator)
                .expect("write_png failed");
            let dst_png = stills_dir.join(format!("{}-{label}.png", canvas.tag));
            std::fs::copy(&src_png, &dst_png).expect("copy png failed");
            println!("[v3-stills] wrote {}", dst_png.display());
        }
    }
}
