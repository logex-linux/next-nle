//! M5 Sprint 2 — film color grade admission and Web Scene v2 identity/budget checks.

use nle_core::Editor;
use nle_media::color_grade::resolve_color_grade;
use nle_media::mg::{MgCache, MgKey};
use nle_media::render::plate_picture_determinant;
use nle_media::web_scene::{expected_web_scene_identity, render_web_scene};
use nle_media::{digest, Ffmpeg, Frame, MediaConfig, ProjectRoot, RenderEngine};
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

const CLIP_ID: &str = "55555555-5555-4555-8555-555555555556";
const TRACK_ID: &str = "44444444-4444-4444-8444-444444444445";

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nle-m5-sprint2-{}-{}",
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

fn engine(root: &ProjectRoot) -> RenderEngine {
    RenderEngine::new(
        root.clone(),
        Ffmpeg::discover(MediaConfig {
            ffmpeg: Some(std::env::current_exe().unwrap()),
            ..MediaConfig::default()
        })
        .unwrap(),
        1024 * 1024,
    )
}

fn base_project(width: u32, height: u32) -> Value {
    let mut project: Value = serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project.valid.json"
    ))
    .unwrap();
    for key in ["assets", "semanticAnchors", "cueToSfx", "variants"] {
        project[key] = json!([]);
    }
    project["schemaVersion"] = json!("1.3.0");
    project["revision"] = json!(1);
    project["canvases"] = json!([project["canvases"][0].clone()]);
    project["canvases"][0]["width"] = json!(width);
    project["canvases"][0]["height"] = json!(height);
    project["timebase"]["fps"] = json!({"numerator": 30, "denominator": 1});
    project["tracks"] = json!([]);
    project
}

fn mg_key(project: &Value) -> MgKey {
    MgKey {
        shot_id: "color-grade-shot".into(),
        source_hash: format!("sha256:{}", digest(b"color-grade-source")),
        props: json!({}),
        viewport: project["canvases"][0].clone(),
        seed: 7,
        handoff_in: json!({}),
        handoff_out: json!({}),
        codec: "ffv1".into(),
        fps: project["timebase"]["fps"].clone(),
        duration_micros: None,
        overrides: None,
        web_scene: None,
    }
}

fn mg_project(grade: Option<Value>) -> (Value, MgKey) {
    let mut project = base_project(16, 9);
    let key = mg_key(&project);
    project["tracks"] = json!([{
        "id": TRACK_ID,
        "kind": "mg",
        "name": "MG",
        "muted": false,
        "locked": false,
        "clips": [{
            "type": "mg",
            "id": CLIP_ID,
            "name": "Solid MG",
            "startMicros": "0",
            "durationMicros": "1000000",
            "shotId": key.shot_id.clone(),
            "seed": key.seed,
            "props": key.props.clone(),
            "handoff": key.handoff_in.clone()
        }]
    }]);
    if let Some(grade) = grade {
        project["colorGrade"] = grade;
    }
    (project, key)
}

fn bind_solid_mg(engine: &RenderEngine, root: &ProjectRoot, key: &MgKey) {
    let frame_count = 30_u64;
    let rgba = vec![180_u8; 16 * 9 * 4]
        .chunks_exact_mut(4)
        .flat_map(|_| [180_u8, 120, 60, 255])
        .collect::<Vec<_>>();
    let frame = Frame::new(16, 9, rgba).unwrap();
    let raw = frame.rgba.repeat(frame_count as usize);
    let hash = key.hash().unwrap();
    let relative = format!(".mg-cache/{hash}.rgba");
    fs::write(root.output(&relative).unwrap(), &raw).unwrap();
    let cache = MgCache {
        key: hash.clone(),
        determinants: key.clone(),
        frame_count,
        relative_path: relative,
        encoded_relative_path: format!(".mg-cache/{hash}.mkv"),
        encoded_codec: "ffv1".into(),
        raw_bytes: raw.len() as u64,
        encoded_bytes: 1,
        frame_hashes: vec![frame.hash(); frame_count as usize],
        fallbacks: Vec::new(),
        codec_validation: json!({}),
    };
    engine.bind_mg(CLIP_ID.to_owned(), cache);
}

fn snapshot(engine: &RenderEngine, project: Value) -> nle_media::RenderSnapshot {
    engine
        .snapshot(Editor::new(project).unwrap().snapshot(), None)
        .unwrap()
}

fn command(revision: u64, body: Value) -> Value {
    json!({
        "commandId": format!("aaaaaaaa-aaaa-4aaa-8aaa-{revision:012x}"),
        "expectedRevision": revision,
        "body": body
    })
}

fn web_scene_clip(web_scene: Value, duration_micros: &str) -> Value {
    json!({
        "type": "mg",
        "id": CLIP_ID,
        "name": "Web Scene",
        "startMicros": "0",
        "durationMicros": duration_micros,
        "shotId": "web-scene",
        "seed": 7,
        "props": {"headline": "Grade"},
        "handoff": {},
        "webScene": web_scene
    })
}

