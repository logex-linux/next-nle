//! Persisted AI-director turns under `<projectRoot>/.nle-chat/turns/`.
//!
//! Adapted from OpenFilm (MIT License, Copyright (c) 2026 OpenFilm contributors);
//! see THIRD_PARTY_NOTICES.md. The on-disk turn-record concept is reused; the
//! records below describe next-nle's two-stage director gate and turn undo.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const CHAT_DIR: &str = ".nle-chat";
const TURNS_DIR: &str = "turns";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectorError {
    pub code: String,
    pub message: String,
}

impl DirectorError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for DirectorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for DirectorError {}

pub fn validate_turn_id(id: &str) -> Result<(), DirectorError> {
    let valid = (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if valid {
        Ok(())
    } else {
        Err(DirectorError::new(
            "DIRECTOR_TURN_ID_INVALID",
            format!("turn id must be 1..=64 ASCII [A-Za-z0-9_-] characters: {id:?}"),
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DirectorStage {
    PlanAndPreview,
    ApprovedExecute,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectorBeat {
    pub time_micros: i64,
    pub end_micros: i64,
    pub spoken_cue: String,
    pub visual_action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectorPreviewFrame {
    pub time_micros: i64,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectorProposal {
    pub proposal_hash: String,
    pub title: String,
    pub summary: String,
    pub beats: Vec<DirectorBeat>,
    pub commands: Vec<Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnChangeSummary {
    pub modified_clips: Vec<String>,
    pub added_clips: Vec<String>,
    pub removed_clips: Vec<String>,
    pub canvases: Vec<String>,
    pub preserved_overrides: usize,
}

/// One settled director turn, restored from `<root>/.nle-chat/turns/<id>.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedTurnRecord {
    pub turn_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_start_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_end_revision: Option<u64>,
    #[serde(default)]
    pub undone: bool,
    #[serde(default)]
    pub session_expired: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change_summary: Option<TurnChangeSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal: Option<DirectorProposal>,
    pub assistant_text: String,
    pub events: Vec<Value>,
}

fn turns_dir(root: &Path) -> PathBuf {
    root.join(CHAT_DIR).join(TURNS_DIR)
}

fn turn_path(root: &Path, turn_id: &str) -> Result<PathBuf, DirectorError> {
    validate_turn_id(turn_id)?;
    Ok(turns_dir(root).join(format!("{turn_id}.json")))
}

fn io_error(path: &Path, err: io::Error) -> DirectorError {
    DirectorError::new("DIRECTOR_STORE_IO", format!("{}: {err}", path.display()))
}

/// Write atomically: a sibling temp file, then one rename.
pub fn save_turn_record(root: &Path, record: &PersistedTurnRecord) -> Result<(), DirectorError> {
    let path = turn_path(root, &record.turn_id)?;
    let bytes = serde_json::to_vec_pretty(record).map_err(|err| {
        DirectorError::new(
            "DIRECTOR_STORE_SERIALIZE",
            format!("turn {} could not be encoded: {err}", record.turn_id),
        )
    })?;
    let dir = turns_dir(root);
    fs::create_dir_all(&dir).map_err(|err| io_error(&dir, err))?;
    let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    fs::write(&tmp, &bytes).map_err(|err| io_error(&tmp, err))?;
    fs::rename(&tmp, &path).map_err(|err| {
        let _ = fs::remove_file(&tmp);
        io_error(&path, err)
    })
}

pub fn load_turn_record(root: &Path, turn_id: &str) -> Result<PersistedTurnRecord, DirectorError> {
    let path = turn_path(root, turn_id)?;
    let text = fs::read_to_string(&path).map_err(|err| match err.kind() {
        io::ErrorKind::NotFound => DirectorError::new(
            "DIRECTOR_TURN_NOT_FOUND",
            format!("no persisted turn {turn_id}"),
        ),
        _ => io_error(&path, err),
    })?;
    let record: PersistedTurnRecord = serde_json::from_str(&text).map_err(|err| {
        DirectorError::new(
            "DIRECTOR_STORE_CORRUPT",
            format!("{}: {err}", path.display()),
        )
    })?;
    if record.turn_id != turn_id {
        return Err(DirectorError::new(
            "DIRECTOR_STORE_CORRUPT",
            format!("{}: record names {:?}", path.display(), record.turn_id),
        ));
    }
    Ok(record)
}

/// Every readable turn, ascending by turn id; a missing directory is empty.
pub fn list_turns(root: &Path) -> Result<Vec<PersistedTurnRecord>, DirectorError> {
    let dir = turns_dir(root);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(io_error(&dir, err)),
    };
    let mut records = Vec::new();
    for entry in entries {
        let path = entry.map_err(|err| io_error(&dir, err))?.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let Some(turn_id) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        if validate_turn_id(turn_id).is_err() {
            continue;
        }
        match load_turn_record(root, turn_id) {
            Ok(record) => records.push(record),
            Err(err) if err.code == "DIRECTOR_TURN_NOT_FOUND" => {}
            Err(err) => return Err(err),
        }
    }
    records.sort_by(|a, b| a.turn_id.cmp(&b.turn_id));
    Ok(records)
}

/// Mark every not-yet-expired turn as no longer undoable after a restart.
pub fn invalidate_open_session_turns(root: &Path) -> Result<(), DirectorError> {
    for mut record in list_turns(root)? {
        if !record.session_expired {
            record.session_expired = true;
            save_turn_record(root, &record)?;
        }
    }
    Ok(())
}
