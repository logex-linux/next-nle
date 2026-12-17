//! M4 Sprint 2B — per-canvas layout for the hybrid A-roll package.
//!
//! The 16:9 and 9:16 canvases each carry their own approved-anchor box and their own
//! clip-local tracking samples (`props.canvasLayout["16:9"]` / `["9:16"]`), so the two
//! variants never share or pollute one layout. The flat legacy props stay pinned to the
//! 16:9 anchor for backwards compatibility.
use nle_bridge::{composite, ContractVersion};
use nle_core::schema::Validator;
use nle_core::Editor;
use serde_json::{json, Value};

const CANVAS_16_9: &str = "22222222-2222-4222-8222-222222222222";
const CANVAS_9_16: &str = "22222222-2222-4222-8222-222222222223";
const FOOTAGE_CLIP: &str = "55555555-5555-4555-8555-555555555555";

const ANCHOR_16_9_A: &str = "55555555-5555-4555-8555-5555555555a1";
const ANCHOR_16_9_B: &str = "55555555-5555-4555-8555-5555555555a3";
const ANCHOR_9_16: &str = "55555555-5555-4555-8555-5555555555a2";
const RUN_16_9: &str = "44444444-4444-4444-8444-4444444444a1";
const RUN_9_16: &str = "44444444-4444-4444-8444-4444444444a2";
const OBS_16_9_A: &str = "44444444-4444-4444-8444-4444444444b1";
const OBS_16_9_B: &str = "44444444-4444-4444-8444-4444444444b3";
const OBS_9_16: &str = "44444444-4444-4444-8444-4444444444b2";

/// 16:9 subject: horizontally centred, upper third.
fn bbox_16_9() -> Value {
    json!({"x": 0.1, "y": 0.2, "width": 0.3, "height": 0.4})
}

/// Second 16:9 observation (later in the window) — proves samples are ordered and broken.
fn bbox_16_9_b() -> Value {
    json!({"x": 0.14, "y": 0.24, "width": 0.3, "height": 0.4})
}

/// 9:16 subject: clearly different box from 16:9.
fn bbox_9_16() -> Value {
    json!({"x": 0.3, "y": 0.3, "width": 0.4, "height": 0.5})
}

fn project_fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project.valid.json"
    ))
    .unwrap()
}

fn run_template() -> Value {
    let project: Value = serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project-v12.valid.json"
    ))
    .unwrap();
    project["perceptionRuns"][0].clone()
}

fn observation(observation_id: &str, bbox: Value, start: &str, end: &str) -> Value {
    json!({
        "observationId": observation_id,
        "kind": "subject",
        "label": "performer",
        "startMicros": start,
        "endMicros": end,
        "confidence": 0.9,
        "bbox": bbox,
        "classification": "semantic"
    })
}

fn plate_run(project_id: &str, id: &str, canvas: &str, observations: Vec<Value>) -> Value {
    let mut run = run_template();
    run["id"] = json!(id);
    run["projectId"] = json!(project_id);
    run["canvasId"] = json!(canvas);
    run["sourceRevision"] = json!(0);
    run["analysisMicros"] = json!("1000000");
    run["selection"] = json!({"kind": "base"});
    run.as_object_mut().unwrap().remove("windowTimesMicros");
    run["evidenceDomain"] = json!("plate");
    run["observations"] = json!(observations);
    run
}

fn approved_anchor(
    id: &str,
    run: &str,
    observation: &str,
    bbox: Value,
    start: &str,
    end: &str,
) -> Value {
    json!({
        "id": id,
        "kind": "subject",
        "label": "performer",
        "startMicros": start,
        "endMicros": end,
        "bbox": bbox,
        "confidence": 0.9,
        "source": {"runId": run, "observationId": observation},
        "review": {"status": "approved", "actor": "editor"}
    })
}

fn review_event(
    event_id: &str,
    anchor_id: &str,
    run_id: &str,
    observation: &str,
    bbox: Value,
    start: &str,
    end: &str,
) -> Value {
    let values = json!({
        "label": "performer",
        "startMicros": start,
        "endMicros": end,
        "bbox": bbox
    });
    json!({
        "eventId": event_id,
        "anchorId": anchor_id,
        "runId": run_id,
        "observationId": observation,
        "actor": "editor",
        "expectedRevision": 0,
        "appliedRevision": 1,
        "status": "approved",
        "fields": [],
        "before": values,
        "after": values,
        "rationale": "reviewed"
    })
}

