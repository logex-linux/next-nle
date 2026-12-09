use crate::common::{I64Micros, JsonObject, Rational, Uuid};
use crate::project::{
    AnchorRef, Checkpoint, CueToSfx, NormalizedRect, SemanticAnchor, VariantOverlay,
};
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
    #[serde(rename = "timeline.ripple_insert")]
    TimelineRippleInsert { track_id: Uuid, clip: CommandClip },
    #[serde(rename = "timeline.ripple_remove")]
    TimelineRippleRemove { track_id: Uuid, clip_id: Uuid },
    #[serde(rename = "timeline.ripple_trim")]
    TimelineRippleTrim {
        track_id: Uuid,
        clip_id: Uuid,
        edge: RippleEdge,
        time_micros: I64Micros,
    },
    #[serde(rename = "checkpoints.upsert")]
    CheckpointsUpsert { checkpoint: Checkpoint },
    #[serde(rename = "checkpoints.remove")]
    CheckpointsRemove { checkpoint_id: Uuid },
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RippleEdge {
    In,
    Out,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_in_micros: Option<I64Micros>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_out_micros: Option<I64Micros>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playback_rate: Option<Rational>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gain_db: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pan: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<NormalizedRect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_group_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_refs: Option<Vec<AnchorRef>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub props: Option<JsonObject>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<JsonObject>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff_in: Option<JsonObject>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff_out: Option<JsonObject>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(flatten)]
    pub extra: JsonObject,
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
