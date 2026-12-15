//! Focused Red/Green coverage for the SYNC-M3-C02 contract corrections.
//!
//! Everything here is inline JSON on purpose: `packages/contracts/fixtures/` belongs to the
//! M3 fixture phase, and the pre-correction matrix fixture must not be silently rewritten by
//! this change. Each test names the boundary it protects and fails if the Rust path ever
//! becomes more permissive than the JSON Schema.

use next_nle_contracts::{
    AnchorOverrideOperation, AnchorOverridePatch, CommandBody, ContractVersion, EditorCommand,
    I64Micros, JsonSchema, JsonSchemaType, McpInitializeRequest, McpToolsetCatalog, NormalizedRect,
    PerceptionObservation, PerceptionRect, Project, RpcRequest, SessionCapabilitiesResult,
    VariantMatrixConflict, VariantMatrixEvaluated, VariantMatrixLayer, VariantMatrixResult,
    VariantMatrixStatus, VariantSelection,
};
use serde_json::{json, Value};

const PROJECT_ID: &str = "11111111-1111-4111-8111-111111111111";
const RUN_ID: &str = "33333333-3333-4333-8333-333333333333";
const OBSERVATION_ID: &str = "44444444-4444-4444-8444-444444444444";
const ANCHOR_ID: &str = "55555555-5555-4555-8555-555555555555";
const VARIANT_A: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const VARIANT_B: &str = "aaaaaaaa-0000-4000-8000-000000000002";

fn hash(byte: char) -> String {
    format!("sha256:{}", byte.to_string().repeat(64))
}

fn project_json() -> Value {
    json!({
        "schemaVersion": "1.2.0",
        "id": PROJECT_ID,
        "name": "Strictness document",
        "revision": 3,
        "createdAt": "2026-12-15T00:00:00Z",
        "updatedAt": "2026-12-15T00:00:00Z",
        "timebase": { "unit": "microsecond", "fps": { "numerator": 30000, "denominator": 1001 } },
        "canvases": [{
            "id": "22222222-2222-4222-8222-222222222222",
            "aspectRatio": "16:9",
            "width": 1920,
            "height": 1080,
            "safeArea": { "top": 0.05, "right": 0.05, "bottom": 0.05, "left": 0.05 }
        }],
        "assets": [{
            "id": "66666666-6666-4666-8666-666666666666",
            "kind": "audio",
            "relativePath": "media/sfx.wav",
            "contentHash": hash('d')
        }],
        "tracks": [{
            "id": "77777777-7777-4777-8777-777777777777",
            "kind": "audio",
            "name": "SFX",
            "muted": false,
            "locked": false,
            "clips": [{
                "type": "audio",
                "id": "88888888-8888-4888-8888-888888888888",
                "name": "hit",
                "startMicros": "0",
                "durationMicros": "1000000",
                "sourceInMicros": "0",
                "assetId": "66666666-6666-4666-8666-666666666666",
                "gainDb": 0.0
            }]
        }],
        "semanticAnchors": [{
            "id": ANCHOR_ID,
            "kind": "beat",
            "label": "hand-authored beat",
            "startMicros": "0",
            "endMicros": "1000000",
            "confidence": 0.5
        }],
        "cueToSfx": [{
            "id": "99999999-9999-4999-8999-999999999998",
            "cueId": ANCHOR_ID,
            "atMicros": "100000",
            "sfxAssetId": "66666666-6666-4666-8666-666666666666",
            "gainDb": 0.0
        }],
        "variants": [{
            "id": VARIANT_A,
            "name": "No-op",
            "baseRevision": 2,
            "enabled": false,
            "overrides": [{ "op": "remove", "path": "/semanticAnchors/0/metadata" }]
        }],
        "perceptionRuns": [{
            "id": RUN_ID,
            "projectId": PROJECT_ID,
            "backend": "rgba-edge-saliency-v1",
            "algorithmId": "rgba-edge-saliency",
            "algorithmVersion": "1.0.0",
            "backendFingerprint": hash('a'),
            "inputFingerprint": hash('b'),
            "sourceRevision": 2,
            "canvasId": "22222222-2222-4222-8222-222222222222",
            "analysisMicros": "1000000",
            "selection": { "kind": "base" },
            "provenance": {
                "platform": "macos-arm64",
                "environment": {
                    "osVersion": "15.8.3",
                    "osBuild": "24H241",
                    "hardware": "Apple M4",
                    "computeUnit": "cpu"
                }
            },
            "determinism": { "status": "unverified", "trials": [] },
            "observations": [{
                "observationId": OBSERVATION_ID,
                "kind": "action",
                "label": "gesture",
                "startMicros": "0",
                "endMicros": "1000000",
                "confidence": 0.7,
                "classification": "semantic"
            }]
        }]
    })
}

