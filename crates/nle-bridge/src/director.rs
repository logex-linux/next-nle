//! Two-stage physical gate for AI-director tool calls (M5 Sprint 1).
//!
//! Stage 1 (`PlanAndPreview`) physically exposes only read-only inspection, pause analysis,
//! proposal staging and ephemeral in-memory keyframe preview. Every other tool — and every
//! command body outside the Stage 2 allowlist — fails closed.

use crate::director_store::{
    load_turn_record, save_turn_record, validate_turn_id, DirectorError, DirectorProposal,
    PersistedTurnRecord, TurnChangeSummary,
};
use crate::Service;
use serde_json::{json, Value};
use std::path::Path;

/// Command bodies an approved Stage 2 turn may ever apply: `timeline.*`, `variants.*` and
/// `cue.accept_suggestion`. `perception.*`, `anchors.*` and `history.*` are never allowed.
pub fn is_stage2_command_allowed(body: &Value) -> bool {
    let Some(kind) = body["type"].as_str() else {
        return false;
    };
    kind.starts_with("timeline.")
        || kind.starts_with("variants.")
        || kind == "cue.accept_suggestion"
}

/// Every command body a Stage 1 tool call carries must stay inside the Stage 2 allowlist.
fn require_stage1_commands(commands: &[Value]) -> Result<(), DirectorError> {
    match commands
        .iter()
        .find(|body| !is_stage2_command_allowed(body))
    {
        Some(body) => Err(DirectorError::new(
            "DIRECTOR_STAGE1_WRITE_FORBIDDEN",
            format!("command body {:?} is forbidden in Stage 1", body["type"]),
        )),
        None => Ok(()),
    }
}

/// The Stage 1 tool surface reachable from one director turn.
pub struct DirectorToolRouter;

impl DirectorToolRouter {
    /// Run one Stage 1 tool; nothing here mutates the service editor or `project.json`.
    pub fn execute_stage1(
        service: &Service,
        turn_id: &str,
        tool_name: &str,
        args: Value,
    ) -> Result<Value, DirectorError> {
        match tool_name {
            "director.project.inspect" => {
                Ok(service.handle(crate::request(json!(1), "core.project.get", json!({}))))
            }
            "director.audio.analyze_pauses" => crate::director_preview::analyze_pauses(
                service,
                args["asset"].as_str().unwrap_or(""),
            ),
            "director.plan.propose" => {
                let commands = args["commands"].as_array().cloned().unwrap_or_default();
                require_stage1_commands(&commands)?;
                let encoded = serde_json::to_vec(&commands).map_err(|err| {
                    DirectorError::new(
                        "DIRECTOR_PROPOSAL_UNENCODABLE",
                        format!("proposal commands could not be encoded: {err}"),
                    )
                })?;
                Ok(json!({
                    "proposalHash": format!("sha256:{}", nle_media::digest(&encoded)),
                    "title": args["title"],
                    "summary": args["summary"],
                    "beats": args["beats"],
                    "commands": commands,
                }))
            }
            "director.preview.render_keyframes" => {
                let commands = args["commands"].as_array().cloned().unwrap_or_default();
                // Previewing a body outside the allowlist would be a Stage 1 write path.
                require_stage1_commands(&commands)?;
                let times = args["timesMicros"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .map(|item| match item.as_i64() {
                        Some(value) => Ok(value),
                        None => nle_core::timeline::micros(item)
                            .map_err(|err| DirectorError::new(err.code, err.message)),
                    })
                    .collect::<Result<Vec<i64>, DirectorError>>()?;
                let frames = crate::director_preview::render_keyframes_ephemeral(
                    service, turn_id, &commands, &times,
                )?;
                Ok(json!(frames))
            }
            _ => Err(DirectorError::new(
                "DIRECTOR_STAGE1_WRITE_FORBIDDEN",
                format!("tool {tool_name} is forbidden in Stage 1"),
            )),
        }
    }
}

/// The error of a rejected `Service::handle` response, keeping the command's own code.
fn rpc_error(response: &Value) -> Option<DirectorError> {
    let error = response.get("error")?;
    let command = &error["data"]["commandError"];
    let code = command["code"]
        .as_str()
        .or_else(|| error["data"]["cause"]["code"].as_str())
        .unwrap_or("DIRECTOR_COMMAND_REJECTED");
    let message = command["message"]
        .as_str()
        .or_else(|| error["message"].as_str())
        .unwrap_or("director command was rejected");
    Some(DirectorError::new(code, message))
}

/// Apply exactly one command through the live service on the current (v1.3) contract
/// surface, so `cue.accept_suggestion`/`variants.*` bodies and clip `overrides` are admitted
/// while anything the surface refuses stays closed.
fn apply_command(service: &Service, command: Value) -> Result<Value, DirectorError> {
    let mut request = crate::request(json!(1), "core.command.apply", json!({"command": command}));
    request["contractVersion"] = json!("1.3.0");
    let response = service.handle(request);
    match rpc_error(&response) {
        Some(error) => Err(error),
        None => Ok(response["result"].clone()),
    }
}

fn find_clip<'a>(project: &'a Value, clip_id: &str) -> Option<&'a Value> {
    project["tracks"]
        .as_array()?
        .iter()
        .filter_map(|track| track["clips"].as_array())
        .flatten()
        .find(|clip| clip["id"] == clip_id)
}

