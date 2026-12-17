//! M4 Sprint 2A — Web Scene sandbox rendering and admission (`nle-media`).
//!
//! These tests run the real `scripts/web-scene-render.mjs` helper against the
//! system Chromium-based browser and Node built-ins. The only process-wide
//! state they touch are the documented helper environment variables, so every
//! test in this file runs under one mutex.
#![cfg(target_os = "macos")]

use nle_media::{
    render_web_scene, Ffmpeg, MediaConfig, ProjectRoot, RenderEngine, WebSceneRenderOutcome,
};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn tools() -> Ffmpeg {
    let config = MediaConfig {
        ffmpeg: std::env::var_os("NLE_FFMPEG").map(Into::into),
        ffprobe: std::env::var_os("NLE_FFPROBE").map(Into::into),
        ..MediaConfig::default()
    };
    Ffmpeg::discover(config).expect("external-tools gate requires configured FFmpeg")
}

fn project(width: u32, height: u32) -> Value {
    let mut p: Value = serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project.valid.json"
    ))
    .unwrap();
    for key in [
        "assets",
        "tracks",
        "semanticAnchors",
        "cueToSfx",
        "variants",
    ] {
        p[key] = json!([]);
    }
    p["canvases"] = json!([p["canvases"][0].clone()]);
    p["canvases"][0]["width"] = width.into();
    p["canvases"][0]["height"] = height.into();
    p["timebase"]["fps"] = json!({"numerator":30,"denominator":1});
    p
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nle-web-scene-{}-{}",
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

/// Every test in this binary shares the helper environment variables.
fn env_guard() -> MutexGuard<'static, ()> {
    let guard = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    for key in ["NLE_WEB_SCENE_RENDERER", "NEXT_NLE_CHROME", "NLE_NODE"] {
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
    panic!("Web Scene tests require a system Chrome/Chromium installation");
}

fn use_real_tools() {
    std::env::set_var("NEXT_NLE_CHROME", real_chrome());
}

fn engine_for(root: &ProjectRoot) -> RenderEngine {
    RenderEngine::new(root.clone(), tools(), 8 * 1024 * 1024)
}

const CLIP_ID: &str = "55555555-5555-4555-8555-555555555551";
const CANVAS_ID: &str = "22222222-2222-4222-8222-222222222222";
const RUN_ID: &str = "44444444-4444-4444-8444-444444444444";
const OBSERVATION_ID: &str = "44444444-4444-4444-8444-444444444445";
const ANCHOR_ID: &str = "55555555-5555-4555-8555-555555555555";

fn web_scene_clip(scene_path: &str, duration: &str, overrides: Value) -> Value {
    let mut clip = json!({
        "type": "mg",
        "id": CLIP_ID,
        "name": "Hybrid Web Scene",
        "startMicros": "0",
        "durationMicros": duration,
        "shotId": "web-scene",
        "seed": 7,
        "props": {"headline": "Hybrid", "accent": "#5B8CFF"},
        "handoff": {"focusX": 0.5, "focusY": 0.5, "momentum": 0.5},
        "webScene": {"path": scene_path},
        "depthLayer": "behind_subject",
    });
    if !overrides.is_null() {
        clip["overrides"] = overrides;
    }
    clip
}

