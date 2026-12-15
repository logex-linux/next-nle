//! M3 Sprint 1 Red regressions — immutable perception truth, the review journal and the
//! typed mutation boundary.
//!
//! Every case drives the frozen public `EditorCommand` JSON surface
//! (`nle_core::Editor::apply`); no private core helper is used and no new API is assumed.
//! The frozen expectations come from `docs/SYNC.md` `SYNC-M3-C01`/`SYNC-M3-C02` and from the
//! `packages/contracts/fixtures/*v12*` documents.
use nle_core::schema::{contract, Contract};
use nle_core::Editor;
use serde_json::{json, Value};

const RUN_ID: &str = "44444444-4444-4444-8444-444444444444";
const OBSERVATION_ID: &str = "44444444-4444-4444-8444-444444444445";
const ANCHOR_ID: &str = "55555555-5555-4555-8555-555555555555";
const MISSING_ID: &str = "55555555-5555-4555-8555-5555555555ff";
const PROPOSE_COMMAND: &str = "99999999-9999-4999-8999-999999999997";
const OVERRIDE_COMMAND: &str = "99999999-9999-4999-8999-999999999998";

fn v12_project() -> Value {
    serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project-v12.valid.json"
    ))
    .unwrap()
}

/// The frozen v1.2 run document, taken from the approved command fixture so the test cannot
/// drift from the contract.
fn v12_run() -> Value {
    let command: Value = serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/command-v12.valid.json"
    ))
    .unwrap();
    command["body"]["commands"][0]["run"].clone()
}

/// Same project shape, but at revision 0 with no perception truth yet.
fn base() -> Value {
    let mut project = v12_project();
    project["revision"] = json!(0);
    project["perceptionRuns"] = json!([]);
    project["perceptionReviewEvents"] = json!([]);
    project["cueToSfx"] = json!([]);
    project["semanticAnchors"] = json!([project["semanticAnchors"][0].clone()]);
    for variant in project["variants"].as_array_mut().unwrap() {
        variant["baseRevision"] = json!(0);
    }
    project
}

fn run() -> Value {
    let mut run = v12_run();
    run["sourceRevision"] = json!(0);
    run
}

fn command(revision: u64, id: &str, body: Value) -> Value {
    json!({"commandId": id, "expectedRevision": revision, "body": body})
}

fn transaction(revision: u64, id: &str, commands: Vec<Value>) -> Value {
    command(
        revision,
        id,
        json!({"type": "transaction.apply", "mode": "all_or_nothing", "commands": commands}),
    )
}

fn record() -> Value {
    json!({"type": "perception.runs.record", "run": run(), "runHandle": "handle-m3-truth-1"})
}

fn propose() -> Value {
    json!({
        "type": "anchors.propose",
        "runId": RUN_ID,
        "observationId": OBSERVATION_ID,
        "actor": "editor",
        "anchorId": ANCHOR_ID
    })
}

fn review(status: &str, actor: &str) -> Value {
    json!({"type": "anchors.review", "anchorId": ANCHOR_ID, "actor": actor, "status": status,
           "rationale": "reviewed subject bounds"})
}

/// Record the trusted run and approve its subject observation in one revision.
fn reviewed() -> Editor {
    let mut editor = Editor::new(base()).unwrap();
    editor
        .apply(transaction(
            0,
            PROPOSE_COMMAND,
            vec![record(), propose(), review("approved", "editor")],
        ))
        .unwrap();
    assert_eq!(editor.revision(), 1);
    editor
}

fn anchor<'a>(project: &'a Value, id: &str) -> &'a Value {
    project["semanticAnchors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|anchor| anchor["id"] == id)
        .unwrap_or_else(|| panic!("anchor {id} missing"))
}

/// `Editor` is deliberately not `Debug`, so the failure is unwrapped by hand.
fn open_error(project: Value) -> nle_core::EditError {
    match Editor::new(project) {
        Ok(_) => panic!("the document must be rejected"),
        Err(error) => error,
    }
}

fn journal(project: &Value) -> &Vec<Value> {
    project["perceptionReviewEvents"].as_array().unwrap()
}

#[test]
fn recording_a_run_and_reviewing_a_proposal_commits_one_revision_with_an_ordered_journal() {
    let mut editor = Editor::new(base()).unwrap();
    let event = editor
        .apply(transaction(
            0,
            PROPOSE_COMMAND,
            vec![record(), propose(), review("approved", "editor")],
        ))
        .unwrap();
    assert_eq!(event.revision, 1);
    assert_eq!(editor.revision(), 1);
    let project = editor.project();

    assert_eq!(project["perceptionRuns"].as_array().unwrap().len(), 1);
    assert_eq!(project["perceptionRuns"][0], run());

    let proposed = anchor(project, ANCHOR_ID);
    assert_eq!(proposed["source"]["runId"], RUN_ID);
    assert_eq!(proposed["source"]["observationId"], OBSERVATION_ID);
    assert_eq!(proposed["review"]["status"], "approved");
    assert_eq!(proposed["review"]["actor"], "editor");
    // Copied from the identified observation; never authored by the proposal command.
    assert_eq!(proposed["label"], "performer");
    assert_eq!(proposed["confidence"], 0.91);
    assert_eq!(
        proposed["bbox"],
        json!({"x":0.1,"y":0.2,"width":0.3,"height":0.4})
    );

    // Journal order is the transaction sub-operation order at this revision and every child
    // carries the originating outer command id (C02 nested-review rule).
    let events = journal(project);
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(events[0]["status"], "proposed");
    assert_eq!(events[1]["status"], "approved");
    for entry in events {
        assert_eq!(entry["eventId"], PROPOSE_COMMAND);
        assert_eq!(entry["anchorId"], ANCHOR_ID);
        assert_eq!(entry["runId"], RUN_ID);
        assert_eq!(entry["observationId"], OBSERVATION_ID);
        assert_eq!(entry["actor"], "editor");
        assert_eq!(entry["expectedRevision"], 0);
        assert_eq!(entry["appliedRevision"], 1);
        assert_eq!(entry["before"]["label"], "performer");
        assert_eq!(entry["before"]["startMicros"], "0");
        assert_eq!(entry["before"]["endMicros"], "2000000");
        assert_eq!(entry["after"]["label"], "performer");
    }
    assert_eq!(events[1]["rationale"], "reviewed subject bounds");
}

