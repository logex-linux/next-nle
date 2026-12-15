//! M3 Sprint 1 Red regressions — approved-anchor subject evidence for native QC.
//!
//! The audit runs on an empty timeline, so no media is decoded (the service is built with a
//! deliberately non-media executable). The evidence rules are the frozen ones from
//! `SYNC-M3-C01` and `packages/contracts/schemas/quality-audit.schema.json`.
//!
//! The evidence chain the audit resolves (a recorded run, its review journal and the approved
//! sourced anchor) is perception truth, so it is only admitted through a project-relative
//! saved document that core validates on load; an inline `core.project.open` document is the
//! empty creation lane. The audit also binds the run to the picture it claims to have
//! measured, so every fixture carries the fingerprint of this document's own rendered picture.
mod m3_test_support;

use m3_test_support::{open_locator, save_document, service_at, Scratch};
use nle_bridge::{request, Service};
use nle_core::schema::{contract, Contract};
use nle_core::timeline::micros;
use serde_json::{json, Value};
use std::sync::Arc;

const RUN_ID: &str = "44444444-4444-4444-8444-444444444444";
const ANCHOR_ID: &str = "55555555-5555-4555-8555-555555555555";
const OTHER_CANVAS: &str = "22222222-2222-4222-8222-222222222223";

/// The approved v1.2 document with an empty timeline: the audit renders blank frames and never
/// needs FFmpeg, while run/anchor/review truth stays exactly as the contract fixture has it.
fn project() -> Value {
    let mut project: Value = serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project-v12.valid.json"
    ))
    .unwrap();
    for key in ["assets", "tracks", "cueToSfx"] {
        project[key] = json!([]);
    }
    // The native audit target is the base program; the run must be measured under the
    // same tagged selection.
    run_mut(&mut project)["selection"] = json!({"kind": "base"});
    project
}

fn anchor_mut(project: &mut Value) -> &mut Value {
    project["semanticAnchors"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|anchor| anchor["id"] == ANCHOR_ID)
        .expect("approved subject anchor present")
}

fn run_mut(project: &mut Value) -> &mut Value {
    project["perceptionRuns"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|run| run["id"] == RUN_ID)
        .expect("recorded run present")
}

/// Give the recorded run the fingerprint of the picture this document really renders.
///
/// The audit binds a recorded run to the rendered picture before it accepts its evidence, so
/// placeholder fingerprint bytes are not evidence. The value is measured, never authored: the
/// same `nle_media` helpers the audit itself uses — the base snapshot of this document, the
/// frame at the run's own analysis time and `recorded_run_input_fingerprint` — compute it.
fn seal_picture_fingerprint(service: &Service, project: &mut Value) {
    let Some(index) = project["perceptionRuns"]
        .as_array()
        .and_then(|runs| runs.iter().position(|run| run["id"] == RUN_ID))
    else {
        // A fixture without the recorded run carries no picture-bound evidence.
        return;
    };
    let engine = service.engine().unwrap();
    let snapshot = engine
        .snapshot_variant(Arc::new(project.clone()), None, None)
        .unwrap();
    let run = project["perceptionRuns"][index].clone();
    let analysis = micros(&run["analysisMicros"]).unwrap();
    let frame = engine.render_frame(&snapshot, analysis).unwrap();
    let fingerprint =
        nle_media::perception::recorded_run_input_fingerprint(&snapshot, &run, &frame).unwrap();
    project["perceptionRuns"][index]["inputFingerprint"] = json!(fingerprint);
}

/// Publish one document through the confined project output lane and reopen it through its
/// project-relative locator, so core validates the whole truth chain on load.
fn reopen(service: &Service, project: &mut Value) -> Value {
    seal_picture_fingerprint(service, project);
    let locator = save_document(service, "state/project.json", project);
    open_locator(service, &locator)
}