fn approved_truth(revision: u64) -> (Value, Value, Value) {
    let run = json!({
        "id": RUN_ID,
        "projectId": "11111111-1111-4111-8111-111111111111",
        "backend": "rgba-edge-saliency-v1",
        "algorithmId": "rgba-edge-saliency",
        "algorithmVersion": "1.0.0",
        "backendFingerprint": "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "inputFingerprint": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        "sourceRevision": revision,
        "canvasId": CANVAS_ID,
        "analysisMicros": "0",
        "selection": {"kind": "base"},
        "provenance": {
            "platform": "macos-arm64",
            "environment": {
                "osVersion": "15.8.3",
                "osBuild": "24H241",
                "sdk": "macOS.sdk",
                "hardware": "Apple M4",
                "computeUnit": "cpu"
            }
        },
        "determinism": {
            "status": "deterministic",
            "trials": [
                {"trialId": "t1", "processId": "p1", "payloadHash": "sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"},
                {"trialId": "t2", "processId": "p2", "payloadHash": "sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"},
                {"trialId": "t3", "processId": "p3", "payloadHash": "sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"}
            ],
            "cacheHit": {"payloadHash": "sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc", "matched": true}
        },
        "observations": [{
            "observationId": OBSERVATION_ID,
            "kind": "subject",
            "label": "performer",
            "startMicros": "0",
            "endMicros": "200000",
            "confidence": 0.91,
            "bbox": {"x": 0.1, "y": 0.2, "width": 0.3, "height": 0.4},
            "classification": "semantic"
        }]
    });
    let anchor = json!({
        "id": ANCHOR_ID,
        "kind": "subject",
        "label": "performer (approved)",
        "startMicros": "0",
        "endMicros": "200000",
        "bbox": {"x": 0.1, "y": 0.2, "width": 0.3, "height": 0.4},
        "confidence": 0.91,
        "source": {"runId": RUN_ID, "observationId": OBSERVATION_ID},
        "review": {"status": "approved", "actor": "editor", "overriddenFields": ["label", "bbox"]}
    });
    let event = json!({
        "eventId": "99999999-9999-4999-8999-999999999999",
        "anchorId": ANCHOR_ID,
        "runId": RUN_ID,
        "observationId": OBSERVATION_ID,
        "actor": "editor",
        "expectedRevision": revision - 1,
        "appliedRevision": revision,
        "status": "approved",
        "fields": ["label", "bbox"],
        "before": {
            "label": "performer",
            "startMicros": "0",
            "endMicros": "200000",
            "bbox": {"x": 0.1, "y": 0.2, "width": 0.3, "height": 0.4}
        },
        "after": {
            "label": "performer (approved)",
            "startMicros": "0",
            "endMicros": "200000",
            "bbox": {"x": 0.1, "y": 0.2, "width": 0.3, "height": 0.4}
        },
        "rationale": "reviewed subject bounds"
    });
    (run, anchor, event)
}

fn project_with_clip(clip: Value, with_subject: bool) -> Value {
    let mut project = project(160, 90);
    project["schemaVersion"] = json!("1.3.0");
    project["revision"] = json!(1);
    project["tracks"] = json!([{
        "id": "44444444-4444-4444-8444-444444444445",
        "kind": "mg",
        "name": "MG",
        "muted": false,
        "locked": false,
        "clips": [clip]
    }]);
    if with_subject {
        let (run, anchor, event) = approved_truth(1);
        project["perceptionRuns"] = json!([run]);
        project["semanticAnchors"] = json!([anchor]);
        project["perceptionReviewEvents"] = json!([event]);
    }
    project
}

fn write_scene(root: &ProjectRoot, path: &str, html: &str) -> String {
    let file = root.output(path).unwrap();
    fs::write(&file, html).unwrap();
    format!("sha256:{}", nle_media::digest(html.as_bytes()))
}

/// The positive fixture scene: DOM/CSS drawing driven by `ctx.timeSeconds`,
/// the approved subject box from `ctx.subject.box`, and a `data-nle-id` node
/// targeted by scene overrides.
fn positive_scene_html() -> String {
    r#"<!doctype html>
<html><head><meta charset="utf-8"><style>
html,body{margin:0;padding:0;width:100%;height:100%;background:transparent;overflow:hidden}
#track{position:absolute;left:0;top:20px;width:24px;height:24px;background:#5B8CFF}
#subject-box{position:absolute;left:0;top:0;box-sizing:border-box;border:2px solid #22CC88;display:none}
#title{position:absolute;left:8px;top:66px;color:#FFFFFF;font:12px monospace}
</style></head>
<body>
<div id="track" data-nle-id="track"></div>
<div id="subject-box"></div>
<div id="title" data-nle-id="callout-title">placeholder</div>
<script>
window.nleScene = {
  ready: Promise.resolve(true),
  frame: function (t, ctx) {
    var track = document.getElementById('track');
    track.style.left = Math.round(ctx.timeSeconds * 400) + 'px';
    var box = document.getElementById('subject-box');
    if (ctx.subject && ctx.subject.box) {
      var b = ctx.subject.box;
      box.style.display = 'block';
      box.style.left = Math.round(b.x * ctx.width) + 'px';
      box.style.top = Math.round(b.y * ctx.height) + 'px';
      box.style.width = Math.round(b.width * ctx.width) + 'px';
      box.style.height = Math.round(b.height * ctx.height) + 'px';
    } else {
      box.style.display = 'none';
    }
  }
};
</script>
</body></html>"#
        .to_owned()
}