/// Recursively compare two documents, requiring identical keys, array lengths, strings,
/// booleans and nulls, and numerically equal numbers. JSON `0` and `0.0` denote the same
/// contract number, and a `f64` field legitimately re-serializes with a decimal point, so the
/// comparison is numeric for numbers only.
fn assert_document_equivalent(left: &Value, right: &Value, path: &str) {
    match (left, right) {
        (Value::Object(a), Value::Object(b)) => {
            let mut a_keys: Vec<&String> = a.keys().collect();
            let mut b_keys: Vec<&String> = b.keys().collect();
            a_keys.sort();
            b_keys.sort();
            assert_eq!(a_keys, b_keys, "key set mismatch at {path}");
            for key in a_keys {
                assert_document_equivalent(&a[key], &b[key], &format!("{path}/{key}"));
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            assert_eq!(a.len(), b.len(), "array length mismatch at {path}");
            for (index, (left, right)) in a.iter().zip(b.iter()).enumerate() {
                assert_document_equivalent(left, right, &format!("{path}/{index}"));
            }
        }
        (Value::Number(a), Value::Number(b)) => {
            let a = a.as_f64().expect("number");
            let b = b.as_f64().expect("number");
            assert_eq!(a, b, "number mismatch at {path}");
        }
        _ => assert_eq!(left, right, "value mismatch at {path}"),
    }
}

fn find_nulls(value: &Value, path: &str) -> Vec<String> {
    let mut found = Vec::new();
    match value {
        Value::Null => found.push(path.to_owned()),
        Value::Object(map) => {
            for (key, child) in map {
                found.extend(find_nulls(child, &format!("{path}/{key}")));
            }
        }
        Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                found.extend(find_nulls(child, &format!("{path}/{index}")));
            }
        }
        _ => {}
    }
    found
}

