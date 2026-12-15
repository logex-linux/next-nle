//! M3 Sprint 1 Red regressions — ordered variant matrix identity and atomic rebase.
//!
//! The legacy single-variant behaviour (`Editor::evaluate_variant`,
//! `Editor::rebase_variant_body`) is frozen by `SYNC-M3-C01`; the new atomic body
//! (`variants.rebase`) is the only multi-variant mutation path. Every case drives the public
//! `EditorCommand` JSON surface, so no private helper is assumed.
use nle_core::schema::{contract, Contract};
use nle_core::Editor;
use serde_json::{json, Value};

const VARIANT_A: &str = "88888888-8888-4888-8888-888888888888";
const VARIANT_B: &str = "88888888-8888-4888-8888-888888888889";
const ANCHOR_ID: &str = "66666666-6666-4666-8666-666666666666";
const INSERTED_ANCHOR_ID: &str = "66666666-6666-4666-8666-666666666667";
const REBASE_COMMAND: &str = "99999999-9999-4999-8999-999999999980";
const PATCH_COMMAND: &str = "99999999-9999-4999-8999-999999999981";

fn fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project.valid.json"
    ))
    .unwrap()
}

/// Two enabled overlays on disjoint canvas paths, both based on revision 0.
fn base() -> Value {
    let mut project = fixture();
    project["variants"] = json!([
        {
            "id": VARIANT_A,
            "name": "Vertical safe-area",
            "baseRevision": 0,
            "enabled": true,
            "overrides": [{"op": "replace", "path": "/canvases/1/safeArea/bottom", "value": 0.2}]
        },
        {
            "id": VARIANT_B,
            "name": "Caption emphasis",
            "baseRevision": 0,
            "enabled": true,
            "overrides": [{"op": "replace", "path": "/canvases/1/safeArea/top", "value": 0.09}]
        }
    ]);
    project
}

fn command(revision: u64, id: &str, body: Value) -> Value {
    json!({"commandId": id, "expectedRevision": revision, "body": body})
}

fn rebase(revision: u64, id: &str, ids: Vec<&str>) -> Value {
    command(
        revision,
        id,
        json!({"type": "variants.rebase", "variantIds": ids}),
    )
}

fn variant<'a>(project: &'a Value, id: &str) -> &'a Value {
    project["variants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|variant| variant["id"] == id)
        .unwrap_or_else(|| panic!("variant {id} missing"))
}

/// Compare project content while ignoring the monotonically increasing revision.
fn content(project: &Value) -> Value {
    let mut copy = project.clone();
    copy["revision"] = json!(0);
    copy
}

fn reason_of(error: &nle_core::EditError) -> String {
    fn walk(value: &Value) -> Option<String> {
        match value {
            Value::Object(map) => {
                if let Some(reason) = map.get("reason").and_then(Value::as_str) {
                    return Some(reason.to_owned());
                }
                map.values().find_map(walk)
            }
            Value::Array(items) => items.iter().find_map(walk),
            _ => None,
        }
    }
    walk(&error.data).unwrap_or_default()
}

fn mentions(error: &nle_core::EditError, needle: &str) -> bool {
    serde_json::to_string(&error.data)
        .map(|text| text.contains(needle))
        .unwrap_or(false)
}

#[test]
fn legacy_single_variant_evaluation_and_rebase_helper_keep_their_frozen_shape() {
    let mut editor = Editor::new(base()).unwrap();
    let before = editor.project().clone();

    let evaluated = editor.evaluate_variant(Some(VARIANT_A)).unwrap();
    // The legacy result is the evaluated project document itself, not a wrapper.
    assert!(evaluated.get("project").is_none(), "{evaluated}");
    assert_eq!(evaluated["canvases"][1]["safeArea"]["bottom"], 0.2);
    assert_eq!(evaluated["canvases"][1]["safeArea"]["top"], 0.12);
    assert_eq!(evaluated["revision"], 0);
    assert_eq!(editor.project(), &before, "evaluation must not mutate");
    assert_eq!(editor.evaluate_variant(None).unwrap().as_ref(), &before);

    let body = editor.rebase_variant_body(VARIANT_A).unwrap();
    let keys: Vec<_> = body.as_object().unwrap().keys().cloned().collect();
    assert_eq!(keys, vec!["type".to_owned(), "variant".to_owned()]);
    assert_eq!(body["type"], "variants.upsert");
    assert_eq!(body["variant"]["id"], VARIANT_A);
    assert_eq!(body["variant"]["baseRevision"], 1);
    assert_eq!(
        body["variant"]["overrides"],
        json!([{"op": "replace", "path": "/canvases/1/safeArea/bottom", "value": 0.2}])
    );

    editor.apply(command(0, REBASE_COMMAND, body)).unwrap();
    assert_eq!(editor.revision(), 1);
    assert_eq!(variant(editor.project(), VARIANT_A)["baseRevision"], 1);
    // The untouched overlay stays stale until it is rebased explicitly.
    assert_eq!(variant(editor.project(), VARIANT_B)["baseRevision"], 0);
}