#[test]
fn override_rewrites_only_label_time_and_bbox_and_journals_before_and_after() {
    let mut editor = reviewed();
    let before_run = editor.project()["perceptionRuns"][0].clone();
    let event = editor
        .apply(command(
            1,
            OVERRIDE_COMMAND,
            json!({
                "type": "anchors.override",
                "anchorId": ANCHOR_ID,
                "actor": "reviewer",
                "rationale": "tightened bounds",
                "patch": {"operations": [
                    {"op": "replace", "path": "/label", "value": "performer (approved)"},
                    {"op": "replace", "path": "/startMicros", "value": "250000"},
                    {"op": "replace", "path": "/bbox", "value": {"x":0.12,"y":0.2,"width":0.3,"height":0.4}}
                ]}
            }),
        ))
        .unwrap();
    assert_eq!(event.revision, 2);

    let project = editor.project();
    let overridden = anchor(project, ANCHOR_ID);
    assert_eq!(overridden["label"], "performer (approved)");
    assert_eq!(overridden["startMicros"], "250000");
    assert_eq!(overridden["bbox"]["x"], 0.12);
    // Confidence, source identity and run data never change through an override.
    assert_eq!(overridden["confidence"], 0.91);
    assert_eq!(overridden["source"]["runId"], RUN_ID);
    assert_eq!(project["perceptionRuns"][0], before_run);
    assert_eq!(
        overridden["review"]["overriddenFields"],
        json!(["label", "startMicros", "bbox"])
    );
    assert_eq!(overridden["review"]["status"], "approved");
    // The override's journal event is the last review decision, so it carries the actor too.
    assert_eq!(overridden["review"]["actor"], "reviewer");

    let events = journal(project);
    assert_eq!(events.len(), 3, "{events:?}");
    let override_event = &events[2];
    assert_eq!(override_event["eventId"], OVERRIDE_COMMAND);
    assert_eq!(override_event["actor"], "reviewer");
    assert_eq!(override_event["expectedRevision"], 1);
    assert_eq!(override_event["appliedRevision"], 2);
    assert_eq!(override_event["status"], "approved");
    assert_eq!(
        override_event["fields"],
        json!(["label", "startMicros", "bbox"])
    );
    assert_eq!(override_event["before"]["label"], "performer");
    assert_eq!(override_event["after"]["label"], "performer (approved)");
    assert_eq!(override_event["before"]["startMicros"], "0");
    assert_eq!(override_event["after"]["startMicros"], "250000");
    assert_eq!(override_event["before"]["bbox"]["x"], 0.1);
    assert_eq!(override_event["after"]["bbox"]["x"], 0.12);
    assert_eq!(override_event["rationale"], "tightened bounds");
}

#[test]
fn raw_run_and_observation_bytes_survive_whole_document_save_and_load() {
    let mut editor = reviewed();
    editor
        .apply(command(
            1,
            OVERRIDE_COMMAND,
            json!({
                "type": "anchors.override",
                "anchorId": ANCHOR_ID,
                "actor": "reviewer",
                "patch": {"operations": [{"op": "replace", "path": "/label", "value": "renamed"}]}
            }),
        ))
        .unwrap();

    let saved = serde_json::to_string_pretty(editor.project()).unwrap();
    // C02: absent optional members are absent, never null, in the whole persisted document.
    assert!(
        !saved.contains("\"bbox\":null"),
        "absent bbox must stay absent:\n{saved}"
    );
    assert!(!saved.contains("\"rationale\":null"));

    let reloaded = Editor::from_json(&saved).unwrap();
    assert_eq!(reloaded.project(), editor.project());
    assert_eq!(reloaded.project()["perceptionRuns"][0], run());
    let observation = &reloaded.project()["perceptionRuns"][0]["observations"][0];
    assert_eq!(observation["label"], "performer");
    assert_eq!(observation["confidence"], 0.91);
    assert_eq!(observation["classification"], "semantic");
    // The second observation is saliency-only and has no bbox at all.
    assert!(reloaded.project()["perceptionRuns"][0]["observations"][1]
        .get("bbox")
        .is_none());
    assert_eq!(journal(reloaded.project()).len(), 3);
}