#[test]
fn perception_rect_only_exists_when_bounded() {
    // Constructed values are checked.
    let rect = PerceptionRect::new(0.1, 0.2, 0.3, 0.4).expect("bounded rect");
    assert_eq!(
        (rect.x(), rect.y(), rect.width(), rect.height()),
        (0.1, 0.2, 0.3, 0.4)
    );
    for (x, y, width, height) in [
        (0.7, 0.2, 0.5, 0.4),
        (0.2, 0.7, 0.4, 0.5),
        (0.1, 0.2, 0.0, 0.4),
        (0.1, 0.2, 0.3, 0.0),
        (-0.1, 0.2, 0.3, 0.4),
        (0.1, 0.2, 1.2, 0.4),
        (f64::NAN, 0.2, 0.3, 0.4),
        (0.1, f64::INFINITY, 0.3, 0.4),
    ] {
        assert!(
            PerceptionRect::new(x, y, width, height).is_err(),
            "expected ({x}, {y}, {width}, {height}) to be rejected"
        );
    }

    // Deserialization runs the same rules.
    let parsed: PerceptionRect =
        serde_json::from_value(json!({ "x": 0.1, "y": 0.2, "width": 0.3, "height": 0.4 }))
            .expect("bounded wire rect");
    assert_eq!(parsed, rect);
    assert_eq!(
        serde_json::to_value(parsed).expect("wire rect"),
        json!({
            "x": 0.1,
            "y": 0.2,
            "width": 0.3,
            "height": 0.4
        })
    );

    for wire in [
        json!({ "x": 0.7, "y": 0.2, "width": 0.5, "height": 0.4 }),
        json!({ "x": 0.2, "y": 0.7, "width": 0.4, "height": 0.5 }),
        json!({ "x": 0.1, "y": 0.2, "width": 0, "height": 0.4 }),
        json!({ "x": 0.1, "y": 0.2, "width": 0.3, "height": -1 }),
        json!({ "x": 0.1, "y": 0.2, "width": 0.3, "height": 0.4, "extra": 1 }),
        json!({ "x": "0.1", "y": 0.2, "width": 0.3, "height": 0.4 }),
        json!(null),
    ] {
        assert!(
            serde_json::from_value::<PerceptionRect>(wire.clone()).is_err(),
            "expected {wire} to be rejected"
        );
    }

    // Legacy placements keep their original zero-size semantics.
    let legacy: NormalizedRect =
        serde_json::from_value(json!({ "x": 0.5, "y": 0.5, "width": 0, "height": 0 }))
            .expect("legacy zero-size rect");
    assert!(legacy.to_perception_rect().is_err());

    // Observation bboxes are typed and absent-not-null.
    let observation: PerceptionObservation = serde_json::from_value(json!({
        "observationId": OBSERVATION_ID,
        "kind": "scene",
        "label": "salient region",
        "startMicros": "0",
        "endMicros": "1000000",
        "confidence": 0.4,
        "classification": "saliency"
    }))
    .expect("observation without bbox");
    assert!(observation.bbox.is_none());
    assert!(serde_json::to_value(&observation)
        .expect("observation value")
        .get("bbox")
        .is_none());

    let overflowing = json!({
        "observationId": OBSERVATION_ID,
        "kind": "subject",
        "label": "performer",
        "startMicros": "0",
        "endMicros": "1000000",
        "confidence": 0.9,
        "bbox": { "x": 0.7, "y": 0.2, "width": 0.5, "height": 0.4 },
        "classification": "semantic"
    });
    assert!(serde_json::from_value::<PerceptionObservation>(overflowing).is_err());

    let null_bbox = json!({
        "observationId": OBSERVATION_ID,
        "kind": "scene",
        "label": "salient region",
        "startMicros": "0",
        "endMicros": "1000000",
        "confidence": 0.4,
        "bbox": null,
        "classification": "saliency"
    });
    assert!(serde_json::from_value::<PerceptionObservation>(null_bbox).is_err());
}