#[test]
fn color_grade_disabled_is_byte_identical() {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let engine = engine(&root);
    let (ungraded, key) = mg_project(None);
    bind_solid_mg(&engine, &root, &key);
    let ungraded_snapshot = snapshot(&engine, ungraded);

    let (disabled, _) = mg_project(Some(json!({"enabled": false, "preset": "kodak_2383"})));
    let disabled_snapshot = snapshot(&engine, disabled);

    assert_eq!(
        ungraded_snapshot.picture_determinant, disabled_snapshot.picture_determinant,
        "a disabled grade must not enter the picture identity"
    );
    assert_eq!(
        engine.render_frame(&ungraded_snapshot, 0).unwrap().hash(),
        engine.render_frame(&disabled_snapshot, 0).unwrap().hash(),
        "a disabled grade must leave rendered bytes unchanged"
    );
}

#[test]
fn color_grade_single_path_deterministic_and_plate_invariant() {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let engine = engine(&root);
    let (ungraded, key) = mg_project(None);
    bind_solid_mg(&engine, &root, &key);
    let ungraded_snapshot = snapshot(&engine, ungraded);

    let (graded, _) = mg_project(Some(json!({"enabled": true, "preset": "cine_warm"})));
    let graded_snapshot = snapshot(&engine, graded);

    let first = engine.render_frame(&graded_snapshot, 0).unwrap();
    let second = engine.render_frame(&graded_snapshot, 0).unwrap();
    assert_eq!(first.hash(), second.hash());
    assert_ne!(
        first.hash(),
        engine.render_frame(&ungraded_snapshot, 0).unwrap().hash()
    );

    assert_eq!(
        engine.plate_frame(&graded_snapshot, 0).unwrap().hash(),
        engine.plate_frame(&ungraded_snapshot, 0).unwrap().hash(),
        "a color grade never changes the live-action plate frame"
    );
    assert_eq!(
        plate_picture_determinant(&graded_snapshot).unwrap(),
        plate_picture_determinant(&ungraded_snapshot).unwrap(),
        "a color grade never changes the plate determinant"
    );
}

#[test]
fn color_grade_explicit_zero_overrides_preset() {
    let grade = resolve_color_grade(&json!({
        "enabled": true,
        "preset": "cine_warm",
        "grain": 0,
        "vignette": 0
    }))
    .unwrap()
    .unwrap();
    assert_eq!(grade.grain, 0.0);
    assert_eq!(grade.vignette, 0.0);
    assert_eq!(grade.temperature, 15.0);
    assert_eq!(grade.contrast, 10.0);
}

#[test]
fn timeline_set_color_grade_undo_redo() {
    let mut project = base_project(16, 9);
    project["revision"] = json!(0);
    let mut editor = Editor::new(project).unwrap();

    editor
        .apply(command(
            0,
            json!({
                "type": "timeline.set_color_grade",
                "colorGrade": {"enabled": true, "preset": "teal_orange"}
            }),
        ))
        .unwrap();
    assert_eq!(editor.project()["colorGrade"]["preset"], "teal_orange");

    editor
        .apply(command(1, json!({"type": "history.undo"})))
        .unwrap();
    assert!(editor.project().get("colorGrade").is_none());

    editor
        .apply(command(2, json!({"type": "history.redo"})))
        .unwrap();
    assert_eq!(editor.project()["colorGrade"]["preset"], "teal_orange");
}

#[test]
fn web_scene_v2_context_hash_and_budget_limit() {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let engine = engine(&root);
    fs::write(
        root.output("scenes/s.html").unwrap(),
        "<!doctype html><html><body></body></html>",
    )
    .unwrap();

    let mut project = base_project(160, 90);
    project["tracks"] = json!([{
        "id": TRACK_ID,
        "kind": "mg",
        "name": "MG",
        "muted": false,
        "locked": false,
        "clips": [web_scene_clip(json!({"path": "scenes/s.html"}), "1000000")]
    }]);
    let snapshot = snapshot(&engine, project);
    let canvas = snapshot.canvas.clone();
    let context_hash = |web_scene: Value, duration: &str| {
        expected_web_scene_identity(
            &engine,
            &root,
            &snapshot,
            &web_scene_clip(web_scene, duration),
            &canvas,
        )
        .unwrap()
        .1
    };

    let base = context_hash(json!({"path": "scenes/s.html"}), "1000000");
    let dom = context_hash(
        json!({"path": "scenes/s.html", "graphics": "dom"}),
        "1000000",
    );
    assert_eq!(base, dom);

    let webgl = context_hash(
        json!({"path": "scenes/s.html", "graphics": "webgl"}),
        "1000000",
    );
    assert_ne!(base, webgl);

    let motion_blur = context_hash(
        json!({
            "path": "scenes/s.html",
            "motionBlur": {"enabled": true, "samples": 8, "shutterAngle": 180}
        }),
        "1000000",
    );
    assert_ne!(base, motion_blur);

    let budget_clip = web_scene_clip(
        json!({
            "path": "scenes/s.html",
            "motionBlur": {"enabled": true, "samples": 16, "shutterAngle": 180}
        }),
        "10000000",
    );
    let error = render_web_scene(&engine, &snapshot, &budget_clip, &canvas).unwrap_err();
    assert_eq!(error.code, "RESOURCE_LIMIT", "{}", error.message);
    assert!(
        error.message.contains("sub-frame budget"),
        "{}",
        error.message
    );
    assert!(
        !root.path().join(".web-scene").exists(),
        "a budget rejection must happen before staging or helper launch"
    );
}