#[test]
fn atomic_rebase_moves_every_overlay_to_the_next_revision_once_and_undo_redo_recovers() {
    let mut editor = Editor::new(base()).unwrap();
    let before = editor.project().clone();

    editor
        .apply(rebase(0, REBASE_COMMAND, vec![VARIANT_A, VARIANT_B]))
        .unwrap();
    assert_eq!(editor.revision(), 1, "one outer command increments once");
    assert_eq!(variant(editor.project(), VARIANT_A)["baseRevision"], 1);
    assert_eq!(variant(editor.project(), VARIANT_B)["baseRevision"], 1);
    let after = editor.project().clone();
    // Both overlays evaluate against the new base revision.
    assert_eq!(
        editor.evaluate_variant(Some(VARIANT_A)).unwrap()["canvases"][1]["safeArea"]["bottom"],
        0.2
    );
    assert_eq!(
        editor.evaluate_variant(Some(VARIANT_B)).unwrap()["canvases"][1]["safeArea"]["top"],
        0.09
    );

    editor
        .apply(command(
            1,
            "99999999-9999-4999-8999-999999999982",
            json!({"type": "history.undo"}),
        ))
        .unwrap();
    assert_eq!(editor.revision(), 2);
    assert_eq!(variant(editor.project(), VARIANT_A)["baseRevision"], 0);
    assert_eq!(variant(editor.project(), VARIANT_B)["baseRevision"], 0);
    assert_eq!(content(editor.project()), content(&before));

    editor
        .apply(command(
            2,
            "99999999-9999-4999-8999-999999999983",
            json!({"type": "history.redo"}),
        ))
        .unwrap();
    assert_eq!(editor.revision(), 3);
    assert_eq!(variant(editor.project(), VARIANT_A)["baseRevision"], 1);
    assert_eq!(variant(editor.project(), VARIANT_B)["baseRevision"], 1);
    assert_eq!(content(editor.project()), content(&after));
}

#[test]
fn array_index_drift_is_a_conflict_even_when_the_indexed_value_is_unchanged() {
    let mut editor = Editor::new(base()).unwrap();
    let original = editor.project()["semanticAnchors"][0].clone();
    assert_eq!(original["id"], ANCHOR_ID);
    assert_eq!(original["label"], "speaker");

    // An overlay that addresses the legacy anchor by array index.
    editor
        .apply(command(
            0,
            REBASE_COMMAND,
            json!({"type": "variants.upsert", "variant": {
                "id": VARIANT_A, "name": "anchor label", "baseRevision": 0, "enabled": true,
                "overrides": [{"op": "replace", "path": "/semanticAnchors/0/label",
                               "value": "drifted"}]
            }}),
        ))
        .unwrap();
    // Upstream insert of a *value-identical* anchor (only the id differs) at index 0.
    let mut inserted = original.clone();
    inserted["id"] = json!(INSERTED_ANCHOR_ID);
    editor
        .apply(command(
            1,
            PATCH_COMMAND,
            json!({"type": "project.patch", "patch": {"operations": [
                {"op": "add", "path": "/semanticAnchors/0", "value": inserted}
            ]}}),
        ))
        .unwrap();
    assert_eq!(editor.revision(), 2);
    // Index 0 still reads the same label, so a value comparison cannot prove identity.
    assert_eq!(editor.project()["semanticAnchors"][0]["label"], "speaker");
    assert_eq!(
        editor.project()["semanticAnchors"][0]["id"],
        INSERTED_ANCHOR_ID
    );
    assert_eq!(variant(editor.project(), VARIANT_A)["baseRevision"], 0);
    let before = editor.project().clone();

    let error = editor.rebase_variant_body(VARIANT_A).unwrap_err();
    assert_eq!(error.code, "TRANSACTION_CONFLICT");
    assert_eq!(reason_of(&error), "array_index_drift", "{error:?}");
    assert!(
        mentions(&error, "/semanticAnchors/0/label"),
        "the conflicting pointer must be reported: {error:?}"
    );

    let error = editor
        .apply(rebase(2, REBASE_COMMAND, vec![VARIANT_A]))
        .unwrap_err();
    assert_eq!(error.code, "TRANSACTION_CONFLICT");
    assert_eq!(reason_of(&error), "array_index_drift", "{error:?}");
    assert_eq!(editor.revision(), 2);
    assert_eq!(editor.project(), &before);
}