#[test]
fn sourced_anchors_carry_bounded_bbox_and_review() {
    let sourced = |kind: &str, bbox: Option<Value>| {
        let mut anchor = json!({
            "id": ANCHOR_ID,
            "kind": kind,
            "label": "performer",
            "startMicros": "0",
            "endMicros": "1000000",
            "confidence": 0.9,
            "source": { "runId": RUN_ID, "observationId": OBSERVATION_ID },
            "review": { "status": "approved", "actor": "editor" }
        });
        if let Some(bbox) = bbox {
            anchor["bbox"] = bbox;
        }
        anchor
    };

    let bounded = json!({ "x": 0.1, "y": 0.2, "width": 0.3, "height": 0.4 });
    let accepted = serde_json::from_value::<next_nle_contracts::SemanticAnchor>(sourced(
        "subject",
        Some(bounded.clone()),
    ))
    .expect("sourced subject with bounded bbox");
    assert!(accepted.source.is_some());

    // A sourced subject must carry a bbox, and that bbox must be a valid measurement.
    assert!(
        serde_json::from_value::<next_nle_contracts::SemanticAnchor>(sourced("subject", None))
            .is_err()
    );
    for bad in [
        json!({ "x": 0.1, "y": 0.2, "width": 0, "height": 0.4 }),
        json!({ "x": 0.7, "y": 0.2, "width": 0.5, "height": 0.4 }),
        json!({ "x": 0.2, "y": 0.7, "width": 0.4, "height": 0.5 }),
    ] {
        assert!(
            serde_json::from_value::<next_nle_contracts::SemanticAnchor>(sourced(
                "subject",
                Some(bad.clone())
            ))
            .is_err(),
            "expected sourced bbox {bad} to be rejected"
        );
    }

    // A sourced non-subject anchor without a bbox stays legal.
    let action =
        serde_json::from_value::<next_nle_contracts::SemanticAnchor>(sourced("action", None))
            .expect("sourced action without bbox");
    assert!(action.bbox.is_none());

    // A sourced anchor without review state is rejected.
    let mut missing_review = sourced("action", None);
    missing_review.as_object_mut().unwrap().remove("review");
    assert!(serde_json::from_value::<next_nle_contracts::SemanticAnchor>(missing_review).is_err());

    // Legacy unsourced anchors keep their original bbox semantics.
    let legacy = json!({
        "id": ANCHOR_ID,
        "kind": "subject",
        "label": "hand-authored",
        "startMicros": "0",
        "endMicros": "1000000",
        "bbox": { "x": 0.5, "y": 0.5, "width": 0, "height": 0 },
        "confidence": 0.5
    });
    let legacy_anchor = serde_json::from_value::<next_nle_contracts::SemanticAnchor>(legacy)
        .expect("legacy anchor keeps zero-size bbox");
    assert!(legacy_anchor.source.is_none());

    // The same rules apply when the anchor arrives inside an editor command.
    let command = json!({
        "commandId": ANCHOR_ID,
        "expectedRevision": 3,
        "body": { "type": "anchors.upsert", "anchor": sourced("subject", None) }
    });
    assert!(serde_json::from_value::<EditorCommand>(command).is_err());
}

