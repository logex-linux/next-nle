//! v1.2 additive round-trip checks. These use inline JSON on purpose: the shared fixture
//! directory is owned by the M3 fixture phase and pre-existing v1.0/v1.1 fixtures must stay
//! byte-identical.

use next_nle_contracts::{
    AnchorReviewStatus, CommandBody, ContractVersion, CueSfxSuggestion, EditorCommand,
    PerceptionBackend, PerceptionClassification, PerceptionDeterminismStatus, Project, RpcMethod,
    RpcRequest, SubjectEvidence, SubjectEvidenceClass, VariantSelection,
};
use serde_json::{json, Value};

const PROJECT_ID: &str = "11111111-1111-4111-8111-111111111111";
const CANVAS_ID: &str = "22222222-2222-4222-8222-222222222222";
const RUN_ID: &str = "33333333-3333-4333-8333-333333333333";
const OBSERVATION_ID: &str = "44444444-4444-4444-8444-444444444444";
const ANCHOR_ID: &str = "55555555-5555-4555-8555-555555555555";
const ASSET_ID: &str = "66666666-6666-4666-8666-666666666666";
const CUE_ID: &str = "77777777-7777-4777-8777-777777777777";
const SUGGESTION_ID: &str = "88888888-8888-4888-8888-888888888888";
const EVENT_ID: &str = "99999999-9999-4999-8999-999999999999";

fn hash(byte: char) -> String {
    format!("sha256:{}", byte.to_string().repeat(64))
}

fn perception_run() -> Value {
    json!({
        "id": RUN_ID,
        "projectId": PROJECT_ID,
        "backend": "rgba-edge-saliency-v1",
        "algorithmId": "rgba-edge-saliency",
        "algorithmVersion": "1.0.0",
        "backendFingerprint": hash('a'),
        "inputFingerprint": hash('b'),
        "sourceRevision": 2,
        "canvasId": CANVAS_ID,
        "analysisMicros": "1000000",
        "selection": { "kind": "matrix", "variantIds": [
            "aaaaaaaa-0000-4000-8000-000000000001",
            "aaaaaaaa-0000-4000-8000-000000000002"
        ]},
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
                { "trialId": "t1", "processId": "p1", "payloadHash": hash('c') },
                { "trialId": "t2", "processId": "p2", "payloadHash": hash('c') },
                { "trialId": "t3", "processId": "p3", "payloadHash": hash('c') }
            ],
            "cacheHit": { "payloadHash": hash('c'), "matched": true }
        },
        "observations": [
            {
                "observationId": OBSERVATION_ID,
                "kind": "subject",
                "label": "performer",
                "startMicros": "0",
                "endMicros": "1000000",
                "confidence": 0.91,
                "bbox": { "x": 0.1, "y": 0.2, "width": 0.3, "height": 0.4 },
                "classification": "semantic"
            },
            {
                "observationId": "44444444-4444-4444-8444-444444444445",
                "kind": "scene",
                "label": "salient region",
                "startMicros": "0",
                "endMicros": "1000000",
                "confidence": 0.4,
                "classification": "saliency"
            }
        ]
    })
}

