use nle_core::Editor;
use serde_json::{json, Value};

fn project() -> Value {
    serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project-v11.valid.json"
    ))
    .unwrap()
}
fn command(revision: u64, body: Value) -> Value {
    json!({"commandId":format!("aaaaaaaa-aaaa-4aaa-8aaa-{revision:012x}"),"expectedRevision":revision,"body":body})
}
fn linked_project() -> Value {
    let mut p = project();
    let video = &p["tracks"][0]["clips"][0];
    let audio = json!({"id":"44444444-4444-4444-8444-000000000001","kind":"audio","name":"Linked audio","muted":false,"locked":false,"clips":[{
        "type":"audio","id":"55555555-5555-4555-8555-000000000001","name":"Linked audio","startMicros":"0","durationMicros":"5000000",
        "sourceInMicros":"1000000","sourceOutMicros":"6000000","assetId":video["assetId"],"gainDb":0,"linkGroupId":video["linkGroupId"]
    }]});
    p["tracks"].as_array_mut().unwrap().push(audio);
    p
}

#[test]
fn approved_command_clip_preserves_fields_extensions_and_absence() {
    for track in project()["tracks"].as_array().unwrap() {
        let mut clip = track["clips"][0].clone();
        clip["providerExtension"] = json!({"version":2,"label":"中文"});
        let typed: next_nle_contracts::CommandClip = serde_json::from_value(clip.clone()).unwrap();
        assert_eq!(serde_json::to_value(typed).unwrap(), clip);
    }
    let clip = json!({"id":"55555555-5555-4555-8555-000000000002","type":"subtitle","name":"Word","startMicros":"0","durationMicros":"1000","text":"字","language":"zh-CN"});
    let typed: next_nle_contracts::CommandClip = serde_json::from_value(clip.clone()).unwrap();
    assert_eq!(serde_json::to_value(typed).unwrap(), clip);
}

#[test]
fn v11_round_trip_and_checkpoint_commands_are_revision_safe_and_invertible() {
    let p = project();
    assert_eq!(nle_core::project_round_trip(&p.to_string()).unwrap(), p);
    let mut editor = Editor::new(p.clone()).unwrap();
    let checkpoint = json!({"id":"77777777-7777-4777-8777-000000000001","name":"结果","timeMicros":"4000000","metadata":{"color":"blue"}});
    editor
        .apply(command(
            3,
            json!({"type":"checkpoints.upsert","checkpoint":checkpoint}),
        ))
        .unwrap();
    assert_eq!(editor.project()["checkpoints"][2], checkpoint);
    assert_eq!(
        editor.project()["tracks"],
        p["tracks"],
        "unrelated edits must not relocate follow anchors"
    );
    assert_eq!(
        editor
            .apply(command(
                3,
                json!({"type":"checkpoints.remove","checkpointId":checkpoint["id"]})
            ))
            .unwrap_err()
            .code,
        "REVISION_CONFLICT"
    );
    editor
        .apply(command(
            4,
            json!({"type":"checkpoints.remove","checkpointId":checkpoint["id"]}),
        ))
        .unwrap();
    editor
        .apply(command(5, json!({"type":"history.undo"})))
        .unwrap();
    assert_eq!(editor.project()["checkpoints"][2], checkpoint);
    editor
        .apply(command(6, json!({"type":"history.redo"})))
        .unwrap();
    assert_eq!(editor.project()["checkpoints"], p["checkpoints"]);
}

#[test]
fn explicit_source_out_is_bounded_and_canonical() {
    let p = project();
    assert_eq!(
        nle_core::timeline::source_range(&p["tracks"][0]["clips"][0]).unwrap(),
        (1_000_000, 6_000_000)
    );
    for out in ["1000000", "5999999", "-1", "9223372036854775808"] {
        let mut bad = p.clone();
        bad["tracks"][0]["clips"][0]["sourceOutMicros"] = out.into();
        assert!(
            Editor::new(bad).is_err(),
            "invalid source out {out} must not be silently ignored"
        );
    }
}

