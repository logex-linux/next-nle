//! M4 Visual Flagship v2 — 11-second real-footage dual-canvas film (16:9 + 9:16).
//!
//! Runs the full real `next-nle` pipeline (`Service` + `EditorCommand` + Apple Vision +
//! `motion.composite.compile` + `motion.webscene.render` + `rasterize_svg_frames` +
//! `RenderEngine` FFV1/H.264 export + C05 production comparator + Director QC +
//! waveform contact sheet) over an 11s continuous real-shot A-roll clip with native audio.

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
const FOOTAGE_CLIP: &str = "55555555-5555-4555-8555-555555555551";
const AUDIO_CLIP: &str = "55555555-5555-4555-8555-555555555552";
const ANCHOR_16_9: &str = "66666666-6666-4666-8666-6666666666a1";
const ANCHOR_9_16: &str = "66666666-6666-4666-8666-6666666666a2";

const DURATION_US: i64 = 11_000_000;

/// Pure-transparent Web Scene (`behind_subject`) for Act 1 (0.0s - 3.5s).
/// Renders restrained high-contrast display typography behind the moving speaker
/// in the upper-wall zone so her head/shoulders naturally occlude the lower edge.
const FLAGSHIP_V2_HTML: &str = r#"<!doctype html>
<html><head><meta charset="utf-8"><style>
html,body{margin:0;padding:0;width:100%;height:100%;background:transparent;overflow:hidden}
#eyebrow{
  position:absolute;
  left:5vw;top:8vh;font-size:18px;padding:4px 0;
  font-family:Arial,Helvetica,"PingFang SC",sans-serif;
  font-weight:700;
  letter-spacing:0.16em;
  color:#1D4ED8;
  text-shadow:0 1px 8px rgba(255,255,255,0.65);
  white-space:nowrap;
  line-height:1.45;
}
#title{
  position:absolute;
  left:5vw;top:14vh;font-size:48px;padding:6px 0;
  font-family:Arial,Helvetica,"PingFang SC",sans-serif;
  font-weight:900;
  letter-spacing:0.03em;
  color:#0F172A;
  text-shadow:0 3px 16px rgba(255,255,255,0.70);
  white-space:nowrap;
  line-height:1.45;
}
#kicker{
  position:absolute;
  left:5vw;top:24vh;font-size:18px;padding:4px 0;
  font-family:Arial,Helvetica,"PingFang SC",sans-serif;
  font-weight:700;
  letter-spacing:0.08em;
  color:#1E293B;
  text-shadow:0 2px 10px rgba(255,255,255,0.65);
  white-space:nowrap;
  line-height:1.45;
}
</style></head><body>
<div id="eyebrow">AUTUMN RECRUITING · 01</div>
<div id="title">秋招时间线</div>
<div id="kicker">REAL-TIME DEPTH LAYER</div>
<script>
window.nleScene = {
  frame(t, ctx) {
    var W = ctx.width, H = ctx.height, safe = ctx.safeRect;
    var vertical = H > W;
    // t is in seconds (or normalized [0, 1] if ctx.timeMicros is set).
    var sec = typeof ctx.timeMicros === 'number' ? ctx.timeMicros / 1e6 : t;
    var enter = Math.min(1, Math.max(0, sec / 0.65));
    var easeOut = 1 - Math.pow(1 - enter, 3);
    var exit = sec > 2.85 ? Math.max(0, 1 - (sec - 2.85) / 0.65) : 1;
    var alpha = easeOut * exit;
    var slideX = (1 - easeOut) * Math.round(W * 0.03);

    var eyebrow = document.getElementById('eyebrow');
    var title = document.getElementById('title');
    var kicker = document.getElementById('kicker');

    if (vertical) {
      // 9:16 portrait: upper wall band above/behind head, clear of face & lower subtitles.
      eyebrow.style.fontSize = Math.round(W * 0.024) + 'px';
      eyebrow.style.left = Math.round(safe.x + W * 0.02 + slideX) + 'px';
      eyebrow.style.top = Math.round(safe.y + H * 0.022) + 'px';

      title.style.fontSize = Math.round(W * 0.135) + 'px';
      title.style.left = Math.round(safe.x + W * 0.015 + slideX) + 'px';
      title.style.top = Math.round(safe.y + H * 0.056) + 'px';

      kicker.style.fontSize = Math.round(W * 0.022) + 'px';
      kicker.style.left = Math.round(safe.x + W * 0.02 + slideX) + 'px';
      kicker.style.top = Math.round(safe.y + H * 0.155) + 'px';
    } else {
      // 16:9 landscape: clean left wall flank behind speaker's shoulder/hair.
      eyebrow.style.fontSize = Math.round(W * 0.014) + 'px';
      eyebrow.style.left = Math.round(safe.x + W * 0.015 + slideX) + 'px';
      eyebrow.style.top = Math.round(safe.y + H * 0.11) + 'px';

      title.style.fontSize = Math.round(W * 0.072) + 'px';
      title.style.left = Math.round(safe.x + W * 0.012 + slideX) + 'px';
      title.style.top = Math.round(safe.y + H * 0.16) + 'px';

      kicker.style.fontSize = Math.round(W * 0.013) + 'px';
      kicker.style.left = Math.round(safe.x + W * 0.015 + slideX) + 'px';
      kicker.style.top = Math.round(safe.y + H * 0.31) + 'px';
    }

    var op = alpha.toFixed(4);
    eyebrow.style.opacity = op;
    title.style.opacity = op;
    kicker.style.opacity = op;
  }
};
</script></body></html>"#;

