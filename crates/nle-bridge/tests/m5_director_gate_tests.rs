//! M5 Sprint 1 — the two-stage director gate and revision-bound turn undo.
//!
//! Stage 1 exposes only read-only inspection, pause analysis, proposal staging and ephemeral
//! preview; an approved Stage 2 turn applies one allowlisted transaction and persists its
//! record, and `TurnUndo` restores the pre-turn state only while the revision still matches
//! the turn's end and the session has not expired.
use nle_bridge::director::*;
use nle_bridge::director_store::*;
use nle_bridge::{request, Service, ToolTier};
use nle_media::{MediaConfig, ProjectRoot};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

const MG_TRACK: &str = "44444444-4444-4444-8444-444444444445";
const NEW_CLIP: &str = "55555555-5555-4555-8555-555555555559";

struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A full-tier service over a temp copy of the shared valid fixture, opened through the
/// project-relative saved-document lane.
fn open() -> (Scratch, Service) {
    static ID: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "nle-m5-director-gate-{}-{}",
        std::process::id(),
        ID.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&path).unwrap();
    std::fs::write(
        path.join("project.json"),
        include_str!("../../../packages/contracts/fixtures/project.valid.json"),
    )
    .unwrap();
    let service = Service::new(
        ProjectRoot::new(&path).unwrap(),
        ToolTier::Full,
        MediaConfig {
            ffmpeg: Some(std::env::current_exe().unwrap()),
            ..MediaConfig::default()
        },
    );
    let opened = service.handle(request(
        json!(1),
        "core.project.open",
        json!({"locator": "project.json"}),
    ));
    assert!(opened.get("result").is_some(), "{opened}");
    (Scratch(path), service)
}

fn insert_command() -> Value {
    json!({
        "type": "timeline.insert_clip",
        "trackId": MG_TRACK,
        "clip": {
            "type": "mg",
            "id": NEW_CLIP,
            "name": "Result card",
            "startMicros": "2000000",
            "durationMicros": "1000000",
            "shotId": "kinetic-hook-card",
            "seed": 43,
            "props": {"headline": "Done"},
            "handoff": {"focusX": 0.5, "focusY": 0.5, "momentum": 0.2}
        }
    })
}

/// Stage the insert through the real Stage 1 proposal tool, so the hash under test is the
/// hash the gate itself produced.
fn stage_insert(service: &Service, turn_id: &str) -> DirectorProposal {
    let staged = DirectorToolRouter::execute_stage1(
        service,
        turn_id,
        "director.plan.propose",
        json!({
            "title": "Result card",
            "summary": "one insert",
            "beats": [],
            "commands": [insert_command()]
        }),
    )
    .unwrap();
    serde_json::from_value(staged).unwrap()
}

#[test]
fn stage1_surface_refuses_every_write_and_never_moves_the_revision() {
    let (_scratch, service) = open();
    for body in [
        json!({"type": "transaction.apply", "mode": "all_or_nothing", "commands": []}),
        json!({"type": "perception.runs.record"}),
    ] {
        let args = json!({"title": "t", "summary": "s", "beats": [], "commands": [body]});
        let error = DirectorToolRouter::execute_stage1(
            &service,
            "turn-stage1",
            "director.plan.propose",
            args,
        )
        .unwrap_err();
        assert_eq!(error.code, "DIRECTOR_STAGE1_WRITE_FORBIDDEN");
    }
    let error = DirectorToolRouter::execute_stage1(
        &service,
        "turn-stage1",
        "core.command.apply",
        json!({}),
    )
    .unwrap_err();
    assert_eq!(error.code, "DIRECTOR_STAGE1_WRITE_FORBIDDEN");
    assert_eq!(service.project_snapshot(None).unwrap()["revision"], 0);
}

#[test]
fn approved_turn_applies_one_transaction_and_undo_is_revision_and_session_bound() {
    let (_scratch, service) = open();
    let root = service.root.path().to_path_buf();

    // A Stage 2 turn may never carry a perception truth body.
    let forbidden = DirectorProposal {
        proposal_hash: "sha256:forbidden".into(),
        title: "t".into(),
        summary: "s".into(),
        beats: Vec::new(),
        commands: vec![json!({"type": "perception.runs.record"})],
    };
    let error =
        approve_proposal(&service, "turn-stage2", "sha256:forbidden", 0, &forbidden).unwrap_err();
    assert_eq!(error.code, "DIRECTOR_STAGE2_FORBIDDEN");

    // One approved proposal applies as one transaction and persists its turn record.
    let proposal = stage_insert(&service, "turn-alpha");
    let applied = approve_proposal(
        &service,
        "turn-alpha",
        &proposal.proposal_hash,
        0,
        &proposal,
    )
    .unwrap();
    assert_eq!(applied["revision"], 1);
    assert!(root.join(".nle-chat/turns/turn-alpha.json").is_file());
    let record = load_turn_record(&root, "turn-alpha").unwrap();
    assert_eq!(record.turn_end_revision, Some(1));
    assert_eq!(record.change_summary.unwrap().added_clips, vec![NEW_CLIP]);

    // Undo restores the exact pre-turn state while the revision is still the turn's end.
    let undone = turn_undo(&service, &root, "turn-alpha").unwrap();
    assert_eq!(undone["undone"], true);
    assert_eq!(undone["restoredRevision"], 0);
    assert_eq!(service.project_snapshot(None).unwrap()["revision"], 2);

    // A later manual command turns the next turn's undo into a conflict, and a session
    // restart expires it outright.
    let second = stage_insert(&service, "turn-beta");
    let revision = service.project_snapshot(None).unwrap()["revision"]
        .as_u64()
        .unwrap();
    let ended = approve_proposal(
        &service,
        "turn-beta",
        &second.proposal_hash,
        revision,
        &second,
    )
    .unwrap()["revision"]
        .as_u64()
        .unwrap();
    let rename = service.handle(request(
        json!(1),
        "core.command.apply",
        json!({"command": {
            "commandId": "aaaaaaaa-aaaa-4aaa-8aaa-00000000000b",
            "expectedRevision": ended,
            "body": {"type": "project.patch", "patch": {"operations": [
                {"op": "replace", "path": "/name", "value": "Renamed after the turn"}
            ]}}
        }}),
    ));
    assert!(rename.get("result").is_some(), "{rename}");
    let error = turn_undo(&service, &root, "turn-beta").unwrap_err();
    assert_eq!(error.code, "DIRECTOR_TURN_UNDO_CONFLICT");
    invalidate_open_session_turns(&root).unwrap();
    let error = turn_undo(&service, &root, "turn-beta").unwrap_err();
    assert_eq!(error.code, "DIRECTOR_TURN_UNDO_EXPIRED");
    assert_eq!(
        service.project_snapshot(None).unwrap()["revision"],
        ended + 1
    );
}