#[test]
fn anchor_override_operations_cannot_be_bypassed() {
    let parse = |operation: Value| {
        serde_json::from_value::<AnchorOverrideOperation>(operation)
            .map_err(|error| error.to_string())
    };

    // Every schema-allowed combination has a typed variant and round-trips exactly.
    for operation in [
        json!({ "op": "replace", "path": "/label", "value": "performer (approved)" }),
        json!({ "op": "replace", "path": "/startMicros", "value": "1000" }),
        json!({ "op": "replace", "path": "/endMicros", "value": "2000" }),
        json!({ "op": "replace", "path": "/bbox", "value": { "x": 0.1, "y": 0.2, "width": 0.3, "height": 0.4 } }),
        json!({ "op": "add", "path": "/bbox", "value": { "x": 0.1, "y": 0.2, "width": 0.3, "height": 0.4 } }),
        json!({ "op": "remove", "path": "/bbox" }),
    ] {
        let parsed = parse(operation.clone())
            .unwrap_or_else(|error| panic!("{operation} should parse: {error}"));
        assert_eq!(
            serde_json::to_value(&parsed).expect("serialize override"),
            operation
        );
    }

    // Combinations the command schema rejects must not parse at all.
    for operation in [
        // only bbox may be added
        json!({ "op": "add", "path": "/label", "value": "x" }),
        json!({ "op": "add", "path": "/startMicros", "value": "1" }),
        json!({ "op": "add", "path": "/endMicros", "value": "1" }),
        // only bbox may be removed
        json!({ "op": "remove", "path": "/label" }),
        json!({ "op": "remove", "path": "/startMicros" }),
        json!({ "op": "remove", "path": "/endMicros" }),
        // a remove never carries a value
        json!({ "op": "remove", "path": "/bbox", "value": { "x": 0.1, "y": 0.2, "width": 0.3, "height": 0.4 } }),
        // time values are canonical i64 strings, never JSON numbers
        json!({ "op": "replace", "path": "/startMicros", "value": 1000 }),
        json!({ "op": "replace", "path": "/endMicros", "value": 1000.5 }),
        json!({ "op": "replace", "path": "/startMicros", "value": "1000.0" }),
        json!({ "op": "replace", "path": "/startMicros", "value": "-0" }),
        json!({ "op": "replace", "path": "/endMicros", "value": "01000" }),
        // labels are non-empty strings
        json!({ "op": "replace", "path": "/label", "value": "" }),
        json!({ "op": "replace", "path": "/label", "value": 7 }),
        json!({ "op": "replace", "path": "/label" }),
        // bbox values use the checked measurement rectangle
        json!({ "op": "replace", "path": "/bbox", "value": { "x": 0.7, "y": 0.2, "width": 0.5, "height": 0.4 } }),
        json!({ "op": "replace", "path": "/bbox", "value": { "x": 0.1, "y": 0.2, "width": 0, "height": 0.4 } }),
        json!({ "op": "replace", "path": "/bbox", "value": "0,0,1,1" }),
        // unsupported paths, operations and unknown fields
        json!({ "op": "replace", "path": "/confidence", "value": 0.5 }),
        json!({ "op": "replace", "path": "/source", "value": {} }),
        json!({ "op": "move", "path": "/bbox", "from": "/label" }),
        json!({ "op": "replace", "path": "/label", "value": "x", "extra": true }),
        json!({ "op": "replace", "path": "label", "value": "x" }),
    ] {
        assert!(
            parse(operation.clone()).is_err(),
            "{operation} must not deserialize"
        );
    }

    // A patch still validates its operations inside a command body.
    let command = json!({
        "commandId": ANCHOR_ID,
        "expectedRevision": 3,
        "body": {
            "type": "anchors.override",
            "anchorId": ANCHOR_ID,
            "actor": "editor",
            "patch": { "operations": [{ "op": "remove", "path": "/startMicros" }] }
        }
    });
    assert!(serde_json::from_value::<EditorCommand>(command).is_err());

    let patch: AnchorOverridePatch = serde_json::from_value(json!({
        "operations": [{ "op": "remove", "path": "/bbox" }]
    }))
    .expect("typed patch");
    assert_eq!(patch.operations[0], AnchorOverrideOperation::RemoveBbox);
    let body = CommandBody::AnchorsOverride {
        anchor_id: ANCHOR_ID.to_owned(),
        actor: "editor".to_owned(),
        patch,
        rationale: None,
    };
    assert_eq!(
        serde_json::to_value(&body).expect("command body"),
        json!({
            "type": "anchors.override",
            "anchorId": ANCHOR_ID,
            "actor": "editor",
            "patch": { "operations": [{ "op": "remove", "path": "/bbox" }] }
        })
    );
}

fn evaluated_json() -> Value {
    json!({
        "status": "evaluated",
        "projectId": PROJECT_ID,
        "inputRevision": 3,
        "selection": { "kind": "matrix", "variantIds": [VARIANT_A, VARIANT_B] },
        "project": project_json(),
        "appliedLayers": [
            { "variantId": VARIANT_A, "enabled": true, "appliedOperationCount": 1 },
            { "variantId": VARIANT_B, "enabled": false, "appliedOperationCount": 0 }
        ],
        "conflicts": [],
        "evaluationHash": hash('e')
    })
}

fn conflict_json() -> Value {
    json!({
        "status": "conflict",
        "projectId": PROJECT_ID,
        "inputRevision": 3,
        "selection": { "kind": "matrix", "variantIds": [VARIANT_A, VARIANT_B] },
        "appliedLayers": [
            { "variantId": VARIANT_A, "enabled": true },
            { "variantId": VARIANT_B, "enabled": true }
        ],
        "conflicts": [{
            "variantId": VARIANT_B,
            "otherVariantId": VARIANT_A,
            "baseRevision": 2,
            "targetRevision": 3,
            "op": "replace",
            "path": "/canvases/0/safeArea/bottom",
            "reason": "value_mismatch",
            "baseValue": 0.16,
            "currentValue": 0.2
        }]
    })
}