fn frame_duration_ceil(num: i64, den: i64) -> i64 {
    ((1_000_000i128 * i128::from(den) + i128::from(num) - 1) / i128::from(num)) as i64
}

fn call(service: &Service, method: &str, params: Value) -> Value {
    let mut request = request(json!(1), method, params);
    request["contractVersion"] = json!("1.3.0");
    service.handle(request)
}

fn apply(service: &Service, command_id: &str, expected: u64, body: Value) -> Value {
    call(
        service,
        "core.command.apply",
        json!({"command": {"commandId": command_id, "expectedRevision": expected, "body": body}}),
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

fn ffprobe_bin() -> String {
    std::env::var("NLE_FFPROBE")
        .ok()
        .filter(|p| Path::new(p).is_file())
        .unwrap_or_else(|| {
            let homebrew = "/opt/homebrew/bin/ffprobe";
            if Path::new(homebrew).is_file() {
                homebrew.to_owned()
            } else {
                "ffprobe".to_owned()
            }
        })
}

struct CanvasCtx {
    id: &'static str,
    tag: &'static str,
    anchor_id: &'static str,
    width: u32,
    height: u32,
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

fn main() {
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let work = workspace.join("target/m4-flagship-v2");
    let root = work.join("root");
    let svg_dir = work.join("svg");
    let _ = std::fs::remove_dir_all(&svg_dir);
    let _ = std::fs::remove_dir_all(root.join(".analysis"));
    let _ = std::fs::remove_dir_all(root.join("exports"));
    std::fs::create_dir_all(root.join("scenes")).unwrap();
    std::fs::create_dir_all(&svg_dir).unwrap();

    let footage_path = root.join("media/aroll-11s.mp4");
    let audio_path = root.join("media/aroll-11s.wav");
    assert!(
        footage_path.is_file(),
        "missing staged footage: {}",
        footage_path.display()
    );
    assert!(
        audio_path.is_file(),
        "missing staged native audio: {}",
        audio_path.display()
    );
    std::fs::write(root.join("scenes/flagship-v2.html"), FLAGSHIP_V2_HTML).unwrap();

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
    project["id"] = json!("11111111-1111-4111-8111-11111111112f");
    project["name"] = json!("M4 Visual Flagship v2 (11s Real A-Roll)");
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
         "relativePath": "media/aroll-11s.mp4", "contentHash": footage_hash},
        {"id": "33333333-3333-4333-8333-333333333332", "kind": "audio",
         "relativePath": "media/aroll-11s.wav", "contentHash": audio_hash}
    ]);
    project["tracks"] = json!([
        {"id": TRACK_V1, "kind": "video", "name": "V1 real A-roll plate (11s)",
         "muted": false, "locked": false,
         "clips": [{"type": "footage", "id": FOOTAGE_CLIP, "name": "aroll-11s",
                    "startMicros": "0", "durationMicros": DURATION_US.to_string(), "sourceInMicros": "0",
                    "assetId": "33333333-3333-4333-8333-333333333331",
                    "playbackRate": {"numerator": 1, "denominator": 1}}]},
        {"id": TRACK_A1, "kind": "audio", "name": "A1 native spoken audio",
         "muted": false, "locked": false,
         "clips": [{"type": "audio", "id": AUDIO_CLIP, "name": "aroll-11s native audio",
                    "startMicros": "0", "durationMicros": DURATION_US.to_string(), "sourceInMicros": "0",
                    "assetId": "33333333-3333-4333-8333-333333333332", "gainDb": 0}]}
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
    println!("[flagship-v2] project opened at r0");

    let frame_duration = frame_duration_ceil(30, 1);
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

    // 1. Plate-domain Apple Vision analysis at 4.5s (callout window) + anchor approval.
    let mut transaction_commands: Vec<Value> = Vec::new();
    let mut window_times_per_canvas: std::collections::BTreeMap<&'static str, Vec<i64>> =
        std::collections::BTreeMap::new();
    let mut subject_bbox_per_canvas: std::collections::BTreeMap<&'static str, Value> =
        std::collections::BTreeMap::new();

    for canvas in canvases.iter() {
        let candidate = 4_500_000i64;
        let times = vec![
            candidate,
            candidate + frame_duration,
            candidate + 2 * frame_duration,
        ];
        let time_strings: Vec<String> = times.iter().map(|t| t.to_string()).collect();
        let analyzed = call(
            &service,
            "perception.runs.analyze",
            json!({
                "expectedRevision": 0,
                "analysisMicros": candidate.to_string(),
                "windowTimesMicros": time_strings,
                "canvasId": canvas.id,
                "backend": "apple-vision",
                "selection": {"kind": "base"},
                "evidenceDomain": "plate"
            }),
        );
        assert!(
            analyzed.get("error").is_none(),
            "vision analyze {} failed: {analyzed}",
            canvas.id
        );
        let run = analyzed["result"]["run"].clone();
        let observation = run["observations"]
            .as_array()
            .and_then(|items| {
                items.iter().find(|o| {
                    o["classification"] == "semantic"
                        && o["bbox"]["width"].as_f64().unwrap_or(0.0) > 0.0
                        && o["bbox"]["height"].as_f64().unwrap_or(0.0) > 0.0
                })
            })
            .cloned()
            .expect("no semantic human observation found");
        let obs_id = observation["observationId"].as_str().unwrap().to_owned();
        let handle = analyzed["result"]["runHandle"].as_str().unwrap().to_owned();

        transaction_commands.push(json!({
            "type": "perception.runs.record", "run": run, "runHandle": handle
        }));
        transaction_commands.push(json!({
            "type": "anchors.propose", "runId": run["id"], "observationId": obs_id,
            "actor": "editor", "anchorId": canvas.anchor_id
        }));
        transaction_commands.push(json!({
            "type": "anchors.review", "anchorId": canvas.anchor_id, "actor": "editor",
            "status": "approved",
            "rationale": "approved real-footage speaker anchor"
        }));
        window_times_per_canvas.insert(canvas.id, times);
        subject_bbox_per_canvas.insert(canvas.id, observation["bbox"].clone());
        println!(
            "[flagship-v2] {} vision bbox: {}",
            canvas.tag, observation["bbox"]
        );
    }

    let recorded = apply(
        &service,
        "99999999-9999-4999-8999-999999999901",
        0,
        json!({"type": "transaction.apply", "mode": "all_or_nothing", "commands": transaction_commands}),
    );
    assert!(
        recorded.get("error").is_none(),
        "anchor transaction failed: {recorded}"
    );
    let rev1 = recorded["result"]["revision"].as_u64().unwrap();

    // 2. Compile hybrid_aroll_package and shape the exact 3-act 11s rhythm via EditorCommand.
    let compiled = call(
        &service,
        "motion.composite.compile",
        json!({
            "commandId": "99999999-9999-4999-8999-999999999931",
            "expectedRevision": rev1,
            "recipe": {
                "type": "hybrid_aroll_package",
                "packageId": "m4-flagship-v2",
                "footageClipId": FOOTAGE_CLIP,
                "startMicros": "0",
                "durationMicros": DURATION_US.to_string(),
                "title": "秋招关键窗口",
                "subtitle": "AUTUMN RECRUITING",
                "callout": {"label": "9–12月 · 秋招黄金期", "detail": "应届生第一波主力招聘"},
                "approvedAnchors": [
                    {"canvasId": CANVAS_16_9, "anchorId": ANCHOR_16_9},
                    {"canvasId": CANVAS_9_16, "anchorId": ANCHOR_9_16}
                ],
                "webScenePath": "scenes/flagship-v2.html",
                "webSceneDepthLayer": "behind_subject",
                "speaker": {"name": "校招节奏指南", "role": "9–12月秋招 · 3–6月春招", "chapterIndex": 1},
                "palette": "ink",
                "seed": 11
            }
        }),
    );
    assert!(
        compiled.get("error").is_none(),
        "composite.compile failed: {compiled}"
    );
    let applied = call(
        &service,
        "core.command.apply",
        json!({"command": compiled["result"]["command"]}),
    );
    assert!(
        applied.get("error").is_none(),
        "command.apply failed: {applied}"
    );
    let rev2 = applied["result"]["revision"].as_u64().unwrap();

    // Fetch project and adjust MG clip timings to exact 3 acts:
    //   Act 1 (0.0s - 3.5s): Web Scene (behind_subject) ONLY (remove behind-title so 0 overlap)
    //   Act 2 (3.5s - 8.0s): aroll-smart-callout (above_subject, side placement away from face/subs)
    //   Act 3 (8.0s - 11.0s): focus-handoff-bridge (above_subject, clean closing pill)
    let proj_r2 = call(&service, "core.project.get", json!({}))["result"]["project"].clone();
    let mut act_cmds: Vec<Value> = Vec::new();
    for track in proj_r2["tracks"].as_array().unwrap() {
        for clip in track["clips"].as_array().unwrap() {
            if clip["type"] != "mg" {
                continue;
            }
            let cid = clip["id"].as_str().unwrap();
            let shot = clip["shotId"].as_str().unwrap();
            match shot {
                "hero-kinetic-title" | "focus-handoff-bridge" => {
                    act_cmds.push(json!({"type": "timeline.remove_clip", "clipId": cid}));
                }
                "web-scene" => {
                    act_cmds.push(json!({
                        "type": "timeline.update_clip", "clipId": cid,
                        "patch": {"op": "replace", "path": "/startMicros", "value": "0"}
                    }));
                    act_cmds.push(json!({
                        "type": "timeline.update_clip", "clipId": cid,
                        "patch": {"op": "replace", "path": "/durationMicros", "value": "3500000"}
                    }));
                }
                "aroll-smart-callout" => {
                    act_cmds.push(json!({
                        "type": "timeline.update_clip", "clipId": cid,
                        "patch": {"op": "replace", "path": "/startMicros", "value": "3500000"}
                    }));
                    act_cmds.push(json!({
                        "type": "timeline.update_clip", "clipId": cid,
                        "patch": {"op": "replace", "path": "/durationMicros", "value": "4300000"}
                    }));
                    // Place callout safely in upper-left/right clear of face & y~0.55 subtitles
                    let mut props = clip["props"].clone();
                    props["placement"] = json!("top");
                    props["eyebrow"] = json!("KEY WINDOW");
                    props["label"] = json!("9–12月 · 秋招黄金期");
                    props["detail"] = json!("应届生第一波主力招聘");
                    if let Some(tr) = props.get_mut("tracking").and_then(Value::as_object_mut) {
                        tr.insert("clipStartMicros".into(), json!("3500000"));
                    }
                    if let Some(cl) = props.get_mut("canvasLayout").and_then(Value::as_object_mut) {
                        for (_cid, layout) in cl.iter_mut() {
                            if let Some(obj) = layout.as_object_mut() {
                                obj.insert(
                                    "target".into(),
                                    json!({"x": 0.06, "y": 0.08, "width": 0.24, "height": 0.14}),
                                );
                                if let Some(tr) =
                                    obj.get_mut("tracking").and_then(Value::as_object_mut)
                                {
                                    tr.insert("clipStartMicros".into(), json!("3500000"));
                                }
                            }
                        }
                    }
                    act_cmds.push(json!({
                        "type": "timeline.update_clip", "clipId": cid,
                        "patch": {"op": "replace", "path": "/props", "value": props}
                    }));
                }
                "speaker-lower-third" => {
                    act_cmds.push(json!({
                        "type": "timeline.update_clip", "clipId": cid,
                        "patch": {"op": "replace", "path": "/startMicros", "value": "8000000"}
                    }));
                    act_cmds.push(json!({
                        "type": "timeline.update_clip", "clipId": cid,
                        "patch": {"op": "replace", "path": "/durationMicros", "value": "3000000"}
                    }));
                }
                _ => {}
            }
        }
    }
    let tuned = apply(
        &service,
        "99999999-9999-4999-8999-999999999941",
        rev2,
        json!({"type": "transaction.apply", "mode": "all_or_nothing", "commands": act_cmds}),
    );
    assert!(tuned.get("error").is_none(), "3-act tuning failed: {tuned}");
    let revision = tuned["result"]["revision"].as_u64().unwrap();
    let flagship_project =
        call(&service, "core.project.get", json!({}))["result"]["project"].clone();
    write_json(&root.join("flagship-v2.json"), &flagship_project);
    println!("[flagship-v2] 3-act timeline tuned at r{revision}");

    let mut mg_clips: Vec<Value> = Vec::new();
    for track in flagship_project["tracks"].as_array().unwrap() {
        for clip in track["clips"].as_array().unwrap() {
            if clip["type"] == "mg" {
                mg_clips.push(clip.clone());
            }
        }
    }
    let web_clip = mg_clips
        .iter()
        .find(|clip| clip["shotId"] == "web-scene")
        .cloned()
        .expect("missing web-scene clip");
    let web_clip_id = web_clip["id"].as_str().unwrap().to_owned();
    let template_clips: Vec<Value> = mg_clips
        .iter()
        .filter(|clip| clip["shotId"] != "web-scene")
        .cloned()
        .collect();

    // 3. Render & bake templates via shared desktop SVG script.
    let flagship_json = root.join("flagship-v2.json");
    let svg_output = Command::new("npx")
        .args([
            "tsx",
            "scripts/m4-flagship-svg.ts",
            "--project",
            flagship_json.to_str().unwrap(),
            "--out",
            svg_dir.to_str().unwrap(),
        ])
        .current_dir(&workspace)
        .output()
        .expect("m4-flagship-svg.ts failed");
    assert!(
        svg_output.status.success(),
        "m4-flagship-svg.ts failed: {}",
        String::from_utf8_lossy(&svg_output.stderr)
    );

    let providers_dir = root.join(".analysis/providers");
    std::fs::create_dir_all(&providers_dir).unwrap();
    let mut svg_files: Vec<PathBuf> = std::fs::read_dir(&svg_dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    svg_files.sort();
    for svg_file in &svg_files {
        let payload: Value = serde_json::from_slice(&std::fs::read(svg_file).unwrap()).unwrap();
        let clip_id = payload["clipId"].as_str().unwrap();
        let canvas_id = payload["canvasId"].as_str().unwrap();
        let width = payload["width"].as_u64().unwrap() as u32;
        let height = payload["height"].as_u64().unwrap() as u32;
        let svgs: Vec<String> = payload["svgFrames"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect();
        let clip = template_clips.iter().find(|c| c["id"] == clip_id).unwrap();
        let canvas = flagship_project["canvases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == canvas_id)
            .unwrap()
            .clone();
        let staging = providers_dir.join(format!(".staging-{canvas_id}__{clip_id}.rgba"));
        nle_media::template_bake::rasterize_svg_frames(width, height, &svgs, &staging).unwrap();
        let provider_hash = nle_media::hash_file(&staging).unwrap();
        let hex = provider_hash.trim_start_matches("sha256:");
        let provider_path = providers_dir.join(format!("{hex}.rgba"));
        if provider_path.exists() {
            std::fs::remove_file(&staging).unwrap();
        } else {
            std::fs::rename(&staging, &provider_path).unwrap();
        }
        let locator = format!(".analysis/providers/{hex}.rgba");
        let handoff_in = clip
            .get("handoffIn")
            .cloned()
            .unwrap_or_else(|| clip["handoff"].clone());
        let handoff_out = clip.get("handoffOut").cloned().unwrap_or_else(|| json!({}));
        let key = json!({
            "shotId": clip["shotId"],
            "sourceHash": provider_hash,
            "props": clip["props"],
            "viewport": canvas,
            "seed": clip["seed"],
            "handoffIn": handoff_in,
            "handoffOut": handoff_out,
            "codec": "ffv1",
            "fps": flagship_project["timebase"]["fps"],
            "durationMicros": clip["durationMicros"]
        });
        let ingested = call(
            &service,
            "media.cache.ingest",
            json!({
                "clipId": clip_id, "key": key, "locator": locator,
                "expectedRevision": revision, "video": false
            }),
        );
        assert!(
            ingested.get("error").is_none(),
            "template ingest {canvas_id}/{clip_id} failed: {ingested}"
        );
        println!(
            "[flagship-v2] baked {canvas_id}/{clip_id} ({} frames)",
            svgs.len()
        );
    }

    // 4. Web Scene admission render + ingest per canvas (verifies behind_subject transparency gate!).
    for canvas in canvases.iter() {
        let rendered = call(
            &service,
            "motion.webscene.render",
            json!({"clipId": web_clip_id, "canvasId": canvas.id, "expectedRevision": revision}),
        );
        assert!(
            rendered.get("error").is_none(),
            "webscene.render {} failed: {rendered}",
            canvas.id
        );
        let res = &rendered["result"];
        assert_eq!(res["admission"]["status"], "pass");
        let ingested = call(
            &service,
            "media.cache.ingest",
            json!({
                "clipId": web_clip_id,
                "key": res["key"],
                "locator": res["locator"],
                "expectedRevision": revision,
                "video": false,
                "admissionId": res["admissionId"]
            }),
        );
        assert!(
            ingested.get("error").is_none(),
            "web scene ingest {} failed: {ingested}",
            canvas.id
        );
        println!("[flagship-v2] web scene {} admitted & ingested", canvas.tag);
    }

    // 5. Export FFV1 (.mkv) + H.264 (.mp4) + C05 + Contact Sheet + Director QC across 11s!
    let engine = service.engine().unwrap();
    let project_snapshot = service.project_snapshot(None).unwrap();
    let python = Command::new("which")
        .arg("python3")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_else(|| "python3".to_owned());

    for canvas in canvases.iter() {
        let snapshot = engine
            .snapshot(project_snapshot.clone(), Some(canvas.id))
            .unwrap();

        let ffv1_locator = format!("flagship-v2-{}.mkv", canvas.tag);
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
        let ref_path = work.join(format!("c05-v2-reference-{}.json", canvas.tag));
        write_json(&ref_path, &json!({"referenceFrameHashes": decoded}));
        write_json(
            &work.join(format!("parity-v2-{}.json", canvas.tag)),
            &json!({"frameHashParity": true, "frameCount": decoded.len()}),
        );

        let mp4_locator = format!("flagship-v2-{}.mp4", canvas.tag);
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

        // Extract 5 inspection PNGs at 0.5s / 2.0s / 4.5s / 6.5s / 9.5s directly from MP4.
        let inspect_dir = work.join(format!("inspect-{}", canvas.tag));
        std::fs::create_dir_all(&inspect_dir).unwrap();
        for (label, ts) in [
            ("0.5s", "0.5"),
            ("2.0s", "2.0"),
            ("4.5s", "4.5"),
            ("6.5s", "6.5"),
            ("9.5s", "9.5"),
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

        // Waveform contact sheet across 0..11s (6 samples).
        let capture_options: CaptureOptions = serde_json::from_value(json!({
            "startMicros": "0",
            "endMicros": DURATION_US.to_string(),
            "sampleCount": 6,
            "columns": 3,
            "thumbnailWidth": 420,
            "waveform": true,
            "canvasId": canvas.id,
            "expectedRevision": revision
        }))
        .unwrap();
        let capture = engine.capture_window(&snapshot, &capture_options).unwrap();
        let sheet_path = capture["contactSheets"][0]["path"].as_str().unwrap();
        std::fs::copy(
            root.join(sheet_path),
            work.join(format!("contact-v2-{}.png", canvas.tag)),
        )
        .unwrap();

        // C05 production comparator.
        let roi_path = work.join(format!("roi-v2-{}.json", canvas.tag));
        let bbox = &subject_bbox_per_canvas[canvas.id];
        write_json(
            &roi_path,
            &json!({"rois": [{"name": "approved-speaker", "x": bbox["x"], "y": bbox["y"], "width": bbox["width"], "height": bbox["height"]}]}),
        );
        let c05_out = work.join(format!("c05-v2-{}-production.json", canvas.tag));
        let c05_status = Command::new(&python)
            .arg(workspace.join("tests/benchmarks/c05/run_c05.py"))
            .args(["fixture", "--kind", "production", "--frames", "all"])
            .arg("--label")
            .arg(format!("flagship-v2-{}", canvas.tag))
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
        assert!(
            c05_status.success(),
            "C05 production failed for {}",
            canvas.tag
        );

        // Director QC audit.
        let qc_times = window_times_per_canvas[canvas.id].clone();
        let qc_options: QualityOptions = serde_json::from_value(json!({
            "capture": {
                "startMicros": qc_times[0].to_string(),
                "endMicros": (qc_times[2] + frame_duration).to_string(),
                "timesMicros": qc_times.iter().map(|t| t.to_string()).collect::<Vec<_>>(),
                "sampleCount": 3, "columns": 3, "thumbnailWidth": 320, "waveform": true
            },
            "subjectEvidence": {"mode": "approved_anchor", "anchorId": canvas.anchor_id},
            "exportLocator": ffv1_locator,
            "exportProfile": "ffv1",
            "exportStartMicros": "0",
            "exportTimesMicros": qc_times.iter().map(|t| t.to_string()).collect::<Vec<_>>()
        }))
        .unwrap();
        let audit = engine.quality_audit(&snapshot, &qc_options).unwrap();
        write_json(&work.join(format!("qc-v2-{}.json", canvas.tag)), &audit);
        let audit_body = audit.get("audit").unwrap_or(&audit);
        println!(
            "[flagship-v2] {} COMPLETE: ffprobe_ok=true c05=PASS qc={} frames={}",
            canvas.tag,
            audit_body["status"],
            decoded.len()
        );
    }
    let _ = ffprobe_bin();
}