#[test]
fn generic_project_patch_cannot_mutate_immutable_truth_or_the_review_journal() {
    let attempts: Vec<(&str, Value)> = vec![
        (
            "replace an observation label",
            json!({"op": "replace", "path": "/perceptionRuns/0/observations/0/label", "value": "forged"}),
        ),
        (
            "add a second run",
            json!({"op": "add", "path": "/perceptionRuns/-", "value": run()}),
        ),
        (
            "remove a journal entry",
            json!({"op": "remove", "path": "/perceptionReviewEvents/0"}),
        ),
        (
            "copy the run",
            json!({"op": "copy", "from": "/perceptionRuns/0", "path": "/perceptionRuns/1"}),
        ),
        (
            "move the run over an anchor",
            json!({"op": "move", "from": "/perceptionRuns/0", "path": "/semanticAnchors/0"}),
        ),
        (
            "replace the sourced confidence",
            json!({"op": "replace", "path": "/semanticAnchors/1/confidence", "value": 0.2}),
        ),
        (
            "reject a reviewed anchor through a patch",
            json!({"op": "replace", "path": "/semanticAnchors/1/review/status", "value": "rejected"}),
        ),
        (
            "test a protected pointer",
            json!({"op": "test", "path": "/perceptionRuns/0/id", "value": RUN_ID}),
        ),
    ];
    for (label, operation) in attempts {
        let mut editor = reviewed();
        let before = editor.project().clone();
        let error = editor
            .apply(command(
                1,
                "99999999-9999-4999-8999-999999999995",
                json!({"type": "project.patch", "patch": {"operations": [operation]}}),
            ))
            .unwrap_err();
        assert!(
            matches!(
                error.code.as_str(),
                "VALIDATION_FAILED" | "TRANSACTION_CONFLICT"
            ),
            "{label}: unexpected error {error:?}"
        );
        assert_eq!(editor.revision(), 1, "{label}");
        assert_eq!(editor.project(), &before, "{label}");
    }

    // A root replacement cannot hide a protected change either.
    let mut editor = reviewed();
    let before = editor.project().clone();
    let mut forged = before.clone();
    forged["perceptionRuns"][0]["observations"][0]["confidence"] = json!(0.01);
    let error = editor
        .apply(command(
            1,
            "99999999-9999-4999-8999-999999999994",
            json!({"type": "project.patch", "patch": {"operations": [
                {"op": "replace", "path": "", "value": forged}
            ]}}),
        ))
        .unwrap_err();
    assert!(
        matches!(
            error.code.as_str(),
            "VALIDATION_FAILED" | "TRANSACTION_CONFLICT"
        ),
        "root replacement: {error:?}"
    );
    assert_eq!(editor.project(), &before);

    // A non-protected `test` operation keeps working (the guard is not a blanket patch ban).
    let mut editor = reviewed();
    editor
        .apply(command(
            1,
            "99999999-9999-4999-8999-999999999993",
            json!({"type": "project.patch", "patch": {"operations": [
                {"op": "test", "path": "/name", "value": editor.project()["name"].clone()}
            ]}}),
        ))
        .unwrap();
    assert_eq!(editor.revision(), 2);
}

#[test]
fn forged_anchor_commands_and_variant_overlays_cannot_rewrite_sourced_truth() {
    // anchors.upsert must not replace a sourced anchor with authored values.
    let mut editor = reviewed();
    let before = editor.project().clone();
    let mut forged = anchor(&before, ANCHOR_ID).clone();
    forged["confidence"] = json!(0.2);
    let error = editor
        .apply(command(
            1,
            "99999999-9999-4999-8999-999999999992",
            json!({"type": "anchors.upsert", "anchor": forged}),
        ))
        .unwrap_err();
    assert!(
        matches!(
            error.code.as_str(),
            "VALIDATION_FAILED" | "TRANSACTION_CONFLICT"
        ),
        "forged upsert: {error:?}"
    );
    assert_eq!(editor.project(), &before);

    // anchors.remove must not erase a sourced anchor (and its review trail).
    let error = editor
        .apply(command(
            1,
            "99999999-9999-4999-8999-999999999991",
            json!({"type": "anchors.remove", "anchorId": ANCHOR_ID}),
        ))
        .unwrap_err();
    assert!(
        matches!(
            error.code.as_str(),
            "VALIDATION_FAILED" | "TRANSACTION_CONFLICT"
        ),
        "forged remove: {error:?}"
    );
    assert_eq!(editor.project(), &before);

    // A variant overlay is never a back door to raw truth.
    for (index, path) in [
        "/perceptionRuns/0/observations/0/confidence",
        "/perceptionReviewEvents/0/status",
        "/semanticAnchors/1/confidence",
    ]
    .iter()
    .enumerate()
    {
        let mut editor = reviewed();
        let before = editor.project().clone();
        let variant = json!({
            "id": format!("aaaaaaaa-0000-4000-8000-00000000000{index}"),
            "name": "forged overlay",
            "baseRevision": 1,
            "enabled": true,
            "overrides": [{"op": "replace", "path": path, "value": 0.01}]
        });
        let applied = editor.apply(command(
            1,
            "99999999-9999-4999-8999-999999999990",
            json!({"type": "variants.upsert", "variant": variant}),
        ));
        if applied.is_ok() {
            // If the overlay is stored, evaluating it must fail instead of rewriting truth.
            let id = format!("aaaaaaaa-0000-4000-8000-00000000000{index}");
            let evaluated = editor.evaluate_variant(Some(&id));
            assert!(
                evaluated.is_err(),
                "variant overlay {path} must not evaluate: {evaluated:?}"
            );
            assert_eq!(editor.project()["perceptionRuns"][0], run(), "{path}");
            assert_eq!(anchor(editor.project(), ANCHOR_ID)["confidence"], 0.91);
        } else {
            assert_eq!(editor.project(), &before, "{path}");
        }
    }
}

