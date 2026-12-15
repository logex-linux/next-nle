//! M3 schema keyword regressions.
//!
//! The immutable-truth prefix denial must stay inside the look-around-free pattern vocabulary
//! the offline Rust validator can compile, so it is expressed as `pattern` + `not.pattern`
//! instead of a negative look-ahead. These cases pin the denial on both `path` and `from`,
//! and pin the draft-07 applicators the approved contracts rely on (`not`,
//! `if`/`then`/`else`, numeric `exclusiveMinimum`) together with their reported error paths.
use nle_core::schema::{contract, Contract, Validator};
use serde_json::{json, Value};

const RUN_ID: &str = "44444444-4444-4444-8444-444444444444";
const OBSERVATION_ID: &str = "44444444-4444-4444-8444-444444444445";
const ANCHOR_ID: &str = "55555555-5555-4555-8555-555555555555";
const SFX_ID: &str = "66666666-6666-4666-8666-666666666666";

/// Every document location that is immutable perception truth or its review journal.
const FORBIDDEN: [&str; 6] = [
    "/perceptionRuns",
    "/perceptionRuns/0",
    "/perceptionRuns/0/observations/2",
    "/perceptionReviewEvents",
    "/perceptionReviewEvents/0",
    "/perceptionReviewEvents/3/status",
];

/// Near-miss and unrelated locations that the original pointer format must still allow.
const ALLOWED: [&str; 8] = [
    "",
    "/",
    "/tracks/0/clips/3",
    "/semanticAnchors/0/label",
    "/perceptionRunsX",
    "/perceptionRunsX/0",
    "/perceptionReviewEventsLog/1",
    "/variants/0/overrides",
];

fn command(name: &str, value: &Value) -> nle_core::Result<()> {
    contract(Contract::Command).definition(name, value)
}

fn project(name: &str, value: &Value) -> nle_core::Result<()> {
    contract(Contract::Project).definition(name, value)
}

fn anchor(extra: Value) -> Value {
    let mut value = json!({
        "id": ANCHOR_ID,
        "kind": "subject",
        "label": "presenter",
        "startMicros": "0",
        "endMicros": "1000000",
        "confidence": 0.9
    });
    for (key, item) in extra.as_object().expect("anchor overrides") {
        value[key] = item.clone();
    }
    value
}

fn source() -> Value {
    json!({ "runId": RUN_ID, "observationId": OBSERVATION_ID })
}

fn review() -> Value {
    json!({ "status": "approved", "actor": "agent-c" })
}

fn rect(width: f64, height: f64) -> Value {
    json!({ "x": 0.1, "y": 0.1, "width": width, "height": height })
}

fn cue(extra: Value) -> Value {
    let mut value = json!({
        "id": ANCHOR_ID,
        "cueId": "cue-1",
        "atMicros": "0",
        "sfxAssetId": SFX_ID,
        "gainDb": -6.0
    });
    for (key, item) in extra.as_object().expect("cue overrides") {
        value[key] = item.clone();
    }
    value
}

#[test]
fn command_json_pointer_denies_truth_prefixes_on_path_and_from() {
    for pointer in FORBIDDEN {
        let error = command("JsonPointer", &json!(pointer)).expect_err(pointer);
        assert_eq!(error.code, "VALIDATION_FAILED", "{pointer}");
        for op in ["add", "remove", "replace", "test"] {
            let patch = json!({"operations": [{"op": op, "path": pointer, "value": 1}]});
            let error = command("ProjectPatch", &patch).expect_err(pointer);
            assert_eq!(error.code, "VALIDATION_FAILED", "{op} {pointer}");
            assert_eq!(error.data["path"], json!("/operations/0/path"), "{op}");
        }
        for op in ["move", "copy"] {
            let patch = json!({"operations": [{"op": op, "from": pointer, "path": "/tracks/0"}]});
            let error = command("ProjectPatch", &patch).expect_err(pointer);
            assert_eq!(error.code, "VALIDATION_FAILED", "{op} {pointer}");
            assert_eq!(error.data["path"], json!("/operations/0/from"), "{op}");
        }
    }
}

