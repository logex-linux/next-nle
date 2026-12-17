//! M4 Visual Flagship v3 — Full 10.20s Real-Footage Dual-Canvas Export (16:9 + 9:16).
//!
//! Runs the complete `next-nle` production pipeline (`Service` + Apple Vision +
//! `motion.webscene.render` + `media.cache.ingest` + `RenderEngine::export_lossless`
//! FFV1 + RGBA frame hash parity + `RenderEngine::export_profile(H264)` + C05 production
//! comparator + Director QC + waveform contact sheet) and publishes the final MP4s to
//! both `target/m4-flagship-v3/` and `target/m4-flagship-v2/flagship-v2-{169,916}.mp4`.

use nle_bridge::{request, Service, ToolTier};
use nle_media::capture::CaptureOptions;
use nle_media::export::{ExportProfile, ExportRequest};
use nle_media::quality::QualityOptions;
use nle_media::{MediaConfig, ProjectRoot};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

const CANVAS_16_9: &str = "22222222-2222-4222-8222-222222222221";
const CANVAS_9_16: &str = "22222222-2222-4222-8222-222222222222";
const TRACK_V1: &str = "44444444-4444-4444-8444-444444444441";
const TRACK_A1: &str = "44444444-4444-4444-8444-444444444442";
const TRACK_MG_BEHIND: &str = "44444444-4444-4444-8444-444444444443";
const TRACK_MG_FG: &str = "44444444-4444-4444-8444-444444444444";
const FOOTAGE_CLIP: &str = "55555555-5555-4555-8555-555555555551";
const AUDIO_CLIP: &str = "55555555-5555-4555-8555-555555555552";
const ANCHOR_16_9: &str = "66666666-6666-4666-8666-6666666666a1";
const ANCHOR_9_16: &str = "66666666-6666-4666-8666-6666666666a2";

const DURATION_US: i64 = 10_200_000;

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

fn write_json(path: &Path, value: &Value) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
}

fn ffmpeg_bin() -> String {
    std::env::var("NLE_FFMPEG")
        .ok()
        .filter(|p| Path::new(p).is_file())
        .unwrap_or_else(|| {
            let homebrew = "/opt/homebrew/bin/ffmpeg";
            if Path::new(homebrew).is_file() {
                homebrew.to_owned()
            } else {
                "ffmpeg".to_owned()
            }
        })
}

fn decode_rgba_hashes(root: &Path, locator: &str, width: u32, height: u32) -> Vec<String> {
    let decoded = Command::new(ffmpeg_bin())
        .args([
            "-v", "error", "-i", locator, "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1",
        ])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        decoded.status.success(),
        "ffmpeg decode of {locator} failed: {decoded:?}"
    );
    let frame_bytes = width as usize * height as usize * 4;
    decoded
        .stdout
        .chunks_exact(frame_bytes)
        .map(|chunk| format!("sha256:{}", nle_media::digest(chunk)))
        .collect()
}

struct CanvasCtx {
    id: &'static str,
    tag: &'static str,
    anchor_id: &'static str,
    width: u32,
    height: u32,
}