fn render(
    engine: &RenderEngine,
    clip: &Value,
    with_subject: bool,
) -> nle_media::Result<(WebSceneRenderOutcome, Vec<u8>)> {
    let mut project = project_with_clip(clip.clone(), with_subject);
    if with_subject {
        // A plate-domain run must carry the live plate fingerprint; compute the real
        // expected value for this fixture instead of a placeholder digest.
        project["perceptionRuns"][0]["evidenceDomain"] = json!("plate");
        let probe = engine
            .snapshot(
                nle_core::Editor::new(project.clone()).unwrap().snapshot(),
                None,
            )
            .unwrap();
        let run = project["perceptionRuns"][0].clone();
        let expected = nle_media::perception::recorded_run_plate_input_fingerprint_with_engine(
            engine, &probe, &run,
        )
        .unwrap();
        project["perceptionRuns"][0]["inputFingerprint"] = json!(expected);
    }
    let snapshot = engine
        .snapshot(nle_core::Editor::new(project).unwrap().snapshot(), None)
        .unwrap();
    let canvas = snapshot.canvas.clone();
    let outcome = render_web_scene(engine, &snapshot, clip, &canvas)?;
    let frames = fs::read(engine.root.resolve(&outcome.locator).unwrap()).unwrap();
    Ok((outcome, frames))
}

/// Published (non-staging) entries under `.web-scene`, if the directory exists.
fn published_entries(root: &ProjectRoot) -> Vec<String> {
    let dir = root.path().join(".web-scene");
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort();
    names
}

fn digest_dir_of(locator: &str) -> String {
    locator
        .strip_prefix(".web-scene/")
        .unwrap()
        .strip_suffix("/frames.rgba")
        .unwrap()
        .to_owned()
}

fn assert_nothing_published(root: &ProjectRoot) {
    assert!(
        published_entries(root).is_empty(),
        "a failed render must not leave a published .web-scene entry"
    );
    let staging_exists = fs::read_dir(root.path().join(".web-scene"))
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .any(|entry| entry.file_name().to_string_lossy().starts_with(".staging-"))
        })
        .unwrap_or(false);
    assert!(!staging_exists, "staging directories must be cleaned up");
}