fn hybrid_project() -> Value {
    let mut project = project_fixture();
    project["schemaVersion"] = json!("1.3.0");
    project["revision"] = json!(1);
    let project_id = project["id"].as_str().unwrap().to_owned();
    project["perceptionRuns"] = json!([
        plate_run(
            &project_id,
            RUN_16_9,
            CANVAS_16_9,
            vec![
                observation(OBS_16_9_A, bbox_16_9(), "1000000", "1800000"),
                observation(OBS_16_9_B, bbox_16_9_b(), "2000000", "3200000"),
            ],
        ),
        plate_run(
            &project_id,
            RUN_9_16,
            CANVAS_9_16,
            vec![observation(OBS_9_16, bbox_9_16(), "1000000", "3200000")],
        ),
    ]);
    let mut anchors = project["semanticAnchors"].as_array().unwrap().clone();
    anchors.push(approved_anchor(
        ANCHOR_16_9_A,
        RUN_16_9,
        OBS_16_9_A,
        bbox_16_9(),
        "1000000",
        "1800000",
    ));
    anchors.push(approved_anchor(
        ANCHOR_16_9_B,
        RUN_16_9,
        OBS_16_9_B,
        bbox_16_9_b(),
        "2000000",
        "3200000",
    ));
    anchors.push(approved_anchor(
        ANCHOR_9_16,
        RUN_9_16,
        OBS_9_16,
        bbox_9_16(),
        "1000000",
        "3200000",
    ));
    project["semanticAnchors"] = json!(anchors);
    project["perceptionReviewEvents"] = json!([
        review_event(
            "99999999-9999-4999-8999-9999999999a1",
            ANCHOR_16_9_A,
            RUN_16_9,
            OBS_16_9_A,
            bbox_16_9(),
            "1000000",
            "1800000",
        ),
        review_event(
            "99999999-9999-4999-8999-9999999999a3",
            ANCHOR_16_9_B,
            RUN_16_9,
            OBS_16_9_B,
            bbox_16_9_b(),
            "2000000",
            "3200000",
        ),
        review_event(
            "99999999-9999-4999-8999-9999999999a2",
            ANCHOR_9_16,
            RUN_9_16,
            OBS_9_16,
            bbox_9_16(),
            "1000000",
            "3200000",
        ),
    ]);
    project
}

fn hybrid_params(expected_revision: u64, command_id: &str, title: &str) -> Value {
    json!({
        "commandId": command_id,
        "expectedRevision": expected_revision,
        "recipe": {
            "type": "hybrid_aroll_package",
            "packageId": "pkg-001",
            "footageClipId": FOOTAGE_CLIP,
            "startMicros": "1000000",
            "durationMicros": "3000000",
            "title": title,
            "subtitle": "deterministic subtitle",
            "callout": {"label": "Agent status", "detail": "callout detail"},
            "approvedAnchors": [
                {"canvasId": CANVAS_16_9, "anchorId": ANCHOR_16_9_A},
                {"canvasId": CANVAS_9_16, "anchorId": ANCHOR_9_16}
            ],
            "speaker": {"name": "Narrator", "role": "Host", "chapterIndex": 2, "chapterTotal": 5, "chapterLabel": "Intro"},
            "palette": "ink",
            "seed": 7
        }
    })
}

fn micros(value: &Value) -> i64 {
    value.as_str().unwrap().parse().unwrap()
}

/// A 9:16 subject box that pokes outside the canvas safe area (left/top/bottom).
fn bbox_9_16_outside_safe() -> Value {
    json!({"x": 0.02, "y": 0.05, "width": 0.9, "height": 0.9})
}

fn hybrid_project_with_vertical_bbox(bbox: Value) -> Value {
    let mut project = hybrid_project();
    let run = project["perceptionRuns"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|run| run["id"] == json!(RUN_9_16))
        .unwrap();
    run["observations"][0]["bbox"] = bbox.clone();
    for anchor in project["semanticAnchors"].as_array_mut().unwrap() {
        if anchor["id"] == json!(ANCHOR_9_16) {
            anchor["bbox"] = bbox.clone();
        }
    }
    for event in project["perceptionReviewEvents"].as_array_mut().unwrap() {
        if event["anchorId"] == json!(ANCHOR_9_16) {
            event["before"]["bbox"] = bbox.clone();
            event["after"]["bbox"] = bbox.clone();
        }
    }
    project
}