/// The live `overrides` an update targets, when the clip carries any.
fn live_overrides<'a>(project: &'a Value, command: &Value) -> Option<&'a Value> {
    find_clip(project, command["clipId"].as_str()?)
        .and_then(|clip| clip.get("overrides"))
        .filter(|overrides| {
            overrides
                .as_array()
                .is_some_and(|entries| !entries.is_empty())
        })
}

fn change_summary(commands: &[Value], preserved_overrides: usize) -> TurnChangeSummary {
    let mut summary = TurnChangeSummary {
        preserved_overrides,
        ..TurnChangeSummary::default()
    };
    for command in commands {
        let clip_id = command["clipId"].as_str().map(str::to_owned);
        match command["type"].as_str() {
            Some("timeline.update_clip") => summary.modified_clips.extend(clip_id),
            Some("timeline.remove_clip") => summary.removed_clips.extend(clip_id),
            Some("timeline.insert_clip") => summary
                .added_clips
                .extend(command["clip"]["id"].as_str().map(str::to_owned)),
            _ => {}
        }
    }
    summary
}

/// The record of `turn_id`, reusing an earlier turn log of the same turn when present.
fn turn_record(root: &Path, turn_id: &str) -> Result<PersistedTurnRecord, DirectorError> {
    match load_turn_record(root, turn_id) {
        Ok(record) => Ok(record),
        Err(err) if err.code == "DIRECTOR_TURN_NOT_FOUND" => Ok(PersistedTurnRecord {
            turn_id: turn_id.to_owned(),
            turn_start_revision: None,
            turn_end_revision: None,
            undone: false,
            session_expired: false,
            change_summary: None,
            proposal: None,
            assistant_text: String::new(),
            events: Vec::new(),
        }),
        Err(err) => Err(err),
    }
}

