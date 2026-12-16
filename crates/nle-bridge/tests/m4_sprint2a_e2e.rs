//! M4 Sprint 2A real-material hybrid sample (ignored by default; run with `--ignored`).
//!
//! Uses the real-person fixture under `target/m4-sprint1/e2e/media/` to prove:
//! plate-domain Vision window run → explicit anchor approval → Custom Web Scene
//! `window.nleScene.frame(t, ctx)` rendered under the offline sandbox with overrides →
//! `media.cache.ingest` (admission token) → `RenderEngine::render_layers` behind_subject
//! compositing → preview PNG / waveform contact sheet / FFV1 export / frame-hash parity,
//! plus four Web Scene negative admission logs.
use nle_bridge::{request, Service, ToolTier};
use nle_media::{MediaConfig, ProjectRoot};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

const CANVAS: &str = "22222222-2222-4222-8222-222222222221";
const CANVAS_VERTICAL: &str = "22222222-2222-4222-8222-222222222222";
const TRACK_V1: &str = "44444444-4444-4444-8444-444444444441";
const TRACK_A1: &str = "44444444-4444-4444-8444-444444444442";
const TRACK_MG: &str = "44444444-4444-4444-8444-444444444443";
const FOOTAGE_CLIP: &str = "55555555-5555-4555-8555-555555555551";
const AUDIO_CLIP: &str = "55555555-5555-4555-8555-555555555552";
const WEB_CLIP: &str = "55555555-5555-4555-8555-555555555560";
const ANCHOR_A: &str = "66666666-6666-4666-8666-6666666666a1";
const ANCHOR_B: &str = "66666666-6666-4666-8666-6666666666a2";