#[test]
fn variant_matrix_result_is_discriminated() {
    let evaluated = serde_json::from_value::<VariantMatrixResult>(evaluated_json())
        .expect("evaluated matrix result");
    assert_eq!(evaluated.status(), VariantMatrixStatus::Evaluated);
    let arm = evaluated.evaluated().expect("evaluated arm");
    assert_eq!(arm.project.id, PROJECT_ID);
    assert_eq!(arm.applied_layers.len(), 2);
    assert!(arm.conflicts().is_empty());
    assert!(evaluated.conflict().is_none());
    assert_eq!(
        serde_json::to_value(&evaluated).expect("evaluated value"),
        evaluated_json()
    );

    let conflict = serde_json::from_value::<VariantMatrixResult>(conflict_json())
        .expect("conflicted matrix result");
    assert_eq!(conflict.status(), VariantMatrixStatus::Conflict);
    let arm = conflict.conflict().expect("conflict arm");
    assert_eq!(arm.conflicts().len(), 1);
    assert!(conflict.evaluated().is_none());
    assert_eq!(
        serde_json::to_value(&conflict).expect("conflict value"),
        conflict_json()
    );

    // A success cannot claim conflicts, and cannot omit its project or hash.
    for mutate in [
        |value: &mut Value| {
            value["conflicts"] = conflict_json()["conflicts"].clone();
        },
        |value: &mut Value| {
            value.as_object_mut().unwrap().remove("project");
        },
        |value: &mut Value| {
            value.as_object_mut().unwrap().remove("evaluationHash");
        },
        |value: &mut Value| {
            value["project"] = json!({ "schemaVersion": "1.2.0", "id": PROJECT_ID, "revision": 3 });
        },
    ] {
        let mut value = evaluated_json();
        mutate(&mut value);
        assert!(
            serde_json::from_value::<VariantMatrixResult>(value.clone()).is_err(),
            "evaluated result must reject {value}"
        );
    }

    // A conflict cannot carry a project, a hash, or an empty conflict list.
    for mutate in [
        |value: &mut Value| {
            value["project"] = project_json();
        },
        |value: &mut Value| {
            value["evaluationHash"] = json!(hash('e'));
        },
        |value: &mut Value| {
            value["conflicts"] = json!([]);
        },
    ] {
        let mut value = conflict_json();
        mutate(&mut value);
        assert!(
            serde_json::from_value::<VariantMatrixResult>(value.clone()).is_err(),
            "conflict result must reject {value}"
        );
    }

    // Unknown status, unknown fields and a missing discriminator are rejected.
    for value in [
        {
            let mut value = evaluated_json();
            value["status"] = json!("partial");
            value
        },
        {
            let mut value = evaluated_json();
            value["extra"] = json!(true);
            value
        },
        {
            let mut value = evaluated_json();
            value.as_object_mut().unwrap().remove("status");
            value
        },
    ] {
        assert!(serde_json::from_value::<VariantMatrixResult>(value.clone()).is_err());
    }

    // The typed constructors enforce the same restraint without any wire round-trip.
    let project: Project = serde_json::from_value(project_json()).expect("typed project");
    let layers = vec![VariantMatrixLayer {
        variant_id: VARIANT_A.to_owned(),
        enabled: true,
        applied_operation_count: Some(1),
    }];
    let evaluated = VariantMatrixEvaluated::new(
        PROJECT_ID.to_owned(),
        3,
        VariantSelection::Base,
        project.clone(),
        layers.clone(),
        hash('e'),
    );
    assert!(evaluated.conflicts().is_empty());
    assert!(VariantMatrixConflict::new(
        PROJECT_ID.to_owned(),
        3,
        VariantSelection::Base,
        layers.clone(),
        Vec::new()
    )
    .is_err());
    let conflict = VariantMatrixConflict::new(
        PROJECT_ID.to_owned(),
        3,
        VariantSelection::Base,
        layers,
        serde_json::from_value(json!([conflict_json()["conflicts"][0].clone()]))
            .expect("typed conflict"),
    )
    .expect("non-empty conflict list");
    assert_eq!(conflict.conflicts().len(), 1);
}