/// Stage 2 (`ApprovedExecute`): apply one approved proposal as a single atomic transaction.
///
/// The approved hash must match the staged proposal, every command body must be inside the
/// Stage 2 allowlist, and every re-choreographed clip keeps its live user `overrides`.
pub fn approve_proposal(
    service: &Service,
    turn_id: &str,
    proposal_hash: &str,
    expected_revision: u64,
    proposal: &DirectorProposal,
) -> Result<Value, DirectorError> {
    validate_turn_id(turn_id)?;
    // The allowlist is checked first: a forbidden body is refused whatever hash it claims.
    if let Some(body) = proposal
        .commands
        .iter()
        .find(|body| !is_stage2_command_allowed(body))
    {
        return Err(DirectorError::new(
            "DIRECTOR_STAGE2_FORBIDDEN",
            format!("command body {:?} is forbidden in Stage 2", body["type"]),
        ));
    }
    if proposal.proposal_hash != proposal_hash {
        return Err(DirectorError::new(
            "DIRECTOR_PROPOSAL_MISMATCH",
            format!(
                "approved hash {proposal_hash} does not match proposal {}",
                proposal.proposal_hash
            ),
        ));
    }
    // The approved hash is re-derived from the commands themselves, so a tampered
    // `proposalHash` alongside different commands can never be applied.
    let encoded = serde_json::to_vec(&proposal.commands).map_err(|err| {
        DirectorError::new(
            "DIRECTOR_PROPOSAL_UNENCODABLE",
            format!("proposal commands could not be encoded: {err}"),
        )
    })?;
    let computed_hash = format!("sha256:{}", nle_media::digest(&encoded));
    if computed_hash != proposal_hash {
        return Err(DirectorError::new(
            "DIRECTOR_PROPOSAL_MISMATCH",
            format!(
                "approved hash {proposal_hash} does not match the staged commands ({computed_hash})"
            ),
        ));
    }
    let project = service
        .project_snapshot(None)
        .map_err(|err| DirectorError::new(err.code, err.message))?;
    let mut commands = Vec::with_capacity(proposal.commands.len());
    let mut preserved_overrides = 0;
    for command in &proposal.commands {
        commands.push(command.clone());
        if command["type"] != "timeline.update_clip" {
            continue;
        }
        if let Some(overrides) = live_overrides(project.as_ref(), command) {
            commands.push(json!({
                "type": "timeline.update_clip",
                "clipId": command["clipId"],
                "patch": {"op": "add", "path": "/overrides", "value": overrides},
            }));
            preserved_overrides += 1;
        }
    }
    let result = apply_command(
        service,
        json!({
            "commandId": crate::composite::uuid(&format!("director-turn:{turn_id}:1")),
            "expectedRevision": expected_revision,
            "body": {
                "type": "transaction.apply",
                "mode": "all_or_nothing",
                "commands": commands,
            },
        }),
    )?;
    let root = service.root.path();
    let mut record = turn_record(root, turn_id)?;
    record.turn_start_revision = Some(expected_revision);
    record.turn_end_revision = result["revision"].as_u64();
    record.undone = false;
    record.change_summary = Some(change_summary(&proposal.commands, preserved_overrides));
    record.proposal = Some(proposal.clone());
    save_turn_record(root, &record)?;
    Ok(result)
}

/// `TurnUndo`: restore the exact state before an applied turn, active session only.
///
/// The undo is refused once the project moved past the turn's end revision, after the turn
/// was already undone, or after a restart expired the session.
pub fn turn_undo(service: &Service, root: &Path, turn_id: &str) -> Result<Value, DirectorError> {
    validate_turn_id(turn_id)?;
    let mut record = load_turn_record(root, turn_id)?;
    if record.session_expired {
        return Err(DirectorError::new(
            "DIRECTOR_TURN_UNDO_EXPIRED",
            format!("turn {turn_id} belongs to a previous session and can no longer be undone"),
        ));
    }
    if record.undone {
        return Err(DirectorError::new(
            "TURN_ALREADY_UNDONE",
            format!("turn {turn_id} is already undone"),
        ));
    }
    let snapshot = service
        .project_snapshot(None)
        .map_err(|err| DirectorError::new(err.code, err.message))?;
    let current = snapshot["revision"].as_u64();
    let Some(turn_end) = record.turn_end_revision else {
        return Err(DirectorError::new(
            "DIRECTOR_TURN_UNDO_CONFLICT",
            format!("turn {turn_id} was never applied"),
        ));
    };
    if current != Some(turn_end) {
        return Err(DirectorError::new(
            "DIRECTOR_TURN_UNDO_CONFLICT",
            format!("turn {turn_id} ended at revision {turn_end}, current revision is {current:?}"),
        ));
    }
    let result = apply_command(
        service,
        json!({
            "commandId": crate::composite::uuid(&format!("director-turn:{turn_id}:undo")),
            "expectedRevision": turn_end,
            "body": {"type": "history.undo"},
        }),
    )?;
    record.undone = true;
    save_turn_record(root, &record)?;
    Ok(json!({
        "turnId": turn_id,
        "undone": true,
        "revision": result["revision"],
        "restoredRevision": record.turn_start_revision,
        "event": result["event"],
    }))
}
