//! M3 Sprint 1 Red regressions — the native (Tauri) boundary.
//!
//! The module under test is the real `src/backend.rs` compiled into this test binary, so the
//! cases exercise the exact code the Tauri commands call. No GUI, no window and no filesystem
//! authority outside a scratch project root is involved.
use crate::backend::{self, ManagedBackend, Session};
use crate::commands;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

const VARIANT_A: &str = "88888888-8888-4888-8888-888888888888";
const VARIANT_B: &str = "88888888-8888-4888-8888-888888888889";
const CANVAS: &str = "22222222-2222-4222-8222-222222222222";

struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nle-m3-native-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn project() -> Value {
    let mut project: Value = serde_json::from_str(include_str!(
        "../../../../packages/contracts/fixtures/project.valid.json"
    ))
    .unwrap();
    for key in ["assets", "tracks", "semanticAnchors", "cueToSfx"] {
        project[key] = json!([]);
    }
    project["variants"] = json!([
        {"id": VARIANT_A, "name": "A", "baseRevision": 0, "enabled": true,
         "overrides": [{"op": "replace", "path": "/canvases/1/safeArea/bottom", "value": 0.2}]},
        {"id": VARIANT_B, "name": "B", "baseRevision": 0, "enabled": true,
         "overrides": [{"op": "replace", "path": "/canvases/1/safeArea/top", "value": 0.09}]}
    ]);
    project
}

fn activate(backend: &ManagedBackend, scratch: &Scratch) -> std::sync::Arc<Session> {
    let (receipt, session) = backend
        .activate_session(
            scratch.0.to_string_lossy().into_owned(),
            Some(project()),
            None,
            None,
        )
        .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(receipt["revision"], 0, "{receipt}");
    assert!(receipt["projectId"]
        .as_str()
        .is_some_and(|id| !id.is_empty()));
    session
}

/// `Pinned`/`Session` are deliberately not `Debug`, so failures are unwrapped by hand.
fn expect_error<T>(result: backend::Result<T>) -> backend::NativeError {
    match result {
        Ok(_) => panic!("expected a native error"),
        Err(error) => error,
    }
}

fn command(revision: u64, id: &str) -> Value {
    json!({
        "commandId": id,
        "expectedRevision": revision,
        "body": {"type": "project.patch", "patch": {"operations": [
            {"op": "replace", "path": "/name", "value": "renamed"}
        ]}}
    })
}

