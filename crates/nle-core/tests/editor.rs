use nle_core::Editor;
use serde_json::{json, Value};

fn project() -> Value {
    serde_json::from_str(FIXTURE).unwrap()
}
fn command(revision: u64, body: Value) -> Value {
    json!({"commandId":format!("99999999-9999-4999-8999-{revision:012x}"),"expectedRevision":revision,"body":body})
}
fn rename(name: &str) -> Value {
    json!({"type":"project.patch","patch":{"operations":[{"op":"replace","path":"/name","value":name}]}})
}

const FIXTURE: &str = include_str!("../../../packages/contracts/fixtures/project.valid.json");

#[test]
fn project_wire_round_trip_is_field_identical() {
    let expected: Value = serde_json::from_str(FIXTURE).unwrap();
    let actual = nle_core::project_round_trip(FIXTURE).unwrap();
    assert_eq!(
        actual, expected,
        "optional absent fields must not become null"
    );
}

#[test]
fn commands_revision_history_and_log_are_deterministic() {
    let mut a = Editor::new(project()).unwrap();
    let mut b = Editor::new(project()).unwrap();
    for (r, body) in [
        rename("中文编辑"),
        json!({"type":"history.undo"}),
        json!({"type":"history.redo"}),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            a.apply(command(r as u64, body.clone())).unwrap(),
            b.apply(command(r as u64, body)).unwrap()
        );
        assert_eq!(a.project(), b.project());
    }
    assert_eq!(a.revision(), 3);
    assert_eq!(a.project()["name"], "中文编辑");
    assert_eq!(a.events(), b.events());
    let before = a.snapshot();
    let error = a.apply(command(1, rename("stale"))).unwrap_err();
    assert_eq!(error.code, "REVISION_CONFLICT");
    assert_eq!(error.data["actualRevision"], 3);
    assert_eq!(a.project(), before.as_ref());
    nle_core::schema::contract(nle_core::schema::Contract::Command)
        .validate(&serde_json::to_value(error).unwrap())
        .unwrap();
}
#[test]
fn transaction_is_one_revision_and_rolls_back_with_coordinates() {
    let mut e = Editor::new(project()).unwrap();
    let before = e.snapshot();
    let body = json!({"type":"transaction.apply","mode":"all_or_nothing","commands":[rename("not committed"),{"type":"timeline.remove_clip","clipId":"00000000-0000-4000-8000-000000000001"}]});
    let error = e.apply(command(0, body)).unwrap_err();
    assert_eq!(error.code, "TRANSACTION_CONFLICT");
    assert_eq!(error.data["commandPath"], json!([1]));
    assert_eq!(e.project(), before.as_ref());
    assert!(e.events().is_empty());
    let body = json!({"type":"transaction.apply","mode":"all_or_nothing","commands":[rename("one"),rename("two")]});
    e.apply(command(0, body)).unwrap();
    assert_eq!(e.revision(), 1);
    assert_eq!(e.project()["name"], "two");
    e.apply(command(1, json!({"type":"history.undo"}))).unwrap();
    assert_eq!(e.project()["name"], before["name"]);
}
#[test]
fn full_insert_clip_preserves_source_and_subtitle_fields() {
    let mut e = Editor::new(project()).unwrap();
    let mut c = project()["tracks"][2]["clips"][0].clone();
    c["id"] = "55555555-5555-4555-8555-555555555558".into();
    c["startMicros"] = "4000000".into();
    e.apply(command(
        0,
        json!({"type":"timeline.insert_clip","trackId":project()["tracks"][2]["id"],"clip":c}),
    ))
    .unwrap();
    assert_eq!(e.project()["tracks"][2]["clips"][1], c);
    let clip = &e.project()["tracks"][0]["clips"][0];
    assert_eq!(
        nle_core::timeline::source_range(clip).unwrap(),
        (1_000_000, 9_000_000)
    );
}
#[test]
fn locked_tracks_metadata_and_overlaps_cannot_be_bypassed() {
    let mut p = project();
    p["tracks"][0]["locked"] = true.into();
    let mut e = Editor::new(p).unwrap();
    let id = project()["tracks"][0]["clips"][0]["id"].clone();
    assert!(e
        .apply(command(
            0,
            json!({"type":"timeline.remove_clip","clipId":id})
        ))
        .is_err());
    let body = json!({"type":"project.patch","patch":{"operations":[{"op":"remove","path":"/tracks/0/clips/0"}]}});
    assert!(e.apply(command(0, body)).is_err());
    assert_eq!(e.revision(), 0);
    let body = json!({"type":"project.patch","patch":{"operations":[{"op":"replace","path":"/revision","value":123}]}});
    assert!(e.apply(command(0, body)).is_err());
    let mut c = project()["tracks"][2]["clips"][0].clone();
    c["id"] = "55555555-5555-4555-8555-555555555559".into();
    assert!(e
        .apply(command(
            0,
            json!({"type":"timeline.insert_clip","trackId":project()["tracks"][2]["id"],"clip":c})
        ))
        .is_err());
}
#[test]
fn all_patch_ops_and_failure_atomicity() {
    let mut v = json!({"a":[1,2],"x/y":{"~":3}});
    nle_core::patch::apply(
        &mut v,
        &[
            json!({"op":"add","path":"/a/1","value":7}),
            json!({"op":"copy","from":"/x~1y/~0","path":"/a/-"}),
            json!({"op":"move","from":"/a/0","path":"/a/2"}),
            json!({"op":"test","path":"/a/2","value":1}),
            json!({"op":"replace","path":"/a/0","value":8}),
            json!({"op":"remove","path":"/a/1"}),
        ],
    )
    .unwrap();
    assert_eq!(v["a"], json!([8, 1, 3]));
    let before = v.clone();
    assert!(nle_core::patch::apply(
        &mut v,
        &[
            json!({"op":"remove","path":"/a/0"}),
            json!({"op":"test","path":"/a/0","value":99})
        ]
    )
    .is_err());
    assert_eq!(before, v);
    for path in ["/a/01", "/a/-", "/bad~2"] {
        assert!(nle_core::patch::read(&v, path).is_err());
    }
}
#[test]
fn canonical_microseconds_paths_and_schema_rejections() {
    for bad in [
        "-0",
        "+1",
        "01",
        "9223372036854775808",
        "-9223372036854775809",
    ] {
        let mut p = project();
        p["tracks"][0]["clips"][0]["startMicros"] = bad.into();
        assert!(Editor::new(p).is_err(), "{bad}");
    }
    for bad in [
        "/absolute",
        "C:/x",
        "C:\\x",
        "\\\\server\\x",
        "../x",
        "a/../x",
        "a//x",
        "a/./x",
        "CON.txt",
        "a/NUL",
        "a\u{0000}b",
    ] {
        assert!(nle_core::normalize_locator(bad).is_err(), "{bad}");
    }
    assert_eq!(
        nle_core::normalize_locator("素材/片段一.mp4").unwrap(),
        "素材/片段一.mp4"
    );
    let mut p = project();
    p["linkGroupId"] = "unapproved".into();
    assert!(Editor::new(p).is_err());
    let mut p = project();
    p["timebase"]["fps"]["denominator"] = 0.into();
    assert!(Editor::new(p).is_err());
}
#[test]
fn variants_checkpoints_and_new_edit_after_undo() {
    let mut e = Editor::new(project()).unwrap();
    let id = project()["variants"][0]["id"].as_str().unwrap().to_owned();
    let variant = e.evaluate_variant(Some(&id)).unwrap();
    assert_eq!(variant["canvases"][1]["safeArea"]["bottom"], 0.2);
    assert_eq!(e.project()["canvases"][1]["safeArea"]["bottom"], 0.16);
    e.checkpoint("开场").unwrap();
    e.apply(command(0, rename("v2"))).unwrap();
    assert_eq!(e.get_checkpoint("开场").unwrap()["revision"], 0);
    assert!(e.evaluate_variant(Some(&id)).is_err());
    e.apply(command(1, json!({"type":"history.undo"}))).unwrap();
    e.apply(command(2, rename("fork"))).unwrap();
    assert!(e.apply(command(3, json!({"type":"history.redo"}))).is_err());
}