fn project_json() -> Value {
    json!({
        "schemaVersion": "1.2.0",
        "id": PROJECT_ID,
        "name": "M3 Sprint 1",
        "revision": 3,
        "createdAt": "2026-12-15T00:00:00Z",
        "updatedAt": "2026-12-15T00:00:00Z",
        "timebase": { "unit": "microsecond", "fps": { "numerator": 30000, "denominator": 1001 } },
        "canvases": [{
            "id": CANVAS_ID,
            "aspectRatio": "16:9",
            "width": 1920,
            "height": 1080,
            "safeArea": { "top": 0.05, "right": 0.05, "bottom": 0.05, "left": 0.05 }
        }],
        "assets": [{
            "id": ASSET_ID,
            "kind": "audio",
            "relativePath": "media/sfx.wav",
            "contentHash": hash('d')
        }],
        "tracks": [],
        "semanticAnchors": [{
            "id": ANCHOR_ID,
            "kind": "subject",
            "label": "performer",
            "startMicros": "0",
            "endMicros": "1000000",
            "bbox": { "x": 0.1, "y": 0.2, "width": 0.3, "height": 0.4 },
            "confidence": 0.91,
            "metadata": {},
            "source": { "runId": RUN_ID, "observationId": OBSERVATION_ID },
            "review": { "status": "approved", "actor": "editor", "overriddenFields": ["label"] }
        }],
        "cueToSfx": [{
            "id": CUE_ID,
            "cueId": ANCHOR_ID,
            "atMicros": "100000",
            "sfxAssetId": ASSET_ID,
            "gainDb": 0.0,
            "reason": "approved-anchor-audio-v1",
            "source": {
                "runId": RUN_ID,
                "observationId": OBSERVATION_ID,
                "anchorId": ANCHOR_ID,
                "suggestionId": SUGGESTION_ID,
                "canvasId": CANVAS_ID,
                "selection": { "kind": "base" },
                "suggestionHash": hash('e'),
                "confidence": 0.91
            },
            "approval": { "actor": "editor", "approvedRevision": 2 }
        }],
        "variants": [],
        "perceptionRuns": [perception_run()],
        "perceptionReviewEvents": [{
            "eventId": EVENT_ID,
            "anchorId": ANCHOR_ID,
            "runId": RUN_ID,
            "observationId": OBSERVATION_ID,
            "actor": "editor",
            "expectedRevision": 2,
            "appliedRevision": 3,
            "status": "approved",
            "fields": ["label"],
            "before": {
                "label": "performer",
                "startMicros": "0",
                "endMicros": "1000000",
                "bbox": { "x": 0.1, "y": 0.2, "width": 0.3, "height": 0.4 }
            },
            "after": {
                "label": "performer (approved)",
                "startMicros": "0",
                "endMicros": "1000000",
                "bbox": { "x": 0.1, "y": 0.2, "width": 0.3, "height": 0.4 }
            },
            "rationale": "reviewed bounds"
        }]
    })
}

fn reserialize(value: &Value) -> Value {
    serde_json::to_value(value).expect("serialize back")
}

#[test]
fn v12_project_round_trips_perception_truth_and_review_state() {
    let raw = project_json();
    let project: Project = serde_json::from_value(raw.clone()).expect("v1.2 project");
    assert_eq!(project.schema_version, "1.2.0");
    assert_eq!(project.revision, 3);

    let runs = project.perception_runs.as_ref().expect("perceptionRuns");
    assert_eq!(runs.len(), 1);
    let run = &runs[0];
    assert_eq!(run.backend, PerceptionBackend::RgbaEdgeSaliencyV1);
    assert_eq!(run.source_revision, 2);
    assert_eq!(run.analysis_micros.to_string(), "1000000");
    assert_eq!(
        run.determinism.status,
        PerceptionDeterminismStatus::Deterministic
    );
    assert_eq!(run.determinism.trials.len(), 3);
    assert_eq!(
        run.selection,
        VariantSelection::Matrix {
            variant_ids: vec![
                "aaaaaaaa-0000-4000-8000-000000000001".to_string(),
                "aaaaaaaa-0000-4000-8000-000000000002".to_string()
            ]
        }
    );
    assert_eq!(
        run.observations[0].classification,
        PerceptionClassification::Semantic
    );
    assert_eq!(
        run.observations[1].classification,
        PerceptionClassification::Saliency
    );
    assert!(run.observations[1].bbox.is_none());

    let anchor = &project.semantic_anchors[0];
    let source = anchor.source.as_ref().expect("anchor source");
    assert_eq!(source.run_id, RUN_ID);
    assert_eq!(source.observation_id, OBSERVATION_ID);
    let review = anchor.review.as_ref().expect("anchor review");
    assert_eq!(review.status, AnchorReviewStatus::Approved);
    assert_eq!(review.actor, "editor");
    assert_eq!(review.overridden_fields.as_ref().map(Vec::len), Some(1));

    let cue = &project.cue_to_sfx[0];
    assert_eq!(cue.cue_id, ANCHOR_ID);
    assert!(cue.source.is_some() && cue.approval.is_some());
    assert_eq!(cue.approval.as_ref().unwrap().approved_revision, 2);

    let events = project
        .perception_review_events
        .as_ref()
        .expect("review events");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_id, EVENT_ID);
    assert_eq!(events[0].expected_revision, 2);
    assert_eq!(events[0].applied_revision, 3);
    assert_eq!(events[0].before.label, "performer");
    assert_eq!(events[0].after.label, "performer (approved)");

    // Persisted bytes survive save/open: every v1.2 slice serializes back identically.
    let round_tripped = reserialize(&serde_json::to_value(&project).expect("project value"));
    for key in [
        "semanticAnchors",
        "cueToSfx",
        "perceptionRuns",
        "perceptionReviewEvents",
    ] {
        assert_eq!(
            round_tripped[key], raw[key],
            "round-trip mismatch for {key}"
        );
    }
}