#[test]
fn real_helper_renders_frames_admission_and_repeatable_hashes() {
    let _guard = env_guard();
    use_real_tools();
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let engine = engine_for(&root);
    let html = positive_scene_html();
    let scene_hash = write_scene(&root, "scenes/intro.html", &html);
    let overrides = json!([
        {"target": "scene", "key": "callout-title", "property": "text", "value": "REAL x VIRTUAL"},
        {"target": "scene", "key": "track", "property": "opacity", "value": 0.6}
    ]);
    let clip = web_scene_clip("scenes/intro.html", "100000", overrides.clone());
    let (outcome, frames) = render(&engine, &clip, true).unwrap();

    // Identity
    assert_eq!(outcome.clip_id, CLIP_ID);
    assert_eq!(outcome.canvas_id, CANVAS_ID);
    assert_eq!(outcome.revision, 1);
    assert_eq!(outcome.scene_path, "scenes/intro.html");
    assert_eq!(outcome.scene_sha256, scene_hash);
    assert!(outcome.context_hash.starts_with("sha256:"));
    assert_eq!(outcome.context_hash.len(), 71);
    assert!(outcome.overrides_hash.starts_with("sha256:"));
    assert_eq!(outcome.overrides_hash.len(), 71);
    assert_eq!(outcome.frame_count, 3);
    assert_eq!(outcome.frame_hashes.len(), 3);
    assert_eq!(
        published_entries(&root),
        vec![digest_dir_of(&outcome.locator)]
    );
    assert!(
        outcome.locator.starts_with(".web-scene/") && outcome.locator.ends_with("/frames.rgba")
    );
    assert_eq!(frames.len(), 160 * 90 * 4 * 3);
    let frame_bytes = 160 * 90 * 4;
    for (index, hash) in outcome.frame_hashes.iter().enumerate() {
        let expected = format!(
            "sha256:{}",
            nle_media::digest(&frames[index * frame_bytes..(index + 1) * frame_bytes])
        );
        assert_eq!(*hash, expected, "frame {index} digest mismatch");
    }
    assert_eq!(
        outcome.source_hash,
        nle_media::hash_file(&root.resolve(&outcome.locator).unwrap()).unwrap()
    );

    // Transparent background and real content per frame.
    let corner = &frames[0..4];
    assert_eq!(corner[3], 0, "transparent scene corner must keep alpha 0");
    let subject_border = ((18 + 1) * 160 + 16 + 1) * 4;
    assert!(
        frames[subject_border + 3] > 0,
        "approved subject box must be drawn from ctx.subject.box"
    );
    let first = &frames[0..frame_bytes];
    let second = &frames[frame_bytes..frame_bytes * 2];
    assert_ne!(first, second, "successive frames must differ over time");
    // Admission is complete and self-consistent.
    let admission = &outcome.admission;
    assert_eq!(admission["status"], "pass");
    assert_eq!(admission["algorithm"], "web-scene-admission-v1");
    assert_eq!(
        admission["sampledTimesMicros"],
        json!(["0", "33334", "66667"])
    );
    assert_eq!(admission["orderA"], json!([1, 2, 0]));
    assert_eq!(admission["orderB"], json!([2, 1, 0]));
    let samples = admission["samples"].as_array().unwrap();
    assert_eq!(samples.len(), 3);
    for (index, sample) in samples.iter().enumerate() {
        assert_eq!(sample["frameIndex"], index as u64);
        assert_eq!(sample["equal"], true);
        assert_eq!(sample["sha256A"], outcome.frame_hashes[index]);
        assert_eq!(sample["sha256B"], outcome.frame_hashes[index]);
    }
    for field in [
        "forbiddenApis",
        "blockedRequests",
        "consoleErrors",
        "fontErrors",
        "textOverflows",
    ] {
        assert_eq!(admission[field], json!([]), "{field} must be empty");
    }

    // Key determinants for ingest.
    assert_eq!(outcome.key["shotId"], "web-scene");
    assert_eq!(outcome.key["codec"], "ffv1");
    assert_eq!(outcome.key["sourceHash"], outcome.source_hash.clone());
    assert_eq!(outcome.key["webScene"]["path"], "scenes/intro.html");
    assert_eq!(outcome.key["webScene"]["sha256"], scene_hash);
    assert_eq!(
        outcome.key["webScene"]["contextHash"],
        outcome.context_hash.clone()
    );
    assert_eq!(
        outcome.key["webScene"]["overridesHash"],
        outcome.overrides_hash.clone()
    );
    assert_eq!(outcome.key["overrides"], overrides);
    assert_eq!(outcome.key["durationMicros"], "100000");

    // Result matches the frozen v1.3 RPC schema once the bridge supplies the id.
    assert_eq!(outcome.result["admissionId"], "");
    let mut schema_result = outcome.result.clone();
    schema_result["admissionId"] = json!("00000000-0000-4000-8000-000000000001");
    nle_core::schema::contract(nle_core::schema::Contract::Rpc)
        .definition("WebSceneRenderResult", &schema_result)
        .unwrap();

    // Admission record persisted next to the published frames.
    let digest_dir = digest_dir_of(&outcome.locator);
    let admission_path = root
        .resolve(&format!(".web-scene/{digest_dir}/admission.json"))
        .unwrap();
    let stored: Value = serde_json::from_slice(&fs::read(&admission_path).unwrap()).unwrap();
    assert_eq!(stored["admission"], *admission);
    assert_eq!(stored["key"], outcome.key);
    assert_eq!(stored["sourceHash"], outcome.source_hash.clone());
    assert_eq!(stored["frameHashes"], json!(outcome.frame_hashes));
    assert!(stored.get("timestamp").is_none());
    assert_eq!(published_entries(&root), vec![digest_dir.clone()]);

    // Repeating the identical request reproduces every frame hash byte-for-byte.
    let (repeat, repeat_frames) = render(&engine, &clip, true).unwrap();
    assert_eq!(repeat.frame_hashes, outcome.frame_hashes);
    assert_eq!(repeat.source_hash, outcome.source_hash);
    assert_eq!(repeat.locator, outcome.locator);
    assert_eq!(repeat.context_hash, outcome.context_hash);
    assert_eq!(repeat.overrides_hash, outcome.overrides_hash);
    assert_eq!(repeat.result, outcome.result);
    assert_eq!(repeat_frames, frames);
    assert_eq!(published_entries(&root), vec![digest_dir.clone()]);

    // Overrides reach the DOM: replacing the callout text changes rendered bytes
    // and the override/context identity, under a new published determinant.
    let placeholder_clip = web_scene_clip("scenes/intro.html", "100000", json!([]));
    let (placeholder, _) = render(&engine, &placeholder_clip, true).unwrap();
    assert_ne!(
        outcome.frame_hashes, placeholder.frame_hashes,
        "scene overrides must change rendered bytes"
    );
    assert_ne!(outcome.overrides_hash, placeholder.overrides_hash);
    assert_ne!(outcome.context_hash, placeholder.context_hash);
    assert_eq!(published_entries(&root).len(), 2);
    assert!(published_entries(&root).contains(&digest_dir));
}

