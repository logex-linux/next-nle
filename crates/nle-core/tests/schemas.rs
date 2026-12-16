//! Every approved contract fixture, checked against its compiled schema and against the
//! typed boundaries JSON Schema draft-07 cannot express.
//!
//! The walker is generic: each fixture is classified by its name, validated against the
//! compiled document, and then run through the same typed rectangle rules the Node fixture
//! validator applies. A negative fixture is therefore reported as rejected for the *reason*
//! that actually rejected it: a schema failure is never claimed for a document the schema
//! accepts, and a typed-only rejection never hides a schema regression.
use nle_core::schema::{contract, Contract};
use serde_json::Value;

const RECT_KEYS: [&str; 4] = ["height", "width", "x", "y"];

/// `x`, `y`, `width`, `height` with finite coordinates, positive size and total bounds.
fn typed_rect(rect: &Value) -> bool {
    let Some(map) = rect.as_object() else {
        return false;
    };
    let mut keys: Vec<&str> = map.keys().map(String::as_str).collect();
    keys.sort_unstable();
    if keys != RECT_KEYS {
        return false;
    }
    let number = |key: &str| {
        map.get(key)
            .and_then(Value::as_f64)
            .filter(|value| value.is_finite() && (0.0..=1.0).contains(value))
    };
    let (Some(x), Some(y), Some(width), Some(height)) =
        (number("x"), number("y"), number("width"), number("height"))
    else {
        return false;
    };
    width > 0.0 && height > 0.0 && x + width <= 1.0 && y + height <= 1.0
}

fn rects_ok(value: &Value, path: &str) -> bool {
    match value {
        Value::Object(map) => map
            .iter()
            .all(|(key, child)| rects_ok(child, &format!("{path}/{key}"))),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .all(|(index, child)| rects_ok(child, &format!("{path}/{index}"))),
        _ => true,
    }
}

fn check_rect(value: Option<&Value>) -> bool {
    match value {
        Some(rect) if rect.is_object() => typed_rect(rect),
        _ => true,
    }
}

fn run_ok(run: &Value) -> bool {
    run["observations"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .all(|observation| check_rect(observation.get("bbox")))
}

fn project_ok(project: &Value) -> bool {
    let anchors = project["semanticAnchors"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .all(|anchor| {
            // Only sourced anchors carry perception measurements; legacy and manual anchors
            // keep their original NormalizedRect semantics.
            if anchor.get("source").is_some() {
                check_rect(anchor.get("bbox"))
            } else {
                true
            }
        });
    let runs = project["perceptionRuns"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .all(run_ok);
    let journal = project["perceptionReviewEvents"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .all(|event| {
            check_rect(event["before"].get("bbox")) && check_rect(event["after"].get("bbox"))
        });
    anchors && runs && journal
}

fn command_ok(body: &Value) -> bool {
    match body["type"].as_str() {
        Some("perception.runs.record") => run_ok(&body["run"]),
        Some("anchors.override") => body["patch"]["operations"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .all(|operation| {
                if operation["path"] == "/bbox" {
                    check_rect(operation.get("value"))
                } else {
                    true
                }
            }),
        Some("transaction.apply") => body["commands"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .all(command_ok),
        _ => true,
    }
}

fn typed_boundaries(kind: Contract, value: &Value) -> bool {
    match kind {
        Contract::Project => project_ok(value),
        Contract::Command => command_ok(&value["body"]),
        Contract::Audit => {
            let evidence = &value["subjectEvidence"];
            if evidence["mode"] == "manual" {
                check_rect(evidence.get("box"))
            } else {
                true
            }
        }
        Contract::Rpc => {
            let run = value.get("run").map(run_ok).unwrap_or(true);
            let project = if value["status"] == "evaluated" {
                value.get("project").map(project_ok).unwrap_or(true)
            } else {
                true
            };
            run && project && rects_ok(value, "$")
        }
        Contract::Shot => true,
    }
}

fn kind_of(name: &str) -> Contract {
    if name.starts_with("project") {
        Contract::Project
    } else if name.starts_with("command") {
        Contract::Command
    } else if name.starts_with("rpc") {
        Contract::Rpc
    } else if name.starts_with("shot") {
        Contract::Shot
    } else {
        Contract::Audit
    }
}

#[test]
fn every_approved_schema_fixture_is_checked() {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/contracts/fixtures");
    let mut v1 = 0;
    let mut v11 = 0;
    let mut v12 = 0;
    let mut v13 = 0;
    let mut rejected_by_schema = 0;
    let mut rejected_by_typed_bounds = 0;
    for item in std::fs::read_dir(root).unwrap() {
        let path = item.unwrap().path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        let kind = kind_of(&name);
        let value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let schema_ok = contract(kind).validate(&value).is_ok();
        let typed_ok = typed_boundaries(kind, &value);
        let valid = name.contains(".valid.");
        assert_eq!(
            schema_ok && typed_ok,
            valid,
            "{name}: schema_ok={schema_ok} typed_bounds_ok={typed_ok}"
        );
        if valid {
            if name.contains("-v13") {
                v13 += 1;
            } else if name.contains("-v12") {
                v12 += 1;
            } else if name.contains("-v11.") {
                v11 += 1;
            } else {
                v1 += 1;
            }
        } else if !schema_ok {
            rejected_by_schema += 1;
        } else {
            // Accepted by the compiled schema and rejected by the typed boundary rules only.
            assert!(!typed_ok, "{name} must be rejected for a stated reason");
            rejected_by_typed_bounds += 1;
        }
    }
    // Frozen legacy counts may never shrink to make room for v1.2 fixtures.
    assert_eq!(v1, 9, "nine v1 positives");
    assert_eq!(v11, 3, "three C-approved v1.1 positives");
    assert!(v12 >= 12, "v1.2 positives: {v12}");
    assert!(v13 >= 5, "v1.3 positives: {v13}");
    assert!(
        rejected_by_schema >= 27,
        "schema-rejected fixtures: {rejected_by_schema}"
    );
    assert!(
        rejected_by_typed_bounds >= 4,
        "typed-boundary-only rejections: {rejected_by_typed_bounds}"
    );
    assert!(
        rejected_by_schema + rejected_by_typed_bounds >= 31,
        "negative fixtures must not shrink"
    );
}