fn canvas_safe_rect(project: &Value, canvas_id: &str) -> (f64, f64, f64, f64) {
    let canvas = project["canvases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|canvas| canvas["id"] == json!(canvas_id))
        .unwrap();
    let inset = |key: &str| canvas["safeArea"][key].as_f64().unwrap();
    let (left, right, top, bottom) = (inset("left"), inset("right"), inset("top"), inset("bottom"));
    (left, top, 1.0 - left - right, 1.0 - top - bottom)
}

fn assert_box_inside_safe(bbox: &Value, safe: (f64, f64, f64, f64), label: &str) {
    let (sx, sy, sw, sh) = safe;
    let number = |key: &str| {
        bbox[key]
            .as_f64()
            .unwrap_or_else(|| panic!("{label}: box {bbox} must carry a numeric \"{key}\""))
    };
    let (x, y, width, height) = (number("x"), number("y"), number("width"), number("height"));
    assert!(
        x >= sx - 1e-9
            && y >= sy - 1e-9
            && x + width <= sx + sw + 1e-9
            && y + height <= sy + sh + 1e-9,
        "{label}: {bbox} must stay inside the canvas safe rect {safe:?}"
    );
}

fn clip_with_shot<'a>(project: &'a Value, shot_id: &str) -> Option<&'a Value> {
    project["tracks"]
        .as_array()?
        .iter()
        .flat_map(|track| track["clips"].as_array().unwrap())
        .find(|clip| clip["shotId"] == shot_id)
}

fn canvas_entry<'a>(clip: &'a Value, ratio: &str) -> &'a Value {
    &clip["props"]["canvasLayout"][ratio]
}