#[test]
fn cross_layer_overlap_missing_base_and_unsafe_pointers_abort_the_whole_rebase() {
    // Two layers writing the same path cannot be ordered into a plausible result.
    let mut project = base();
    project["variants"][1]["overrides"] =
        json!([{"op": "replace", "path": "/canvases/1/safeArea/bottom", "value": 0.3}]);
    let mut editor = Editor::new(project).unwrap();
    let before = editor.project().clone();
    let error = editor
        .apply(rebase(0, REBASE_COMMAND, vec![VARIANT_A, VARIANT_B]))
        .unwrap_err();
    assert_eq!(error.code, "TRANSACTION_CONFLICT");
    assert_eq!(reason_of(&error), "cross_layer_overlap", "{error:?}");
    // All or nothing: the first, otherwise rebasable overlay is not touched either.
    assert_eq!(editor.revision(), 0);
    assert_eq!(variant(editor.project(), VARIANT_A)["baseRevision"], 0);
    assert_eq!(variant(editor.project(), VARIANT_B)["baseRevision"], 0);
    assert_eq!(editor.project(), &before);

    // A base revision whose snapshot is gone is a conflict, not a silent re-base. A freshly
    // opened document retains no earlier snapshot at all.
    let mut reopened = base();
    reopened["revision"] = json!(3);
    let mut editor = Editor::new(reopened).unwrap();
    let before = editor.project().clone();
    assert_eq!(
        editor.rebase_variant_body(VARIANT_A).unwrap_err().code,
        "TRANSACTION_CONFLICT"
    );
    let error = editor
        .apply(rebase(3, REBASE_COMMAND, vec![VARIANT_A]))
        .unwrap_err();
    assert_eq!(error.code, "TRANSACTION_CONFLICT");
    assert!(
        matches!(reason_of(&error).as_str(), "missing_base" | "stale_base"),
        "{error:?}"
    );
    assert_eq!(editor.revision(), 3);
    assert_eq!(editor.project(), &before);

    // A pointer that moves a parent into its own descendant can never be rebased.
    let mut project = base();
    project["variants"][0]["overrides"] = json!([
        {"op": "move", "from": "/canvases/0", "path": "/canvases/0/safeArea"}
    ]);
    let mut editor = Editor::new(project).unwrap();
    let before = editor.project().clone();
    assert!(editor.evaluate_variant(Some(VARIANT_A)).is_err());
    let error = editor
        .apply(rebase(0, REBASE_COMMAND, vec![VARIANT_A]))
        .unwrap_err();
    assert_eq!(error.code, "TRANSACTION_CONFLICT");
    assert_eq!(editor.revision(), 0);
    assert_eq!(editor.project(), &before);
}

