//! M4 Sprint 2B Phase 3 — flagship dual-canvas film (ignored by default; run with `--ignored`).
//!
//! One v1.3 project, one shared real-person底片 (human-1x1.mp4) and one shared audio tone,
//! compiled into a hybrid package on **two canvases** (16:9 1920x1080, 9:16 1080x1920):
//!   plate-domain Apple Vision window run per canvas → single transaction anchor approval →
//!   `motion.composite.compile` `hybrid_aroll_package` → `core.command.apply` →
//!   template SVG frames (`scripts/m4-flagship-svg.ts`) → `rasterize_svg_frames` →
//!   `media.cache.ingest` bake per canvas → Web Scene `motion.webscene.render` (admission) →
//!   ingest → preview PNG / FFV1 export + frame-hash parity / H.264 delivery + ffprobe /
//!   C05 comparator / waveform contact sheet / Director QC audit.
//!
//! Every artifact is written under `target/m4-sprint2b/flagship/`; the rebuilt project
//! root lives in `target/m4-sprint2b/flagship/root` and is removed at the start of each run.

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

const FLAGSHIP_HTML: &str = r#"<!doctype html>
<html><head><meta charset="utf-8"><style>
html,body{margin:0;padding:0;width:100%;height:100%;background:transparent;overflow:hidden}
#eyebrow{position:absolute;font-family:Arial,Helvetica,sans-serif;font-weight:700;color:#9FB4D8;letter-spacing:.14em;white-space:nowrap;line-height:1.3}
#title{position:absolute;font-family:Arial,Helvetica,sans-serif;font-weight:800;color:#F5F7FA;letter-spacing:.02em;white-space:nowrap;line-height:1.3;text-shadow:0 6px 24px rgba(0,0,0,.35)}
#subtitle{position:absolute;font-family:Arial,Helvetica,sans-serif;font-weight:700;color:#5B8CFF;white-space:nowrap;line-height:1.3}
#callout{position:absolute;display:none;box-sizing:border-box;border:6px solid #5B8CFF;border-radius:18px;background:rgba(91,140,255,.10)}
#callout-label{position:absolute;display:none;font-family:Arial,Helvetica,sans-serif;font-weight:700;color:#0E1117;background:#5B8CFF;border-radius:999px;white-space:nowrap;line-height:1.3}
</style></head><body>
<div id="eyebrow" data-nle-id="eyebrow">NEXT-NLE M4 · FLAGSHIP</div>
<div id="title" data-nle-id="title">REAL × VIRTUAL</div>
<div id="subtitle" data-nle-id="subtitle">次世代虚实融合</div>
<div id="callout" data-nle-id="callout"></div>
<div id="callout-label" data-nle-id="callout-label">追踪呼出</div>
<script>
window.nleScene = {
  frame(t, ctx) {
    var W = ctx.width, H = ctx.height, safe = ctx.safeRect;
    var props = ctx.props || {};
    var overrides = Array.isArray(ctx.overrides) ? ctx.overrides : [];
    var prop = function (key, fallback) {
      for (var i = 0; i < overrides.length; i += 1) {
        var o = overrides[i];
        if (o && o.target === 'scene' && o.key === key && o.property === 'text') { return o.value; }
      }
      return typeof props[key] === 'string' ? props[key] : fallback;
    };
    var color = function (key, fallback) {
      for (var i = 0; i < overrides.length; i += 1) {
        var o = overrides[i];
        if (o && o.target === 'scene' && o.key === key && o.property === 'color') { return o.value; }
      }
      return typeof props[key + 'Color'] === 'string' ? props[key + 'Color'] : fallback;
    };
    var vertical = H > W;
    var eyebrow = document.getElementById('eyebrow');
    eyebrow.textContent = prop('eyebrow', 'NEXT-NLE M4 · FLAGSHIP');
    eyebrow.style.fontSize = Math.round(W * (vertical ? 0.024 : 0.018)) + 'px';
    eyebrow.style.color = color('eyebrow', '#9FB4D8');
    eyebrow.style.left = Math.round(safe.x + W * 0.012) + 'px';
    eyebrow.style.top = Math.round(safe.y + H * 0.045) + 'px';
    eyebrow.style.opacity = String(Math.min(1, 0.4 + t * 2.5));
    var title = document.getElementById('title');
    title.textContent = prop('title', 'REAL × VIRTUAL');
    title.style.fontSize = Math.round(W * (vertical ? 0.084 : 0.072)) + 'px';
    title.style.color = color('title', '#F5F7FA');
    title.style.left = Math.round(safe.x + W * 0.012) + 'px';
    title.style.top = Math.round(safe.y + H * 0.095) + 'px';
    title.style.opacity = String(Math.min(1, 0.35 + t * 2.2));
    var subtitle = document.getElementById('subtitle');
    subtitle.textContent = prop('subtitle', '次世代虚实融合');
    subtitle.style.fontSize = Math.round(W * (vertical ? 0.044 : 0.034)) + 'px';
    subtitle.style.color = color('subtitle', '#5B8CFF');
    subtitle.style.left = Math.round(safe.x + W * 0.014) + 'px';
    subtitle.style.top = Math.round(safe.y + H * 0.27) + 'px';
    subtitle.style.opacity = String(Math.min(1, 0.2 + t * 1.8));
    var box = document.getElementById('callout');
    var label = document.getElementById('callout-label');
    label.textContent = prop('calloutLabel', '追踪呼出');
    if (ctx.subject && ctx.subject.box) {
      var b = ctx.subject.box;
      var pad = Math.round(W * 0.012);
      var left = Math.round(b.x * W - pad);
      var top = Math.round(b.y * H - pad);
      var right = Math.round((b.x + b.width) * W + pad);
      var bottom = Math.round((b.y + b.height) * H + pad);
      var safeLeft = Math.round(safe.x), safeTop = Math.round(safe.y);
      var safeRight = Math.round(safe.x + safe.width), safeBottom = Math.round(safe.y + safe.height);
      left = Math.max(safeLeft, left);
      top = Math.max(safeTop, top);
      right = Math.min(safeRight, right);
      bottom = Math.min(safeBottom, bottom);
      box.style.display = 'block';
      box.style.left = left + 'px';
      box.style.top = top + 'px';
      box.style.width = Math.max(1, right - left) + 'px';
      box.style.height = Math.max(1, bottom - top) + 'px';
      box.style.borderColor = color('callout-label', '#5B8CFF');
      box.style.opacity = String(Math.min(1, 0.4 + t * 3));
      label.style.display = 'block';
      var labelFont = Math.round(W * 0.022);
      var padV = Math.round(W * 0.008);
      label.style.fontSize = labelFont + 'px';
      label.style.padding = padV + 'px ' + Math.round(W * 0.018) + 'px';
      var labelHeight = Math.round(labelFont * 1.3) + 2 * padV;
      var labelLeft = Math.min(left, safeRight - Math.round(W * 0.16));
      label.style.left = Math.max(safeLeft, labelLeft) + 'px';
      label.style.top = Math.max(safeTop, top - labelHeight) + 'px';
      label.style.background = color('callout-label', '#5B8CFF');
    } else {
      box.style.display = 'none';
      label.style.display = 'none';
    }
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

fn file_info(path: &Path) -> Value {
    let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let sha = nle_media::hash_file(path).unwrap_or_default();
    json!({"path": path.display().to_string(), "bytes": bytes, "sha256": sha})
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

fn git(workspace: &Path, args: &[&str]) -> String {
    Command::new("git")
        .args(args)
        .current_dir(workspace)
        .output()
        .ok()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .unwrap_or_default()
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

#[test]
#[ignore = "requires real ffmpeg/ffprobe, Apple Vision helper, Node/npx and Chrome; run explicitly"]
fn m4_sprint2b_flagship_dual_canvas_film() {
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let work = workspace.join("target/m4-sprint2b/flagship");
    let root = work.join("root");
    let svg_dir = work.join("svg");
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&svg_dir);
    std::fs::create_dir_all(root.join("media")).unwrap();
    std::fs::create_dir_all(root.join("scenes")).unwrap();
    std::fs::create_dir_all(&svg_dir).unwrap();

    let human = workspace.join("target/m4-sprint1/e2e/media/human-1x1.mp4");
    let tone = workspace.join("target/m4-sprint1/e2e/media/tone-48k.wav");
    assert!(human.is_file(), "fixture missing: {}", human.display());
    assert!(tone.is_file(), "audio fixture missing: {}", tone.display());
    std::fs::copy(&human, root.join("media/human-1x1.mp4")).unwrap();
    std::fs::copy(&tone, root.join("media/tone-48k.wav")).unwrap();
    std::fs::write(root.join("scenes/flagship.html"), FLAGSHIP_HTML).unwrap();

    let helper = workspace.join("apps/desktop/src-tauri/resources/nle-vision-helper");
    if helper.is_file() && std::env::var_os("NLE_VISION_HELPER").is_none() {
        std::env::set_var("NLE_VISION_HELPER", &helper);
    }

    let human_hash = nle_media::hash_file(&root.join("media/human-1x1.mp4")).unwrap();
    let tone_hash = nle_media::hash_file(&root.join("media/tone-48k.wav")).unwrap();
    // Start from the shared contract fixture so every required project member exists.
    let mut project: Value = serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project.valid.json"
    ))
    .unwrap();
    // Clear every fixture truth/cue/variant array without naming its members, then rebuild
    // the deterministic flagship timeline below.
    for (key, value) in project.as_object_mut().unwrap().iter_mut() {
        if value.is_array() && !matches!(key.as_str(), "canvases" | "assets" | "tracks") {
            *value = json!([]);
        }
    }
    project["schemaVersion"] = json!("1.3.0");
    project["id"] = json!("11111111-1111-4111-8111-11111111112b");
    project["name"] = json!("M4 Sprint 2B flagship dual-canvas film");
    project["revision"] = json!(0);
    project["createdAt"] = json!("2026-12-16T00:00:00Z");
    project["updatedAt"] = json!("2026-12-16T00:00:00Z");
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
         "relativePath": "media/human-1x1.mp4", "contentHash": human_hash},
        {"id": "33333333-3333-4333-8333-333333333332", "kind": "audio",
         "relativePath": "media/tone-48k.wav", "contentHash": tone_hash}
    ]);
    project["tracks"] = json!([
        {"id": TRACK_V1, "kind": "video", "name": "V1 shared real-person plate",
         "muted": false, "locked": false,
         "clips": [{"type": "footage", "id": FOOTAGE_CLIP, "name": "human 1x1 shared plate",
                    "startMicros": "0", "durationMicros": "4000000", "sourceInMicros": "0",
                    "assetId": "33333333-3333-4333-8333-333333333331",
                    "playbackRate": {"numerator": 1, "denominator": 1}}]},
        {"id": TRACK_A1, "kind": "audio", "name": "A1 tone",
         "muted": false, "locked": false,
         "clips": [{"type": "audio", "id": AUDIO_CLIP, "name": "tone 48k",
                    "startMicros": "0", "durationMicros": "4000000", "sourceInMicros": "0",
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
    println!("[flagship] project opened, revision 0");

    // 1. Real plate-domain Apple Vision window runs (one per canvas) + single-transaction
    //    anchor proposal and approval.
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
    let candidate_starts = [1_450_000i64, 1_500_000, 1_550_000];
    let mut runs_receipt: Vec<Value> = Vec::new();
    let mut anchor_receipt: Vec<Value> = Vec::new();
    let mut transaction_commands: Vec<Value> = Vec::new();
    let mut window_times_per_canvas: std::collections::BTreeMap<&'static str, Vec<i64>> =
        std::collections::BTreeMap::new();
    let mut subject_bbox_per_canvas: std::collections::BTreeMap<&'static str, Value> =
        std::collections::BTreeMap::new();
    for canvas in canvases.iter() {
        let mut picked: Option<(i64, Vec<i64>, Value, Value)> = None;
        let mut attempts: Vec<Value> = Vec::new();
        for candidate in candidate_starts {
            let times: Vec<i64> = vec![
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
            if analyzed.get("error").is_some() {
                attempts.push(
                    json!({"startMicros": candidate.to_string(), "error": analyzed["error"]}),
                );
                continue;
            }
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
                .cloned();
            attempts.push(json!({
                "startMicros": candidate.to_string(),
                "runId": run["id"],
                "observations": run["observations"].as_array().map(|a| a.len()).unwrap_or(0),
                "semantic": observation.is_some()
            }));
            if let Some(observation) = observation {
                let handle = analyzed["result"]["runHandle"].as_str().unwrap().to_owned();
                picked = Some((
                    candidate,
                    times,
                    run,
                    json!({"observation": observation, "handle": handle}),
                ));
                break;
            }
        }
        let Some((start_micros, times, run, extra)) = picked else {
            panic!(
                "canvas {} has no semantic Apple Vision window: {attempts:?}",
                canvas.id
            );
        };
        assert_eq!(run["evidenceDomain"], "plate");
        let observation = extra["observation"].clone();
        let observation_id = observation["observationId"].as_str().unwrap().to_owned();
        let handle = extra["handle"].as_str().unwrap().to_owned();
        transaction_commands.push(json!({
            "type": "perception.runs.record", "run": run, "runHandle": handle
        }));
        transaction_commands.push(json!({
            "type": "anchors.propose", "runId": run["id"], "observationId": observation_id,
            "actor": "editor", "anchorId": canvas.anchor_id
        }));
        transaction_commands.push(json!({
            "type": "anchors.review", "anchorId": canvas.anchor_id, "actor": "editor",
            "status": "approved",
            "rationale": "explicitly approved plate-domain subject on the flagship canvas"
        }));
        runs_receipt.push(json!({
            "canvasId": canvas.id,
            "aspectRatio": if canvas.tag == "169" { "16:9" } else { "9:16" },
            "runId": run["id"],
            "canvasObservationId": observation_id,
            "analysisMicros": start_micros.to_string(),
            "windowTimesMicros": times.iter().map(|t| t.to_string()).collect::<Vec<_>>(),
            "evidenceDomain": run["evidenceDomain"],
            "backend": run["backend"],
            "observation": observation,
            "attempts": attempts
        }));
        anchor_receipt.push(json!({
            "canvasId": canvas.id,
            "anchorId": canvas.anchor_id,
            "runId": run["id"],
            "observationId": observation_id,
            "actor": "editor",
            "status": "approved"
        }));
        window_times_per_canvas.insert(canvas.id, times);
        subject_bbox_per_canvas.insert(canvas.id, observation["bbox"].clone());
    }
    let anchor_cmd_id = "99999999-9999-4999-8999-999999999901";
    let recorded = apply(
        &service,
        anchor_cmd_id,
        0,
        json!({"type": "transaction.apply", "mode": "all_or_nothing", "commands": transaction_commands}),
    );
    assert!(
        recorded.get("error").is_none(),
        "anchor transaction failed: {recorded}"
    );
    let revision_after_anchors = recorded["result"]["revision"].as_u64().unwrap();
    assert_eq!(revision_after_anchors, 1);
    println!("[flagship] anchors approved at revision {revision_after_anchors}");

    // 2. Compile the hybrid_aroll_package recipe into one EditorCommand and apply it atomically.
    let compile_params = json!({
        "commandId": "99999999-9999-4999-8999-999999999931",
        "expectedRevision": revision_after_anchors,
        "recipe": {
            "type": "hybrid_aroll_package",
            "packageId": "m4-flagship-2b",
            "footageClipId": FOOTAGE_CLIP,
            "startMicros": "1000000",
            "durationMicros": "1000000",
            "title": "虚实融合 · 旗舰示范",
            "subtitle": "NEXT-NLE M4",
            "callout": {"label": "追踪呼出", "detail": "Real × Virtual"},
            "approvedAnchors": [
                {"canvasId": CANVAS_16_9, "anchorId": ANCHOR_16_9},
                {"canvasId": CANVAS_9_16, "anchorId": ANCHOR_9_16}
            ],
            "webScenePath": "scenes/flagship.html",
            "webSceneDepthLayer": "behind_subject",
            "palette": "ink",
            "seed": 7
        }
    });
    let compiled = call(&service, "motion.composite.compile", compile_params);
    assert!(
        compiled.get("error").is_none(),
        "composite.compile failed: {compiled}"
    );
    let command = compiled["result"]["command"].clone();
    assert_eq!(command["body"]["type"], "transaction.apply");
    assert_eq!(command["body"]["mode"], "all_or_nothing");
    let applied = call(&service, "core.command.apply", json!({"command": command}));
    assert!(
        applied.get("error").is_none(),
        "command.apply failed: {applied}"
    );
    let revision = applied["result"]["revision"].as_u64().unwrap();
    assert_eq!(
        revision,
        revision_after_anchors + 1,
        "atomic revision increment"
    );
    let project_after = call(&service, "core.project.get", json!({}));
    assert!(
        project_after.get("result").is_some(),
        "project.get failed: {project_after}"
    );
    let flagship_project = project_after["result"]["project"].clone();
    write_json(&root.join("flagship.json"), &flagship_project);
    println!("[flagship] compile applied, revision {revision}");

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
        .expect("compiled web scene clip missing");
    let web_clip_id = web_clip["id"].as_str().unwrap().to_owned();
    let template_clips: Vec<Value> = mg_clips
        .iter()
        .filter(|clip| clip["shotId"] != "web-scene")
        .cloned()
        .collect();
    assert_eq!(
        template_clips.len(),
        3,
        "behind title + callout + transition"
    );
    let clip_summary: Vec<Value> = mg_clips
        .iter()
        .map(|clip| {
            json!({
                "id": clip["id"], "name": clip["name"], "shotId": clip["shotId"],
                "startMicros": clip["startMicros"], "durationMicros": clip["durationMicros"],
                "depthLayer": clip["depthLayer"], "seed": clip["seed"]
            })
        })
        .collect();

    // 3. Template SVG frames through the desktop-shared script (byte-identical to desktop preview).
    let flagship_json = root.join("flagship.json");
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
        .expect("npx tsx m4-flagship-svg.ts failed to spawn");
    assert!(
        svg_output.status.success(),
        "m4-flagship-svg.ts failed: stdout={} stderr={}",
        String::from_utf8_lossy(&svg_output.stdout),
        String::from_utf8_lossy(&svg_output.stderr)
    );
    let svg_summary_line = String::from_utf8_lossy(&svg_output.stdout)
        .lines()
        .rev()
        .find(|line| line.trim_start().starts_with('{'))
        .unwrap_or("")
        .to_owned();
    let svg_summary: Value = serde_json::from_str(&svg_summary_line).unwrap_or(Value::Null);
    assert_eq!(svg_summary["ok"], true, "svg script summary: {svg_summary}");

    // 4. Rasterize every (canvas, template clip) SVG sequence into a raw RGBA provider and
    //    ingest/bake it onto the canvas scope of the live clip.
    let providers_dir = root.join(".analysis/providers");
    std::fs::create_dir_all(&providers_dir).unwrap();
    let mut svg_files: Vec<PathBuf> = std::fs::read_dir(&svg_dir)
        .unwrap()
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    svg_files.sort();
    assert!(!svg_files.is_empty(), "no svg frame bundles were produced");
    let mut bake_receipt: Vec<Value> = Vec::new();
    for svg_file in &svg_files {
        let payload: Value =
            serde_json::from_slice(&std::fs::read(svg_file).unwrap()).expect("svg bundle json");
        let clip_id = payload["clipId"].as_str().unwrap().to_owned();
        let canvas_id = payload["canvasId"].as_str().unwrap().to_owned();
        let width = payload["width"].as_u64().unwrap() as u32;
        let height = payload["height"].as_u64().unwrap() as u32;
        let svgs: Vec<String> = payload["svgFrames"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap().to_owned())
            .collect();
        assert_eq!(svgs.len(), payload["frameCount"].as_u64().unwrap() as usize);
        let clip = template_clips
            .iter()
            .find(|clip| clip["id"] == clip_id)
            .unwrap_or_else(|| panic!("svg bundle names unknown clip {clip_id}"));
        let canvas = flagship_project["canvases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|canvas| canvas["id"] == canvas_id)
            .unwrap_or_else(|| panic!("svg bundle names unknown canvas {canvas_id}"))
            .clone();
        let staging_path = providers_dir.join(format!(".staging-{canvas_id}__{clip_id}.rgba"));
        let raster_hashes =
            nle_media::template_bake::rasterize_svg_frames(width, height, &svgs, &staging_path)
                .unwrap_or_else(|error| panic!("rasterize {canvas_id}/{clip_id} failed: {error}"));
        assert_eq!(raster_hashes.len(), svgs.len());
        let provider_hash = nle_media::hash_file(&staging_path).unwrap();
        let hex = provider_hash.trim_start_matches("sha256:").to_owned();
        let provider_path = providers_dir.join(format!("{hex}.rgba"));
        if provider_path.exists() {
            std::fs::remove_file(&staging_path).unwrap();
        } else {
            std::fs::rename(&staging_path, &provider_path).unwrap();
        }
        let locator = format!(".analysis/providers/{hex}.rgba");
        let handoff_in = clip
            .get("handoffIn")
            .cloned()
            .unwrap_or_else(|| clip["handoff"].clone());
        let handoff_out = clip.get("handoffOut").cloned().unwrap_or_else(|| json!({}));
        let mut key = json!({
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
        if let Some(overrides) = clip.get("overrides").and_then(Value::as_array) {
            if !overrides.is_empty() {
                key["overrides"] = json!(overrides);
            }
        }
        let ingested = call(
            &service,
            "media.cache.ingest",
            json!({
                "clipId": clip_id,
                "key": key,
                "locator": locator,
                "expectedRevision": revision,
                "video": false
            }),
        );
        assert!(
            ingested.get("error").is_none(),
            "template ingest {canvas_id}/{clip_id} failed: {ingested}"
        );
        bake_receipt.push(json!({
            "canvasId": canvas_id,
            "clipId": clip_id,
            "shotId": clip["shotId"],
            "width": width, "height": height,
            "frameCount": svgs.len(),
            "providerLocator": locator,
            "providerBytes": std::fs::metadata(&provider_path).map(|m| m.len()).unwrap_or(0),
            "providerHash": provider_hash,
            "rasterFrameHashes": raster_hashes,
            "cacheKey": ingested["result"]["key"],
            "cacheFrameCount": ingested["result"]["frameCount"],
            "cacheRelativePath": ingested["result"]["relativePath"]
        }));
        println!(
            "[flagship] baked {canvas_id}/{clip_id} ({} frames)",
            svgs.len()
        );
    }
    write_json(
        &work.join("bake-receipt.json"),
        &json!({"bakes": bake_receipt, "svgScript": svg_summary}),
    );

    // 5. Web Scene admission render + ingest per canvas.
    let mut web_receipt: Vec<Value> = Vec::new();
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
        let render_result = rendered["result"].clone();
        assert_eq!(
            render_result["admission"]["status"], "pass",
            "web scene admission {} not pass: {}",
            canvas.id, render_result["admission"]
        );
        write_json(
            &work.join(format!("webscene-render-{}.json", canvas.tag)),
            &render_result,
        );
        let ingested = call(
            &service,
            "media.cache.ingest",
            json!({
                "clipId": web_clip_id,
                "key": render_result["key"],
                "locator": render_result["locator"],
                "expectedRevision": revision,
                "video": false,
                "admissionId": render_result["admissionId"]
            }),
        );
        assert!(
            ingested.get("error").is_none(),
            "web scene ingest {} failed: {ingested}",
            canvas.id
        );
        web_receipt.push(json!({
            "canvasId": canvas.id,
            "clipId": web_clip_id,
            "renderResultPath": work.join(format!("webscene-render-{}.json", canvas.tag)).display().to_string(),
            "admissionStatus": render_result["admission"]["status"],
            "admissionId": render_result["admissionId"],
            "locator": render_result["locator"],
            "sourceHash": render_result["sourceHash"],
            "frameCount": render_result["frameCount"],
            "samples": render_result["admission"]["samples"],
            "ingest": {"key": ingested["result"]["key"], "frameCount": ingested["result"]["frameCount"]}
        }));
        println!("[flagship] web scene {} admitted and ingested", canvas.id);
    }
    write_json(
        &work.join("webscene-receipt.json"),
        &json!({"canvases": web_receipt}),
    );

    // 6. Renderability probe + preview / FFV1 parity / H.264 delivery / contact sheet / QC.
    let engine = service.engine().unwrap();
    let window_start = 1_000_000i64;
    let window_end = 2_000_000i64;
    let project_snapshot = service.project_snapshot(None).unwrap();

    let mut parity_receipts: Vec<Value> = Vec::new();
    let mut outputs_receipt: Vec<Value> = Vec::new();
    let mut qc_receipts: Vec<Value> = Vec::new();
    let mut capture_receipts: Vec<Value> = Vec::new();
    let mut probe_receipts: Vec<Value> = Vec::new();
    let mut ffprobe_receipts: Vec<Value> = Vec::new();
    let mut reference_hashes_by_canvas: serde_json::Map<String, Value> = serde_json::Map::new();
    let mut c05_receipts: Vec<Value> = Vec::new();

    for canvas in canvases.iter() {
        let snapshot = engine
            .snapshot(project_snapshot.clone(), Some(canvas.id))
            .unwrap();
        // Renderability probe: every template/Web Scene window renders without MG_CACHE_MISSING.
        let mut probe_hashes = Vec::new();
        for time in [1_000_000i64, 1_400_000, 1_750_000, 1_966_666] {
            let frame = engine
                .render_frame(&snapshot, time)
                .unwrap_or_else(|error| {
                    panic!("render_frame {}@{time} failed: {error}", canvas.id)
                });
            probe_hashes.push(json!({"timeMicros": time.to_string(), "hash": frame.hash()}));
        }
        probe_receipts.push(json!({"canvasId": canvas.id, "probes": probe_hashes}));

        // Preview PNG.
        let preview = engine
            .render_frame(&snapshot, window_start)
            .expect("preview render_frame");
        let preview_hash = preview.hash();
        let preview_locator = format!("preview-{}.png", canvas.tag);
        engine.write_png(&preview, &preview_locator).unwrap();
        let preview_out = work.join(&preview_locator);
        std::fs::copy(root.join(&preview_locator), &preview_out).unwrap();
        outputs_receipt.push(file_info(&preview_out));

        // FFV1 lossless export + full decode parity.
        let ffv1_locator = format!("flagship-{}.mkv", canvas.tag);
        let exported = engine
            .export_lossless(&snapshot, &ffv1_locator, window_start, window_end)
            .unwrap_or_else(|error| panic!("export_lossless {} failed: {error}", canvas.id));
        let ffv1_out = work.join(&ffv1_locator);
        std::fs::copy(root.join(&ffv1_locator), &ffv1_out).unwrap();
        outputs_receipt.push(file_info(&ffv1_out));
        let export_hashes: Vec<String> = exported["frameHashes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap().to_owned())
            .collect();
        let decoded = decode_rgba_hashes(&root, &ffv1_locator, canvas.width, canvas.height);
        let parity = json!({
            "canvasId": canvas.id,
            "aspectRatio": if canvas.tag == "169" { "16:9" } else { "9:16" },
            "window": {"startMicros": window_start.to_string(), "endMicros": window_end.to_string()},
            "previewHash": preview_hash,
            "exportFrameHashes": export_hashes,
            "decodedFrameHashes": decoded,
            "frameHashParity": decoded == export_hashes,
            "previewEqualsDecoded0": decoded.first().map(|h| h == &preview_hash).unwrap_or(false),
            "frameCount": decoded.len(),
            "ffv1Bytes": std::fs::metadata(&ffv1_out).map(|m| m.len()).unwrap_or(0),
            "exportReceipt": {
                "codec": exported["codec"], "encoder": exported["encoder"],
                "profile": exported["profile"], "alphaPolicy": exported["alphaPolicy"],
                "pipeline": exported["pipeline"], "revision": exported["revision"],
                "snapshotHash": exported["snapshotHash"]
            }
        });
        assert_eq!(
            parity["frameHashParity"], true,
            "decoded FFV1 hashes differ from export receipt: {parity}"
        );
        assert_eq!(
            parity["previewEqualsDecoded0"], true,
            "preview != FFV1 frame 0"
        );
        write_json(
            &work.join(format!("parity-receipt-{}.json", canvas.tag)),
            &parity,
        );
        parity_receipts.push(parity.clone());

        // Whole-frame reference hash sequence for the C05 comparator.
        let reference_path = work.join(format!("c05-reference-{}.json", canvas.tag));
        write_json(&reference_path, &json!({"referenceFrameHashes": decoded}));
        reference_hashes_by_canvas.insert(canvas.tag.to_owned(), json!({"frameHashes": decoded}));

        // H.264 delivery profile (C05 encode path) + ffprobe.
        let mp4_locator = format!("flagship-{}.mp4", canvas.tag);
        let h264_receipt = engine
            .export_profile(
                ExportRequest {
                    snapshot: &snapshot,
                    locator: &mp4_locator,
                    start_us: window_start,
                    end_us: window_end,
                    voice: &[],
                    profile: ExportProfile::H264,
                },
                |_, _, _| {},
            )
            .unwrap_or_else(|error| panic!("export_profile H264 {} failed: {error}", canvas.id));
        let mp4_out = work.join(&mp4_locator);
        std::fs::copy(root.join(&mp4_locator), &mp4_out).unwrap();
        outputs_receipt.push(file_info(&mp4_out));
        let probed = Command::new(ffprobe_bin())
            .args([
                "-v",
                "error",
                "-show_streams",
                "-show_format",
                "-of",
                "json",
            ])
            .arg(&mp4_out)
            .output()
            .expect("ffprobe spawn");
        let probed_json: Value = serde_json::from_slice(&probed.stdout).unwrap_or(json!({
            "error": String::from_utf8_lossy(&probed.stderr).to_string()
        }));
        let has_video_yuv420p = probed_json["streams"]
            .as_array()
            .map(|streams| {
                streams.iter().any(|stream| {
                    stream["codec_type"] == "video"
                        && stream["pix_fmt"] == "yuv420p"
                        && stream["codec_name"] == "h264"
                })
            })
            .unwrap_or(false);
        let has_audio = probed_json["streams"]
            .as_array()
            .map(|streams| streams.iter().any(|s| s["codec_type"] == "audio"))
            .unwrap_or(false);
        let video_frames = probed_json["streams"]
            .as_array()
            .and_then(|streams| {
                streams
                    .iter()
                    .find(|s| s["codec_type"] == "video")
                    .map(|s| s["nb_frames"].clone())
            })
            .unwrap_or(Value::Null);
        ffprobe_receipts.push(json!({
            "canvasId": canvas.id,
            "locator": mp4_locator,
            "path": mp4_out.display().to_string(),
            "hasVideoH264Yuv420p": has_video_yuv420p,
            "hasAudioStream": has_audio,
            "videoFrames": video_frames,
            "exportReceipt": {
                "codec": h264_receipt["codec"], "encoder": h264_receipt["encoder"],
                "profile": h264_receipt["profile"], "acceleration": h264_receipt["acceleration"],
                "alphaPolicy": h264_receipt["alphaPolicy"], "conversion": h264_receipt["conversion"],
                "frameCount": h264_receipt["frameHashes"].as_array().map(|a| a.len()),
                "fallbacks": h264_receipt["fallbacks"]
            },
            "ffprobe": probed_json
        }));

        // C05 comparator: production attempt (recorded verbatim) then historical sampled run.
        let python = Command::new("which")
            .arg("python3")
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| "python3".to_owned());
        let script = workspace.join("tests/benchmarks/c05/run_c05.py");
        let result_path = work.join(format!("c05-{}.json", canvas.tag));
        let roi_path = work.join(format!("roi-{}.json", canvas.tag));
        let bbox = subject_bbox_per_canvas
            .get(canvas.id)
            .cloned()
            .unwrap_or_else(|| json!({}));
        write_json(
            &roi_path,
            &json!({"rois": [{
                "name": format!("approved-subject-anchor-{}", canvas.tag),
                "x": bbox["x"], "y": bbox["y"], "width": bbox["width"], "height": bbox["height"]
            }], "source": "approved plate-domain semantic subject observation bbox (normalized)"}),
        );
        let production_result_path = work.join(format!("c05-{}-production.json", canvas.tag));
        let production_output = Command::new(&python)
            .arg(&script)
            .args(["fixture", "--kind", "production", "--frames", "all"])
            .arg("--label")
            .arg(format!("flagship-{}", canvas.tag))
            .arg("--golden")
            .arg(&ffv1_out)
            .arg("--candidate")
            .arg(&mp4_out)
            .arg("--reference-hashes")
            .arg(&reference_path)
            .arg("--roi-manifest")
            .arg(&roi_path)
            .arg("--audio-source")
            .arg(&ffv1_out)
            .arg("--audio-candidate")
            .arg(&mp4_out)
            .arg("--audio-sample-rate")
            .arg("48000")
            .arg("--result")
            .arg(&production_result_path)
            .current_dir(&workspace)
            .output();
        let production_parsed: Value = std::fs::read(&production_result_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or(Value::Null);
        let production = match &production_output {
            Ok(out) => json!({
                "status": if out.status.success() { "PASS" } else { "FAIL" },
                "exitCode": out.status.code(),
                "summary": production_parsed["summary"].clone(),
                "checks": production_parsed["checks"].as_array().map(|checks| {
                    checks.iter().map(|check| json!({
                        "id": check["id"], "status": check["status"], "group": check["group"]
                    })).collect::<Vec<_>>()
                }),
                "stdoutTail": String::from_utf8_lossy(&out.stdout).lines().rev().take(4).collect::<Vec<_>>(),
                "stderrTail": String::from_utf8_lossy(&out.stderr).lines().rev().take(6).collect::<Vec<_>>(),
                "note": "production C05 with all frames, independent FFV1 reference hash sequence, approved-anchor semantic ROI manifest and shared-clock golden/candidate audio"
            }),
            Err(error) => json!({"status": "BLOCKED", "error": error.to_string()}),
        };
        let historical_output = Command::new(&python)
            .arg(&script)
            .args(["fixture", "--kind", "historical", "--frames", "0,1,7,14,29"])
            .arg("--label")
            .arg(format!("flagship-{}", canvas.tag))
            .arg("--golden")
            .arg(&ffv1_out)
            .arg("--candidate")
            .arg(&mp4_out)
            .arg("--reference-hashes")
            .arg(&reference_path)
            .arg("--result")
            .arg(&result_path)
            .current_dir(&workspace)
            .output();
        let historical = match &historical_output {
            Ok(out) => {
                let parsed: Value = std::fs::read(&result_path)
                    .ok()
                    .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                    .unwrap_or(Value::Null);
                json!({
                    "status": if out.status.success() { "PASS" } else { "FAIL" },
                    "exitCode": out.status.code(),
                    "resultPath": result_path.display().to_string(),
                    "summary": parsed["summary"].clone(),
                    "checks": parsed["checks"].as_array().map(|checks| {
                        checks.iter().map(|check| json!({
                            "id": check["id"], "status": check["status"], "group": check["group"]
                        })).collect::<Vec<_>>()
                    }),
                    "stdoutTail": String::from_utf8_lossy(&out.stdout).lines().rev().take(4).collect::<Vec<_>>(),
                    "stderrTail": String::from_utf8_lossy(&out.stderr).lines().rev().take(6).collect::<Vec<_>>()
                })
            }
            Err(error) => json!({"status": "BLOCKED", "error": error.to_string()}),
        };
        c05_receipts.push(json!({
            "canvasId": canvas.id,
            "production": production,
            "historical": historical
        }));

        // Waveform contact sheet (window 1s..2s, 6 samples, 3 columns, 320px thumbnails).
        let capture_options: CaptureOptions = serde_json::from_value(json!({
            "startMicros": window_start.to_string(),
            "endMicros": window_end.to_string(),
            "sampleCount": 6,
            "columns": 3,
            "thumbnailWidth": 320,
            "waveform": true,
            "canvasId": canvas.id,
            "expectedRevision": revision
        }))
        .unwrap();
        let capture = engine
            .capture_window(&snapshot, &capture_options)
            .unwrap_or_else(|error| panic!("capture_window {} failed: {error}", canvas.id));
        let sheet_path = capture["contactSheets"][0]["path"]
            .as_str()
            .unwrap()
            .to_owned();
        let sheet_sha = capture["contactSheets"][0]["sha256"]
            .as_str()
            .unwrap()
            .to_owned();
        let contact_out = work.join(format!("contact-{}.png", canvas.tag));
        std::fs::copy(root.join(&sheet_path), &contact_out).unwrap();
        outputs_receipt.push(file_info(&contact_out));
        write_json(&work.join(format!("capture-{}.json", canvas.tag)), &capture);
        capture_receipts.push(json!({
            "canvasId": canvas.id,
            "capturePath": work.join(format!("capture-{}.json", canvas.tag)).display().to_string(),
            "contactSheetPath": contact_out.display().to_string(),
            "contactSheetRootLocator": sheet_path,
            "contactSheetSha256": sheet_sha,
            "contactSheetFileSha256": nle_media::hash_file(&contact_out).unwrap_or_default(),
            "waveform": capture["motionWindows"][0]["waveform"],
            "hasAudio": capture["motionWindows"][0]["waveform"]["hasAudio"],
            "frameCount": capture["motionWindows"][0]["frames"].as_array().map(|a| a.len())
        }));

        // Director QC audit against the canvas approved anchor on the run observation frames.
        let qc_times = window_times_per_canvas[canvas.id].clone();
        let qc_start = qc_times[0];
        let qc_end = qc_times[2] + frame_duration;
        let qc_options: QualityOptions = serde_json::from_value(json!({
            "capture": {
                "startMicros": qc_start.to_string(),
                "endMicros": qc_end.to_string(),
                "timesMicros": qc_times.iter().map(|t| t.to_string()).collect::<Vec<_>>(),
                "sampleCount": 3,
                "columns": 3,
                "thumbnailWidth": 320,
                "waveform": true
            },
            "subjectEvidence": {"mode": "approved_anchor", "anchorId": canvas.anchor_id},
            "exportLocator": ffv1_locator,
            "exportProfile": "ffv1",
            "exportStartMicros": window_start.to_string(),
            "exportTimesMicros": qc_times.iter().map(|t| t.to_string()).collect::<Vec<_>>()
        }))
        .unwrap();
        let audit = engine
            .quality_audit(&snapshot, &qc_options)
            .unwrap_or_else(|error| panic!("quality_audit {} failed: {error}", canvas.id));
        write_json(&work.join(format!("qc-{}.json", canvas.tag)), &audit);
        let audit_body = audit.get("audit").unwrap_or(&audit);
        let checks: Vec<Value> = audit_body["checks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|check| {
                json!({
                    "id": check["checkId"], "category": check["category"],
                    "status": check["status"], "severity": check["severity"],
                    "subjectEvidence": check["subjectEvidence"], "message": check["message"]
                })
            })
            .collect();
        let subject_evidence_ok = audit_body["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|check| {
                check["category"] == "subject_occlusion"
                    && check["subjectEvidence"] == "approved_anchor"
                    && check["status"] == "pass"
            });
        qc_receipts.push(json!({
            "canvasId": canvas.id,
            "anchorId": canvas.anchor_id,
            "qcPath": work.join(format!("qc-{}.json", canvas.tag)).display().to_string(),
            "status": audit_body["status"],
            "summary": audit_body["summary"],
            "subjectEvidenceApprovedAnchorPass": subject_evidence_ok,
            "checks": checks,
            "captureTimesMicros": qc_times.iter().map(|t| t.to_string()).collect::<Vec<_>>()
        }));
        println!(
            "[flagship] {} done: parity={} qc={} subjectEvidence={}",
            canvas.tag, parity["frameHashParity"], audit_body["status"], subject_evidence_ok
        );
    }
    write_json(
        &work.join("flagship-reference-hashes.json"),
        &json!({"referenceFrameHashes": reference_hashes_by_canvas}),
    );

    // 7. Report + receipt.
    let receipt = json!({
        "receipt": "m4-sprint2b-flagship-film",
        "git": {
            "head": git(&workspace, &["rev-parse", "HEAD"]),
            "branch": git(&workspace, &["rev-parse", "--abbrev-ref", "HEAD"])
        },
        "media": {
            "footage": {"fixture": human.display().to_string(), "rootLocator": "media/human-1x1.mp4", "contentHash": human_hash},
            "audio": {"fixture": tone.display().to_string(), "rootLocator": "media/tone-48k.wav", "contentHash": tone_hash},
            "note": "one shared 1080x1080 real-person plate is stretched into both canvases (16:9 1920x1080 and 9:16 1080x1920)"
        },
        "project": {
            "id": flagship_project["id"],
            "schemaVersion": flagship_project["schemaVersion"],
            "revisions": {"initial": 0, "afterAnchors": revision_after_anchors, "afterCompile": revision},
            "root": root.display().to_string(),
            "flagshipJson": root.join("flagship.json").display().to_string(),
            "window": {"startMicros": window_start.to_string(), "endMicros": window_end.to_string(), "frameDurationCeilMicros": frame_duration}
        },
        "runs": runs_receipt,
        "anchors": anchor_receipt,
        "compile": {
            "commandId": "99999999-9999-4999-8999-999999999931",
            "recipe": {
                "type": "hybrid_aroll_package", "packageId": "m4-flagship-2b",
                "footageClipId": FOOTAGE_CLIP, "startMicros": "1000000", "durationMicros": "1000000",
                "webScenePath": "scenes/flagship.html", "webSceneDepthLayer": "behind_subject",
                "palette": "ink", "seed": 7
            },
            "clips": clip_summary,
            "webSceneClipId": web_clip_id,
            "appliedEvents": applied["result"]["event"]
        },
        "templateBake": {
            "svgScript": svg_summary,
            "bakes": bake_receipt
        },
        "webScene": web_receipt,
        "outputs": outputs_receipt,
        "parity": parity_receipts,
        "captures": capture_receipts,
        "qc": qc_receipts,
        "c05": c05_receipts,
        "ffprobe": ffprobe_receipts,
        "renderabilityProbes": probe_receipts,
        "limitations": [
            "one 1080x1080 real-person clip is stretched into both 16:9 (1920x1080) and 9:16 (1080x1920) canvases; no per-canvas reframing was applied",
            "delivery is the software libx264 -qp 1 C05 profile with AAC audio (mp4); it is lossy by design",
            "C05 production kind requires a predeclared semantic ROI manifest and shared-clock audio inputs; the production attempt is recorded verbatim and the historical sampled run is reported separately",
            "Web Scene subject callout is only visible where an approved sourced plate anchor covers the frame time; outside the run observation interval it is hidden rather than invented"
        ]
    });
    write_json(&work.join("flagship-receipt.json"), &receipt);

    let report = format!(
        r#"# M4 Sprint 2B Phase 3 — Flagship dual-canvas film (FILM)

Branch `{branch}` @ `{head}`.

## Project & recipe
- root: `target/m4-sprint2b/flagship/root` (rebuilt each run), post-commit project: `root/flagship.json`
- project id `{project_id}`, schema `1.3.0`, revisions: 0 → {rev_anchors} (anchor transaction) → {rev} (hybrid_aroll_package compile, single EditorCommand applied atomically)
- shared plate `media/human-1x1.mp4` ({human_hash}) stretched to both canvases; audio `media/tone-48k.wav` ({tone_hash})
- window {start}..{end} µs (30 frames @ 30 fps, frame duration ceil {frame_duration} µs)
- recipe `hybrid_aroll_package` packageId `m4-flagship-2b`, title 虚实融合 · 旗舰示范, subtitle NEXT-NLE M4, callout 追踪呼出 / Real × Virtual, web scene `scenes/flagship.html` behind_subject, palette ink, seed 7
- compiled clips: {clip_list}

## Evidence chain
1. Apple Vision plate-domain window runs per canvas (real helper): {run_summary}
2. One anchor transaction: propose + review approved per canvas (actor `editor`): {anchor_summary}
3. Template SVG frames via `scripts/m4-flagship-svg.ts` → `rasterize_svg_frames` → raw RGBA provider → `media.cache.ingest` per (canvas, clip): {bake_summary}
4. Web Scene: `motion.webscene.render` admission `pass` + `media.cache.ingest` per canvas: {web_summary}
5. Outputs (all under `target/m4-sprint2b/flagship/`):
{output_list}

## Parity / QC / C05
{per_canvas_status}

## Honest limitations
- One 1080x1080 real-person plate is stretched into both canvases; 16:9 and 9:16 both share the exact same footage/audio bytes.
- Preview PNG == FFV1 decoded frame 0; FFV1 frame hashes are compared against a full ffmpeg rawvideo rgba decode (`parity-receipt-*.json`).
- H.264 delivery (`flagship-169.mp4` / `flagship-916.mp4`) is libx264 -qp 1 yuv420p with AAC audio; it is lossy.
- C05: see `c05-169.json` / `c05-916.json` and the `c05` block in `flagship-receipt.json`; production kind requires a predeclared ROI manifest + shared-clock audio inputs and its verbatim result is recorded (UNVERIFIED if it did not pass). The historical sampled run is a diagnostic, not a production certification.
- Web Scene tracking callout is only shown where the approved plate anchor covers the frame time; it is hidden otherwise (no invented box).
"#,
        branch = git(&workspace, &["rev-parse", "--abbrev-ref", "HEAD"]),
        head = git(&workspace, &["rev-parse", "HEAD"]),
        project_id = flagship_project["id"],
        rev_anchors = revision_after_anchors,
        rev = revision,
        human_hash = human_hash,
        tone_hash = tone_hash,
        start = window_start,
        end = window_end,
        frame_duration = frame_duration,
        clip_list = clip_summary
            .iter()
            .map(|clip| format!(
                "`{}` {} ({}) [{}..+{}] {}",
                clip["id"].as_str().unwrap_or(""),
                clip["shotId"].as_str().unwrap_or(""),
                clip["name"].as_str().unwrap_or(""),
                clip["startMicros"].as_str().unwrap_or(""),
                clip["durationMicros"].as_str().unwrap_or(""),
                clip["depthLayer"].as_str().unwrap_or("")
            ))
            .collect::<Vec<_>>()
            .join("\n  - "),
        run_summary = runs_receipt
            .iter()
            .map(|run| format!(
                "{} → run `{}` @ {} ({} observation, domain {})",
                run["aspectRatio"].as_str().unwrap_or(""),
                run["runId"].as_str().unwrap_or(""),
                run["analysisMicros"].as_str().unwrap_or(""),
                run["canvasObservationId"].as_str().unwrap_or(""),
                run["evidenceDomain"].as_str().unwrap_or("")
            ))
            .collect::<Vec<_>>()
            .join("; "),
        anchor_summary = anchor_receipt
            .iter()
            .map(|anchor| format!(
                "{} → `{}`",
                anchor["canvasId"].as_str().unwrap_or(""),
                anchor["anchorId"].as_str().unwrap_or("")
            ))
            .collect::<Vec<_>>()
            .join("; "),
        bake_summary = bake_receipt
            .iter()
            .map(|bake| format!(
                "{} {} {} frames → `{}`",
                bake["canvasId"].as_str().unwrap_or(""),
                bake["shotId"].as_str().unwrap_or(""),
                bake["frameCount"],
                bake["providerLocator"].as_str().unwrap_or("")
            ))
            .collect::<Vec<_>>()
            .join("; "),
        web_summary = web_receipt
            .iter()
            .map(|web| format!(
                "{} admission={} frames={} locator `{}`",
                web["canvasId"].as_str().unwrap_or(""),
                web["admissionStatus"].as_str().unwrap_or(""),
                web["frameCount"],
                web["locator"].as_str().unwrap_or("")
            ))
            .collect::<Vec<_>>()
            .join("; "),
        output_list = outputs_receipt
            .iter()
            .map(|out| format!(
                "  - `{}` ({} bytes, {})",
                Path::new(out["path"].as_str().unwrap_or(""))
                    .strip_prefix(&work)
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|_| out["path"].as_str().unwrap_or("").to_owned()),
                out["bytes"],
                out["sha256"].as_str().unwrap_or("")
            ))
            .collect::<Vec<_>>()
            .join("\n"),
        per_canvas_status = (0..canvases.len())
            .map(|index| {
                let canvas = &canvases[index];
                let parity = &parity_receipts[index];
                let qc = &qc_receipts[index];
                let c05 = &c05_receipts[index];
                let capture = &capture_receipts[index];
                let ffprobe = &ffprobe_receipts[index];
                format!(
                    "### {} ({})\n- parity: frameHashParity={} previewEqualsDecoded0={} frames={} previewHash={}\n- contact sheet: `contact-{}.png` hasAudio={} sha={}\n- QC audit status={} subjectEvidenceApprovedAnchorPass={} ({})\n- ffprobe: h264/yuv420p={} audioStream={} frames={}\n- C05 production: {} — {} | C05 historical: {} ({})\n",
                    canvas.tag,
                    if canvas.tag == "169" { "16:9" } else { "9:16" },
                    parity["frameHashParity"],
                    parity["previewEqualsDecoded0"],
                    parity["frameCount"],
                    parity["previewHash"].as_str().unwrap_or(""),
                    canvas.tag,
                    capture["hasAudio"],
                    capture["contactSheetSha256"].as_str().unwrap_or(""),
                    qc["status"],
                    qc["subjectEvidenceApprovedAnchorPass"],
                    qc["checks"]
                        .as_array()
                        .map(|checks| checks
                            .iter()
                            .map(|check| format!("{}={}", check["id"].as_str().unwrap_or(""), check["status"].as_str().unwrap_or("")))
                            .collect::<Vec<_>>()
                            .join(", "))
                        .unwrap_or_default(),
                    ffprobe["hasVideoH264Yuv420p"],
                    ffprobe["hasAudioStream"],
                    ffprobe["videoFrames"],
                    c05["production"]["status"].as_str().unwrap_or(""),
                    c05["production"]["stderrTail"].as_array().map(|t| t.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(" | ")).unwrap_or_default(),
                    c05["historical"]["status"].as_str().unwrap_or(""),
                    c05["historical"]["resultPath"].as_str().unwrap_or("")
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    );
    std::fs::write(work.join("REPORT.md"), report).unwrap();

    println!(
        "[flagship] complete: receipt={}",
        work.join("flagship-receipt.json").display()
    );
}