#[test]
fn v12_omits_absent_optional_collections() {
    let mut raw = project_json();
    raw.as_object_mut().unwrap().remove("perceptionRuns");
    raw.as_object_mut()
        .unwrap()
        .remove("perceptionReviewEvents");
    let project: Project = serde_json::from_value(raw).expect("v1.2 project without runs");
    assert!(project.perception_runs.is_none());
    assert!(project.perception_review_events.is_none());

    let value = serde_json::to_value(&project).expect("serialize");
    assert!(value.get("perceptionRuns").is_none());
    assert!(value.get("perceptionReviewEvents").is_none());
}

#[test]
fn v12_command_bodies_round_trip() {
    let suggestion: CueSfxSuggestion = serde_json::from_value(json!({
        "suggestionId": SUGGESTION_ID,
        "projectId": PROJECT_ID,
        "sourceRevision": 3,
        "runId": RUN_ID,
        "observationId": OBSERVATION_ID,
        "anchorId": ANCHOR_ID,
        "cueId": ANCHOR_ID,
        "atMicros": "100000",
        "sfxAssetId": ASSET_ID,
        "gainDb": 0.0,
        "reason": "approved-anchor-audio-v1",
        "confidence": 0.91,
        "canvasId": CANVAS_ID,
        "selection": { "kind": "single", "variantId": "aaaaaaaa-0000-4000-8000-000000000001" },
        "suggestionHash": hash('e')
    }))
    .expect("suggestion shape");
    assert_eq!(suggestion.cue_id, ANCHOR_ID);
    let suggestion_value = serde_json::to_value(&suggestion).expect("suggestion value");

    let bodies = vec![
        json!({ "type": "perception.runs.record", "run": perception_run(), "runHandle": "handle-1" }),
        json!({
            "type": "anchors.propose",
            "runId": RUN_ID,
            "observationId": OBSERVATION_ID,
            "actor": "editor",
            "anchorId": ANCHOR_ID
        }),
        json!({
            "type": "anchors.review",
            "anchorId": ANCHOR_ID,
            "actor": "editor",
            "status": "approved",
            "rationale": "reviewed"
        }),
        json!({
            "type": "anchors.override",
            "anchorId": ANCHOR_ID,
            "actor": "editor",
            "patch": { "operations": [
                { "op": "replace", "path": "/label", "value": "performer (approved)" },
                { "op": "replace", "path": "/startMicros", "value": "1000" },
                { "op": "replace", "path": "/endMicros", "value": "2000" },
                { "op": "add", "path": "/bbox", "value": { "x": 0.1, "y": 0.2, "width": 0.3, "height": 0.4 } }
            ]},
            "rationale": "manual bounds"
        }),
        json!({ "type": "cue.accept_suggestion", "suggestion": suggestion_value, "actor": "editor" }),
        json!({ "type": "variants.rebase", "variantIds": [
            "aaaaaaaa-0000-4000-8000-000000000001",
            "aaaaaaaa-0000-4000-8000-000000000002"
        ]}),
    ];

    for body in bodies {
        let command: EditorCommand = serde_json::from_value(json!({
            "commandId": EVENT_ID,
            "expectedRevision": 3,
            "body": body
        }))
        .unwrap_or_else(|error| panic!("v1.2 command body {body}: {error}"));
        let round_tripped = serde_json::to_value(&command.body).expect("serialize body");
        assert_eq!(round_tripped, body);
    }

    let record: EditorCommand = serde_json::from_value(json!({
        "commandId": EVENT_ID,
        "expectedRevision": 3,
        "body": { "type": "perception.runs.record", "run": perception_run() }
    }))
    .expect("record without handle");
    match record.body {
        CommandBody::PerceptionRunsRecord { run, run_handle } => {
            assert!(run_handle.is_none());
            assert_eq!(run.id, RUN_ID);
        }
        other => panic!("unexpected body {other:?}"),
    }
}