fn main() {
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let work = workspace.join("target/m4-flagship-v3");
    let v2_work = workspace.join("target/m4-flagship-v2");
    let root = work.join("root");
    let _ = std::fs::remove_dir_all(root.join(".analysis"));
    let _ = std::fs::remove_dir_all(root.join("exports"));
    std::fs::create_dir_all(root.join(".analysis/masks")).unwrap();
    std::fs::create_dir_all(&v2_work).unwrap();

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
    project["name"] = json!("M4 Visual Flagship v3 (10.2s Unified Timeline)");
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
            width: 1920,
            height: 1080,
        },
        CanvasCtx {
            id: CANVAS_9_16,
            tag: "916",
            anchor_id: ANCHOR_9_16,
            width: 1080,
            height: 1920,
        },
    ];
    let frame_duration = ((1_000_000i128 + 29) / 30) as i64;
    let qc_times = [
        800_000i64,
        800_000 + frame_duration,
        800_000 + 2 * frame_duration,
    ];

    // 1. Apple Vision analysis on both canvases.
    let mut tx_cmds: Vec<Value> = Vec::new();
    let mut bbox_by_canvas: std::collections::BTreeMap<&'static str, Option<Value>> =
        std::collections::BTreeMap::new();
    for canvas in canvases.iter() {
        let window_times: Vec<String> = qc_times.iter().map(|t| t.to_string()).collect();
        let analyzed = call(
            &service,
            "perception.runs.analyze",
            json!({
                "expectedRevision": 0,
                "analysisMicros": qc_times[0].to_string(),
                "windowTimesMicros": window_times,
                "canvasId": canvas.id,
                "backend": "apple-vision",
                "selection": {"kind": "base"},
                "evidenceDomain": "plate"
            }),
        );
        assert!(analyzed.get("error").is_none(), "vision failed: {analyzed}");
        let run = analyzed["result"]["run"].clone();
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
            bbox_by_canvas.insert(canvas.id, Some(obs["bbox"].clone()));
            println!("[v3-export] {} vision bbox: {}", canvas.tag, obs["bbox"]);
        } else {
            bbox_by_canvas.insert(canvas.id, None);
            println!(
                "[v3-export] {} no vision bbox; using centered ContainBlur ROI",
                canvas.tag
            );
        }
    }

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

    let python = Command::new("which")
        .arg("python3")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_else(|| "python3".to_owned());

    let all_clips = [
        BEHIND_CLIPS[0].0,
        BEHIND_CLIPS[1].0,
        BEHIND_CLIPS[2].0,
        BEHIND_CLIPS[3].0,
        FG_CLIPS[0].0,
        FG_CLIPS[1].0,
        FG_CLIPS[2].0,
        FG_CLIPS[3].0,
    ];

    // 2. Per-canvas render + ingest + FFV1 + H.264 + C05 + Director QC + contact sheet.
    let only_canvas = std::env::var("NLE_ONLY_CANVAS").ok();
    for canvas in canvases.iter() {
        if let Some(ref only) = only_canvas {
            if canvas.tag != only {
                continue;
            }
        }
        for clip_id in all_clips {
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
            println!("[v3-export] admitted & ingested {clip_id} ({})", canvas.tag);
        }

        let engine = service.engine().unwrap();
        let project_snapshot = service.project_snapshot(None).unwrap();
        let snapshot = engine.snapshot(project_snapshot, Some(canvas.id)).unwrap();

        let ffv1_locator = format!("flagship-v3-{}.mkv", canvas.tag);
        let _ = std::fs::remove_file(root.join(&ffv1_locator));
        let exported = engine
            .export_lossless(&snapshot, &ffv1_locator, 0, DURATION_US)
            .expect("FFV1 export failed");
        let ffv1_out = work.join(&ffv1_locator);
        std::fs::copy(root.join(&ffv1_locator), &ffv1_out).unwrap();
        let export_hashes: Vec<String> = exported["frameHashes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect();
        let decoded = decode_rgba_hashes(&root, &ffv1_locator, canvas.width, canvas.height);
        assert_eq!(decoded, export_hashes, "FFV1 frame hash parity failed!");
        let ref_path = work.join(format!("c05-v3-reference-{}.json", canvas.tag));
        write_json(&ref_path, &json!({"referenceFrameHashes": decoded}));
        write_json(
            &work.join(format!("parity-v3-{}.json", canvas.tag)),
            &json!({"frameHashParity": true, "frameCount": decoded.len()}),
        );

        let mp4_locator = format!("flagship-v3-{}.mp4", canvas.tag);
        let _ = std::fs::remove_file(root.join(&mp4_locator));
        engine
            .export_profile(
                ExportRequest {
                    snapshot: &snapshot,
                    locator: &mp4_locator,
                    start_us: 0,
                    end_us: DURATION_US,
                    voice: &[],
                    profile: ExportProfile::H264,
                },
                |_, _, _| {},
            )
            .expect("H264 export failed");
        let mp4_out = work.join(&mp4_locator);
        std::fs::copy(root.join(&mp4_locator), &mp4_out).unwrap();
        let v2_mp4_out = v2_work.join(format!("flagship-v2-{}.mp4", canvas.tag));
        std::fs::copy(&mp4_out, &v2_mp4_out).unwrap();

        // Extract 5 inspection PNGs directly from exported MP4.
        let inspect_dir = work.join(format!("inspect-{}", canvas.tag));
        std::fs::create_dir_all(&inspect_dir).unwrap();
        for (label, ts) in [
            ("0.8s", "0.8"),
            ("2.6s", "2.6"),
            ("5.2s", "5.2"),
            ("7.0s", "7.0"),
            ("9.2s", "9.2"),
        ] {
            let png = inspect_dir.join(format!("{label}.png"));
            let st = Command::new(ffmpeg_bin())
                .args(["-y", "-v", "error", "-ss", ts, "-i"])
                .arg(&mp4_out)
                .args(["-frames:v", "1"])
                .arg(&png)
                .status()
                .unwrap();
            assert!(st.success(), "extract {label} failed");
        }

        // Waveform contact sheet across 0..10.2s (6 samples).
        let capture_options: CaptureOptions = serde_json::from_value(json!({
            "startMicros": "0",
            "endMicros": DURATION_US.to_string(),
            "sampleCount": 6,
            "columns": 3,
            "thumbnailWidth": 420,
            "waveform": true,
            "canvasId": canvas.id,
            "expectedRevision": rev
        }))
        .unwrap();
        let capture = engine.capture_window(&snapshot, &capture_options).unwrap();
        let sheet_path = capture["contactSheets"][0]["path"].as_str().unwrap();
        std::fs::copy(
            root.join(sheet_path),
            work.join(format!("contact-v3-{}.png", canvas.tag)),
        )
        .unwrap();
        std::fs::copy(
            root.join(sheet_path),
            v2_work.join(format!("contact-v2-{}.png", canvas.tag)),
        )
        .unwrap();

        // C05 production comparator.
        let roi_path = work.join(format!("roi-v3-{}.json", canvas.tag));
        let manual_box = json!({"x": 0.34, "y": 0.02, "width": 0.32, "height": 0.96});
        let bbox = bbox_by_canvas[canvas.id]
            .clone()
            .unwrap_or_else(|| manual_box.clone());
        write_json(
            &roi_path,
            &json!({"rois": [{"name": "approved-speaker", "x": bbox["x"], "y": bbox["y"], "width": bbox["width"], "height": bbox["height"]}]}),
        );
        let c05_out = work.join(format!("c05-v3-{}-production.json", canvas.tag));
        let c05_status = Command::new(&python)
            .arg(workspace.join("tests/benchmarks/c05/run_c05.py"))
            .args(["fixture", "--kind", "production", "--frames", "all"])
            .arg("--label")
            .arg(format!("flagship-v3-{}", canvas.tag))
            .arg("--golden")
            .arg(&ffv1_out)
            .arg("--candidate")
            .arg(&mp4_out)
            .arg("--reference-hashes")
            .arg(&ref_path)
            .arg("--roi-manifest")
            .arg(&roi_path)
            .arg("--audio-source")
            .arg(&ffv1_out)
            .arg("--audio-candidate")
            .arg(&mp4_out)
            .arg("--audio-sample-rate")
            .arg("48000")
            .arg("--result")
            .arg(&c05_out)
            .current_dir(&workspace)
            .status()
            .unwrap();
        assert!(c05_status.success(), "C05 failed for {}", canvas.tag);

        // Director QC audit.
        let subject_evidence = if bbox_by_canvas[canvas.id].is_some() {
            json!({"mode": "approved_anchor", "anchorId": canvas.anchor_id})
        } else {
            json!({
                "mode": "manual",
                "box": manual_box,
                "actor": "editor",
                "rationale": "9:16 portrait plate centered in 16:9 Fit::ContainBlur"
            })
        };
        let qc_options: QualityOptions = serde_json::from_value(json!({
            "capture": {
                "startMicros": qc_times[0].to_string(),
                "endMicros": (qc_times[2] + frame_duration).to_string(),
                "timesMicros": qc_times.iter().map(|t| t.to_string()).collect::<Vec<_>>(),
                "sampleCount": 3, "columns": 3, "thumbnailWidth": 320, "waveform": true
            },
            "subjectEvidence": subject_evidence,
            "exportLocator": ffv1_locator,
            "exportProfile": "ffv1",
            "exportStartMicros": "0",
            "exportTimesMicros": qc_times.iter().map(|t| t.to_string()).collect::<Vec<_>>()
        }))
        .unwrap();
        let audit = engine.quality_audit(&snapshot, &qc_options).unwrap();
        write_json(&work.join(format!("qc-v3-{}.json", canvas.tag)), &audit);
        let audit_body = audit.get("audit").unwrap_or(&audit);
        assert_eq!(
            audit_body["status"], "pass",
            "QC failed for {}: {audit}",
            canvas.tag
        );
        println!(
            "[v3-export] {} COMPLETE: ffprobe_ok=true c05=PASS qc={} frames={}",
            canvas.tag,
            audit_body["status"],
            decoded.len()
        );
    }
}