#[test]
fn activation_scoped_tokens_never_grant_paths_and_reject_foreign_activations() {
    let scratch = Scratch::new();
    let backend = ManagedBackend::default();
    let session = activate(&backend, &scratch);
    assert!(session.session_id().len() >= 32);

    let pinned = session
        .pin_render(0, Some(CANVAS), Some(VARIANT_A))
        .unwrap();
    let token = pinned.meta.token.clone();
    assert!(token.starts_with("snap"), "{token}");
    assert_eq!(pinned.meta.variant_id.as_deref(), Some(VARIANT_A));
    assert_eq!(pinned.meta.canvas_id, CANVAS);
    assert_eq!(pinned.meta.revision, 0);
    // The receipt hash is the bare snapshot determinant the export/audit artifacts write.
    assert_eq!(pinned.meta.snapshot_hash.len(), 64);
    assert!(pinned
        .meta
        .snapshot_hash
        .bytes()
        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    assert!(!pinned.meta.snapshot_hash.starts_with("sha256:"));

    assert_eq!(
        session.resolve_pin(&token).unwrap().meta.token,
        token,
        "the same activation resolves its own token"
    );

    // A token is never a path and never a capability outside its activation.
    for candidate in ["/etc/passwd", "../../secret.json", "snap-not-a-token", ""] {
        let error = expect_error(session.resolve_pin(candidate));
        assert_eq!(error.code, "SNAPSHOT_EXPIRED", "{candidate}: {error:?}");
    }
    let foreign = format!("snap{}{:016x}", "0".repeat(32), 1);
    assert_eq!(
        expect_error(session.resolve_pin(&foreign)).code,
        "SESSION_CONFLICT"
    );

    // Present selectors must match the pin exactly; omitted selectors inherit.
    Session::check_selectors(&pinned, Some(0), Some(CANVAS), Some(VARIANT_A)).unwrap();
    Session::check_selectors(&pinned, None, None, None).unwrap();
    assert_eq!(
        Session::check_selectors(&pinned, Some(1), None, None)
            .unwrap_err()
            .code,
        "REVISION_CONFLICT"
    );
    assert_eq!(
        Session::check_selectors(
            &pinned,
            None,
            Some("22222222-2222-4222-8222-222222222223"),
            None
        )
        .unwrap_err()
        .code,
        "SNAPSHOT_MISMATCH"
    );
    assert_eq!(
        Session::check_selectors(&pinned, None, None, Some(VARIANT_B))
            .unwrap_err()
            .code,
        "SNAPSHOT_MISMATCH"
    );

    // The activation identity is checked before any work is done.
    assert_eq!(
        session.check_session("bogus").unwrap_err().code,
        "SESSION_CONFLICT"
    );
    session.check_session(session.session_id()).unwrap();
}

#[test]
fn a_single_variant_pin_can_never_serve_a_different_selection() {
    let scratch = Scratch::new();
    let backend = ManagedBackend::default();
    let session = activate(&backend, &scratch);

    let pinned = session
        .pin_render(0, Some(CANVAS), Some(VARIANT_A))
        .unwrap();
    // A matrix request names more than one variant; no single pin may satisfy it.
    assert_eq!(
        Session::check_selectors(&pinned, None, Some(CANVAS), Some(VARIANT_B))
            .unwrap_err()
            .code,
        "SNAPSHOT_MISMATCH",
        "a second variant can never be served by the first pin"
    );

    // The store is bounded and evicts only future lookups.
    let first = pinned.meta.token.clone();
    let mut tokens = vec![first.clone()];
    for index in 0..4 {
        let extra = session
            .pin_render(0, Some(CANVAS), Some(VARIANT_A))
            .unwrap_or_else(|error| panic!("pin {index}: {error:?}"));
        tokens.push(extra.meta.token.clone());
    }
    let (len, retained) = session.pin_store_state().unwrap();
    assert_eq!(len, backend::PIN_LIMIT);
    assert_eq!(retained.len(), backend::PIN_LIMIT);
    assert!(!retained.contains(&first), "the oldest entry was evicted");
    assert_eq!(
        expect_error(session.resolve_pin(&first)).code,
        "SNAPSHOT_EXPIRED"
    );
    let newest = tokens.last().unwrap();
    assert_eq!(session.resolve_pin(newest).unwrap().meta.token, *newest);
}

#[test]
fn a_failed_pin_or_a_forged_run_record_leaves_store_and_history_untouched() {
    let scratch = Scratch::new();
    let backend = ManagedBackend::default();
    let session = activate(&backend, &scratch);
    let before = session.pin_store_state().unwrap();

    let error = expect_error(session.pin_render(7, Some(CANVAS), None));
    assert_eq!(error.code, "REVISION_CONFLICT");
    assert_eq!(error.data["expectedRevision"], 7);
    assert_eq!(error.data["actualRevision"], 0);
    assert_eq!(session.pin_store_state().unwrap(), before);

    // A self-asserted run handle can never materialize immutable perception truth through the
    // native lane; the shared admission path is the only writer.
    let forged = backend::rpc(
        &session.service,
        "core.command.apply",
        json!({"command": {
            "commandId": "99999999-9999-4999-8999-999999999930",
            "expectedRevision": 0,
            "body": {"type": "perception.runs.record", "runHandle": "forged-handle",
                     "run": {
                        "id": "44444444-4444-4444-8444-444444444444",
                        "projectId": "11111111-1111-4111-8111-111111111111",
                        "backend": "rgba-edge-saliency-v1",
                        "algorithmId": "rgba-edge-saliency",
                        "algorithmVersion": "1.0.0",
                        "backendFingerprint": format!("sha256:{}", "a".repeat(64)),
                        "inputFingerprint": format!("sha256:{}", "b".repeat(64)),
                        "sourceRevision": 0,
                        "canvasId": CANVAS,
                        "analysisMicros": "0",
                        "selection": {"kind": "base"},
                        "provenance": {"platform": "macos-arm64",
                                       "environment": {"osVersion": "x", "osBuild": "x",
                                                       "hardware": "x", "computeUnit": "cpu"}},
                        "determinism": {"status": "unverified", "trials": []},
                        "observations": []
                     }}
        }}),
    );
    assert!(forged.is_err(), "forged run record accepted: {forged:?}");
    let project = session.service.project_snapshot(None).unwrap();
    assert_eq!(project["revision"], 0);
    assert!(
        project.get("perceptionRuns").is_none(),
        "no truth was admitted: {project}"
    );

    // The ordinary native edit path still commits exactly one revision.
    let applied = backend::rpc(
        &session.service,
        "core.command.apply",
        json!({"command": command(0, "99999999-9999-4999-8999-999999999931")}),
    );
    assert!(applied.is_ok(), "{applied:?}");
    assert_eq!(
        session.service.project_snapshot(None).unwrap()["revision"],
        1
    );
}

#[test]
fn save_and_activation_guards_refuse_foreign_sessions_and_unconfined_locators() {
    let scratch = Scratch::new();
    let backend = ManagedBackend::default();
    assert_eq!(
        expect_error(backend.with_session(|_| Ok(()))).code,
        "NOT_FOUND"
    );

    let session = activate(&backend, &scratch);
    assert_eq!(
        expect_error(backend.with_active_session("not-the-active-session", |_| Ok(()))).code,
        "SESSION_CONFLICT"
    );
    backend
        .with_active_session(session.session_id(), |_| Ok(()))
        .unwrap();

    // No raw file write outside the project root, and no non-JSON persistence target.
    for locator in ["../escape.json", "/etc/passwd.json", "media/notes.txt"] {
        let error = session.save(locator, 0, None).unwrap_err();
        assert!(
            matches!(
                error.code.as_str(),
                "INVALID_PATH" | "VALIDATION_FAILED" | "IO_ERROR"
            ),
            "{locator}: {error:?}"
        );
        assert!(!scratch.0.parent().unwrap().join("escape.json").exists());
    }
    let receipt = session.save("project.json", 0, None).unwrap();
    assert!(receipt["contentHash"]
        .as_str()
        .is_some_and(|h| h.starts_with("sha256:")));
    assert!(scratch.0.join("project.json").is_file());

    // Replacing an edited, unsaved session is refused before the new activation happens.
    let applied = backend::rpc(
        &session.service,
        "core.command.apply",
        json!({"command": command(0, "99999999-9999-4999-8999-999999999932")}),
    );
    assert!(applied.is_ok(), "{applied:?}");
    let error = expect_error(backend.activate_session(
        scratch.0.to_string_lossy().into_owned(),
        Some(project()),
        None,
        None,
    ));
    assert_eq!(error.code, "TRANSACTION_CONFLICT");
    // The original session is still the active one.
    let active = backend.session().unwrap();
    assert_eq!(active.session_id(), session.session_id());
}

// ---------------------------------------------------------------------------
// M3 native run-admission closure: the v1.2 perception lane through the real
// `commands.rs` helpers, on an empty v1.2 render fixture.
// ---------------------------------------------------------------------------

/// A v1.2 project at revision 0 with no perception truth: the empty timeline is
/// measured in-process, so no case here ever decodes media.
fn v12_project() -> Value {
    let mut project: Value = serde_json::from_str(include_str!(
        "../../../../packages/contracts/fixtures/project-v12.valid.json"
    ))
    .unwrap();
    project["revision"] = json!(0);
    project["tracks"] = json!([]);
    project["perceptionRuns"] = json!([]);
    project["perceptionReviewEvents"] = json!([]);
    project["semanticAnchors"] = json!([]);
    project["cueToSfx"] = json!([]);
    for variant in project["variants"].as_array_mut().unwrap() {
        variant["baseRevision"] = json!(0);
    }
    project
}

fn activate_v12(backend: &ManagedBackend, scratch: &Scratch) -> std::sync::Arc<Session> {
    let (receipt, session) = backend
        .activate_session(
            scratch.0.to_string_lossy().into_owned(),
            Some(v12_project()),
            None,
            None,
        )
        .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(receipt["revision"], 0, "{receipt}");
    session
}

/// `perception_runs_analyze` through the real native envelope and read path.
fn analyze(backend: &ManagedBackend, session: &Session, revision: u64) -> Value {
    let envelope = backend::perception_envelope(&json!({
        "input": {"expectedRevision": revision, "analysisMicros": "0", "canvasId": CANVAS,
                  "selection": {"kind": "base"}},
        "expectedSessionId": session.session_id(),
        "contractVersion": "1.2.0",
    }))
    .unwrap_or_else(|error| panic!("{error:?}"));
    commands::perception_read_response(
        backend,
        envelope.session_id,
        "perception.runs.analyze",
        envelope.input,
    )
    .unwrap_or_else(|error| panic!("{error:?}"))
}

/// A flat `perception_runs_record` input naming one measured run and its handle.
fn record_input(command_id: &str, revision: u64, analyzed: &Value) -> Value {
    json!({
        "commandId": command_id,
        "expectedRevision": revision,
        "runHandle": analyzed["runHandle"].clone(),
        "run": analyzed["run"].clone(),
    })
}

#[test]
fn the_native_record_lane_commits_one_admitted_run_and_refreshes_snapshot_truth() {
    let scratch = Scratch::new();
    let backend = ManagedBackend::default();
    let session = activate_v12(&backend, &scratch);

    let analyzed = analyze(&backend, &session, 0);
    let run = analyzed["run"].clone();
    let handle = analyzed["runHandle"]
        .as_str()
        .unwrap_or_else(|| panic!("no run handle: {analyzed}"))
        .to_owned();
    assert!(handle.starts_with("run"), "{handle}");
    // The measurement is admitted inside this very activation.
    assert!(
        session.service.pending_run_handles().contains(&handle),
        "handle is not bound to the native activation"
    );
    assert_eq!(analyzed["run"]["sourceRevision"], 0);
    assert_eq!(analyzed["run"]["canvasId"], CANVAS);

    let mut emitted: Vec<(String, Value)> = Vec::new();
    let response = commands::record_admitted_run_response(
        &session,
        record_input("99999999-9999-4999-8999-999999999940", 0, &analyzed),
        |session, result| {
            emitted.push((session.session_id().to_owned(), result["revision"].clone()));
            true
        },
    )
    .unwrap_or_else(|error| panic!("{error:?}"));

    // Exactly one revision, one event, and the event names this activation.
    assert_eq!(response["revision"], 1, "{response}");
    assert_eq!(response["commandResult"]["revision"], 1, "{response}");
    assert_eq!(response["revisionEventEmitted"], true, "{response}");
    assert_eq!(emitted.len(), 1, "exactly one revision event is published");
    assert_eq!(emitted[0].0, session.session_id());
    assert_eq!(emitted[0].1, json!(1));
    assert_eq!(
        response["commandResult"]["event"]["commandType"],
        "perception.runs.record"
    );
    assert_eq!(
        response["commandResult"]["event"]["commandId"],
        "99999999-9999-4999-8999-999999999940"
    );

    // The response is the authoritative native snapshot, not a self-echo.
    assert_eq!(response["project"]["revision"], 1);
    let runs = response["project"]["perceptionRuns"]
        .as_array()
        .unwrap_or_else(|| panic!("no perceptionRuns: {response}"));
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0], run, "the recorded run must be the admitted bytes");
    assert_eq!(
        response["project"]["perceptionReviewEvents"],
        json!([]),
        "recording a run must never approve or review anything"
    );
    assert_eq!(response["project"]["semanticAnchors"], json!([]));
    assert_eq!(response["projectId"], response["project"]["id"]);
    assert_eq!(response["projectRoot"], session.root);

    // The receipt is consumed exactly once, and the live revision is unchanged by the replay.
    assert!(session.service.pending_run_handles().is_empty());
    let replay = expect_error(commands::record_admitted_run_response(
        &session,
        record_input("99999999-9999-4999-8999-999999999941", 1, &analyzed),
        |_, _| true,
    ));
    assert!(
        matches!(
            replay.code.as_str(),
            "RUN_HANDLE_UNKNOWN" | "RUN_HANDLE_CONSUMED"
        ),
        "{replay:?}"
    );
    assert_eq!(
        session.service.project_snapshot(None).unwrap()["revision"],
        1
    );

    // `get_snapshot` answers from that same truth and can echo the activation.
    let snapshot = commands::snapshot_response(
        &session,
        commands::SnapshotInput {
            variant_id: None,
            include_session_id: Some(true),
            pin_render: None,
        },
    )
    .unwrap();
    assert_eq!(snapshot["revision"], 1, "{snapshot}");
    assert_eq!(snapshot["project"]["perceptionRuns"][0], run);
    assert_eq!(snapshot["sessionId"], session.session_id());
    assert_eq!(snapshot["projectId"], response["projectId"]);
    assert_eq!(snapshot["projectRoot"], session.root);
}