fn expect_failure(scene: &str, overrides: Value, project: bool) -> (String, String, Scratch) {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let engine = engine_for(&root);
    write_scene(&root, "scenes/bad.html", scene);
    let clip = web_scene_clip("scenes/bad.html", "100000", overrides);
    let project = project_with_clip(clip.clone(), project);
    let snapshot = engine
        .snapshot(nle_core::Editor::new(project).unwrap().snapshot(), None)
        .unwrap();
    let canvas = snapshot.canvas.clone();
    let error = match render_web_scene(&engine, &snapshot, &clip, &canvas) {
        Ok(_) => panic!("scene must not be admitted"),
        Err(error) => error,
    };
    assert_nothing_published(&root);
    (error.code, error.message, scratch)
}

#[test]
fn nondeterministic_scene_api_fails_admission() {
    let _guard = env_guard();
    use_real_tools();
    let scene = r#"<!doctype html><html><body><div id="noise"></div><script>
window.nleScene = { frame: function (t, ctx) {
  document.getElementById('noise').style.opacity = Math.random();
} };
</script></body></html>"#;
    let (code, message, _scratch) = expect_failure(scene, Value::Null, false);
    assert_eq!(code, "WEB_SCENE_NONDETERMINISTIC", "{message}");
    assert!(message.contains("Math.random"), "{message}");
}

#[test]
fn stateful_cross_order_leak_fails_admission() {
    let _guard = env_guard();
    use_real_tools();
    let scene = r#"<!doctype html><html><body><script>
var counter = 0;
window.nleScene = { frame: function (t, ctx) {
  counter += 1;
  var box = document.createElement('div');
  box.style.cssText = 'position:absolute;left:4px;top:4px;height:8px;background:#FF0000;width:' + (8 + counter * 4) + 'px';
  document.body.appendChild(box);
} };
</script></body></html>"#;
    let (code, message, _scratch) = expect_failure(scene, Value::Null, false);
    assert_eq!(code, "WEB_SCENE_NONDETERMINISTIC", "{message}");
    assert!(message.contains("render order"), "{message}");
}

#[test]
fn external_network_request_is_blocked() {
    let _guard = env_guard();
    use_real_tools();
    let scene = r#"<!doctype html><html><body><img src="https://example.com/x.png"><script>
window.nleScene = { frame: function (t, ctx) {} };
</script></body></html>"#;
    let (code, message, _scratch) = expect_failure(scene, Value::Null, false);
    assert_eq!(code, "WEB_SCENE_NETWORK_BLOCKED", "{message}");
    assert!(message.contains("example.com"), "{message}");
}

#[test]
fn page_script_exception_fails_admission() {
    let _guard = env_guard();
    use_real_tools();
    let scene = r#"<!doctype html><html><body><script>
window.nleScene = { frame: function (t, ctx) {} };
throw new Error('boom');
</script></body></html>"#;
    let (code, message, _scratch) = expect_failure(scene, Value::Null, false);
    assert_eq!(code, "WEB_SCENE_CONSOLE_ERROR", "{message}");
    assert!(message.contains("boom"), "{message}");
}

#[test]
fn text_overflow_beyond_the_viewport_fails_admission() {
    let _guard = env_guard();
    use_real_tools();
    let scene = r#"<!doctype html><html><head><style>
html,body{margin:0;padding:0}
#overflowing{position:absolute;left:150px;top:12px;white-space:nowrap;color:#FFFFFF;font:12px monospace}
</style></head><body>
<div id="overflowing">THIS TEXT RUNS FAR PAST THE VIEWPORT EDGE</div>
<script>window.nleScene = { frame: function (t, ctx) {} };</script>
</body></html>"#;
    let (code, message, _scratch) = expect_failure(scene, Value::Null, false);
    assert_eq!(code, "WEB_SCENE_TEXT_OVERFLOW", "{message}");
    assert!(message.contains("outside viewport"), "{message}");
}