#[test]
fn legacy_and_matrix_evaluation_reject_the_same_immutable_metadata() {
    // Every project member an overlay may never write that the command schema still lets a
    // stored overlay name, including the one the legacy single-variant path used to miss.
    let immutable = [
        ("id", json!("11111111-1111-4111-8111-1111111111ff")),
        ("schemaVersion", json!("1.1.0")),
        ("createdAt", json!("2027-01-01T00:00:00Z")),
        ("updatedAt", json!("2027-01-01T00:00:00Z")),
        ("revision", json!(9)),
    ];
    for (field, value) in immutable {
        let mut project = base();
        project["variants"] = json!([{
            "id": VARIANT_A,
            "name": "forged metadata",
            "baseRevision": 0,
            "enabled": true,
            "overrides": [{"op": "replace", "path": format!("/{field}"), "value": value}]
        }]);
        let editor = Editor::new(project).unwrap();
        let live = editor.project().clone();

        let error = editor.evaluate_variant(Some(VARIANT_A)).unwrap_err();
        assert_eq!(error.code, "VALIDATION_FAILED", "{field}: {error:?}");
        assert!(
            mentions(&error, &format!("/{field}")),
            "{field}: the immutable pointer must be reported: {error:?}"
        );

        let result = editor
            .evaluate_matrix(0, &json!({"kind": "single", "variantId": VARIANT_A}))
            .expect("an immutable target is a conflict result, not an error");
        assert_eq!(
            result.status(),
            next_nle_contracts::VariantMatrixStatus::Conflict,
            "{field}"
        );
        let arm = result.conflict().expect("conflict arm");
        assert_eq!(
            arm.conflicts()[0].reason,
            next_nle_contracts::VariantConflictReason::ImmutableTarget,
            "{field}: {arm:?}"
        );

        // Neither spelling mutates the live document.
        assert_eq!(editor.project(), &live, "{field}");
        assert_eq!(editor.revision(), 0, "{field}");
    }

    // The two perception collections are denied one boundary earlier, by the schema both
    // evaluation paths share, so they can never even be stored as an overlay.
    for field in ["perceptionRuns", "perceptionReviewEvents"] {
        let mut project = base();
        project["variants"] = json!([{
            "id": VARIANT_A,
            "name": "forged truth",
            "baseRevision": 0,
            "enabled": true,
            "overrides": [{"op": "replace", "path": format!("/{field}"), "value": json!([])}]
        }]);
        assert!(
            contract(Contract::Project).validate(&project).is_err(),
            "{field} must be denied by the shared schema"
        );
    }

    // The stricter resolver does not disturb an overlay that stays inside the project.
    let editor = Editor::new(base()).unwrap();
    let evaluated = editor.evaluate_variant(Some(VARIANT_A)).unwrap();
    assert_eq!(evaluated["canvases"][1]["safeArea"]["bottom"], 0.2);
    let matrix = editor
        .evaluate_matrix(0, &json!({"kind": "single", "variantId": VARIANT_A}))
        .expect("evaluated");
    assert_eq!(
        matrix.evaluated().unwrap().project.canvases[1]
            .safe_area
            .bottom,
        0.2
    );
}

#[test]
fn rebase_and_evaluation_reject_overlays_targeting_protected_perception_truth() {
    let cases: Vec<(&str, Value)> = vec![
        (
            "sourced anchor confidence",
            json!({"op": "replace", "path": "/semanticAnchors/1/confidence", "value": 0.01}),
        ),
        (
            "sourced anchor label",
            json!({"op": "replace", "path": "/semanticAnchors/1/label", "value": "forged"}),
        ),
        (
            "sourced anchor review",
            json!({"op": "replace", "path": "/semanticAnchors/1/review/status", "value": "rejected"}),
        ),
        (
            "sourced cue gain",
            json!({"op": "replace", "path": "/cueToSfx/0/gainDb", "value": 6}),
        ),
        (
            "sourced cue confidence",
            json!({"op": "replace", "path": "/cueToSfx/0/source/confidence", "value": 0.5}),
        ),
    ];
    for (label, op) in cases {
        let path = op["path"].as_str().unwrap().to_owned();
        let mut project: Value = serde_json::from_str(include_str!(
            "../../../packages/contracts/fixtures/project-v12.valid.json"
        ))
        .unwrap();
        project["revision"] = json!(4);
        for variant in project["variants"].as_array_mut().unwrap() {
            variant["baseRevision"] = json!(4);
        }
        let vid = project["variants"][0]["id"].as_str().unwrap().to_owned();
        project["variants"][0]["overrides"] = json!([op]);
        let mut editor = Editor::new(project).unwrap_or_else(|error| panic!("{label}: {error:?}"));
        let before = editor.project().clone();

        let error = editor
            .apply(rebase(4, REBASE_COMMAND, vec![&vid]))
            .unwrap_err();
        assert_eq!(error.code, "TRANSACTION_CONFLICT", "{label}: {error:?}");
        assert_eq!(reason_of(&error), "immutable_target", "{label}: {error:?}");
        assert_eq!(editor.revision(), 4, "{label}");
        assert_eq!(editor.project(), &before, "{label}");

        let error = editor.evaluate_variant(Some(&vid)).unwrap_err();
        assert_eq!(error.code, "TRANSACTION_CONFLICT", "{label}: {error:?}");

        let result = editor
            .evaluate_matrix(4, &json!({"kind": "single", "variantId": vid}))
            .expect("a protected target is a conflict arm, not a panic");
        let conflict = result.conflict().expect("conflict arm");
        assert_eq!(
            conflict.conflicts()[0].reason,
            next_nle_contracts::VariantConflictReason::ImmutableTarget,
            "{label}: {conflict:?}"
        );
        assert_eq!(conflict.conflicts()[0].path, path, "{label}");
        assert!(result.evaluated().is_none(), "{label}");
        assert_eq!(editor.project(), &before, "{label}");
    }
}