#[test]
fn command_json_pointer_keeps_the_original_allowed_formats() {
    for pointer in ALLOWED {
        command("JsonPointer", &json!(pointer)).expect(pointer);
        let patch = json!({"operations": [{"op": "replace", "path": pointer, "value": 1}]});
        command("ProjectPatch", &patch).expect(pointer);
    }
    // `from` is the same JsonPointer definition, so it keeps the original `^(/.*)?$` format.
    command(
        "ProjectPatch",
        &json!({"operations": [{"op": "copy", "from": "/tracks/0", "path": "/tracks/1"}]}),
    )
    .expect("allowed move source");
    command(
        "ProjectPatch",
        &json!({"operations": [{"op": "copy", "from": "", "path": "/tracks/1"}]}),
    )
    .expect("empty from stays a valid pointer");
}

#[test]
fn project_variant_override_denies_truth_prefixes_on_path_and_from() {
    for pointer in FORBIDDEN {
        let error = project(
            "VariantOverride",
            &json!({"op": "replace", "path": pointer, "value": 1}),
        )
        .expect_err(pointer);
        assert_eq!(error.code, "VALIDATION_FAILED", "{pointer}");
        assert_eq!(error.data["path"], json!("/path"), "{pointer}");
        let error = project(
            "VariantOverride",
            &json!({"op": "move", "from": pointer, "path": "/tracks/0"}),
        )
        .expect_err(pointer);
        assert_eq!(error.code, "VALIDATION_FAILED", "{pointer}");
        assert_eq!(error.data["path"], json!("/from"), "{pointer}");
    }
    for pointer in ALLOWED {
        project(
            "VariantOverride",
            &json!({"op": "replace", "path": pointer, "value": 1}),
        )
        .expect(pointer);
    }
    project(
        "VariantOverride",
        &json!({"op": "copy", "from": "/tracks/0", "path": "/tracks/1"}),
    )
    .expect("allowed override source");
    let error = project(
        "VariantOverride",
        &json!({"op": "copy", "from": "", "path": "/tracks/1"}),
    )
    .expect_err("empty from is not a pointer");
    assert_eq!(error.data["path"], json!("/from"));
}

#[test]
fn sourced_anchors_apply_then_only_when_the_source_is_present() {
    for kind in [Contract::Command, Contract::Project] {
        let validator = contract(kind);
        let check = |value: &Value| validator.definition("SemanticAnchor", value);

        // Legacy unsourced anchors keep their original semantics: no review, no bbox.
        check(&anchor(json!({}))).expect("legacy unsourced anchor");
        check(&anchor(json!({"kind": "object", "bbox": rect(0.0, 0.0)})))
            .expect("legacy bbox keeps NormalizedRect rules");

        // A sourced non-subject anchor needs review, and a bbox is optional for it.
        check(&anchor(
            json!({"kind": "object", "source": source(), "review": review()}),
        ))
        .expect("sourced object anchor without bbox");
        let error = check(&anchor(json!({"kind": "object", "source": source()})))
            .expect_err("sourced anchor without review");
        assert_eq!(error.code, "VALIDATION_FAILED");
        assert_eq!(error.data["path"], json!("/review"));

        // A sourced subject anchor additionally needs a positive, bounded bbox.
        check(&anchor(
            json!({"source": source(), "review": review(), "bbox": rect(0.5, 0.5)}),
        ))
        .expect("sourced subject anchor");
        let error = check(&anchor(json!({"source": source(), "review": review()})))
            .expect_err("sourced subject anchor without bbox");
        assert_eq!(error.data["path"], json!("/bbox"));
        let error = check(&anchor(
            json!({"source": source(), "review": review(), "bbox": rect(0.0, 0.5)}),
        ))
        .expect_err("degenerate sourced subject bbox");
        assert_eq!(error.data["path"], json!("/bbox/width"));
    }
}