#[test]
fn forbidden_embedded_canvas_fails_admission() {
    let _guard = env_guard();
    use_real_tools();
    let scene = r#"<!doctype html><html><body>
<canvas width="32" height="32"></canvas>
<script>window.nleScene = { frame: function (t, ctx) {} };</script>
</body></html>"#;
    let (code, message, _scratch) = expect_failure(scene, Value::Null, false);
    assert_eq!(code, "WEB_SCENE_UNSUPPORTED_CONTENT", "{message}");
    assert!(message.contains("canvas"), "{message}");
}

#[test]
fn scene_override_without_exactly_one_node_is_rejected() {
    let _guard = env_guard();
    use_real_tools();
    let scene = r#"<!doctype html><html><body><div data-nle-id="dup">a</div><div data-nle-id="dup">b</div><script>
window.nleScene = { frame: function (t, ctx) {} };
</script></body></html>"#;
    let overrides = json!([
        {"target": "scene", "key": "dup", "property": "text", "value": "x"}
    ]);
    let (code, message, _scratch) = expect_failure(scene, overrides, false);
    assert_eq!(code, "WEB_SCENE_OVERRIDE_INVALID", "{message}");
    assert!(message.contains("matched 2"), "{message}");
}

#[test]
fn scene_path_traversal_is_denied_before_any_helper_runs() {
    let _guard = env_guard();
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let engine = engine_for(&root);
    write_scene(&root, "scenes/bad.html", &positive_scene_html());
    fs::write(
        scratch.0.join("outside.html"),
        "<!doctype html><html></html>",
    )
    .unwrap();
    // The snapshot is pinned to a valid clip; the tampered clip value reaches
    // render_web_scene directly, exactly like an unvalidated bridge argument.
    let good_clip = web_scene_clip("scenes/bad.html", "100000", Value::Null);
    let project = project_with_clip(good_clip, false);
    let snapshot = engine
        .snapshot(nle_core::Editor::new(project).unwrap().snapshot(), None)
        .unwrap();
    let canvas = snapshot.canvas.clone();
    for path in [
        "../outside.html",
        "scenes/../../outside.html",
        "/abs/scene.html",
        "scenes/scene.txt",
        "scenes\\bad.html",
        "scenes/./bad.html",
    ] {
        let clip = web_scene_clip(path, "100000", Value::Null);
        let error = match render_web_scene(&engine, &snapshot, &clip, &canvas) {
            Ok(_) => panic!("path {path} must be denied"),
            Err(error) => error,
        };
        assert_eq!(
            error.code, "WEB_SCENE_PATH_DENIED",
            "{path}: {}",
            error.message
        );
        assert!(
            !root.path().join(".web-scene").exists(),
            "no staging may be created for a denied path"
        );
    }
    // A symlink inside the project that points outside is rejected as well.
    std::os::unix::fs::symlink(
        scratch.0.join("outside.html"),
        scratch.0.join("scenes/escape.html"),
    )
    .unwrap();
    let symlink_clip = web_scene_clip("scenes/escape.html", "100000", Value::Null);
    let error = render_web_scene(&engine, &snapshot, &symlink_clip, &canvas).unwrap_err();
    assert_eq!(error.code, "WEB_SCENE_PATH_DENIED", "{}", error.message);
    assert!(!root.path().join(".web-scene").exists());
}

#[test]
fn missing_scene_file_is_denied() {
    let _guard = env_guard();
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let engine = engine_for(&root);
    let clip = web_scene_clip("scenes/absent.html", "100000", Value::Null);
    let project = project_with_clip(clip.clone(), false);
    let snapshot = engine
        .snapshot(nle_core::Editor::new(project).unwrap().snapshot(), None)
        .unwrap();
    let canvas = snapshot.canvas.clone();
    let error = render_web_scene(&engine, &snapshot, &clip, &canvas).unwrap_err();
    assert_eq!(error.code, "WEB_SCENE_PATH_DENIED", "{}", error.message);
    assert_nothing_published(&root);
}