#[test]
fn v12_rpc_request_carries_contract_version_and_new_methods() {
    let raw = json!({
        "jsonrpc": "2.0",
        "id": 7,
        "method": "perception.runs.analyze",
        "params": { "canvasId": CANVAS_ID },
        "contractVersion": "1.2.0"
    });
    let request: RpcRequest = serde_json::from_value(raw.clone()).expect("v1.2 request");
    assert_eq!(request.method, RpcMethod::PerceptionRunsAnalyze);
    assert_eq!(request.contract_version, Some(ContractVersion::V1_2_0));
    assert_eq!(serde_json::to_value(&request).expect("request value"), raw);

    let legacy: RpcRequest = serde_json::from_value(json!({
        "jsonrpc": "2.0",
        "id": "req-1",
        "method": "perception.variants.evaluate",
        "params": { "variantId": "aaaaaaaa-0000-4000-8000-000000000001" }
    }))
    .expect("legacy request");
    assert!(legacy.contract_version.is_none());
    assert!(serde_json::to_value(&legacy)
        .expect("legacy value")
        .get("contractVersion")
        .is_none());

    // The shared v1.2 request fixture keeps its negotiated version and typed params.
    let fixture_raw: Value =
        serde_json::from_str(include_str!("../../fixtures/rpc-request-v12.valid.json"))
            .expect("request fixture value");
    let fixture: RpcRequest =
        serde_json::from_value(fixture_raw.clone()).expect("v1.2 request fixture");
    assert_eq!(fixture.method, RpcMethod::PerceptionRunsAnalyze);
    assert_eq!(fixture.contract_version, Some(ContractVersion::V1_2_0));
    assert_eq!(fixture.params["analysisMicros"], json!("1000000"));
    assert_eq!(fixture.params["selection"]["kind"], json!("matrix"));
    assert_eq!(
        serde_json::to_value(&fixture).expect("request value"),
        fixture_raw
    );
}

#[test]
fn v12_quality_audit_subject_evidence_round_trips() {
    let approved = json!({ "mode": "approved_anchor", "anchorId": ANCHOR_ID });
    let manual = json!({
        "mode": "manual",
        "box": { "x": 0.1, "y": 0.2, "width": 0.3, "height": 0.4 },
        "actor": "editor",
        "rationale": "reviewed by hand"
    });

    let parsed: SubjectEvidence = serde_json::from_value(approved.clone()).expect("approved mode");
    assert_eq!(
        serde_json::to_value(&parsed).expect("approved value"),
        approved
    );
    let parsed: SubjectEvidence = serde_json::from_value(manual.clone()).expect("manual mode");
    assert_eq!(serde_json::to_value(&parsed).expect("manual value"), manual);

    assert!(serde_json::from_value::<SubjectEvidence>(json!({ "mode": "heuristic" })).is_err());

    for (wire, expected) in [
        ("approved_anchor", SubjectEvidenceClass::ApprovedAnchor),
        ("manual", SubjectEvidenceClass::Manual),
        ("heuristic", SubjectEvidenceClass::Heuristic),
        ("missing", SubjectEvidenceClass::Missing),
    ] {
        let parsed: SubjectEvidenceClass =
            serde_json::from_value(json!(wire)).expect("evidence class");
        assert_eq!(parsed, expected);
        assert_eq!(
            serde_json::to_value(parsed).expect("class value"),
            json!(wire)
        );
    }
}