const SCENE_HTML: &str = r#"<!doctype html>
<html><head><meta charset="utf-8"><style>
html,body{margin:0;padding:0;width:100%;height:100%;background:transparent;overflow:hidden}
#title{position:absolute;font-family:Arial,Helvetica,sans-serif;font-weight:800;color:#F5F7FA;letter-spacing:.02em;white-space:nowrap;line-height:1.3;text-shadow:0 6px 24px rgba(0,0,0,.35)}
#callout{position:absolute;box-sizing:border-box;border:6px solid #5B8CFF;border-radius:16px;background:rgba(91,140,255,.10)}
#callout-label{position:absolute;font-family:Arial,Helvetica,sans-serif;font-weight:700;color:#0E1117;background:#5B8CFF;border-radius:999px;white-space:nowrap}
#eyebrow{position:absolute;font-family:Arial,Helvetica,sans-serif;font-weight:700;color:#9FB4D8;letter-spacing:.14em;white-space:nowrap}
</style></head><body>
<div id="eyebrow" data-nle-id="eyebrow">HYBRID DIRECTOR · M4 SPRINT 2A</div>
<div id="title" data-nle-id="title">REAL × VIRTUAL</div>
<div id="callout" data-nle-id="callout"></div>
<div id="callout-label" data-nle-id="callout-label">TRACKING</div>
<script>
window.nleScene = {
  frame(t, ctx) {
    const W = ctx.width, H = ctx.height;
    const safe = ctx.safeRect;
    const title = document.getElementById('title');
    title.style.fontSize = Math.round(W * 0.082) + 'px';
    title.style.left = Math.round(safe.x + W * 0.01) + 'px';
    title.style.top = Math.round(safe.y + H * 0.12) + 'px';
    title.style.opacity = String(Math.min(1, 0.35 + t * 2.2));
    const eyebrow = document.getElementById('eyebrow');
    eyebrow.style.fontSize = Math.round(W * 0.018) + 'px';
    eyebrow.style.left = Math.round(safe.x + W * 0.012) + 'px';
    eyebrow.style.top = Math.round(safe.y + H * 0.06) + 'px';
    const box = document.getElementById('callout');
    const label = document.getElementById('callout-label');
    if (ctx.subject && ctx.subject.box) {
      const b = ctx.subject.box;
      const pad = Math.round(W * 0.012);
      const x = Math.round(b.x * W - pad);
      const y = Math.round(b.y * H - pad);
      const w = Math.round(b.width * W + pad * 2);
      const h = Math.round(b.height * H + pad * 2);
      box.style.display = 'block';
      box.style.left = x + 'px';
      box.style.top = y + 'px';
      box.style.width = w + 'px';
      box.style.height = h + 'px';
      label.style.display = 'block';
      label.style.fontSize = Math.round(W * 0.022) + 'px';
      label.style.padding = Math.round(W * 0.008) + 'px ' + Math.round(W * 0.018) + 'px';
      label.style.left = Math.max(safe.x, x) + 'px';
      label.style.top = Math.max(safe.y, y - Math.round(W * 0.05)) + 'px';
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

fn sha256_file(path: &Path) -> String {
    nle_media::hash_file(path).unwrap()
}

fn write_negative_scene(root: &Path, name: &str, body: &str) -> String {
    let rel = format!("scenes/{name}.html");
    std::fs::write(root.join(&rel), body).unwrap();
    rel
}

#[test]
#[ignore = "requires real ffmpeg, Apple Vision helper, Node and Chrome; run explicitly"]
fn m4_sprint2a_real_webscene_hybrid_sample() {
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let evidence_root = workspace.join("target/m4-sprint2a");
    let root = evidence_root.join("e2e-root");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("media")).unwrap();
    std::fs::create_dir_all(root.join("scenes")).unwrap();
    std::fs::create_dir_all(evidence_root.join("negative")).unwrap();

    let human = workspace.join("target/m4-sprint1/e2e/media/human-16x9.mp4");
    let tone = workspace.join("target/m4-sprint1/e2e/media/tone-48k.wav");
    assert!(
        human.is_file(),
        "real-person fixture missing: {}",
        human.display()
    );
    assert!(tone.is_file(), "audio fixture missing: {}", tone.display());
    std::fs::copy(&human, root.join("media/human-16x9.mp4")).unwrap();
    std::fs::copy(&tone, root.join("media/tone-48k.wav")).unwrap();
    std::fs::write(root.join("scenes/hybrid-callout.html"), SCENE_HTML).unwrap();

    // Real Apple Vision helper (packaged resource built by scripts/build-vision-helper.sh).
    let helper = workspace.join("apps/desktop/src-tauri/resources/nle-vision-helper");
    if helper.is_file() {
        std::env::set_var("NLE_VISION_HELPER", &helper);
    }

    let human_hash = sha256_file(&root.join("media/human-16x9.mp4"));
    let tone_hash = sha256_file(&root.join("media/tone-48k.wav"));
    let project = json!({
        "schemaVersion": "1.3.0",
        "id": "11111111-1111-4111-8111-11111111112a",
        "name": "M4 Sprint 2A real hybrid sample",
        "revision": 0,
        "createdAt": "2026-12-16T00:00:00Z",
        "updatedAt": "2026-12-16T00:00:00Z",
        "timebase": {"unit": "microsecond", "fps": {"numerator": 30, "denominator": 1}},
        "canvases": [
            {"id": CANVAS, "aspectRatio": "16:9", "width": 1920, "height": 1080,
             "safeArea": {"top": 0.05, "right": 0.05, "bottom": 0.05, "left": 0.05}},
            {"id": CANVAS_VERTICAL, "aspectRatio": "9:16", "width": 1080, "height": 1920,
             "safeArea": {"top": 0.05, "right": 0.05, "bottom": 0.05, "left": 0.05}}
        ],
        "assets": [
            {"id": "33333333-3333-4333-8333-333333333331", "kind": "footage",
             "relativePath": "media/human-16x9.mp4", "contentHash": human_hash},
            {"id": "33333333-3333-4333-8333-333333333332", "kind": "audio",
             "relativePath": "media/tone-48k.wav", "contentHash": tone_hash}
        ],
        "tracks": [
            {"id": TRACK_V1, "kind": "video", "name": "V1 real-person", "muted": false, "locked": false,
             "clips": [{"type": "footage", "id": FOOTAGE_CLIP, "name": "human 16x9",
                        "startMicros": "0", "durationMicros": "8500000", "sourceInMicros": "0",
                        "assetId": "33333333-3333-4333-8333-333333333331",
                        "playbackRate": {"numerator": 1, "denominator": 1}}]},
            {"id": TRACK_A1, "kind": "audio", "name": "A1 tone", "muted": false, "locked": false,
             "clips": [{"type": "audio", "id": AUDIO_CLIP, "name": "tone",
                        "startMicros": "0", "durationMicros": "8500000", "sourceInMicros": "0",
                        "assetId": "33333333-3333-4333-8333-333333333332", "gainDb": 0}]},
            {"id": TRACK_MG, "kind": "mg", "name": "Hybrid Web Scene", "muted": false, "locked": false,
             "clips": []}
        ],
        "semanticAnchors": [],
        "cueToSfx": [],
        "variants": []
    });
    std::fs::write(
        root.join("project.json"),
        serde_json::to_vec_pretty(&project).unwrap(),
    )
    .unwrap();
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

    // 1. Plate-domain Apple Vision window runs + explicit approval (two contiguous windows).
    let mut revision = 0u64;
    let frame_duration = frame_duration_ceil(30, 1);
    let windows = [
        (
            "1000000",
            ANCHOR_A,
            "99999999-9999-4999-8999-9999999999a1",
            "99999999-9999-4999-8999-9999999999b1",
        ),
        (
            "1100000",
            ANCHOR_B,
            "99999999-9999-4999-8999-9999999999a2",
            "99999999-9999-4999-8999-9999999999b2",
        ),
    ];
    for (index, (start, anchor_id, cmd_propose, cmd_review)) in windows.iter().enumerate() {
        let start_i = start.parse::<i64>().unwrap();
        let times = vec![
            start_i.to_string(),
            (start_i + frame_duration).to_string(),
            (start_i + 2 * frame_duration).to_string(),
        ];
        let analyzed = call(
            &service,
            "perception.runs.analyze",
            json!({
                "expectedRevision": revision,
                "analysisMicros": start,
                "windowTimesMicros": times,
                "canvasId": CANVAS,
                "backend": "apple-vision",
                "selection": {"kind": "base"},
                "evidenceDomain": "plate"
            }),
        );
        assert!(
            analyzed.get("error").is_none(),
            "analyze {index} failed: {analyzed}"
        );
        let run = analyzed["result"]["run"].clone();
        let handle = analyzed["result"]["runHandle"].as_str().unwrap().to_owned();
        assert_eq!(run["evidenceDomain"], "plate");
        let observation = run["observations"]
            .as_array()
            .and_then(|o| o.iter().find(|o| o["classification"] == "semantic"))
            .cloned()
            .unwrap_or_else(|| panic!("no semantic observation in run {index}: {run}"));
        let observation_id = observation["observationId"].as_str().unwrap().to_owned();
        let recorded = apply(
            &service,
            if index == 0 { cmd_propose } else { cmd_review },
            revision,
            json!({"type": "transaction.apply", "mode": "all_or_nothing", "commands": [
                {"type": "perception.runs.record", "run": run, "runHandle": handle},
                {"type": "anchors.propose", "runId": run["id"], "observationId": observation_id,
                 "actor": "editor", "anchorId": anchor_id},
                {"type": "anchors.review", "anchorId": anchor_id, "actor": "editor",
                 "status": "approved", "rationale": "explicitly approved plate-domain subject"}
            ]}),
        );
        assert!(
            recorded.get("error").is_none(),
            "record/review {index} failed: {recorded}"
        );
        revision = recorded["result"]["revision"].as_u64().unwrap();
    }

    // 2. Insert the Custom Web Scene behind_subject clip (structured overrides included).
    let inserted = apply(
        &service,
        "99999999-9999-4999-8999-9999999999c1",
        revision,
        json!({"type": "timeline.insert_clip", "trackId": TRACK_MG, "clip": {
            "type": "mg",
            "id": WEB_CLIP,
            "name": "Hybrid Web Scene Callout",
            "startMicros": "1000000",
            "durationMicros": "200000",
            "shotId": "web-scene",
            "seed": 7,
            "depthLayer": "behind_subject",
            "props": {"palette": "ink"},
            "handoff": {"focusX": 0.5, "focusY": 0.5, "momentum": 0.5},
            "webScene": {"path": "scenes/hybrid-callout.html"},
            "overrides": [
                {"target": "scene", "key": "callout-label", "property": "text", "value": "TRACKING · 锁定"},
                {"target": "scene", "key": "title", "property": "color", "value": "#FFE08A"}
            ]
        }}),
    );
    assert!(inserted.get("error").is_none(), "insert failed: {inserted}");
    revision = inserted["result"]["revision"].as_u64().unwrap();

    // 3. Sandbox render + admission + ingest for the 16:9 canvas.
    let rendered = call(
        &service,
        "motion.webscene.render",
        json!({"clipId": WEB_CLIP, "canvasId": CANVAS, "expectedRevision": revision}),
    );
    assert!(
        rendered.get("error").is_none(),
        "webscene.render failed: {rendered}"
    );
    let render_result = rendered["result"].clone();
    assert_eq!(render_result["admission"]["status"], "pass");
    assert_eq!(
        render_result["admission"]["samples"]
            .as_array()
            .unwrap()
            .len(),
        6
    );
    assert_eq!(render_result["frameCount"], 6);
    std::fs::write(
        evidence_root.join("webscene-render-result.json"),
        serde_json::to_vec_pretty(&render_result).unwrap(),
    )
    .unwrap();

    let ingested = call(
        &service,
        "media.cache.ingest",
        json!({
            "clipId": WEB_CLIP,
            "key": render_result["key"],
            "locator": render_result["locator"],
            "expectedRevision": revision,
            "video": false,
            "admissionId": render_result["admissionId"]
        }),
    );
    assert!(ingested.get("error").is_none(), "ingest failed: {ingested}");

    // 4. Shared render path: preview frame, waveform contact sheet, FFV1 export, parity.
    let engine = service.engine().unwrap();
    let snapshot = engine
        .snapshot(service.project_snapshot(None).unwrap(), Some(CANVAS))
        .unwrap();
    let preview_time = 1_000_000i64;
    let preview = engine.render_frame(&snapshot, preview_time).unwrap();
    let preview_hash = preview.hash();
    engine
        .write_png(&preview, "preview-behind-webscene.png")
        .unwrap();
    std::fs::copy(
        root.join("preview-behind-webscene.png"),
        evidence_root.join("preview-behind-webscene.png"),
    )
    .unwrap();

    let exported = engine
        .export_lossless(
            &snapshot,
            "sample-hybrid-webscene.mkv",
            1_000_000,
            1_200_000,
        )
        .unwrap();
    std::fs::copy(
        root.join("sample-hybrid-webscene.mkv"),
        evidence_root.join("sample-hybrid-webscene.mkv"),
    )
    .unwrap();
    let export_hashes: Vec<String> = exported["frameHashes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(export_hashes.len(), 6);
    assert_eq!(
        export_hashes[0], preview_hash,
        "preview must equal FFV1 frame 0"
    );

    let decoded = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-i",
            "sample-hybrid-webscene.mkv",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(
        decoded.status.success(),
        "ffmpeg decode failed: {:?}",
        decoded.status
    );
    let frame_bytes = 1920 * 1080 * 4usize;
    let mut decoded_hashes = Vec::new();
    for chunk in decoded.stdout.chunks_exact(frame_bytes) {
        decoded_hashes.push(format!("sha256:{}", nle_media::digest(chunk)));
    }
    assert_eq!(decoded_hashes.len(), 6);
    assert_eq!(
        decoded_hashes, export_hashes,
        "decoded FFV1 hashes must match export"
    );
    let parity = json!({
        "previewHash": preview_hash,
        "exportFrameHashes": export_hashes,
        "decodedFrameHashes": decoded_hashes,
        "previewEqualsDecodedFrame0": decoded_hashes[0] == preview_hash,
        "frameHashParity": decoded_hashes == export_hashes,
        "frameCount": decoded_hashes.len(),
        "canvasId": CANVAS,
        "clipId": WEB_CLIP,
        "revision": revision,
        "sampleRangeMicros": ["1000000", "1200000"]
    });
    std::fs::write(
        evidence_root.join("parity-receipt.json"),
        serde_json::to_vec_pretty(&parity).unwrap(),
    )
    .unwrap();

    let captured = call(
        &service,
        "motion.preview.window",
        json!({
            "clipId": WEB_CLIP,
            "timesMicros": ["1000000", "1033334", "1066668"],
            "columns": 3,
            "thumbnailWidth": 320,
            "canvasId": CANVAS,
            "expectedRevision": revision,
            "waveform": true
        }),
    );
    assert!(
        captured.get("error").is_none(),
        "capture failed: {captured}"
    );
    let sheet_path = captured["result"]["contactSheets"][0]["path"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        captured["result"]["motionWindows"][0]["waveform"]["hasAudio"],
        true
    );
    std::fs::copy(
        root.join(&sheet_path),
        evidence_root.join("contact-sheet-waveform.png"),
    )
    .unwrap();
    std::fs::write(
        evidence_root.join("capture-waveform-result.json"),
        serde_json::to_vec_pretty(&captured["result"]).unwrap(),
    )
    .unwrap();

    // 5. Four Web Scene negative admission classes (raw RPC responses logged).
    let negatives = [
        ("nondeterministic", "WEB_SCENE_NONDETERMINISTIC",
         "<!doctype html><html><body style='margin:0'><div id='x'></div><script>window.nleScene={frame(t,ctx){window.__n=(window.__n||0)+1;document.getElementById('x').textContent='frame '+window.__n;document.getElementById('x').style.cssText='position:absolute;left:10px;top:10px;color:#fff;font-size:24px';}};</script></body></html>"),
        ("network", "WEB_SCENE_NETWORK_BLOCKED",
         "<!doctype html><html><body style='margin:0'><img src='https://example.com/exfil.png'><script>window.nleScene={frame(t,ctx){}};</script></body></html>"),
        ("script_error", "WEB_SCENE_CONSOLE_ERROR",
         "<!doctype html><html><body style='margin:0'><script>window.nleScene={frame(t,ctx){}}; throw new Error('scene boom');</script></body></html>"),
        ("text_overflow", "WEB_SCENE_TEXT_OVERFLOW",
         "<!doctype html><html><body style='margin:0'><div style='position:absolute;left:0;top:0;width:24px;height:12px;overflow:hidden;font:700 96px Arial;color:#fff'>OVERFLOWING TEXT</div><script>window.nleScene={frame(t,ctx){}};</script></body></html>"),
    ];
    let mut negative_clips = Vec::new();
    for (index, (name, _, html)) in negatives.iter().enumerate() {
        let rel = write_negative_scene(&root, &format!("neg-{name}"), html);
        let clip_id = format!("55555555-5555-4555-8555-5555555556{:02}", index);
        negative_clips.push((name, clip_id.clone(), rel));
    }
    let mut commands = vec![json!({"type": "project.patch", "patch": {"operations": [
        {"op": "add", "path": "/tracks/-", "value": {
            "id": "44444444-4444-4444-8444-44444444444f", "kind": "mg", "name": "Negative probes",
            "muted": false, "locked": false, "clips": []
        }}
    ]}})];
    for (index, (name, clip_id, rel)) in negative_clips.iter().enumerate() {
        commands.push(json!({"type": "timeline.insert_clip", "trackId": "44444444-4444-4444-8444-44444444444f", "clip": {
            "type": "mg", "id": clip_id, "name": format!("neg {name}"),
            "startMicros": (2_000_000 + index as i64 * 1_000_000).to_string(),
            "durationMicros": "100000", "shotId": "web-scene", "seed": 1,
            "props": {}, "handoff": {"focusX": 0.5, "focusY": 0.5, "momentum": 0.5},
            "webScene": {"path": rel}
        }}));
    }
    let negative_cmd = apply(
        &service,
        "99999999-9999-4999-8999-9999999999c2",
        revision,
        json!({"type": "transaction.apply", "mode": "all_or_nothing", "commands": commands}),
    );
    assert!(
        negative_cmd.get("error").is_none(),
        "negative insert failed: {negative_cmd}"
    );
    revision = negative_cmd["result"]["revision"].as_u64().unwrap();
    for (name, clip_id, rel) in &negative_clips {
        let expected_code = negatives.iter().find(|(n, _, _)| n == *name).unwrap().1;
        let response = call(
            &service,
            "motion.webscene.render",
            json!({"clipId": clip_id, "canvasId": CANVAS, "expectedRevision": revision}),
        );
        let raw = json!({
            "name": name,
            "scenePath": rel,
            "clipId": clip_id,
            "request": {"method": "motion.webscene.render", "contractVersion": "1.3.0",
                        "params": {"clipId": clip_id, "canvasId": CANVAS, "expectedRevision": revision}},
            "response": response
        });
        std::fs::write(
            evidence_root.join(format!("negative/{name}.json")),
            serde_json::to_vec_pretty(&raw).unwrap(),
        )
        .unwrap();
        let message = response["error"]["message"].as_str().unwrap_or("");
        let code = response["error"]["data"]["commandError"]["code"]
            .as_str()
            .unwrap_or("");
        assert!(
            response.get("result").is_none(),
            "negative {name} must be rejected: {response}"
        );
        assert!(
            code == expected_code || message.contains(expected_code),
            "negative {name}: expected {expected_code}, got code={code} message={message}"
        );
    }

    println!(
        "M4 Sprint 2A sample complete: preview={} frames={} sheet={}",
        preview_hash,
        export_hashes.len(),
        sheet_path
    );
}