#[test]
fn missing_browser_reports_unavailable() {
    let _guard = env_guard();
    std::env::set_var("NEXT_NLE_CHROME", "/nonexistent/next-nle-chrome");
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let engine = engine_for(&root);
    write_scene(&root, "scenes/intro.html", &positive_scene_html());
    let clip = web_scene_clip("scenes/intro.html", "100000", Value::Null);
    let project = project_with_clip(clip.clone(), false);
    let snapshot = engine
        .snapshot(nle_core::Editor::new(project).unwrap().snapshot(), None)
        .unwrap();
    let canvas = snapshot.canvas.clone();
    let error = render_web_scene(&engine, &snapshot, &clip, &canvas).unwrap_err();
    assert_eq!(error.code, "WEB_SCENE_UNAVAILABLE", "{}", error.message);
    assert_nothing_published(&root);
}

fn write_fake_helper(scratch: &Scratch, name: &str, body: &str) -> String {
    let path = scratch.0.join(name);
    fs::write(&path, body).unwrap();
    path.to_str().unwrap().to_owned()
}

#[test]
fn invalid_helper_json_is_rejected_and_staging_cleaned() {
    let _guard = env_guard();
    let scratch = Scratch::new();
    let helper = write_fake_helper(
        &scratch,
        "bad-json.mjs",
        "process.stdout.write('not json');\n",
    );
    std::env::set_var("NLE_WEB_SCENE_RENDERER", helper);
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let engine = engine_for(&root);
    write_scene(&root, "scenes/intro.html", &positive_scene_html());
    let clip = web_scene_clip("scenes/intro.html", "100000", Value::Null);
    let project = project_with_clip(clip.clone(), false);
    let snapshot = engine
        .snapshot(nle_core::Editor::new(project).unwrap().snapshot(), None)
        .unwrap();
    let canvas = snapshot.canvas.clone();
    let error = render_web_scene(&engine, &snapshot, &clip, &canvas).unwrap_err();
    assert_eq!(error.code, "WEB_SCENE_FAILED", "{}", error.message);
    assert!(error.message.contains("invalid JSON"), "{}", error.message);
    assert_nothing_published(&root);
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
    std::env::set_var("NLE_WEB_SCENE_RENDERER", helper);
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let engine = engine_for(&root);
    write_scene(&root, "scenes/intro.html", &positive_scene_html());
    let clip = web_scene_clip("scenes/intro.html", "100000", Value::Null);
    let project = project_with_clip(clip.clone(), false);
    let snapshot = engine
        .snapshot(nle_core::Editor::new(project).unwrap().snapshot(), None)
        .unwrap();
    let canvas = snapshot.canvas.clone();
    let error = render_web_scene(&engine, &snapshot, &clip, &canvas).unwrap_err();
    assert_eq!(error.code, "WEB_SCENE_FAILED", "{}", error.message);
    assert!(error.message.contains("budget"), "{}", error.message);
    assert_nothing_published(&root);
}

#[test]
fn behind_subject_opaque_background_is_rejected() {
    let _guard = env_guard();
    use_real_tools();
    let scene = r#"<!doctype html><html><head><style>
html,body{margin:0;padding:0;width:100%;height:100%;background:#000000}
</style></head><body><script>
window.nleScene = { frame: function (t, ctx) {} };
</script></body></html>"#;
    let (code, message, _scratch) = expect_failure(scene, Value::Null, false);
    assert_eq!(code, "BEHIND_SUBJECT_OPAQUE_BACKGROUND", "{message}");
    assert!(message.contains("behind_subject"), "{message}");
}

#[test]
fn behind_subject_transparent_background_with_text_is_admitted() {
    let _guard = env_guard();
    use_real_tools();
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let engine = engine_for(&root);
    let scene = r#"<!doctype html><html><head><style>
html,body{margin:0;padding:0;width:100%;height:100%;background:transparent;overflow:hidden}
#title{position:absolute;left:8px;top:8px;color:#FFFFFF;font:12px monospace}
</style></head><body>
<div id="title">BEHIND TEXT</div>
<script>window.nleScene = { frame: function (t, ctx) {} };</script>
</body></html>"#;
    write_scene(&root, "scenes/transparent.html", scene);
    let clip = web_scene_clip("scenes/transparent.html", "100000", Value::Null);
    let (outcome, frames) = render(&engine, &clip, false).unwrap();
    assert_eq!(outcome.admission["status"], "pass");
    assert_eq!(
        frames[3], 0,
        "transparent behind_subject background must keep alpha 0"
    );
    assert!(
        frames.chunks_exact(4).any(|pixel| pixel[3] >= 240),
        "transparent scene text must keep opaque foreground glyph pixels"
    );
}