#[test]
fn sourced_cues_require_approval_through_the_same_conditional() {
    for kind in [Contract::Command, Contract::Project] {
        let validator = contract(kind);
        let check = |value: &Value| validator.definition("CueToSfx", value);

        check(&cue(json!({}))).expect("legacy manual cue");
        check(&cue(json!({
            "source": {
                "runId": RUN_ID,
                "observationId": OBSERVATION_ID,
                "anchorId": ANCHOR_ID,
                "suggestionId": ANCHOR_ID,
                "canvasId": ANCHOR_ID,
                "selection": {"kind": "base"},
                "suggestionHash": format!("sha256:{}", "a".repeat(64)),
                "confidence": 0.8
            },
            "approval": {"actor": "agent-c", "approvedRevision": 3}
        })))
        .expect("sourced and approved cue");

        let error = check(&cue(json!({
            "source": {
                "runId": RUN_ID,
                "observationId": OBSERVATION_ID,
                "anchorId": ANCHOR_ID,
                "suggestionId": ANCHOR_ID,
                "canvasId": ANCHOR_ID,
                "selection": {"kind": "base"},
                "suggestionHash": format!("sha256:{}", "a".repeat(64)),
                "confidence": 0.8
            }
        })))
        .expect_err("sourced cue without approval");
        assert_eq!(error.code, "VALIDATION_FAILED");
        assert_eq!(error.data["path"], json!("/approval"));
    }
}

#[test]
fn exclusive_minimum_rejects_degenerate_perception_rectangles_only() {
    let rect_error = |value: &Value| {
        command("PerceptionRect", value).expect_err("degenerate perception rectangle")
    };
    assert_eq!(rect_error(&rect(0.0, 0.5)).data["path"], json!("/width"));
    assert_eq!(rect_error(&rect(0.5, 0.0)).data["path"], json!("/height"));
    assert_eq!(rect_error(&rect(-0.5, 0.5)).data["path"], json!("/width"));
    command("PerceptionRect", &rect(0.5, 0.5)).expect("positive rectangle");
    // `minimum` stays inclusive, so legacy NormalizedRect keeps accepting zero-size boxes.
    command("NormalizedRect", &rect(0.0, 0.0)).expect("legacy normalized rectangle");
}

#[test]
fn conditional_keywords_are_opt_in_and_default_to_pass() {
    // `if` alone has no branch: it must never reject anything.
    let pass = Validator::new(json!({"if": {"type": "string"}})).expect("if-only schema");
    pass.validate(&json!(1))
        .expect("if without then/else passes");
    pass.validate(&json!("text"))
        .expect("if without then/else passes");

    // `else` applies only when `if` did not match.
    let either = Validator::new(json!({
        "if": {"type": "string"},
        "then": {"minLength": 2},
        "else": {"const": 7}
    }))
    .expect("if/then/else schema");
    either.validate(&json!("ab")).expect("then branch");
    either.validate(&json!(7)).expect("else branch");
    assert_eq!(
        either.validate(&json!("a")).expect_err("then branch").code,
        "VALIDATION_FAILED"
    );
    assert_eq!(
        either.validate(&json!(8)).expect_err("else branch").code,
        "VALIDATION_FAILED"
    );

    // `not` reports the path of the tested value, not of the nested subschema.
    let denied = Validator::new(json!({
        "type": "object",
        "properties": {"path": {"type": "string", "not": {"const": "/perceptionRuns"}}}
    }))
    .expect("not schema");
    let error = denied
        .validate(&json!({"path": "/perceptionRuns"}))
        .expect_err("denied constant");
    assert_eq!(error.code, "VALIDATION_FAILED");
    assert_eq!(error.data["path"], json!("/path"));
    denied
        .validate(&json!({"path": "/tracks/0"}))
        .expect("allowed constant");
}