fn assert_template_schema(clip: &Value) {
    let library = nle_bridge::service::library();
    let shot_id = clip["shotId"].as_str().unwrap();
    let shot = library["shots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|shot| shot["shotId"] == shot_id)
        .unwrap();
    assert!(
        shot["propsSchema"]["properties"]
            .get("canvasLayout")
            .is_some(),
        "{shot_id} must expose the per-canvas layout property"
    );
    Validator::new(shot["propsSchema"].clone())
        .unwrap()
        .validate(&clip["props"])
        .unwrap();
}

#[test]
fn hybrid_package_carries_independent_16_9_and_9_16_canvas_layouts() {
    let project = hybrid_project();
    let params = hybrid_params(1, "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", "Hybrid A-roll");
    let command = composite::compile(&project, &params, ContractVersion::V1_3_0).unwrap();

    // One approved transaction, never a loose command sequence.
    assert_eq!(command["body"]["type"], "transaction.apply");
    assert_eq!(command["body"]["mode"], "all_or_nothing");
    assert!(command["body"]["commands"]
        .as_array()
        .is_some_and(|commands| !commands.is_empty()));

    let mut editor = Editor::new(project.clone()).unwrap();
    editor.apply(command).unwrap();
    assert_eq!(editor.revision(), 2);
    let project = editor.project().clone();

    for shot_id in [
        "hero-kinetic-title",
        "aroll-smart-callout",
        "speaker-lower-third",
    ] {
        let clip = clip_with_shot(&project, shot_id).unwrap_or_else(|| panic!("{shot_id} clip"));
        assert_template_schema(clip);
        let horizontal = canvas_entry(clip, "16:9");
        let vertical = canvas_entry(clip, "9:16");
        assert_eq!(
            horizontal["target"],
            bbox_16_9(),
            "{shot_id}: 16:9 canvas box must be the 16:9 anchor"
        );
        assert_eq!(
            vertical["target"],
            bbox_9_16(),
            "{shot_id}: 9:16 canvas box must be the 9:16 anchor"
        );
        assert_ne!(
            horizontal["target"], vertical["target"],
            "{shot_id}: the two canvases must not share one subject box"
        );
        // Every tracking payload is clip-local to its own clip.
        for (ratio, entry) in [("16:9", horizontal), ("9:16", vertical)] {
            let tracking = &entry["tracking"];
            assert_eq!(
                tracking["clipStartMicros"], clip["startMicros"],
                "{shot_id} {ratio}: tracking starts at the clip start"
            );
            assert_eq!(tracking["fallback"], "static");
            let samples = tracking["samples"].as_array().unwrap();
            assert!(!samples.is_empty(), "{shot_id} {ratio}: samples present");
            let mut previous: Option<i64> = None;
            for sample in samples {
                let micros: i64 = sample["micros"].as_str().unwrap().parse().unwrap();
                assert!(
                    previous.is_none_or(|p| micros > p),
                    "{shot_id} {ratio}: samples strictly increasing"
                );
                previous = Some(micros);
            }
        }
    }

    // The 16:9 clip windows see both 16:9 anchors; the 9:16 windows only their own single one.
    let title = clip_with_shot(&project, "hero-kinetic-title").unwrap();
    let title_16_9 = canvas_entry(title, "16:9")["tracking"]["samples"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(title_16_9.len(), 2);
    assert_eq!(title_16_9[0]["micros"], "0");
    assert_eq!(title_16_9[0]["bbox"], bbox_16_9());
    assert!(title_16_9[0].get("breakBefore").is_none());
    assert_eq!(title_16_9[1]["micros"], "1000000");
    assert_eq!(title_16_9[1]["bbox"], bbox_16_9_b());
    assert_eq!(title_16_9[1]["breakBefore"], json!(true));
    let title_9_16 = canvas_entry(title, "9:16")["tracking"]["samples"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(
        title_9_16.len(),
        1,
        "9:16 samples never borrow 16:9 anchors"
    );
    assert_eq!(title_9_16[0]["bbox"], bbox_9_16());

    // The callout window [2200000, 3250000) drops the earlier 16:9 anchor entirely.
    let callout = clip_with_shot(&project, "aroll-smart-callout").unwrap();
    assert_eq!(callout["startMicros"], "2200000");
    let callout_16_9 = canvas_entry(callout, "16:9")["tracking"]["samples"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(callout_16_9.len(), 1);
    assert_eq!(callout_16_9[0]["micros"], "0");
    assert_eq!(callout_16_9[0]["bbox"], bbox_16_9_b());
    assert_eq!(
        canvas_entry(callout, "9:16")["tracking"]["samples"][0]["bbox"],
        bbox_9_16()
    );

    // Legacy flat props keep the 16:9 anchor for backwards compatibility.
    assert_eq!(callout["props"]["target"], bbox_16_9());
    let speaker = clip_with_shot(&project, "speaker-lower-third").unwrap();
    assert_eq!(speaker["props"]["subject"], bbox_16_9());
    let title = clip_with_shot(&project, "hero-kinetic-title").unwrap();
    assert_eq!(title["props"]["title"], "Hybrid A-roll");
    assert_eq!(title["depthLayer"], "behind_subject");
}

#[test]
fn recompile_keeps_per_canvas_layout_and_preserves_overrides() {
    let project = hybrid_project();
    let params = hybrid_params(1, "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", "Hybrid A-roll");
    let command = composite::compile(&project, &params, ContractVersion::V1_3_0).unwrap();
    let mut editor = Editor::new(project).unwrap();
    editor.apply(command).unwrap();
    let compiled = editor.project().clone();
    let title_id = clip_with_shot(&compiled, "hero-kinetic-title").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let override_patch = json!({
        "commandId": "dddddddd-dddd-4ddd-8ddd-dddddddddddd",
        "expectedRevision": editor.revision(),
        "body": {
            "type": "timeline.update_clip",
            "clipId": title_id,
            "patch": {"op": "add", "path": "/overrides", "value": [
                {"target": "template", "key": "title", "property": "value", "value": "人工精修"}
            ]}
        }
    });
    editor.apply(override_patch).unwrap();
    let with_override = editor.project().clone();
    assert_eq!(
        canvas_entry(
            clip_with_shot(&with_override, "hero-kinetic-title").unwrap(),
            "16:9"
        )["target"],
        bbox_16_9()
    );

    let recompile = hybrid_params(
        editor.revision(),
        "aaaaaaaa-aaaa-4aaa-8aaa-bbbbbbbbbbbb",
        "Recompiled title",
    );
    let command = composite::compile(&with_override, &recompile, ContractVersion::V1_3_0).unwrap();
    editor.apply(command).unwrap();
    let project = editor.project().clone();

    let titles: Vec<Value> = project["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|track| track["clips"].as_array().unwrap())
        .filter(|clip| clip["shotId"] == "hero-kinetic-title")
        .cloned()
        .collect();
    assert_eq!(titles.len(), 1, "recompile updates instead of duplicating");
    assert_eq!(titles[0]["props"]["title"], "Recompiled title");
    assert_eq!(
        titles[0]["overrides"],
        json!([{"target": "template", "key": "title", "property": "value", "value": "人工精修"}])
    );
    // The update path still rewrites the per-canvas layout without touching overrides.
    assert_eq!(canvas_entry(&titles[0], "16:9")["target"], bbox_16_9());
    assert_eq!(canvas_entry(&titles[0], "9:16")["target"], bbox_9_16());
    assert_template_schema(&titles[0]);
}

/// Regression (Phase 1 task 2a): a package with a Custom Web Scene must never stack two
/// behind_subject text layers on the same time slice, and the 9:16 canvas layout must stay
/// inside the 9:16 safe area so the foreground MG never lands on the subject face.
#[test]
fn web_scene_time_slices_behind_text_and_vertical_layout_stays_safe() {
    let project = hybrid_project_with_vertical_bbox(bbox_9_16_outside_safe());
    let mut params = hybrid_params(1, "eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee", "Hybrid A-roll");
    params["recipe"]["webScenePath"] = json!("scenes/hybrid.html");
    let command = composite::compile(&project, &params, ContractVersion::V1_3_0).unwrap();
    let mut editor = Editor::new(project.clone()).unwrap();
    editor.apply(command).unwrap();
    let compiled = editor.project().clone();

    let title = clip_with_shot(&compiled, "hero-kinetic-title").expect("behind title clip");
    let web = clip_with_shot(&compiled, "web-scene").expect("web scene clip");
    let title_start = micros(&title["startMicros"]);
    let title_end = title_start + micros(&title["durationMicros"]);
    let web_start = micros(&web["startMicros"]);
    let web_end = web_start + micros(&web["durationMicros"]);
    assert!(
        title_end <= web_start,
        "web scene [{web_start}, {web_end}) must not stack on the behind title [{title_start}, {title_end})"
    );
    assert_eq!(
        web_end,
        micros(&params["recipe"]["startMicros"]) + micros(&params["recipe"]["durationMicros"]),
        "the web scene keeps the tail of the hybrid window"
    );

    // No two behind_subject clips may ever run concurrently.
    let mut behind: Vec<(String, i64, i64)> = compiled["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|track| track["clips"].as_array().unwrap())
        .filter(|clip| clip["depthLayer"] == "behind_subject")
        .map(|clip| {
            let start = micros(&clip["startMicros"]);
            (
                clip["shotId"].as_str().unwrap().to_owned(),
                start,
                start + micros(&clip["durationMicros"]),
            )
        })
        .collect();
    behind.sort_by_key(|(_, start, end)| (*start, *end));
    assert_eq!(behind.len(), 2, "behind title + web scene: {behind:?}");
    assert!(
        behind[0].2 <= behind[1].1,
        "behind_subject clips overlap in time: {behind:?}"
    );

    // The 9:16 layout target and every tracking sample stay inside the 9:16 safe area.
    // Only shots whose library schema exposes `canvasLayout` carry one: `focus-handoff-bridge`
    // is a pure focus carrier (label/targetX/targetY) with no subject box, so the composite
    // keeps its props untouched instead of inventing a per-canvas layout for it.
    let safe = canvas_safe_rect(&compiled, CANVAS_9_16);
    for shot_id in [
        "hero-kinetic-title",
        "aroll-smart-callout",
        "speaker-lower-third",
    ] {
        let clip = clip_with_shot(&compiled, shot_id).unwrap_or_else(|| panic!("{shot_id} clip"));
        let entry = canvas_entry(clip, "9:16");
        assert_box_inside_safe(&entry["target"], safe, &format!("{shot_id} 9:16 target"));
        if let Some(samples) = entry["tracking"]["samples"].as_array() {
            for (index, sample) in samples.iter().enumerate() {
                assert_box_inside_safe(
                    &sample["bbox"],
                    safe,
                    &format!("{shot_id} 9:16 sample {index}"),
                );
            }
        }
    }
    let bridge = clip_with_shot(&compiled, "focus-handoff-bridge").expect("transition clip");
    assert!(
        bridge["props"].get("canvasLayout").is_none(),
        "focus-handoff-bridge stays out of the per-canvas loop: its schema has no canvasLayout"
    );
    let title_9_16 = canvas_entry(title, "9:16");
    assert_ne!(
        title_9_16["target"],
        bbox_9_16_outside_safe(),
        "an out-of-safe 9:16 anchor must be clamped into the safe area"
    );
    // The 16:9 layout still carries the raw 16:9 anchor (already inside its safe area).
    assert_eq!(canvas_entry(title, "16:9")["target"], bbox_16_9());
}
