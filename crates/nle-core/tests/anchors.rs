use nle_core::{anchors::*, Editor};
use serde_json::{json, Value};
fn fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project.valid.json"
    ))
    .unwrap()
}
fn cmd(revision: u64, body: Value) -> Value {
    json!({"commandId":format!("99999999-9999-4999-8999-{revision:012x}"),"expectedRevision":revision,"body":body})
}
#[test]
fn source_anchor_mg_and_cue_resolve_through_atomic_patch() {
    let mut p = fixture();
    p["semanticAnchors"][0]["endMicros"] = "7000000".into();
    p["tracks"][0]["clips"][0]["startMicros"] = "2000000".into();
    let anchor = p["semanticAnchors"][0]["id"].as_str().unwrap().to_owned();
    let reference = AnchorRef {
        anchor_id: anchor.clone(),
        at_end: false,
        offset_micros: 100_000,
    };
    let ops = resolve_anchors(
        &p,
        &[SourceAnchor {
            anchor_id: anchor,
            clip_id: p["tracks"][0]["clips"][0]["id"].as_str().unwrap().into(),
            source_start: 2_000_000,
            source_end: 3_000_000,
        }],
        &[ClipBinding {
            clip_id: p["tracks"][1]["clips"][0]["id"].as_str().unwrap().into(),
            anchor: reference.clone(),
        }],
        &[CueBinding {
            cue_id: p["cueToSfx"][0]["id"].as_str().unwrap().into(),
            anchor: reference,
        }],
    )
    .unwrap();
    let mut e = Editor::new(p).unwrap();
    e.apply(cmd(
        0,
        json!({"type":"project.patch","patch":{"operations":ops}}),
    ))
    .unwrap();
    assert_eq!(e.project()["semanticAnchors"][0]["startMicros"], "3000000");
    assert_eq!(
        e.project()["tracks"][1]["clips"][0]["startMicros"],
        "3100000"
    );
    assert_eq!(e.project()["cueToSfx"][0]["atMicros"], "3100000");
}
#[test]
fn variant_rebase_surfaces_path_conflicts_and_is_revision_safe() {
    let mut e = Editor::new(fixture()).unwrap();
    let id = e.project()["variants"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    e.apply(cmd(0,json!({"type":"project.patch","patch":{"operations":[{"op":"replace","path":"/name","value":"new"}]}}))).unwrap();
    let body = e.rebase_variant_body(&id).unwrap();
    e.apply(cmd(1, body)).unwrap();
    assert_eq!(e.evaluate_variant(Some(&id)).unwrap()["revision"], 2);
    e.apply(cmd(2,json!({"type":"project.patch","patch":{"operations":[{"op":"replace","path":"/canvases/1/safeArea/bottom","value":0.17}]}}))).unwrap();
    let error = e.rebase_variant_body(&id).unwrap_err();
    assert_eq!(error.code, "TRANSACTION_CONFLICT");
    assert_eq!(error.data["path"], "/canvases/1/safeArea/bottom");
}