#[test]
fn duplicate_stale_and_missing_reference_commands_leave_no_event_behind() {
    let mut editor = Editor::new(base()).unwrap();
    let rename = json!({"type": "project.patch", "patch": {"operations": [
        {"op": "replace", "path": "/name", "value": "renamed"}
    ]}});
    let first = command(0, "99999999-9999-4999-8999-999999999989", rename.clone());
    editor.apply(first).unwrap();
    let committed_events = editor.events().len();

    // The same command id can never be committed twice, even at the current revision.
    let duplicate = editor
        .apply(command(
            1,
            "99999999-9999-4999-8999-999999999989",
            rename.clone(),
        ))
        .unwrap_err();
    assert_eq!(duplicate.code, "VALIDATION_FAILED");
    assert_eq!(duplicate.data["path"], "/commandId");
    assert_eq!(editor.revision(), 1);
    assert_eq!(editor.events().len(), committed_events);

    // A stale expected revision reports both coordinates.
    let stale = editor
        .apply(command(0, "99999999-9999-4999-8999-999999999988", rename))
        .unwrap_err();
    assert_eq!(stale.code, "REVISION_CONFLICT");
    assert_eq!(stale.data["expectedRevision"], 0);
    assert_eq!(stale.data["actualRevision"], 1);

    // A proposal for a run that was never recorded fails without a journal entry.
    let error = editor
        .apply(command(
            1,
            "99999999-9999-4999-8999-999999999987",
            json!({"type": "anchors.propose", "runId": RUN_ID, "observationId": OBSERVATION_ID,
                   "actor": "editor", "anchorId": ANCHOR_ID}),
        ))
        .unwrap_err();
    assert!(
        matches!(
            error.code.as_str(),
            "TRANSACTION_CONFLICT" | "NOT_FOUND" | "VALIDATION_FAILED"
        ),
        "missing run: {error:?}"
    );
    assert_eq!(editor.revision(), 1);
    assert_eq!(journal(editor.project()).len(), 0);
    assert_eq!(
        editor.project()["semanticAnchors"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // Once the run exists, a proposal that still names an unknown observation also fails.
    let mut editor = reviewed();
    let error = editor
        .apply(command(
            1,
            "99999999-9999-4999-8999-999999999986",
            json!({"type": "anchors.propose", "runId": RUN_ID, "observationId": MISSING_ID,
                   "actor": "editor", "anchorId": MISSING_ID}),
        ))
        .unwrap_err();
    assert!(
        matches!(
            error.code.as_str(),
            "TRANSACTION_CONFLICT" | "NOT_FOUND" | "VALIDATION_FAILED"
        ),
        "missing observation: {error:?}"
    );
    assert_eq!(editor.revision(), 1);
    assert_eq!(journal(editor.project()).len(), 2);
}

#[test]
fn sourced_anchors_without_review_or_with_a_degenerate_subject_box_fail_in_core_not_only_in_schema()
{
    // The approved schema now carries the `if`/`then` source conditional and the numeric
    // `exclusiveMinimum` that the shared validator understands, so the document is rejected at
    // the schema boundary first. Core keeps its own independent checks for the same rules, so a
    // typed Rust caller that never runs the schema still cannot load the document. The
    // document is taken straight from the approved fixture, so this case does not depend on
    // any command being implemented.
    let mut forged = v12_project();
    forged["semanticAnchors"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|anchor| anchor["id"] == ANCHOR_ID)
        .unwrap()
        .as_object_mut()
        .unwrap()
        .remove("review");
    let schema_error = contract(Contract::Project)
        .validate(&forged)
        .expect_err("the schema rejects a sourced anchor without review");
    assert_eq!(schema_error.code, "VALIDATION_FAILED");
    assert_eq!(
        schema_error.data["path"],
        json!("/semanticAnchors/1/review")
    );
    let error = open_error(forged);
    assert_eq!(error.code, "VALIDATION_FAILED");

    let mut zero_width = v12_project();
    let anchor = zero_width["semanticAnchors"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|anchor| anchor["id"] == ANCHOR_ID)
        .unwrap();
    anchor["bbox"]["width"] = json!(0.0);
    let schema_error = contract(Contract::Project)
        .validate(&zero_width)
        .expect_err("exclusiveMinimum rejects a degenerate measurement rectangle");
    assert_eq!(schema_error.code, "VALIDATION_FAILED");
    assert_eq!(
        schema_error.data["path"],
        json!("/semanticAnchors/1/bbox/width")
    );
    let error = open_error(zero_width);
    assert_eq!(error.code, "VALIDATION_FAILED");

    // Total-bounds overflow cannot be expressed in draft-07, so core is the only gate and
    // must stay one.
    let mut overflow = v12_project();
    let anchor = overflow["semanticAnchors"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|anchor| anchor["id"] == ANCHOR_ID)
        .unwrap();
    anchor["bbox"]["x"] = json!(0.95);
    contract(Contract::Project)
        .validate(&overflow)
        .expect("draft-07 cannot express x + width <= 1");
    let error = open_error(overflow);
    assert_eq!(error.code, "VALIDATION_FAILED");

    // A sourced anchor must also keep an immutable run link: an unprovable source chain fails
    // at the core trust boundary even though every individual value is schema-valid.
    let mut unlinked = v12_project();
    unlinked["semanticAnchors"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|anchor| anchor["id"] == ANCHOR_ID)
        .unwrap()["source"]["observationId"] = json!(MISSING_ID);
    contract(Contract::Project)
        .validate(&unlinked)
        .expect("an unknown observation id is still a well-formed UUID");
    let error = open_error(unlinked);
    assert_eq!(error.code, "VALIDATION_FAILED");

    // Confidence range is expressible in draft-07, so the schema rejects it first.
    let mut bad_confidence = v12_project();
    bad_confidence["perceptionRuns"][0]["observations"][0]["confidence"] = json!(1.5);
    assert!(contract(Contract::Project)
        .validate(&bad_confidence)
        .is_err());
}

const MANUAL_ID: &str = "55555555-5555-4555-8555-555555555554";
const NEW_MANUAL_ID: &str = "55555555-5555-4555-8555-5555555555aa";
const VARIANT_A: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const VARIANT_B: &str = "aaaaaaaa-0000-4000-8000-000000000002";
const CANVAS_ID: &str = "22222222-2222-4222-8222-222222222222";
const SFX_ASSET_ID: &str = "33333333-3333-4333-8333-333333333334";
const FOOTAGE_ASSET_ID: &str = "33333333-3333-4333-8333-333333333333";
const ACCEPT_COMMAND: &str = "99999999-9999-4999-8999-999999999979";

/// One in-place edit of a persisted document, used to forge a protected field.
type Forge = fn(&mut Value);

/// The canonical suggestion the fixed algorithm produces for the approved anchor.
fn suggestion() -> Value {
    let mut suggestion = json!({
        "suggestionId": "00000000-0000-4000-8000-000000000000",
        "projectId": base()["id"],
        "sourceRevision": 1,
        "runId": RUN_ID,
        "observationId": OBSERVATION_ID,
        "anchorId": ANCHOR_ID,
        "cueId": ANCHOR_ID,
        "atMicros": "0",
        "sfxAssetId": SFX_ASSET_ID,
        "gainDb": 0,
        "reason": "approved-anchor-audio-v1",
        "confidence": 0.91,
        "canvasId": CANVAS_ID,
        "selection": {"kind": "matrix", "variantIds": [VARIANT_A, VARIANT_B]},
        "suggestionHash": "sha256:0000000000000000000000000000000000000000000000000000000000000000"
    });
    suggestion["suggestionId"] = json!(nle_core::digest::deterministic_uuid(&json!({
        "recipe": "approved-anchor-audio-v1",
        "projectId": base()["id"],
        "sourceRevision": 1,
        "runId": RUN_ID,
        "observationId": OBSERVATION_ID,
        "anchorId": ANCHOR_ID,
        "atMicros": "0",
        "sfxAssetId": SFX_ASSET_ID,
        "canvasId": CANVAS_ID,
        "selection": {"kind": "matrix", "variantIds": [VARIANT_A, VARIANT_B]},
    })));
    let hash = nle_core::cue_suggestion_hash(&suggestion).unwrap();
    suggestion["suggestionHash"] = json!(hash);
    suggestion
}

fn suggestion_id() -> String {
    suggestion()["suggestionId"].as_str().unwrap().to_owned()
}

/// Recompute the suggestion hash after an in-place field edit (for negative cases).
fn reseal(mut suggestion: Value) -> Value {
    suggestion["suggestionHash"] =
        json!("sha256:0000000000000000000000000000000000000000000000000000000000000000");
    let hash = nle_core::cue_suggestion_hash(&suggestion).unwrap();
    suggestion["suggestionHash"] = json!(hash);
    suggestion
}

/// Recompute both the deterministic suggestion id and hash after an in-place edit.
fn resign(mut suggestion: Value) -> Value {
    suggestion["suggestionId"] = json!(nle_core::digest::deterministic_uuid(&json!({
        "recipe": "approved-anchor-audio-v1",
        "projectId": suggestion["projectId"],
        "sourceRevision": suggestion["sourceRevision"],
        "runId": suggestion["runId"],
        "observationId": suggestion["observationId"],
        "anchorId": suggestion["anchorId"],
        "atMicros": suggestion["atMicros"],
        "sfxAssetId": suggestion["sfxAssetId"],
        "canvasId": suggestion["canvasId"],
        "selection": suggestion["selection"],
    })));
    reseal(suggestion)
}

fn accept() -> Value {
    json!({"type": "cue.accept_suggestion", "suggestion": suggestion(), "actor": "editor"})
}

/// The reviewed subject plus its accepted cue, at revision 2.
fn accepted() -> Editor {
    let mut editor = reviewed();
    editor.apply(command(1, ACCEPT_COMMAND, accept())).unwrap();
    assert_eq!(editor.revision(), 2);
    editor
}

fn cue_ids(project: &Value) -> Vec<String> {
    project["cueToSfx"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cue| cue["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn the_journal_pins_every_review_field_of_a_sourced_anchor() {
    let editor = reviewed();
    let approved = editor.project().clone();
    assert_eq!(approved["semanticAnchors"][0]["id"], MANUAL_ID);
    assert!(approved["semanticAnchors"][0].get("source").is_none());

    // A review field that no journal event produced cannot be swapped in.
    let attempts: Vec<(&str, Forge, &str)> = vec![
        (
            "status",
            |project| project["semanticAnchors"][1]["review"]["status"] = json!("rejected"),
            "/semanticAnchors/1/review/status",
        ),
        (
            "actor",
            |project| project["semanticAnchors"][1]["review"]["actor"] = json!("intruder"),
            "/semanticAnchors/1/review/actor",
        ),
        (
            "overriddenFields",
            |project| {
                project["semanticAnchors"][1]["review"]["overriddenFields"] = json!(["startMicros"])
            },
            "/semanticAnchors/1/review/overriddenFields",
        ),
        (
            "label",
            |project| project["semanticAnchors"][1]["label"] = json!("forged"),
            "/semanticAnchors/1/label",
        ),
        (
            "bbox",
            |project| project["semanticAnchors"][1]["bbox"]["x"] = json!(0.2),
            "/semanticAnchors/1/bbox",
        ),
        (
            "start edge only",
            |project| project["semanticAnchors"][1]["startMicros"] = json!("1000"),
            "/semanticAnchors/1/startMicros",
        ),
        (
            "duration",
            |project| {
                project["semanticAnchors"][1]["startMicros"] = json!("1000");
                project["semanticAnchors"][1]["endMicros"] = json!("3000000");
            },
            "/semanticAnchors/1/startMicros",
        ),
    ];
    for (label, mutate, path) in attempts {
        let mut forged = approved.clone();
        mutate(&mut forged);
        let error = open_error(forged);
        assert_eq!(error.code, "VALIDATION_FAILED", "{label}: {error:?}");
        assert_eq!(error.data["path"], json!(path), "{label}: {error:?}");
    }

    // Removing the journal leaves a sourced anchor with no locatable review event.
    let mut stripped = approved.clone();
    stripped["perceptionReviewEvents"] = json!([]);
    let error = open_error(stripped);
    assert_eq!(error.code, "VALIDATION_FAILED");
    assert_eq!(error.data["path"], json!("/semanticAnchors/1/review"));

    // Every event belongs to exactly one applied revision.
    let mut skewed = approved.clone();
    skewed["perceptionReviewEvents"][1]["appliedRevision"] = json!(7);
    let error = open_error(skewed);
    assert_eq!(error.code, "VALIDATION_FAILED");
    assert_eq!(
        error.data["path"],
        json!("/perceptionReviewEvents/1/appliedRevision")
    );

    // Review state without provenance is a perception claim no run backs.
    let mut claimed = approved.clone();
    claimed["semanticAnchors"][0]["review"] = json!({"status": "approved", "actor": "editor"});
    let error = open_error(claimed);
    assert_eq!(error.code, "VALIDATION_FAILED");
    assert_eq!(error.data["path"], json!("/semanticAnchors/0/review"));

    // A whole-interval translation is what a timeline command performs and stays loadable.
    let mut shifted = approved.clone();
    shifted["semanticAnchors"][1]["startMicros"] = json!("1000");
    shifted["semanticAnchors"][1]["endMicros"] = json!("2001000");
    Editor::new(shifted).expect("a whole-interval timeline shift keeps the journal interval");

    // The document the commands produced survives save/load unchanged.
    let saved = serde_json::to_string(&approved).unwrap();
    let reloaded = Editor::from_json(&saved).expect("admitted truth reloads");
    assert_eq!(reloaded.project(), &approved);
}

#[test]
fn inline_project_cannot_import_unadmitted_truth() {
    let editor = reviewed();
    let admitted = serde_json::to_string(editor.project()).unwrap();
    // Truth a command admitted is a project this kernel opens.
    assert_eq!(
        Editor::from_json(&admitted).unwrap().project(),
        editor.project()
    );
    assert_eq!(
        nle_core::project_round_trip(&admitted).unwrap(),
        *editor.project()
    );

    // An inline document that imports an observation as a second approved anchor, without
    // the command that would have journalled it, is not admitted.
    let mut imported = editor.project().clone();
    let mut smuggled = imported["semanticAnchors"][1].clone();
    smuggled["id"] = json!(MISSING_ID);
    smuggled["review"] = json!({"status": "approved", "actor": "intruder"});
    imported["semanticAnchors"]
        .as_array_mut()
        .unwrap()
        .push(smuggled);
    assert!(nle_core::truth::is_sourced(&imported["semanticAnchors"][2]));
    assert!(!nle_core::truth::is_sourced(
        &imported["semanticAnchors"][0]
    ));
    assert!(nle_core::truth::carries_perception_truth(&imported));
    let error = open_error(imported.clone());
    assert_eq!(error.code, "VALIDATION_FAILED");
    assert_eq!(error.data["path"], json!("/semanticAnchors/2/review"));
    let inline = serde_json::to_string(&imported).unwrap();
    assert!(nle_core::project_round_trip(&inline).is_err());
    assert!(Editor::from_json(&inline).is_err());

    // A document without perception truth is still an ordinary project.
    assert!(!nle_core::truth::carries_perception_truth(&base()));
}

#[test]
fn sourced_anchor_positions_survive_remove_and_reinsert() {
    let mut editor = reviewed();
    let before = editor.project().clone();
    let manual = before["semanticAnchors"][0].clone();

    // Moving the manual anchor past the sourced one displaces a protected position, whether
    // it is spelled as remove+add or as a single `move`.
    for operations in [
        json!([
            {"op": "remove", "path": "/semanticAnchors/0"},
            {"op": "add", "path": "/semanticAnchors/1", "value": manual}
        ]),
        json!([{"op": "move", "from": "/semanticAnchors/0", "path": "/semanticAnchors/1"}]),
    ] {
        let error = editor
            .apply(command(
                1,
                "99999999-9999-4999-8999-999999999984",
                json!({"type": "project.patch", "patch": {"operations": operations}}),
            ))
            .unwrap_err();
        assert_eq!(error.code, "TRANSACTION_CONFLICT", "{error:?}");
        assert_eq!(error.data["reason"], "array_index_drift");
        assert_eq!(error.data["path"], "/semanticAnchors");
        assert_eq!(editor.revision(), 1);
        assert_eq!(editor.project(), &before);
    }

    // Appending a genuinely new manual anchor at the end keeps every shared position.
    let mut appended = manual.clone();
    appended["id"] = json!(NEW_MANUAL_ID);
    editor
        .apply(command(
            1,
            "99999999-9999-4999-8999-999999999983",
            json!({"type": "project.patch", "patch": {"operations": [
                {"op": "add", "path": "/semanticAnchors/-", "value": appended}
            ]}}),
        ))
        .unwrap();
    assert_eq!(editor.revision(), 2);
    let ids: Vec<&str> = editor.project()["semanticAnchors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|anchor| anchor["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec![MANUAL_ID, ANCHOR_ID, NEW_MANUAL_ID]);
}

#[test]
fn an_observation_is_proposed_once_and_review_decisions_stay_final() {
    // An approved observation cannot be proposed again, under its own id or an alias.
    for anchor_id in [ANCHOR_ID, MISSING_ID] {
        let mut editor = reviewed();
        let before = editor.project().clone();
        let error = editor
            .apply(command(
                1,
                "99999999-9999-4999-8999-999999999982",
                json!({"type": "anchors.propose", "runId": RUN_ID,
                       "observationId": OBSERVATION_ID, "actor": "editor",
                       "anchorId": anchor_id}),
            ))
            .unwrap_err();
        assert_eq!(error.code, "TRANSACTION_CONFLICT", "{error:?}");
        assert_eq!(error.data["path"], "/observationId");
        assert_eq!(editor.revision(), 1);
        assert_eq!(editor.project(), &before, "{anchor_id}");
        assert_eq!(journal(editor.project()).len(), 2);
        assert_eq!(
            anchor(editor.project(), ANCHOR_ID)["review"]["status"],
            "approved"
        );
        assert_eq!(anchor(editor.project(), ANCHOR_ID)["label"], "performer");
    }

    // A proposal that is still only proposed is refused as well.
    let mut editor = Editor::new(base()).unwrap();
    editor
        .apply(transaction(0, PROPOSE_COMMAND, vec![record(), propose()]))
        .unwrap();
    let before = editor.project().clone();
    let error = editor
        .apply(command(
            1,
            "99999999-9999-4999-8999-999999999981",
            json!({"type": "anchors.propose", "runId": RUN_ID,
                   "observationId": OBSERVATION_ID, "actor": "editor"}),
        ))
        .unwrap_err();
    assert_eq!(error.code, "TRANSACTION_CONFLICT");
    assert_eq!(editor.revision(), 1);
    assert_eq!(editor.project(), &before);
    assert_eq!(journal(editor.project()).len(), 1);

    // An explicit later review decision still applies and still reloads.
    let mut editor = reviewed();
    editor
        .apply(command(
            1,
            "99999999-9999-4999-8999-999999999980",
            json!({"type": "anchors.review", "anchorId": ANCHOR_ID, "actor": "reviewer",
                   "status": "rejected"}),
        ))
        .unwrap();
    assert_eq!(
        anchor(editor.project(), ANCHOR_ID)["review"]["status"],
        "rejected"
    );
    assert_eq!(journal(editor.project()).len(), 3);
    let saved = serde_json::to_string(editor.project()).unwrap();
    assert_eq!(
        Editor::from_json(&saved).unwrap().project(),
        editor.project()
    );
}

#[test]
fn accepted_cues_keep_their_acceptance_and_follow_only_their_anchor() {
    let mut editor = accepted();
    let before = editor.project().clone();
    let cue = before["cueToSfx"][0].clone();
    assert_eq!(cue["source"]["anchorId"], ANCHOR_ID);
    assert_eq!(cue["cueId"], ANCHOR_ID);
    assert_eq!(cue_ids(&before), vec![suggestion_id()]);

    // Generic cue.link_sfx may not keep the source and rewrite the acceptance.
    let attempts: Vec<(&str, Forge)> = vec![
        ("gain", |cue| cue["gainDb"] = json!(6)),
        ("approval actor", |cue| {
            cue["approval"]["actor"] = json!("intruder")
        }),
        ("approval revision", |cue| {
            cue["approval"]["approvedRevision"] = json!(9)
        }),
        ("time", |cue| cue["atMicros"] = json!("150000")),
        ("confidence", |cue| cue["source"]["confidence"] = json!(0.5)),
        ("suggestion hash", |cue| {
            cue["source"]["suggestionHash"] = json!(format!("sha256:{}", "1".repeat(64)))
        }),
        ("asset", |cue| cue["sfxAssetId"] = json!(FOOTAGE_ASSET_ID)),
    ];
    for (label, mutate) in attempts {
        let mut forged = cue.clone();
        mutate(&mut forged);
        let error = editor
            .apply(command(
                2,
                "99999999-9999-4999-8999-999999999978",
                json!({"type": "cue.link_sfx", "cue": forged}),
            ))
            .unwrap_err();
        assert_eq!(error.code, "TRANSACTION_CONFLICT", "{label}: {error:?}");
        assert_eq!(editor.revision(), 2, "{label}");
        assert_eq!(editor.project(), &before, "{label}");
    }

    // A manual cue stays legacy behaviour: it carries no acceptance to protect.
    let mut manual = cue.clone();
    manual["id"] = json!("77777777-7777-4777-8777-777777777778");
    manual.as_object_mut().unwrap().remove("source");
    manual.as_object_mut().unwrap().remove("approval");
    editor
        .apply(command(
            2,
            "99999999-9999-4999-8999-999999999977",
            json!({"type": "cue.link_sfx", "cue": manual}),
        ))
        .unwrap();
    assert_eq!(editor.revision(), 3);
    let mut retuned = manual.clone();
    retuned["gainDb"] = json!(-3);
    editor
        .apply(command(
            3,
            "99999999-9999-4999-8999-999999999976",
            json!({"type": "cue.link_sfx", "cue": retuned}),
        ))
        .unwrap();
    assert_eq!(editor.revision(), 4);
    assert_eq!(
        cue_ids(editor.project()),
        vec![suggestion_id(), manual["id"].as_str().unwrap().to_owned()]
    );

    // An explicit override moves the accepted cue by exactly the anchor's own delta and
    // leaves the acceptance receipt untouched.
    let mut editor = accepted();
    let receipt = editor.project()["cueToSfx"][0].clone();
    editor
        .apply(command(
            2,
            OVERRIDE_COMMAND,
            json!({
                "type": "anchors.override",
                "anchorId": ANCHOR_ID,
                "actor": "reviewer",
                "patch": {"operations": [
                    {"op": "replace", "path": "/startMicros", "value": "200000"},
                    {"op": "replace", "path": "/endMicros", "value": "2200000"}
                ]}
            }),
        ))
        .unwrap();
    let followed = &editor.project()["cueToSfx"][0];
    assert_eq!(followed["atMicros"], "200000");
    assert_eq!(followed["source"], receipt["source"]);
    assert_eq!(followed["approval"], receipt["approval"]);
    assert_eq!(followed["gainDb"], receipt["gainDb"]);
    let saved = serde_json::to_string(editor.project()).unwrap();
    assert_eq!(
        Editor::from_json(&saved).unwrap().project(),
        editor.project()
    );

    // A "follow" that is not the anchor's own delta rolls the whole command back.
    let mut editor = accepted();
    let before = editor.project().clone();
    let error = editor
        .apply(transaction(
            2,
            "99999999-9999-4999-8999-999999999975",
            vec![
                json!({"type": "anchors.override", "anchorId": ANCHOR_ID, "actor": "reviewer",
                "patch": {"operations": [
                    {"op": "replace", "path": "/startMicros", "value": "200000"}
                ]}}),
                json!({"type": "project.patch", "patch": {"operations": [
                    {"op": "replace", "path": "/cueToSfx/0/atMicros",
                     "value": "900000"}
                ]}}),
            ],
        ))
        .unwrap_err();
    assert_eq!(error.code, "TRANSACTION_CONFLICT", "{error:?}");
    assert_eq!(error.data["commandPath"], json!([1]));
    assert_eq!(
        error.data["path"],
        json!(format!("/cueToSfx/{}/atMicros", suggestion_id()))
    );
    assert_eq!(editor.revision(), 2);
    assert_eq!(editor.project(), &before);
    assert_eq!(anchor(editor.project(), ANCHOR_ID)["startMicros"], "0");
}

#[test]
fn cue_acceptance_recomputes_the_suggestion_against_the_current_project_and_run() {
    let wrong_canvas = {
        let mut s = suggestion();
        s["canvasId"] = json!("22222222-2222-4222-8222-222222222223");
        resign(s)
    };
    let wrong_selection = {
        let mut s = suggestion();
        s["selection"] = json!({"kind": "base"});
        resign(s)
    };
    let footage_asset = {
        let mut s = suggestion();
        s["sfxAssetId"] = json!(FOOTAGE_ASSET_ID);
        resign(s)
    };
    let non_start_time = {
        let mut s = suggestion();
        s["atMicros"] = json!("100000");
        resign(s)
    };
    let nonzero_gain = {
        let mut s = suggestion();
        s["gainDb"] = json!(6);
        resign(s)
    };
    let forged_confidence = {
        let mut s = suggestion();
        s["confidence"] = json!(0.5);
        resign(s)
    };
    let forged_id = {
        let mut s = suggestion();
        s["suggestionId"] = json!("88888888-8888-4888-8888-888888888888");
        reseal(s)
    };
    let forged_hash = {
        let mut s = suggestion();
        s["suggestionHash"] = json!(format!("sha256:{}", "f".repeat(64)));
        s
    };
    let cases = [
        ("wrong canvas", wrong_canvas),
        ("wrong selection", wrong_selection),
        ("footage asset", footage_asset),
        ("non-start time", non_start_time),
        ("nonzero gain", nonzero_gain),
        ("forged confidence", forged_confidence),
        ("forged suggestion id", forged_id),
        ("forged suggestion hash", forged_hash),
    ];
    for (label, forged) in cases {
        let mut editor = reviewed();
        let before = editor.project().clone();
        let error = editor
            .apply(command(
                1,
                ACCEPT_COMMAND,
                json!({"type": "cue.accept_suggestion", "suggestion": forged, "actor": "editor"}),
            ))
            .unwrap_err();
        assert_eq!(error.code, "TRANSACTION_CONFLICT", "{label}: {error:?}");
        assert_eq!(editor.revision(), 1, "{label}");
        assert_eq!(editor.project(), &before, "{label}");
        assert!(cue_ids(editor.project()).is_empty(), "{label}");
    }
}

#[test]
fn load_rejects_forged_sourced_confidence_and_cue_context() {
    let original = accepted().project().clone();

    let mut forged_anchor = original.clone();
    forged_anchor["semanticAnchors"][1]["confidence"] = json!(0.01);
    let error = open_error(forged_anchor);
    assert_eq!(error.code, "VALIDATION_FAILED");
    assert_eq!(error.data["path"], json!("/semanticAnchors/1/confidence"));

    let mut forged_cue_confidence = original.clone();
    forged_cue_confidence["cueToSfx"][0]["source"]["confidence"] = json!(0.5);
    let error = open_error(forged_cue_confidence);
    assert_eq!(error.code, "VALIDATION_FAILED");
    assert_eq!(error.data["path"], json!("/cueToSfx/0/source/confidence"));

    let mut forged_cue_selection = original.clone();
    forged_cue_selection["cueToSfx"][0]["source"]["selection"] = json!({"kind": "base"});
    let error = open_error(forged_cue_selection);
    assert_eq!(error.code, "VALIDATION_FAILED");
    assert_eq!(error.data["path"], json!("/cueToSfx/0/source/selection"));

    let mut forged_cue_asset = original.clone();
    forged_cue_asset["cueToSfx"][0]["sfxAssetId"] = json!(FOOTAGE_ASSET_ID);
    let error = open_error(forged_cue_asset);
    assert_eq!(error.code, "VALIDATION_FAILED");
    assert_eq!(error.data["path"], json!("/cueToSfx/0/sfxAssetId"));
}

#[test]
fn move_and_copy_cannot_smuggle_truth_through_a_nested_transaction() {
    // A nested transaction that admits truth and then forges a root replacement rolls back
    // completely: no run, no anchor, no journal event and no revision.
    let mut editor = Editor::new(base()).unwrap();
    let before = editor.project().clone();
    let error = editor
        .apply(transaction(
            0,
            PROPOSE_COMMAND,
            vec![
                record(),
                propose(),
                review("approved", "editor"),
                json!({"type": "project.patch", "patch": {"operations": [
                    {"op": "replace", "path": "", "value": base()}
                ]}}),
            ],
        ))
        .unwrap_err();
    assert_eq!(error.code, "TRANSACTION_CONFLICT", "{error:?}");
    assert_eq!(error.data["commandPath"], json!([3]));
    assert_eq!(error.data["path"], json!("/perceptionRuns"));
    assert_eq!(editor.revision(), 0);
    assert_eq!(editor.project(), &before);
    assert!(editor.project()["perceptionRuns"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(journal(editor.project()).is_empty());
    assert_eq!(
        editor.project()["semanticAnchors"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // A root copy and a copied sourced anchor cannot hide a protected change either. The
    // command schema already refuses a root pointer, so the closed boundary is asserted by
    // code class rather than by one spelling.
    for operations in [
        json!([{"op": "copy", "from": "/perceptionRuns/0", "path": ""}]),
        json!([{"op": "copy", "from": "/semanticAnchors/1", "path": "/semanticAnchors/0"}]),
    ] {
        let mut editor = reviewed();
        let before = editor.project().clone();
        let error = editor
            .apply(command(
                1,
                "99999999-9999-4999-8999-999999999974",
                json!({"type": "project.patch", "patch": {"operations": operations}}),
            ))
            .unwrap_err();
        assert!(
            matches!(
                error.code.as_str(),
                "VALIDATION_FAILED" | "TRANSACTION_CONFLICT"
            ),
            "{error:?}"
        );
        assert_eq!(editor.revision(), 1);
        assert_eq!(editor.project(), &before);
    }
}