#[test]
fn the_versioned_native_dispatch_lane_applies_v12_command_bodies() {
    let scratch = Scratch::new();
    let backend = ManagedBackend::default();
    let session = activate_v12(&backend, &scratch);
    let project = session.service.project_snapshot(None).unwrap();
    let variant_ids: Vec<String> = project["variants"]
        .as_array()
        .unwrap()
        .iter()
        .map(|variant| variant["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(variant_ids.len(), 2);

    let command = json!({
        "commandId": "99999999-9999-4999-8999-999999999945",
        "expectedRevision": 0,
        "body": {"type": "variants.rebase", "variantIds": variant_ids},
    });
    let mut emitted: Vec<(String, Value)> = Vec::new();
    let response = commands::dispatch_v12_response(
        &session,
        json!({"command": command.clone()}),
        |session, result| {
            emitted.push((session.session_id().to_owned(), result["revision"].clone()));
            true
        },
    )
    .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(response["commandResult"]["revision"], 1, "{response}");
    assert_eq!(response["revisionEventEmitted"], true, "{response}");
    assert_eq!(emitted.len(), 1);
    let after = session.service.project_snapshot(None).unwrap();
    assert_eq!(after["revision"], 1);
    for variant in after["variants"].as_array().unwrap() {
        assert_eq!(variant["baseRevision"], 1, "{variant}");
    }

    // The legacy lane stays frozen on 1.1 and cannot apply the same body.
    let legacy = expect_error(backend::rpc(
        &session.service,
        "core.command.apply",
        json!({"command": {
            "commandId": "99999999-9999-4999-8999-999999999946",
            "expectedRevision": 1,
            "body": {"type": "variants.rebase", "variantIds": after["variants"].as_array().unwrap().iter().map(|v| v["id"].clone()).collect::<Vec<_>>()},
        }}),
    ));
    assert_eq!(legacy.code, "UNSUPPORTED", "{legacy:?}");
    assert_eq!(
        session.service.project_snapshot(None).unwrap()["revision"],
        1
    );
}

#[test]
fn the_legacy_dispatch_surface_can_never_write_a_v12_run_body() {
    let scratch = Scratch::new();
    let backend = ManagedBackend::default();
    let session = activate_v12(&backend, &scratch);
    let analyzed = analyze(&backend, &session, 0);
    let handle = analyzed["runHandle"].as_str().unwrap().to_owned();

    // The legacy `core.command.apply` lane has no `contractVersion`, so a v1.2 body stays
    // unavailable there — even when the run handle and the bytes are genuinely admitted.
    let single = expect_error(backend::rpc(
        &session.service,
        "core.command.apply",
        json!({"command": {
            "commandId": "99999999-9999-4999-8999-999999999942",
            "expectedRevision": 0,
            "body": {"type": "perception.runs.record", "runHandle": handle,
                     "run": analyzed["run"].clone()}
        }}),
    ));
    assert_eq!(single.code, "UNSUPPORTED", "{single:?}");
    // A legacy transaction cannot smuggle the same body in either.
    let batched = expect_error(backend::rpc(
        &session.service,
        "core.command.apply",
        json!({"command": {
            "commandId": "99999999-9999-4999-8999-999999999943",
            "expectedRevision": 0,
            "body": {"type": "transaction.apply", "mode": "all_or_nothing", "commands": [
                {"type": "perception.runs.record", "runHandle": handle,
                 "run": analyzed["run"].clone()}
            ]}
        }}),
    ));
    assert_eq!(batched.code, "UNSUPPORTED", "{batched:?}");

    // Nothing was committed and the admission was not consumed by the refused attempts.
    let project = session.service.project_snapshot(None).unwrap();
    assert_eq!(project["revision"], 0);
    assert_eq!(project["perceptionRuns"], json!([]));
    assert_eq!(project["perceptionReviewEvents"], json!([]));
    assert!(
        session.service.pending_run_handles().contains(&handle),
        "a refused legacy dispatch must not consume the receipt"
    );

    // The bounded native lane is the only writer, and it commits exactly that run.
    let response = commands::record_admitted_run_response(
        &session,
        record_input("99999999-9999-4999-8999-999999999944", 0, &analyzed),
        |_, _| true,
    )
    .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(response["revision"], 1, "{response}");
    assert_eq!(response["project"]["perceptionRuns"][0], analyzed["run"]);
}

#[test]
fn a_run_handle_never_survives_another_activation_on_the_same_service() {
    let scratch = Scratch::new();
    let backend = ManagedBackend::default();
    let session = activate_v12(&backend, &scratch);
    let analyzed = analyze(&backend, &session, 0);
    let handle = analyzed["runHandle"].as_str().unwrap().to_owned();

    // The same live `Service` bound to a different activation drops every pending receipt,
    // so the old handle can never be recorded under the new scope.
    session
        .service
        .activate_perception_scope("another-activation-0001")
        .unwrap();
    assert!(session.service.pending_run_handles().is_empty());
    let refused = expect_error(commands::record_admitted_run_response(
        &session,
        record_input("99999999-9999-4999-8999-999999999945", 0, &analyzed),
        |_, _| true,
    ));
    assert_eq!(refused.code, "RUN_HANDLE_UNKNOWN", "{refused:?}");
    assert_eq!(
        session.service.project_snapshot(None).unwrap()["revision"],
        0
    );

    // Re-binding this session's own activation restores exactly one recordable measurement.
    session
        .service
        .activate_perception_scope(session.session_id())
        .unwrap();
    assert!(!session.service.pending_run_handles().contains(&handle));
    let fresh = analyze(&backend, &session, 0);
    assert_ne!(fresh["runHandle"], json!(handle));
    let response = commands::record_admitted_run_response(
        &session,
        record_input("99999999-9999-4999-8999-999999999946", 0, &fresh),
        |_, _| true,
    )
    .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(response["revision"], 1);
    assert_eq!(response["project"]["perceptionRuns"][0], fresh["run"]);
}

#[test]
fn replacing_the_activation_closes_the_previous_run_scope() {
    let scratch = Scratch::new();
    let backend = ManagedBackend::default();
    let first = activate_v12(&backend, &scratch);
    let analyzed = analyze(&backend, &first, 0);
    let handle = analyzed["runHandle"].as_str().unwrap().to_owned();
    assert!(first.service.pending_run_handles().contains(&handle));

    // A reopen installs a brand-new activation; the closed one keeps no pending receipt.
    first.save("project.json", 0, None).unwrap();
    let (receipt, second) = backend
        .activate_session(
            scratch.0.to_string_lossy().into_owned(),
            None,
            Some("project.json".into()),
            None,
        )
        .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(receipt["revision"], 0, "{receipt}");
    assert_ne!(second.session_id(), first.session_id());
    assert!(
        first.service.pending_run_handles().is_empty(),
        "the closed activation kept a pending handle"
    );

    // The closed activation can neither record its old handle nor address the new session.
    let closed = expect_error(commands::record_admitted_run_response(
        &first,
        record_input("99999999-9999-4999-8999-999999999947", 0, &analyzed),
        |_, _| true,
    ));
    assert_eq!(closed.code, "RUN_HANDLE_UNKNOWN", "{closed:?}");
    assert_eq!(
        expect_error(backend.with_active_session(first.session_id(), |_| Ok(()))).code,
        "SESSION_CONFLICT"
    );

    // The old handle cannot be replayed into the new activation either.
    let stolen = expect_error(commands::record_admitted_run_response(
        &second,
        record_input("99999999-9999-4999-8999-999999999948", 0, &analyzed),
        |_, _| true,
    ));
    assert_eq!(stolen.code, "RUN_HANDLE_UNKNOWN", "{stolen:?}");
    let project = second.service.project_snapshot(None).unwrap();
    assert_eq!(project["revision"], 0);
    assert_eq!(project["perceptionRuns"], json!([]));

    // The new activation records its own measurement through the bounded lane.
    let fresh = analyze(&backend, &second, 0);
    let response = commands::record_admitted_run_response(
        &second,
        record_input("99999999-9999-4999-8999-999999999949", 0, &fresh),
        |_, _| true,
    )
    .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(response["revision"], 1, "{response}");
    assert_eq!(response["project"]["perceptionRuns"][0], fresh["run"]);
    assert_eq!(response["project"]["perceptionReviewEvents"], json!([]));
}