#[test]
fn absent_optionals_stay_absent_across_the_whole_document() {
    let raw = project_json();
    let project: Project = serde_json::from_value(raw.clone()).expect("strict v1.2 project");
    let serialized = serde_json::to_value(&project).expect("serialize project");

    // Full-document parse -> serialize equality, not a per-field spot check.
    assert_document_equivalent(&raw, &serialized, "$");
    assert_eq!(serialized, raw);
    assert_eq!(find_nulls(&serialized, "$"), Vec::<String>::new());

    // The shared v1.2 fixture round-trips as a whole document too. `gainDb: 0` is written by
    // Rust as `0.0`, so numbers compare numerically while keys, nesting and absence stay
    // exact.
    let fixture: Project =
        serde_json::from_str(include_str!("../../fixtures/project-v12.valid.json"))
            .expect("v1.2 fixture");
    let fixture_raw: Value =
        serde_json::from_str(include_str!("../../fixtures/project-v12.valid.json"))
            .expect("v1.2 fixture value");
    let fixture_serialized = serde_json::to_value(&fixture).expect("serialize fixture");
    assert_document_equivalent(&fixture_raw, &fixture_serialized, "$");
    assert_eq!(find_nulls(&fixture_serialized, "$"), Vec::<String>::new());

    // Absent optional members are omitted, never written as null.
    let serialized = serialized.as_object().expect("project object");
    assert!(!serialized.contains_key("checkpoints"));
    let asset = &serialized["assets"][0];
    assert!(asset.get("probe").is_none());
    let cue = &serialized["cueToSfx"][0];
    assert!(cue.get("reason").is_none());
    assert!(cue.get("source").is_none());
    let anchor = &serialized["semanticAnchors"][0];
    assert!(anchor.get("bbox").is_none());
    assert!(anchor.get("metadata").is_none());
    let observation = &serialized["perceptionRuns"][0]["observations"][0];
    assert!(observation.get("bbox").is_none());

    // An explicit null is not a spelling of "absent" for typed perception evidence.
    let mut nulled = raw;
    nulled["semanticAnchors"][0]["bbox"] = Value::Null;
    assert!(serde_json::from_value::<Project>(nulled).is_err());
}

#[test]
fn canonical_microseconds_and_contract_versions_are_typed() {
    assert_eq!("0".parse::<I64Micros>().expect("zero").to_string(), "0");
    assert_eq!(
        "9223372036854775807"
            .parse::<I64Micros>()
            .expect("max")
            .to_string(),
        "9223372036854775807"
    );
    assert_eq!(
        "-9223372036854775808"
            .parse::<I64Micros>()
            .expect("min")
            .to_string(),
        "-9223372036854775808"
    );
    for bad in [
        "-0",
        "00",
        "01",
        "+1",
        "-",
        "9223372036854775808",
        "1.0",
        "",
    ] {
        assert!(
            bad.parse::<I64Micros>().is_err(),
            "expected {bad} to be rejected"
        );
    }

    for version in ContractVersion::ALL {
        assert_eq!(
            version
                .as_str()
                .parse::<ContractVersion>()
                .expect("round trip"),
            version
        );
    }
    for bad in ["1.3.0", "2.0.0", "", "1.2"] {
        assert!(bad.parse::<ContractVersion>().is_err());
    }

    // The optional request version is a typed enum, so an unsupported version cannot be
    // represented at all. The version-to-method binding stays a bridge runtime rule.
    assert!(serde_json::from_value::<RpcRequest>(json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "perception.capabilities.get",
        "params": {},
        "contractVersion": "1.3.0"
    }))
    .is_err());
    let request: RpcRequest = serde_json::from_value(json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "perception.capabilities.get",
        "params": {},
        "contractVersion": "1.2.0"
    }))
    .expect("supported version");
    assert_eq!(request.contract_version, Some(ContractVersion::V1_2_0));
}