#[test]
fn ripple_insert_remove_moves_linked_tracks_anchors_and_checkpoints_atomically() {
    let p = linked_project();
    let mut editor = Editor::new(p.clone()).unwrap();
    let mut inserted = p["tracks"][0]["clips"][0].clone();
    inserted["id"] = "55555555-5555-4555-8555-000000000003".into();
    inserted["durationMicros"] = "1000000".into();
    inserted["sourceInMicros"] = "0".into();
    inserted["sourceOutMicros"] = "1000000".into();
    inserted.as_object_mut().unwrap().remove("linkGroupId");
    editor
        .apply(command(
            3,
            json!({"type":"timeline.ripple_insert","trackId":p["tracks"][0]["id"],"clip":inserted}),
        ))
        .unwrap();
    assert_eq!(
        editor.project()["tracks"][0]["clips"][0]["startMicros"],
        "1000000"
    );
    assert_eq!(
        editor.project()["tracks"][2]["clips"][0]["startMicros"],
        "1000000"
    );
    assert_eq!(
        editor.project()["tracks"][1]["clips"][0]["startMicros"],
        "2000000"
    );
    assert_eq!(
        editor.project()["semanticAnchors"][0]["startMicros"],
        "1000000"
    );
    assert_eq!(editor.project()["checkpoints"][1]["timeMicros"], "6000000");
    editor.apply(command(4, json!({"type":"timeline.ripple_remove","trackId":p["tracks"][0]["id"],"clipId":inserted["id"]}))).unwrap();
    let mut restored = editor.project().clone();
    restored["revision"] = p["revision"].clone();
    assert_eq!(restored, p);
}

#[test]
fn ripple_trim_keeps_linked_source_ranges_and_history_exact() {
    let p = linked_project();
    let mut editor = Editor::new(p.clone()).unwrap();
    let track = p["tracks"][0]["id"].clone();
    let clip = p["tracks"][0]["clips"][0]["id"].clone();
    editor.apply(command(3,json!({"type":"timeline.ripple_trim","trackId":track,"clipId":clip,"edge":"out","timeMicros":"4000000"}))).unwrap();
    for index in [0, 2] {
        assert_eq!(
            editor.project()["tracks"][index]["clips"][0]["durationMicros"],
            "4000000"
        );
        assert_eq!(
            editor.project()["tracks"][index]["clips"][0]["sourceOutMicros"],
            "5000000"
        );
    }
    assert_eq!(editor.project()["checkpoints"][1]["timeMicros"], "4000000");
    editor.apply(command(4,json!({"type":"timeline.ripple_trim","trackId":track,"clipId":clip,"edge":"in","timeMicros":"1000000"}))).unwrap();
    for index in [0, 2] {
        assert_eq!(
            editor.project()["tracks"][index]["clips"][0]["startMicros"],
            "0"
        );
        assert_eq!(
            editor.project()["tracks"][index]["clips"][0]["durationMicros"],
            "3000000"
        );
        assert_eq!(
            editor.project()["tracks"][index]["clips"][0]["sourceInMicros"],
            "2000000"
        );
        assert_eq!(
            editor.project()["tracks"][index]["clips"][0]["sourceOutMicros"],
            "5000000"
        );
    }
    editor
        .apply(command(5, json!({"type":"history.undo"})))
        .unwrap();
    editor
        .apply(command(6, json!({"type":"history.undo"})))
        .unwrap();
    let mut restored = editor.project().clone();
    restored["revision"] = p["revision"].clone();
    assert_eq!(restored, p);
}
#[test]
fn ripple_invalid_negative_overflow_locked_and_missing_anchor_edits_roll_back() {
    let p = linked_project();
    let track = p["tracks"][0]["id"].clone();
    let clip = p["tracks"][0]["clips"][0]["id"].clone();
    for time in ["-1", "0", "9223372036854775807"] {
        let mut editor = Editor::new(p.clone()).unwrap();
        assert!(editor.apply(command(3,json!({"type":"timeline.ripple_trim","trackId":track,"clipId":clip,"edge":"out","timeMicros":time}))).is_err());
        assert_eq!(editor.project(), &p);
    }
    let mut locked = p.clone();
    locked["tracks"][2]["locked"] = true.into();
    let mut editor = Editor::new(locked.clone()).unwrap();
    assert!(editor
        .apply(command(
            3,
            json!({"type":"timeline.ripple_remove","trackId":track,"clipId":clip})
        ))
        .is_err());
    assert_eq!(editor.project(), &locked);
    let mut editor = Editor::new(p.clone()).unwrap();
    assert!(editor.apply(command(3,json!({"type":"project.patch","patch":{"operations":[{"op":"remove","path":"/semanticAnchors/0"}]}}))).is_err());
    assert_eq!(editor.project(), &p);
    let mut huge = p["tracks"][0]["clips"][0].clone();
    huge["id"] = "55555555-5555-4555-8555-000000000099".into();
    huge["durationMicros"] = "9223372036854775807".into();
    huge["sourceInMicros"] = "0".into();
    huge["sourceOutMicros"] = "9223372036854775807".into();
    assert!(editor
        .apply(command(
            3,
            json!({"type":"timeline.ripple_insert","trackId":track,"clip":huge})
        ))
        .is_err());
    assert_eq!(editor.project(), &p);
}
