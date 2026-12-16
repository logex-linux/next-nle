//! M4 Sprint 2A v1.3 native-lane regressions.
//!
//! These cases exercise the real `src/backend.rs` / `src/commands.rs` code the
//! Tauri commands call. The legacy v1.2 and 1.1 surfaces stay frozen; the
//! additive v1.3 wrappers are checked for strict envelopes, session guard,
//! revision guard and one-command dispatch semantics.
use crate::backend::{self, ManagedBackend, Session};
use crate::commands;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

const CANVAS: &str = "22222222-2222-4222-8222-222222222222";
const CLIP: &str = "33333333-3333-4333-8333-333333333333";
const COMMAND: &str = "99999999-9999-4999-8999-999999999960";

struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nle-m4-native-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn root(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A v1.2 project at revision 0 with an empty timeline: every case here stays
/// in-process and never decodes media.
fn project() -> Value {
    let mut project: Value = serde_json::from_str(include_str!(
        "../../../../packages/contracts/fixtures/project-v12.valid.json"
    ))
    .unwrap();
    project["revision"] = json!(0);
    project["tracks"] = json!([]);
    project["assets"] = json!([]);
    project["perceptionRuns"] = json!([]);
    project["perceptionReviewEvents"] = json!([]);
    project["semanticAnchors"] = json!([]);
    project["cueToSfx"] = json!([]);
    for variant in project["variants"].as_array_mut().unwrap() {
        variant["baseRevision"] = json!(0);
    }
    project
}

fn activate(backend: &ManagedBackend, scratch: &Scratch) -> std::sync::Arc<Session> {
    let (receipt, session) = backend
        .activate_session(scratch.root(), Some(project()), None, None)
        .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(receipt["revision"], 0, "{receipt}");
    session
}

fn expect_error<T>(result: backend::Result<T>) -> backend::NativeError {
    match result {
        Ok(_) => panic!("expected a native error"),
        Err(error) => error,
    }
}

fn legacy_command(id: &str, revision: u64) -> Value {
    json!({
        "commandId": id,
        "expectedRevision": revision,
        "body": {"type": "project.patch", "patch": {"operations": [
            {"op": "replace", "path": "/name", "value": "v13 renamed"}
        ]}}
    })
}

fn shot() -> Value {
    let library: Value = serde_json::from_str(include_str!(
        "../../../../packages/shot-library/shot-library.json"
    ))
    .unwrap();
    library["shots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|shot| shot["shotId"] == "hero-kinetic-title")
        .cloned()
        .unwrap_or_else(|| panic!("hero-kinetic-title missing"))
}

#[test]
fn v13_dispatch_applies_old_commands_and_rejects_stale_revisions() {
    let scratch = Scratch::new();
    let backend = ManagedBackend::default();
    let session = activate(&backend, &scratch);

    let mut emitted = Vec::new();
    let response = commands::dispatch_v13_response(
        &session,
        json!({"command": legacy_command(COMMAND, 0)}),
        |session, result| {
            emitted.push((session.session_id().to_owned(), result["revision"].clone()));
            true
        },
    )
    .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(response["commandResult"]["revision"], 1, "{response}");
    assert_eq!(response["revisionEventEmitted"], true, "{response}");
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted[0], (session.session_id().to_owned(), json!(1)));
    assert_eq!(
        session.service.project_snapshot(None).unwrap()["revision"],
        1
    );
    assert_eq!(
        session.service.project_snapshot(None).unwrap()["name"],
        "v13 renamed"
    );

    // A stale expectedRevision is rejected by the same bridge authority and
    // the failed command leaves no revision side effect.
    let stale = expect_error(commands::dispatch_v13_response(
        &session,
        json!({"command": legacy_command("99999999-9999-4999-8999-999999999961", 0)}),
        |_, _| true,
    ));
    assert_eq!(stale.code, "REVISION_CONFLICT", "{stale:?}");
    assert_eq!(
        session.service.project_snapshot(None).unwrap()["revision"],
        1
    );

    // The old dispatch input shape is still exactly one command: extra keys
    // are rejected instead of being dropped.
    let malformed = expect_error(commands::dispatch_v13_response(
        &session,
        json!({"command": legacy_command(COMMAND, 1), "contractVersion": "1.3.0"}),
        |_, _| true,
    ));
    assert_eq!(malformed.code, "VALIDATION_FAILED", "{malformed:?}");
}

#[test]
fn the_v12_surface_can_never_reach_a_v13_only_method() {
    let scratch = Scratch::new();
    let backend = ManagedBackend::default();
    let session = activate(&backend, &scratch);

    let error = expect_error(backend::rpc_versioned(
        &session.service,
        "motion.webscene.render",
        json!({"clipId": CLIP, "canvasId": CANVAS, "expectedRevision": 0}),
        "1.2.0",
    ));
    assert_eq!(error.code, "UNSUPPORTED", "{error:?}");
    assert_eq!(
        session.service.project_snapshot(None).unwrap()["revision"],
        0
    );
}

#[test]
fn v13_envelopes_are_strict_and_session_confined() {
    let scratch = Scratch::new();
    let backend = ManagedBackend::default();
    let session = activate(&backend, &scratch);

    let webscene = json!({
        "input": {"clipId": CLIP, "canvasId": CANVAS, "expectedRevision": 0},
        "expectedSessionId": session.session_id(),
    });
    let parsed = commands::session_envelope::<commands::WebSceneRenderInput>(webscene.clone())
        .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(parsed.expected_session_id, session.session_id());

    let ingest = json!({
        "input": {"clipId": CLIP, "key": {}, "locator": "cache/scene.mkv",
                  "expectedRevision": 0, "admissionId": "admission-1"},
        "expectedSessionId": session.session_id(),
    });
    commands::session_envelope::<commands::IngestV13Input>(ingest)
        .unwrap_or_else(|error| panic!("{error:?}"));

    let compile = json!({
        "input": {"commandId": COMMAND, "expectedRevision": 0,
                  "recipe": {"type": "cut_pauses", "intervals": []}},
        "expectedSessionId": session.session_id(),
    });
    commands::session_envelope::<commands::CompositeCompileInput>(compile)
        .unwrap_or_else(|error| panic!("{error:?}"));

    for (label, body) in [
        (
            "missing session",
            json!({"input": {"clipId": CLIP, "canvasId": CANVAS, "expectedRevision": 0}}),
        ),
        (
            "empty session",
            json!({"input": {"clipId": CLIP, "canvasId": CANVAS, "expectedRevision": 0},
                   "expectedSessionId": ""}),
        ),
        (
            "unknown envelope key",
            json!({"input": {"clipId": CLIP, "canvasId": CANVAS, "expectedRevision": 0},
                   "expectedSessionId": "s", "contractVersion": "1.3.0"}),
        ),
        (
            "unknown input key",
            json!({"input": {"clipId": CLIP, "canvasId": CANVAS, "expectedRevision": 0,
                             "waveform": true},
                   "expectedSessionId": "s"}),
        ),
        (
            "explicit null variant",
            json!({"input": {"clipId": CLIP, "canvasId": CANVAS, "expectedRevision": 0,
                             "variantId": null},
                   "expectedSessionId": "s"}),
        ),
        (
            "wrong typed revision",
            json!({"input": {"clipId": CLIP, "canvasId": CANVAS, "expectedRevision": "0"},
                   "expectedSessionId": "s"}),
        ),
        ("non-object body", json!([1, 2, 3])),
    ] {
        let error = commands::session_envelope::<commands::WebSceneRenderInput>(body)
            .err()
            .unwrap_or_else(|| panic!("{label} accepted"));
        assert_eq!(error.code, "VALIDATION_FAILED", "{label}: {error:?}");
    }

    // The session guard is checked by the active-session wrapper before any
    // provider work, exactly like the M3 lanes.
    let error = expect_error(backend.with_active_session("not-this-session", |_| Ok(())));
    assert_eq!(error.code, "SESSION_CONFLICT", "{error:?}");
}

#[test]
fn webscene_and_v13_ingest_check_the_live_revision_before_any_bridge_work() {
    let scratch = Scratch::new();
    let backend = ManagedBackend::default();
    let session = activate(&backend, &scratch);

    let webscene = commands::session_envelope::<commands::WebSceneRenderInput>(json!({
        "input": {"clipId": CLIP, "canvasId": CANVAS, "expectedRevision": 7},
        "expectedSessionId": session.session_id(),
    }))
    .unwrap_or_else(|error| panic!("{error:?}"));
    let error = expect_error(commands::webscene_render_response(&session, webscene.input));
    assert_eq!(error.code, "REVISION_CONFLICT", "{error:?}");

    let ingest = commands::session_envelope::<commands::IngestV13Input>(json!({
        "input": {"clipId": CLIP, "key": {}, "locator": "cache/scene.mkv",
                  "expectedRevision": 7},
        "expectedSessionId": session.session_id(),
    }))
    .unwrap_or_else(|error| panic!("{error:?}"));
    let error = expect_error(commands::media_cache_ingest_v13_response(
        &session,
        ingest.input,
    ));
    assert_eq!(error.code, "REVISION_CONFLICT", "{error:?}");
    assert_eq!(
        session.service.project_snapshot(None).unwrap()["revision"],
        0
    );
}

#[test]
fn composite_compile_answers_with_one_editor_command_and_never_commits_it() {
    let scratch = Scratch::new();
    let backend = ManagedBackend::default();
    let session = activate(&backend, &scratch);
    let shot = shot();
    let input = commands::session_envelope::<commands::CompositeCompileInput>(json!({
        "input": {
            "commandId": COMMAND,
            "expectedRevision": 0,
            "recipe": {
                "type": "instantiate_mg",
                "trackId": "77777777-7777-4777-8777-777777777777",
                "trackName": "v1.3 MG",
                "shots": [{
                    "shotId": shot["shotId"],
                    "props": shot["defaultProps"],
                    "handoffIn": shot["defaultHandoff"],
                    "handoffOut": shot["defaultHandoff"],
                    "startMicros": "0",
                    "durationMicros": "1000000",
                    "seed": 1
                }]
            }
        },
        "expectedSessionId": session.session_id(),
    }))
    .unwrap_or_else(|error| panic!("{error:?}"));

    let compiled = commands::composite_compile_response(&session, input.input)
        .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(compiled["executed"], false, "{compiled}");
    assert_eq!(compiled["revision"], 0, "{compiled}");
    assert_eq!(compiled["command"]["commandId"], COMMAND, "{compiled}");
    assert_eq!(
        compiled["command"]["body"]["type"], "transaction.apply",
        "{compiled}"
    );
    let command_types: Vec<&str> = compiled["command"]["body"]["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|command| command["type"].as_str().unwrap())
        .collect();
    assert!(
        command_types.contains(&"timeline.insert_clip"),
        "{compiled}"
    );

    // Compiling is read-only: the live project did not move.
    assert_eq!(
        session.service.project_snapshot(None).unwrap()["revision"],
        0
    );
    assert_eq!(
        session.service.project_snapshot(None).unwrap()["tracks"],
        json!([])
    );
}

#[test]
fn v13_perception_envelope_reaches_analyze_and_record_on_the_v13_surface() {
    let scratch = Scratch::new();
    let backend = ManagedBackend::default();
    let session = activate(&backend, &scratch);

    let envelope = backend::perception_envelope(&json!({
        "input": {
            "expectedRevision": 0,
            "analysisMicros": "0",
            "canvasId": CANVAS,
            "selection": {"kind": "base"},
            "evidenceDomain": "plate"
        },
        "expectedSessionId": session.session_id(),
        "contractVersion": "1.3.0",
    }))
    .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(envelope.contract_version, "1.3.0");
    let version = envelope.contract_version.clone();
    let analyzed = commands::perception_read_response_versioned(
        &backend,
        envelope.session_id,
        "perception.runs.analyze",
        envelope.input,
        &version,
    )
    .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(analyzed["run"]["evidenceDomain"], "plate", "{analyzed}");

    let recorded = commands::record_admitted_run_response_versioned(
        &session,
        json!({
            "commandId": COMMAND,
            "expectedRevision": 0,
            "runHandle": analyzed["runHandle"],
            "run": analyzed["run"],
        }),
        &version,
        |_, _| true,
    )
    .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(recorded["revision"], 1, "{recorded}");
    assert_eq!(
        recorded["project"]["perceptionRuns"][0]["evidenceDomain"], "plate",
        "{recorded}"
    );
}

#[test]
fn waveform_capture_and_audit_reach_the_v13_surface_end_to_end() {
    use crate::commands::{parse_input, AuditExplicit};
    use nle_media::{capture::CaptureOptions, quality::QualityOptions};

    let scratch = Scratch::new();
    let backend = ManagedBackend::default();
    let mut small = project();
    small["canvases"] = json!([small["canvases"][0].clone()]);
    small["canvases"][0]["width"] = 96.into();
    small["canvases"][0]["height"] = 54.into();
    small["variants"] = json!([]);
    backend
        .activate_session(scratch.root(), Some(small), None, None)
        .unwrap_or_else(|error| panic!("{error:?}"));
    let session = backend.session().unwrap();

    let options: CaptureOptions = parse_input(json!({
        "startMicros": "0",
        "endMicros": "100000",
        "expectedRevision": 0,
        "thumbnailWidth": 96,
        "sampleCount": 1,
        "waveform": true
    }))
    .unwrap();
    let captured = commands::capture_motion_window_response(&session, None, options)
        .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(captured["revision"], 0, "{captured}");
    assert_eq!(
        captured["motionWindows"][0]["waveform"]["silence"], true,
        "{captured}"
    );
    assert_eq!(
        captured["motionWindows"][0]["waveform"]["hasAudio"], false,
        "{captured}"
    );

    let audit: QualityOptions = parse_input(json!({
        "capture": {
            "startMicros": "0",
            "endMicros": "100000",
            "expectedRevision": 0,
            "thumbnailWidth": 96,
            "sampleCount": 1,
            "waveform": true
        }
    }))
    .unwrap();
    let audited = commands::audit_response(&session, None, None, AuditExplicit::default(), audit)
        .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(audited["audit"]["revision"], 0, "{audited}");
    assert_eq!(
        audited["capture"]["motionWindows"][0]["waveform"]["silence"], true,
        "{audited}"
    );
    assert_eq!(
        session.service.project_snapshot(None).unwrap()["revision"],
        0
    );
}

#[test]
fn waveform_opt_in_selects_v13_while_the_default_wire_shape_stays_legacy() {
    use crate::commands::{capture_uses_v13, parse_input, quality_uses_v13};
    use nle_media::{capture::CaptureOptions, quality::QualityOptions};

    let capture: CaptureOptions = parse_input(json!({
        "startMicros": "0", "endMicros": "100000", "expectedRevision": 0
    }))
    .unwrap();
    let wire = serde_json::to_value(&capture).unwrap();
    assert!(wire.get("waveform").is_none(), "{wire}");
    assert!(!capture_uses_v13(&wire));

    let waveform: CaptureOptions = parse_input(json!({
        "startMicros": "0", "endMicros": "100000", "expectedRevision": 0,
        "waveform": true
    }))
    .unwrap();
    let wire = serde_json::to_value(&waveform).unwrap();
    assert_eq!(wire["waveform"], true, "{wire}");
    assert!(capture_uses_v13(&wire));

    let audit: QualityOptions = parse_input(json!({
        "capture": {"startMicros": "0", "endMicros": "100000", "expectedRevision": 0}
    }))
    .unwrap();
    let wire = serde_json::to_value(&audit).unwrap();
    assert!(wire["capture"].get("waveform").is_none(), "{wire}");
    assert!(!quality_uses_v13(&wire));

    let audit: QualityOptions = parse_input(json!({
        "capture": {"startMicros": "0", "endMicros": "100000", "expectedRevision": 0,
                    "waveform": true}
    }))
    .unwrap();
    let wire = serde_json::to_value(&audit).unwrap();
    assert_eq!(wire["capture"]["waveform"], true, "{wire}");
    assert!(quality_uses_v13(&wire));
}