#[test]
fn initialize_and_session_capabilities_are_typed() {
    let initialize: McpInitializeRequest = serde_json::from_value(json!({
        "jsonrpc": "2.0",
        "id": "init-1",
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "contractVersion": "1.2.0",
            "clientInfo": { "name": "next-nle-ui", "version": "0.3.0" }
        }
    }))
    .expect("initialize request");
    assert_eq!(
        initialize.params.contract_version,
        Some(ContractVersion::V1_2_0)
    );

    // The method is a constant, the client identity is required and versions are closed.
    for params in [
        json!({ "protocolVersion": "2025-06-18", "contractVersion": "1.2.0" }),
        json!({ "protocolVersion": "2025-06-18", "contractVersion": "1.3.0", "clientInfo": { "name": "a", "version": "b" } }),
        json!({ "protocolVersion": "2025-06-18", "clientInfo": { "name": "a", "version": "b" }, "extra": 1 }),
    ] {
        assert!(serde_json::from_value::<next_nle_contracts::McpInitializeParams>(params).is_err());
    }
    assert!(serde_json::from_value::<McpInitializeRequest>(json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/list",
        "params": {
            "protocolVersion": "2025-06-18",
            "clientInfo": { "name": "a", "version": "b" }
        }
    }))
    .is_err());

    let session: SessionCapabilitiesResult = serde_json::from_value(json!({
        "schemaVersion": "1.2.0",
        "contractVersion": "1.2.0",
        "supportedSchemaVersions": ["1.0.0", "1.1.0", "1.2.0"],
        "methods": ["core.health", "perception.runs.analyze"],
        "transports": ["resident-local-ipc"],
        "nonLoopbackPolicy": {
            "enabledByDefault": false,
            "explicitOptIn": "--allow-remote",
            "tokenRequired": true,
            "wildcardBindAllowed": false,
            "encryption": "use SSH/TLS tunnel on untrusted networks"
        },
        "maxRpcBytes": 1048576,
        "timeWire": "canonical-i64-decimal-string",
        "projectLocator": "relative-posix",
        "nativeExport": "bounded-async-ffv1-reference",
        "mediaInitialized": false
    }))
    .expect("session capabilities");
    assert_eq!(session.contract_version, ContractVersion::V1_2_0);
    assert_eq!(session.supported_schema_versions.len(), 3);
    assert_eq!(
        session.methods[1],
        next_nle_contracts::RpcMethod::PerceptionRunsAnalyze
    );

    // The negotiated version is required: an older envelope without it is not the v1.2 shape.
    let mut legacy = serde_json::to_value(&session).expect("session value");
    legacy.as_object_mut().unwrap().remove("contractVersion");
    assert!(serde_json::from_value::<SessionCapabilitiesResult>(legacy).is_err());
}

#[test]
fn catalog_tools_can_reference_typed_definitions() {
    // A tool schema may reference an existing contract definition instead of degrading to an
    // anonymous object, and a remote reference is unrepresentable.
    let reference = JsonSchema::local_reference("PerceptionRunsAnalyzeParams").expect("reference");
    assert_eq!(
        reference.reference.as_deref(),
        Some("#/definitions/PerceptionRunsAnalyzeParams")
    );
    assert!(reference.schema_type.is_none());
    reference.validate().expect("valid local reference");

    let primitive = JsonSchema::of_type(JsonSchemaType::Object);
    primitive.validate().expect("bare type");
    assert_eq!(
        serde_json::to_value(&primitive).expect("primitive"),
        json!({ "type": "object" })
    );

    for bad in [
        "https://example.com/schema.json",
        "#/properties/name",
        "#/definitions/1bad",
    ] {
        let mut schema = JsonSchema::of_type(JsonSchemaType::Object);
        schema.reference = Some(bad.to_owned());
        assert!(schema.validate().is_err(), "expected {bad} to be rejected");
    }

    let catalog: McpToolsetCatalog =
        serde_json::from_str(include_str!("../../fixtures/rpc-catalog-v12.valid.json"))
            .expect("catalog fixture");
    assert_eq!(catalog.schema_version, ContractVersion::V1_2_0);
    assert!(catalog
        .tools
        .iter()
        .all(|tool| tool.input_schema.validate().is_ok()));
}
