//! M3 Sprint 1 Red regressions — admitted run handles, immutable run truth and the
//! approved-anchor cue recommendation.
//!
//! The service is built with a deliberately non-media executable: an empty timeline renders
//! in-process, so these cases never decode media. Everything goes through the frozen public
//! RPC surface (`Service::handle`).
mod m3_test_support;

use m3_test_support::{open_locator, save_document, service_at, Scratch};
use nle_bridge::{request, Service};
use nle_core::schema::{contract, Contract};
use serde_json::{json, Value};

const RUN_ID: &str = "44444444-4444-4444-8444-444444444444";
const OBSERVATION_ID: &str = "44444444-4444-4444-8444-444444444445";
const ANCHOR_ID: &str = "55555555-5555-4555-8555-555555555555";
const AUDIO_ASSET: &str = "33333333-3333-4333-8333-333333333334";
const CANVAS: &str = "22222222-2222-4222-8222-222222222222";
const VARIANT_A: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const VARIANT_B: &str = "aaaaaaaa-0000-4000-8000-000000000002";

fn v12_project() -> Value {
    serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project-v12.valid.json"
    ))
    .unwrap()
}

/// Revision 0, no perception truth yet, audio asset present, legacy beat anchor only.
///
/// The timeline is empty: an admitted run is measured in-process and never decodes media.
fn project() -> Value {
    let mut project = v12_project();
    project["revision"] = json!(0);
    project["tracks"] = json!([]);
    project["perceptionRuns"] = json!([]);
    project["perceptionReviewEvents"] = json!([]);
    project["cueToSfx"] = json!([]);
    project["semanticAnchors"] = json!([project["semanticAnchors"][0].clone()]);
    for variant in project["variants"].as_array_mut().unwrap() {
        variant["baseRevision"] = json!(0);
    }
    project
}

/// The same empty timeline at the fixture's run revision: it already carries the approved
/// fixture's recorded *semantic* run (revision 3), so review commands can source from it.
fn recorded_project() -> Value {
    let mut project = v12_project();
    project["revision"] = json!(3);
    project["tracks"] = json!([]);
    project["perceptionReviewEvents"] = json!([]);
    project["cueToSfx"] = json!([]);
    project["semanticAnchors"] = json!([]);
    for variant in project["variants"].as_array_mut().unwrap() {
        variant["baseRevision"] = json!(3);
    }
    project
}

/// Create a new, empty document from an inline project (the only inline lane).
fn open_service(scratch: &Scratch, project: Value) -> Service {
    let service = service_at(scratch);
    let opened = service.handle(request(
        json!(0),
        "core.project.open",
        json!({"project": project}),
    ));
    assert!(opened.get("result").is_some(), "{opened}");
    service
}

/// Reopen a saved document through its project-relative confined locator.
///
/// Perception truth is only loaded from a saved document; an inline project is the creation
/// lane for an empty document and never carries runs, a review journal, sourced anchors or
/// sourced cues.
fn open_saved_service(scratch: &Scratch, project: Value) -> Service {
    let service = service_at(scratch);
    let locator = save_document(&service, "state/project.json", &project);
    let opened = open_locator(&service, &locator);
    assert!(opened.get("result").is_some(), "{opened}");
    service
}

fn call(service: &Service, version: &str, method: &str, params: Value) -> Value {
    let mut request = request(json!(1), method, params);
    request["contractVersion"] = json!(version);
    service.handle(request)
}

fn analyze(service: &Service, revision: u64) -> Value {
    let response = call(
        service,
        "1.2.0",
        "perception.runs.analyze",
        json!({"expectedRevision": revision, "analysisMicros": "0", "canvasId": CANVAS,
               "selection": {"kind": "base"}}),
    );
    assert!(response.get("error").is_none(), "{response}");
    response["result"].clone()
}

fn record(service: &Service, revision: u64, command_id: &str, run: &Value, handle: &str) -> Value {
    call(
        service,
        "1.2.0",
        "core.command.apply",
        json!({"command": {
            "commandId": command_id,
            "expectedRevision": revision,
            "body": {"type": "perception.runs.record", "run": run, "runHandle": handle}
        }}),
    )
}