fn run_audit(mut project: Value, extra: Value) -> Value {
    let scratch = Scratch::new("nle-m3-qc");
    let service = service_at(&scratch);
    let opened = reopen(&service, &mut project);
    assert!(opened.get("result").is_some(), "{opened}");
    let mut params = json!({
        "capture": {"startMicros": "0", "endMicros": "100000",
                    "timesMicros": ["0", "33334"], "thumbnailWidth": 96, "columns": 2}
    });
    for (key, value) in extra.as_object().unwrap() {
        params[key] = value.clone();
    }
    let mut call = request(json!(1), "motion.audit.run", params);
    if extra.get("subjectEvidence").is_some() {
        // Discriminated approved/manual evidence is a v1.2 field; the legacy audit
        // surface must not silently accept it.
        call["contractVersion"] = json!("1.2.0");
    }
    service.handle(call)
}

fn subject_check(audit: &Value) -> Value {
    audit["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["category"] == "subject_occlusion")
        .cloned()
        .expect("subject_occlusion check present")
}

fn audit_of(response: &Value) -> Value {
    assert!(response.get("error").is_none(), "{response}");
    let audit = response["result"]["audit"].clone();
    contract(Contract::Audit)
        .validate(&audit)
        .unwrap_or_else(|error| panic!("{error:?}"));
    audit
}

#[test]
fn the_legacy_catalogs_and_service_surface_never_accept_subject_evidence() {
    use nle_bridge::{catalog, ContractVersion, ToolTier};

    for version in [ContractVersion::V1_0_0, ContractVersion::V1_1_0] {
        let tool = catalog::catalog_for(ToolTier::Full, version)["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["method"] == "motion.audit.run")
            .cloned()
            .expect("motion.audit.run is in every full catalog");
        assert!(
            tool["inputSchema"]["properties"]
                .get("subjectEvidence")
                .is_none(),
            "{version:?} must not expose a v1.2 audit field: {tool}"
        );
    }
    let v12 = catalog::catalog_for(ToolTier::Full, ContractVersion::V1_2_0)["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["method"] == "motion.audit.run")
        .cloned()
        .expect("motion.audit.run is in the v1.2 full catalog");
    assert!(v12["inputSchema"]["properties"]
        .get("subjectEvidence")
        .is_some());

    let scratch = Scratch::new("nle-m3-qc");
    let service = service_at(&scratch);
    let mut legacy = request(
        json!(1),
        "motion.audit.run",
        json!({"subjectEvidence": {"mode": "approved_anchor", "anchorId": ANCHOR_ID}}),
    );
    legacy["contractVersion"] = json!("1.1.0");
    let response = service.handle(legacy);
    assert_eq!(response["error"]["code"], -32602, "{response}");

    let mut current = request(
        json!(1),
        "motion.audit.run",
        json!({"subjectEvidence": {"mode": "approved_anchor", "anchorId": ANCHOR_ID}}),
    );
    current["contractVersion"] = json!("1.2.0");
    let response = service.handle(current);
    assert_ne!(response["error"]["code"], -32602, "{response}");
}

#[test]
fn an_approved_subject_anchor_replaces_the_blocked_check_and_is_reported_as_approved() {
    // No evidence at all stays blocked and says so instead of substituting a heuristic box.
    let audit = audit_of(&run_audit(project(), json!({})));
    let check = subject_check(&audit);
    assert_eq!(check["status"], "blocked", "{check}");
    assert_eq!(check["subjectEvidence"], "missing", "{check}");
    assert!(audit.get("subjectEvidence").is_none(), "{audit}");

    // An approved, in-window, same-context anchor is measured evidence instead.
    let audit = audit_of(&run_audit(
        project(),
        json!({"subjectEvidence": {"mode": "approved_anchor", "anchorId": ANCHOR_ID}}),
    ));
    assert_eq!(
        audit["subjectEvidence"],
        json!({"mode": "approved_anchor", "anchorId": ANCHOR_ID})
    );
    let check = subject_check(&audit);
    assert_eq!(check["status"], "pass", "{check}");
    assert_eq!(check["subjectEvidence"], "approved_anchor", "{check}");
}

#[test]
fn unapproved_unknown_or_mismatched_anchor_evidence_stays_blocked() {
    // The review journal's last entry is the only authority for a sourced anchor's review
    // state, so an unapproved anchor carries the journal entry that decided it and no override
    // a review command never performed.
    let mut proposed = project();
    anchor_mut(&mut proposed)["review"] = json!({"status": "proposed", "actor": "editor"});
    proposed["perceptionReviewEvents"][0]["status"] = json!("proposed");
    let mut rejected = project();
    anchor_mut(&mut rejected)["review"] = json!({"status": "rejected", "actor": "editor"});
    rejected["perceptionReviewEvents"][0]["status"] = json!("rejected");
    let mut unsourced = project();
    anchor_mut(&mut unsourced)
        .as_object_mut()
        .unwrap()
        .remove("source");
    anchor_mut(&mut unsourced)
        .as_object_mut()
        .unwrap()
        .remove("review");
    // A legacy anchor carries no review journal and no sourced cue; leaving either behind
    // would be an internally inconsistent document rather than unsourced evidence.
    unsourced["perceptionReviewEvents"] = json!([]);
    unsourced["cueToSfx"] = json!([]);
    // A sourced anchor whose observation is not a subject is not subject evidence. The
    // observation kind moves with the anchor so the document stays internally consistent.
    let mut heuristic = project();
    anchor_mut(&mut heuristic)["kind"] = json!("beat");
    run_mut(&mut heuristic)["observations"][0]["kind"] = json!("beat");
    // A run measured on another declared canvas is not evidence for this program canvas.
    let mut wrong_canvas = project();
    wrong_canvas["canvases"].as_array_mut().unwrap().push(
        json!({"id": OTHER_CANVAS, "aspectRatio": "9:16", "width": 1080,
                     "height": 1920,
                     "safeArea": {"top": 0.05, "right": 0.05, "bottom": 0.05, "left": 0.05}}),
    );
    run_mut(&mut wrong_canvas)["canvasId"] = json!(OTHER_CANVAS);
    let mut wrong_selection = project();
    run_mut(&mut wrong_selection)["selection"] = json!({
        "kind": "matrix",
        "variantIds": [
            "aaaaaaaa-0000-4000-8000-000000000001",
            "aaaaaaaa-0000-4000-8000-000000000002"
        ]
    });
    // The evidence names an anchor this project does not carry. A v1.2 document cannot keep
    // a sourced anchor without its immutable run link, so the whole chain is absent here.
    let mut unknown_anchor = project();
    unknown_anchor["semanticAnchors"] = json!([unknown_anchor["semanticAnchors"][0].clone()]);
    unknown_anchor["perceptionRuns"] = json!([]);
    unknown_anchor["perceptionReviewEvents"] = json!([]);
    unknown_anchor["cueToSfx"] = json!([]);

    for (label, project) in [
        ("proposed", proposed),
        ("rejected", rejected),
        ("unsourced", unsourced),
        ("heuristic kind", heuristic),
        ("wrong canvas", wrong_canvas),
        ("wrong selection", wrong_selection),
        ("unknown anchor", unknown_anchor),
    ] {
        let audit = audit_of(&run_audit(
            project,
            json!({"subjectEvidence": {"mode": "approved_anchor", "anchorId": ANCHOR_ID}}),
        ));
        let check = subject_check(&audit);
        assert_eq!(check["status"], "blocked", "{label}: {check}");
        assert_ne!(
            check["subjectEvidence"], "approved_anchor",
            "{label} must never claim approved evidence: {check}"
        );
    }

    // An anchor outside the audited time window does not apply either.
    let mut anchored = project();
    let scratch = Scratch::new("nle-m3-qc");
    let service = service_at(&scratch);
    let opened = reopen(&service, &mut anchored);
    assert!(opened.get("result").is_some(), "{opened}");
    let mut out_of_window = request(
        json!(1),
        "motion.audit.run",
        json!({
            "capture": {"startMicros": "3000000", "endMicros": "3100000",
                        "timesMicros": ["3000000", "3033334"], "thumbnailWidth": 96, "columns": 2},
            "subjectEvidence": {"mode": "approved_anchor", "anchorId": ANCHOR_ID}
        }),
    );
    out_of_window["contractVersion"] = json!("1.2.0");
    let response = service.handle(out_of_window);
    let audit = audit_of(&response);
    let check = subject_check(&audit);
    assert_eq!(check["status"], "blocked", "out of window: {check}");

    // A degenerate legacy subject box is still rejected outright (thresholds unchanged).
    let response = run_audit(
        project(),
        json!({"subjectBox": {"x": 0.2, "y": 0.2, "width": 0.0, "height": 0.4}}),
    );
    assert!(response.get("error").is_some(), "{response}");
}

#[test]
fn an_explicit_bbox_override_is_approved_evidence_and_the_observation_stays_raw() {
    let mut overridden = project();
    let overridden_bbox = json!({"x": 0.2, "y": 0.25, "width": 0.3, "height": 0.4});
    let anchor = anchor_mut(&mut overridden);
    anchor["bbox"] = overridden_bbox.clone();
    anchor["review"]["overriddenFields"] = json!(["label", "bbox"]);
    // The journal's last approved entry is the override that produced these values: it records
    // the reviewed bbox as `after` while the immutable observation stays as `before`.
    overridden["perceptionReviewEvents"][0]["after"]["bbox"] = overridden_bbox;
    let observation_bbox = overridden["perceptionRuns"][0]["observations"][0]["bbox"].clone();
    assert_eq!(
        observation_bbox,
        json!({"x": 0.1, "y": 0.2, "width": 0.3, "height": 0.4})
    );

    let audit = audit_of(&run_audit(
        overridden.clone(),
        json!({"subjectEvidence": {"mode": "approved_anchor", "anchorId": ANCHOR_ID}}),
    ));
    let check = subject_check(&audit);
    assert_eq!(check["status"], "pass", "{check}");
    assert_eq!(check["subjectEvidence"], "approved_anchor", "{check}");
    // The origin stays observable: the immutable observation was not rewritten.
    assert_eq!(
        overridden["perceptionRuns"][0]["observations"][0]["bbox"],
        observation_bbox
    );
    assert_eq!(
        overridden["perceptionReviewEvents"][0]["before"]["bbox"],
        observation_bbox
    );
}

#[test]
fn manual_subject_evidence_needs_actor_and_rationale_and_is_reported_as_manual() {
    let box_value = json!({"x": 0.31, "y": 0.2, "width": 0.32, "height": 0.53});

    // The legacy manual box keeps its original report shape and wording.
    let audit = audit_of(&run_audit(project(), json!({"subjectBox": box_value})));
    let check = subject_check(&audit);
    assert_eq!(check["status"], "pass", "{check}");
    assert!(
        check.get("subjectEvidence").is_none(),
        "the legacy shape is unchanged: {check}"
    );
    assert!(
        check["message"]
            .as_str()
            .unwrap()
            .contains("supplied or contrast-saliency subject candidate"),
        "{check}"
    );
    assert!(audit.get("subjectEvidence").is_none(), "{audit}");

    for incomplete in [
        json!({"mode": "manual", "box": box_value, "actor": "", "rationale": "measured"}),
        json!({"mode": "manual", "box": box_value, "actor": "reviewer", "rationale": ""}),
    ] {
        let response = run_audit(project(), json!({"subjectEvidence": incomplete}));
        assert!(response.get("error").is_some(), "{incomplete}: {response}");
    }

    let audit = audit_of(&run_audit(
        project(),
        json!({"subjectEvidence": {"mode": "manual", "box": box_value,
                                   "actor": "reviewer", "rationale": "measured on the still"}}),
    ));
    assert_eq!(audit["subjectEvidence"]["mode"], "manual");
    let check = subject_check(&audit);
    assert_eq!(check["status"], "pass", "{check}");
    assert_eq!(check["subjectEvidence"], "manual", "{check}");

    // The two evidence forms are mutually exclusive.
    let response = run_audit(
        project(),
        json!({"subjectEvidence": {"mode": "manual", "box": box_value,
                                   "actor": "reviewer", "rationale": "measured"},
               "subjectBox": box_value}),
    );
    assert!(response.get("error").is_some(), "{response}");
}