#[test]
fn v12_static_fixtures_deserialize() {
    let project: next_nle_contracts::Project =
        serde_json::from_str(include_str!("../../fixtures/project-v12.valid.json"))
            .expect("project v1.2 fixture");
    assert_eq!(project.schema_version, "1.2.0");
    assert_eq!(project.revision, 4);
    let runs = project.perception_runs.as_ref().expect("perceptionRuns");
    assert_eq!(runs.len(), 1);
    assert_eq!(
        runs[0].backend,
        next_nle_contracts::PerceptionBackend::RgbaEdgeSaliencyV1
    );
    assert_eq!(runs[0].observations.len(), 2);
    let events = project
        .perception_review_events
        .as_ref()
        .expect("review events");
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].status,
        next_nle_contracts::AnchorReviewStatus::Approved
    );
    let anchor = &project.semantic_anchors[1];
    assert!(anchor.source.is_some());
    assert_eq!(
        anchor.review.as_ref().unwrap().status,
        next_nle_contracts::AnchorReviewStatus::Approved
    );
    let cue = &project.cue_to_sfx[0];
    assert!(cue.source.is_some());
    assert_eq!(cue.approval.as_ref().unwrap().approved_revision, 3);

    let empty: next_nle_contracts::Project =
        serde_json::from_str(include_str!("../../fixtures/project-v12-empty.valid.json"))
            .expect("empty v1.2 fixture");
    assert!(empty.perception_runs.is_none());
    assert!(empty.perception_review_events.is_none());

    let command: next_nle_contracts::EditorCommand =
        serde_json::from_str(include_str!("../../fixtures/command-v12.valid.json"))
            .expect("command v1.2 fixture");
    let next_nle_contracts::CommandBody::TransactionApply { commands, .. } = command.body else {
        panic!("expected transaction");
    };
    assert_eq!(commands.len(), 6);
    assert!(matches!(
        commands[0],
        next_nle_contracts::CommandBody::PerceptionRunsRecord { .. }
    ));
    assert!(matches!(
        commands[1],
        next_nle_contracts::CommandBody::AnchorsPropose { .. }
    ));
    assert!(matches!(
        commands[2],
        next_nle_contracts::CommandBody::AnchorsReview { .. }
    ));
    assert!(matches!(
        commands[3],
        next_nle_contracts::CommandBody::AnchorsOverride { .. }
    ));
    assert!(matches!(
        commands[4],
        next_nle_contracts::CommandBody::CueAcceptSuggestion { .. }
    ));
    assert!(matches!(
        commands[5],
        next_nle_contracts::CommandBody::VariantsRebase { .. }
    ));

    let capabilities: next_nle_contracts::PerceptionCapabilities = serde_json::from_str(
        include_str!("../../fixtures/rpc-capabilities-v12.valid.json"),
    )
    .expect("capabilities fixture");
    assert_eq!(capabilities.contract_version, ContractVersion::V1_2_0);
    assert_eq!(capabilities.capabilities.len(), 3);
    assert!(!capabilities.capabilities[1].available);
    assert!(capabilities.capabilities[1].reason.is_some());

    let run_result: next_nle_contracts::PerceptionRunResult =
        serde_json::from_str(include_str!("../../fixtures/rpc-run-result-v12.valid.json"))
            .expect("run result fixture");
    assert_eq!(run_result.run.id, runs[0].id);
    assert_eq!(run_result.run_handle, "handle-m3-sprint1-1");

    let suggestion: next_nle_contracts::CueSfxSuggestion = serde_json::from_str(include_str!(
        "../../fixtures/rpc-cue-suggestion-v12.valid.json"
    ))
    .expect("cue suggestion fixture");
    assert_eq!(suggestion.cue_id, ANCHOR_ID);
    assert_eq!(suggestion.gain_db, 0.0);

    // SYNC-M3-C02 makes VariantMatrixResult a discriminated result. Both shared fixtures are
    // round-tripped through the typed arms, and neither arm can represent the other's state.
    let evaluated_raw: Value = serde_json::from_str(include_str!(
        "../../fixtures/rpc-variant-matrix-v12.valid.json"
    ))
    .expect("evaluated matrix fixture value");
    let evaluated: next_nle_contracts::VariantMatrixResult =
        serde_json::from_value(evaluated_raw).expect("evaluated matrix fixture");
    assert_eq!(
        evaluated.status(),
        next_nle_contracts::VariantMatrixStatus::Evaluated
    );
    let arm = evaluated.evaluated().expect("evaluated arm");
    assert!(evaluated.conflict().is_none());
    assert!(arm.conflicts().is_empty());
    assert_eq!(arm.applied_layers.len(), 2);
    assert_eq!(arm.selection, runs[0].selection);
    // The success arm carries the complete evaluated project, not a stub.
    assert_eq!(
        serde_json::to_value(&arm.project).expect("evaluated project"),
        serde_json::to_value(&project).expect("fixture project")
    );
    let evaluated_serialized = serde_json::to_value(&evaluated).expect("evaluated value");
    assert_eq!(evaluated_serialized["status"], json!("evaluated"));
    assert_eq!(evaluated_serialized["conflicts"], json!([]));
    assert_eq!(
        serde_json::from_value::<next_nle_contracts::VariantMatrixResult>(evaluated_serialized)
            .expect("evaluated round trip"),
        evaluated
    );

    let conflict: next_nle_contracts::VariantMatrixResult = serde_json::from_str(include_str!(
        "../../fixtures/rpc-variant-matrix-conflict-v12.valid.json"
    ))
    .expect("conflict matrix fixture");
    assert_eq!(
        conflict.status(),
        next_nle_contracts::VariantMatrixStatus::Conflict
    );
    assert!(conflict.evaluated().is_none());
    let arm = conflict.conflict().expect("conflict arm");
    assert_eq!(arm.conflicts().len(), 2);
    let conflict_serialized = serde_json::to_value(&conflict).expect("conflict value");
    assert!(conflict_serialized.get("project").is_none());
    assert!(conflict_serialized.get("evaluationHash").is_none());
    assert_eq!(
        conflict_serialized["conflicts"][1]["from"],
        json!("/tracks/1/clips/0")
    );
    assert_eq!(
        serde_json::from_value::<next_nle_contracts::VariantMatrixResult>(conflict_serialized)
            .expect("conflict round trip"),
        conflict
    );

    let catalog: next_nle_contracts::McpToolsetCatalog =
        serde_json::from_str(include_str!("../../fixtures/rpc-catalog-v12.valid.json"))
            .expect("catalog v1.2 fixture");
    assert_eq!(catalog.schema_version, ContractVersion::V1_2_0);
    assert_eq!(catalog.tiers.full.len(), 26);
    assert!(catalog
        .tiers
        .full
        .contains(&next_nle_contracts::RpcMethod::PerceptionRunsAnalyze));

    let approved: next_nle_contracts::QualityAudit =
        serde_json::from_str(include_str!("../../fixtures/quality-audit-v12.valid.json"))
            .expect("quality audit v1.2 fixture");
    assert!(matches!(
        approved.subject_evidence,
        Some(next_nle_contracts::SubjectEvidence::ApprovedAnchor { .. })
    ));
    let manual: next_nle_contracts::QualityAudit = serde_json::from_str(include_str!(
        "../../fixtures/quality-audit-v12-manual.valid.json"
    ))
    .expect("quality audit manual fixture");
    assert!(matches!(
        manual.subject_evidence,
        Some(next_nle_contracts::SubjectEvidence::Manual { .. })
    ));
}