fn error_code(response: &Value) -> i64 {
    response["error"]["code"].as_i64().unwrap_or(0)
}

fn snapshot(service: &Service) -> Value {
    service.project_snapshot(None).unwrap().as_ref().clone()
}

#[test]
fn an_admitted_run_handle_materializes_truth_exactly_once_and_only_for_its_own_session() {
    let scratch = Scratch::new("nle-m3-runs");
    let service = open_service(&scratch, project());
    let analyzed = analyze(&service, 0);
    let run = analyzed["run"].clone();
    let handle = analyzed["runHandle"].as_str().unwrap().to_owned();

    let recorded = record(
        &service,
        0,
        "99999999-9999-4999-8999-999999999960",
        &run,
        &handle,
    );
    assert!(recorded.get("error").is_none(), "{recorded}");
    assert_eq!(recorded["result"]["revision"], 1);
    let truth = snapshot(&service);
    assert_eq!(truth["perceptionRuns"].as_array().unwrap().len(), 1);
    assert_eq!(truth["perceptionRuns"][0], run);

    // A successful record consumes the handle.
    let replay = record(
        &service,
        1,
        "99999999-9999-4999-8999-999999999961",
        &run,
        &handle,
    );
    assert!(replay.get("error").is_some(), "handle replay: {replay}");
    assert_eq!(snapshot(&service), truth);
    assert_eq!(snapshot(&service)["revision"], 1);

    // A tampered payload under a fresh handle is rejected without truth.
    let fresh = analyze(&service, 1);
    let mut tampered = fresh["run"].clone();
    tampered["analysisMicros"] = json!("1");
    let forged = record(
        &service,
        1,
        "99999999-9999-4999-8999-999999999962",
        &tampered,
        fresh["runHandle"].as_str().unwrap(),
    );
    assert!(forged.get("error").is_some(), "tampered run: {forged}");
    assert_eq!(
        snapshot(&service)["perceptionRuns"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // A handle minted by another service instance (another activation) is not accepted.
    let other_scratch = Scratch::new("nle-m3-runs");
    let other = open_service(&other_scratch, project());
    let foreign = analyze(&other, 0);
    let response = record(
        &service,
        1,
        "99999999-9999-4999-8999-999999999963",
        &foreign["run"].clone(),
        foreign["runHandle"].as_str().unwrap(),
    );
    assert!(
        response.get("error").is_some(),
        "foreign handle: {response}"
    );
    assert_eq!(
        snapshot(&service)["perceptionRuns"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // A stale source revision cannot be rebound silently: rerun the analysis instead.
    let stale = analyze(&service, 1);
    let edited = call(
        &service,
        "1.2.0",
        "core.command.apply",
        json!({"command": {
            "commandId": "99999999-9999-4999-8999-999999999964",
            "expectedRevision": 1,
            "body": {"type": "project.patch", "patch": {"operations": [
                {"op": "replace", "path": "/name", "value": "edited after analysis"}
            ]}}
        }}),
    );
    assert!(edited.get("error").is_none(), "{edited}");
    let before = snapshot(&service);
    let response = record(
        &service,
        2,
        "99999999-9999-4999-8999-999999999965",
        &stale["run"].clone(),
        stale["runHandle"].as_str().unwrap(),
    );
    assert!(response.get("error").is_some(), "stale source: {response}");
    assert_eq!(snapshot(&service), before);
    assert_eq!(
        snapshot(&service)["perceptionRuns"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(snapshot(&service)["revision"], 2);
}

#[test]
fn cue_suggestions_follow_approved_anchors_and_acceptance_recomputes_at_the_current_revision() {
    let scratch = Scratch::new("nle-m3-runs");
    let service = open_saved_service(&scratch, recorded_project());
    let analyzed = analyze(&service, 3);
    let run = analyzed["run"].clone();
    let handle = analyzed["runHandle"].as_str().unwrap().to_owned();
    let reviewed = call(
        &service,
        "1.2.0",
        "core.command.apply",
        json!({"command": {
            "commandId": "99999999-9999-4999-8999-999999999950",
            "expectedRevision": 3,
            "body": {"type": "transaction.apply", "mode": "all_or_nothing", "commands": [
                {"type": "perception.runs.record", "run": run, "runHandle": handle},
                {"type": "anchors.propose", "runId": RUN_ID, "observationId": OBSERVATION_ID,
                 "actor": "editor", "anchorId": ANCHOR_ID},
                {"type": "anchors.review", "anchorId": ANCHOR_ID, "actor": "editor",
                 "status": "approved", "rationale": "approved subject"}
            ]}
        }}),
    );
    assert!(reviewed.get("error").is_none(), "{reviewed}");
    assert_eq!(reviewed["result"]["revision"], 4);

    let suggested = call(
        &service,
        "1.2.0",
        "perception.cues.suggest",
        json!({"expectedRevision": 4, "runId": RUN_ID, "canvasId": CANVAS,
               "selection": {"kind": "matrix", "variantIds": [VARIANT_A, VARIANT_B]}}),
    );
    assert!(suggested.get("error").is_none(), "{suggested}");
    let suggestions = suggested["result"]["suggestions"].as_array().unwrap();
    assert_eq!(suggestions.len(), 1, "{suggested}");
    let suggestion = suggestions[0].clone();
    contract(Contract::Rpc)
        .definition("CueSfxSuggestion", &suggestion)
        .unwrap_or_else(|error| panic!("{error:?}: {suggestion}"));
    assert_eq!(suggestion["cueId"], ANCHOR_ID);
    assert_eq!(suggestion["anchorId"], ANCHOR_ID);
    assert_eq!(suggestion["runId"], RUN_ID);
    assert_eq!(suggestion["observationId"], OBSERVATION_ID);
    assert_eq!(suggestion["sourceRevision"], 4);
    assert_eq!(suggestion["reason"], "approved-anchor-audio-v1");
    assert_eq!(suggestion["gainDb"], 0);
    assert_eq!(suggestion["atMicros"], "0");
    assert_eq!(suggestion["sfxAssetId"], AUDIO_ASSET);
    assert_eq!(suggestion["canvasId"], CANVAS);
    assert_eq!(
        suggestion["selection"],
        json!({"kind": "matrix", "variantIds": [VARIANT_A, VARIANT_B]})
    );
    assert!(suggestion["suggestionHash"]
        .as_str()
        .is_some_and(|hash| hash.starts_with("sha256:")));
    // Suggesting is read-only.
    assert_eq!(snapshot(&service)["revision"], 4);

    let accepted = call(
        &service,
        "1.2.0",
        "core.command.apply",
        json!({"command": {
            "commandId": "99999999-9999-4999-8999-999999999951",
            "expectedRevision": 4,
            "body": {"type": "cue.accept_suggestion", "suggestion": suggestion, "actor": "editor"}
        }}),
    );
    assert!(accepted.get("error").is_none(), "{accepted}");
    assert_eq!(accepted["result"]["revision"], 5);
    let truth = snapshot(&service);
    let cues = truth["cueToSfx"].as_array().unwrap();
    assert_eq!(cues.len(), 1, "{truth}");
    assert_eq!(cues[0]["cueId"], ANCHOR_ID);
    assert_eq!(cues[0]["sfxAssetId"], AUDIO_ASSET);
    assert_eq!(cues[0]["atMicros"], "0");
    assert_eq!(cues[0]["source"]["anchorId"], ANCHOR_ID);
    assert_eq!(cues[0]["source"]["runId"], RUN_ID);
    assert_eq!(cues[0]["approval"]["actor"], "editor");
    assert_eq!(cues[0]["approval"]["approvedRevision"], 5);
    // Raw truth is untouched by cue acceptance.
    assert_eq!(
        truth["perceptionRuns"][0]["observations"][0]["confidence"],
        0.91
    );

    // A suggestion computed before an edit cannot be accepted against the newer revision.
    let stale = call(
        &service,
        "1.2.0",
        "perception.cues.suggest",
        json!({"expectedRevision": 5, "runId": RUN_ID, "canvasId": CANVAS,
               "selection": {"kind": "matrix", "variantIds": [VARIANT_A, VARIANT_B]}}),
    );
    let stale_suggestion = stale["result"]["suggestions"][0].clone();
    let edited = call(
        &service,
        "1.2.0",
        "core.command.apply",
        json!({"command": {
            "commandId": "99999999-9999-4999-8999-999999999952",
            "expectedRevision": 5,
            "body": {"type": "project.patch", "patch": {"operations": [
                {"op": "replace", "path": "/name", "value": "edited"}
            ]}}
        }}),
    );
    assert!(edited.get("error").is_none(), "{edited}");
    let before = snapshot(&service);
    let rejected = call(
        &service,
        "1.2.0",
        "core.command.apply",
        json!({"command": {
            "commandId": "99999999-9999-4999-8999-999999999953",
            "expectedRevision": 6,
            "body": {"type": "cue.accept_suggestion", "suggestion": stale_suggestion,
                     "actor": "editor"}
        }}),
    );
    assert!(
        rejected.get("error").is_some(),
        "stale suggestion: {rejected}"
    );
    assert_eq!(snapshot(&service), before);
    assert_eq!(snapshot(&service)["cueToSfx"].as_array().unwrap().len(), 1);
    assert_eq!(snapshot(&service)["revision"], 6);
}

#[test]
fn a_matrix_run_is_admitted_and_recorded_under_its_own_selection_scope() {
    let scratch = Scratch::new("nle-m3-runs");
    let service = open_service(&scratch, project());
    let base = analyze(&service, 0);
    let matrix = call(
        &service,
        "1.2.0",
        "perception.runs.analyze",
        json!({"expectedRevision": 0, "analysisMicros": "0", "canvasId": CANVAS,
               "selection": {"kind": "matrix", "variantIds": [VARIANT_A]}}),
    );
    assert!(matrix.get("error").is_none(), "{matrix}");
    let run = matrix["result"]["run"].clone();
    let handle = matrix["result"]["runHandle"].as_str().unwrap().to_owned();
    // The matrix selection is measured under its own identity, never the base one.
    assert_eq!(
        run["selection"],
        json!({"kind": "matrix", "variantIds": [VARIANT_A]})
    );
    assert_ne!(
        run["inputFingerprint"], base["run"]["inputFingerprint"],
        "a matrix selection is a distinct immutable input"
    );

    // The receipt rebinds the matrix-evaluated document and its own MG scope on record, so an
    // admitted matrix run is recordable without ever being re-measured against the base
    // project.
    let recorded = record(
        &service,
        0,
        "99999999-9999-4999-8999-999999999930",
        &run,
        &handle,
    );
    assert!(recorded.get("error").is_none(), "{recorded}");
    assert_eq!(recorded["result"]["revision"], 1);
    assert_eq!(snapshot(&service)["perceptionRuns"][0], run);
    // Only the matrix receipt was consumed; the unrecorded base receipt stays admitted.
    let pending = service.pending_run_handles();
    assert_eq!(pending.len(), 1, "{pending:?}");
    assert_eq!(
        pending[0],
        base["runHandle"].as_str().unwrap(),
        "{pending:?}"
    );
}

#[test]
fn the_activation_identity_is_the_native_binding_and_never_a_request_member() {
    let scratch = Scratch::new("nle-m3-runs");
    let service = open_service(&scratch, project());

    // A direct RPC session binds no activation, so `None == None` admits and records.
    let direct = analyze(&service, 0);
    let recorded = record(
        &service,
        0,
        "99999999-9999-4999-8999-999999999910",
        &direct["run"],
        direct["runHandle"].as_str().unwrap(),
    );
    assert!(recorded.get("error").is_none(), "{recorded}");

    // A request can never name an activation: the analyze params are closed.
    let forged = call(
        &service,
        "1.2.0",
        "perception.runs.analyze",
        json!({"expectedRevision": 1, "analysisMicros": "0", "canvasId": CANVAS,
               "selection": {"kind": "base"}, "activation": "native-elsewhere"}),
    );
    assert_eq!(error_code(&forged), -32602, "{forged}");
    assert!(service.pending_run_handles().is_empty());

    // The binding the native lane calls is the only activation source. It drops every receipt
    // admitted for another scope instead of re-binding it.
    service
        .activate_perception_scope("native-activation-one")
        .unwrap();
    let scoped = analyze(&service, 1);
    let handle = scoped["runHandle"].as_str().unwrap().to_owned();
    service
        .activate_perception_scope("native-activation-two")
        .unwrap();
    let rebound = record(
        &service,
        1,
        "99999999-9999-4999-8999-999999999911",
        &scoped["run"],
        &handle,
    );
    assert!(rebound.get("error").is_some(), "{rebound}");
    let fresh = analyze(&service, 1);
    let accepted = record(
        &service,
        1,
        "99999999-9999-4999-8999-999999999912",
        &fresh["run"],
        fresh["runHandle"].as_str().unwrap(),
    );
    assert!(accepted.get("error").is_none(), "{accepted}");
    assert_eq!(
        snapshot(&service)["perceptionRuns"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    service.reset_perception_scope();
}

#[test]
fn unapproved_or_unresolvable_anchor_evidence_yields_no_suggestion() {
    let scratch = Scratch::new("nle-m3-runs");
    let service = open_saved_service(&scratch, recorded_project());
    let analyzed = analyze(&service, 3);
    let run = analyzed["run"].clone();
    let handle = analyzed["runHandle"].as_str().unwrap().to_owned();
    // Record the run and propose the anchor, but never approve it.
    let proposed = call(
        &service,
        "1.2.0",
        "core.command.apply",
        json!({"command": {
            "commandId": "99999999-9999-4999-8999-999999999940",
            "expectedRevision": 3,
            "body": {"type": "transaction.apply", "mode": "all_or_nothing", "commands": [
                {"type": "perception.runs.record", "run": run, "runHandle": handle},
                {"type": "anchors.propose", "runId": RUN_ID, "observationId": OBSERVATION_ID,
                 "actor": "editor", "anchorId": ANCHOR_ID}
            ]}
        }}),
    );
    assert!(proposed.get("error").is_none(), "{proposed}");
    assert_eq!(proposed["result"]["revision"], 4);

    let suggested = call(
        &service,
        "1.2.0",
        "perception.cues.suggest",
        json!({"expectedRevision": 4, "runId": RUN_ID, "canvasId": CANVAS,
               "selection": {"kind": "matrix", "variantIds": [VARIANT_A, VARIANT_B]}}),
    );
    match suggested.get("error") {
        Some(_) => {}
        None => assert_eq!(
            suggested["result"]["suggestions"],
            json!([]),
            "an unapproved anchor never becomes a cue suggestion: {suggested}"
        ),
    }
    assert_eq!(snapshot(&service)["cueToSfx"], json!([]));
    assert_eq!(snapshot(&service)["revision"], 4);

    // Wrong context: the run exists, the anchor is approved, but the canvas identity differs.
    let scratch = Scratch::new("nle-m3-runs");
    let service = open_saved_service(&scratch, recorded_project());
    let analyzed = analyze(&service, 3);
    let run = analyzed["run"].clone();
    let handle = analyzed["runHandle"].as_str().unwrap().to_owned();
    let reviewed = call(
        &service,
        "1.2.0",
        "core.command.apply",
        json!({"command": {
            "commandId": "99999999-9999-4999-8999-999999999941",
            "expectedRevision": 3,
            "body": {"type": "transaction.apply", "mode": "all_or_nothing", "commands": [
                {"type": "perception.runs.record", "run": run, "runHandle": handle},
                {"type": "anchors.propose", "runId": RUN_ID, "observationId": OBSERVATION_ID,
                 "actor": "editor", "anchorId": ANCHOR_ID},
                {"type": "anchors.review", "anchorId": ANCHOR_ID, "actor": "editor",
                 "status": "approved"}
            ]}
        }}),
    );
    assert!(reviewed.get("error").is_none(), "{reviewed}");
    let wrong_canvas = call(
        &service,
        "1.2.0",
        "perception.cues.suggest",
        json!({"expectedRevision": 4, "runId": RUN_ID,
               "canvasId": "22222222-2222-4222-8222-222222222223",
               "selection": {"kind": "matrix", "variantIds": [VARIANT_A, VARIANT_B]}}),
    );
    match wrong_canvas.get("error") {
        Some(_) => {}
        None => assert_eq!(
            wrong_canvas["result"]["suggestions"],
            json!([]),
            "a different canvas context must not inherit the anchor: {wrong_canvas}"
        ),
    }
}

#[test]
fn admission_is_bounded_activation_bound_and_never_duplicates_or_rebinds() {
    let scratch = Scratch::new("nle-m3-runs");
    let service = open_service(&scratch, project());

    // The store is bounded at 128 receipts and evicts the oldest, so a stale handle can never
    // be recorded after eviction.
    let first = analyze(&service, 0)["runHandle"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut last = first.clone();
    for _ in 0..nle_bridge::ADMISSION_LIMIT {
        last = analyze(&service, 0)["runHandle"]
            .as_str()
            .unwrap()
            .to_owned();
    }
    assert_eq!(nle_bridge::ADMISSION_LIMIT, 128);
    let pending = service.pending_run_handles();
    assert_eq!(pending.len(), nle_bridge::ADMISSION_LIMIT, "{pending:?}");
    assert!(!pending.contains(&first), "the oldest receipt was evicted");
    assert!(pending.contains(&last));
    let evicted = record(
        &service,
        0,
        "99999999-9999-4999-8999-999999999921",
        &analyze(&service, 0)["run"].clone(),
        &first,
    );
    assert!(evicted.get("error").is_some(), "{evicted}");
    assert_eq!(snapshot(&service)["revision"], 0);

    // One command cannot record the same admitted run twice.
    let admitted = analyze(&service, 0);

    // A v1.2 command body is unavailable on the legacy surface, even through apply.
    let legacy = service.handle(request(
        json!(9),
        "core.command.apply",
        json!({"command": {
            "commandId": "99999999-9999-4999-8999-999999999920",
            "expectedRevision": 0,
            "body": {"type": "perception.runs.record", "run": admitted["run"].clone(),
                     "runHandle": admitted["runHandle"].clone()}
        }}),
    ));
    assert_eq!(error_code(&legacy), -32601, "{legacy}");
    assert_eq!(snapshot(&service)["revision"], 0);
    let duplicated = call(
        &service,
        "1.2.0",
        "core.command.apply",
        json!({"command": {
            "commandId": "99999999-9999-4999-8999-999999999922",
            "expectedRevision": 0,
            "body": {"type": "transaction.apply", "mode": "all_or_nothing", "commands": [
                {"type": "perception.runs.record", "run": admitted["run"].clone(),
                 "runHandle": admitted["runHandle"].clone()},
                {"type": "perception.runs.record", "run": admitted["run"].clone(),
                 "runHandle": admitted["runHandle"].clone()}
            ]}
        }}),
    );
    assert!(duplicated.get("error").is_some(), "{duplicated}");
    assert_eq!(snapshot(&service)["revision"], 0);
    assert_eq!(snapshot(&service)["perceptionRuns"], json!([]));

    // A native activation change drops every pending receipt instead of re-binding it.
    service.activate_perception_scope("activation-one").unwrap();
    let scoped = analyze(&service, 0);
    let handle = scoped["runHandle"].as_str().unwrap().to_owned();
    service.activate_perception_scope("activation-two").unwrap();
    assert!(service.pending_run_handles().is_empty());
    let rebound = record(
        &service,
        0,
        "99999999-9999-4999-8999-999999999923",
        &scoped["run"].clone(),
        &handle,
    );
    assert!(rebound.get("error").is_some(), "{rebound}");
    assert_eq!(snapshot(&service)["revision"], 0);

    // The native record lane only accepts one admitted `perception.runs.record`.
    let fresh = analyze(&service, 0);
    let refused = service.record_admitted_run(json!({
        "commandId": "99999999-9999-4999-8999-999999999924",
        "expectedRevision": 0,
        "body": {"type": "project.patch", "patch": {"operations": []}}
    }));
    assert!(refused.is_err());
    let recorded = service
        .record_admitted_run(json!({
            "commandId": "99999999-9999-4999-8999-999999999925",
            "expectedRevision": 0,
            "body": {"type": "perception.runs.record", "run": fresh["run"].clone(),
                     "runHandle": fresh["runHandle"].clone()}
        }))
        .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(recorded["revision"], 1);
    assert_eq!(
        snapshot(&service)["perceptionRuns"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(snapshot(&service)["perceptionRuns"][0], fresh["run"]);
    service.reset_perception_scope();
}
