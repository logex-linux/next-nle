use crate::common::{I64Micros, JsonObject, Uuid};
use crate::project::{CueToSfx, SemanticAnchor, VariantOverlay};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorCommand {
    pub command_id: Uuid,
    pub expected_revision: u64,
    pub body: CommandBody,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all_fields = "camelCase")]
pub enum CommandBody {
    #[serde(rename = "project.patch")]
    ProjectPatch { patch: ProjectPatch },
    #[serde(rename = "timeline.insert_clip")]
    TimelineInsertClip { track_id: Uuid, clip: CommandClip },
    #[serde(rename = "timeline.update_clip")]
    TimelineUpdateClip {
        clip_id: Uuid,
        patch: JsonPatchOperation,
    },
    #[serde(rename = "timeline.remove_clip")]
    TimelineRemoveClip { clip_id: Uuid },
    #[serde(rename = "anchors.upsert")]
    AnchorsUpsert { anchor: SemanticAnchor },
    #[serde(rename = "anchors.remove")]
    AnchorsRemove { anchor_id: Uuid },
    #[serde(rename = "cue.link_sfx")]
    CueLinkSfx { cue: CueToSfx },
    #[serde(rename = "variants.upsert")]
    VariantsUpsert { variant: VariantOverlay },
    #[serde(rename = "variants.remove")]
    VariantsRemove { variant_id: Uuid },
    #[serde(rename = "history.undo")]
    HistoryUndo,
    #[serde(rename = "history.redo")]
    HistoryRedo,
    #[serde(rename = "transaction.apply")]
    TransactionApply {
        mode: TransactionMode,
        commands: Vec<CommandBody>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransactionMode {
    AllOrNothing,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectPatch {
    pub operations: Vec<JsonPatchOperation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JsonPatchOp {
    Add,
    Remove,
    Replace,
    Move,
    Copy,
    Test,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JsonPatchOperation {
    pub op: JsonPatchOp,
    pub path: String,
    pub from: Option<String>,
    pub value: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandClip {
    pub id: Uuid,
    #[serde(rename = "type")]
    pub clip_type: CommandClipType,
    pub name: String,
    pub start_micros: I64Micros,
    pub duration_micros: I64Micros,
    pub source_in_micros: Option<I64Micros>,
    pub asset_id: Option<Uuid>,
    pub shot_id: Option<String>,
    pub seed: Option<u32>,
    pub props: Option<JsonObject>,
    pub handoff: Option<JsonObject>,
    pub variant_id: Option<Uuid>,
    pub enabled: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandClipType {
    Footage,
    Audio,
    Subtitle,
    Mg,
    Overlay,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RevisionConflictData {
    pub expected_revision: u64,
    pub actual_revision: u64,
    pub command_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CommandError {
    RevisionConflict {
        message: String,
        data: RevisionConflictData,
        #[serde(default)]
        retryable: Option<bool>,
    },
    TransactionConflict {
        message: String,
        #[serde(default)]
        data: Option<Value>,
        #[serde(default)]
        retryable: Option<bool>,
    },
    ValidationFailed {
        message: String,
        #[serde(default)]
        data: Option<Value>,
        #[serde(default)]
        retryable: Option<bool>,
    },
    NotFound {
        message: String,
        #[serde(default)]
        data: Option<Value>,
        #[serde(default)]
        retryable: Option<bool>,
    },
    Unsupported {
        message: String,
        #[serde(default)]
        data: Option<Value>,
        #[serde(default)]
        retryable: Option<bool>,
    },
    Internal {
        message: String,
        #[serde(default)]
        data: Option<Value>,
        #[serde(default)]
        retryable: Option<bool>,
    },
}
