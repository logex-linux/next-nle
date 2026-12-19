use crate::common::{ContractValueError, I64Micros, JsonObject, Rational, Uuid};
use crate::perception::{
    AnchorReviewDecision, CueSfxSuggestion, PerceptionRect, PerceptionRun, RunHandle,
};
use crate::project::{
    AnchorRef, Checkpoint, ColorGradeSpec, CueToSfx, NormalizedRect, SemanticAnchor, VariantOverlay,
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
    #[serde(rename = "perception.runs.record")]
    PerceptionRunsRecord {
        run: PerceptionRun,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run_handle: Option<RunHandle>,
    },
    #[serde(rename = "anchors.propose")]
    AnchorsPropose {
        run_id: Uuid,
        observation_id: Uuid,
        actor: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        anchor_id: Option<Uuid>,
    },
    #[serde(rename = "anchors.review")]
    AnchorsReview {
        anchor_id: Uuid,
        actor: String,
        status: AnchorReviewDecision,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rationale: Option<String>,
    },
    #[serde(rename = "anchors.override")]
    AnchorsOverride {
        anchor_id: Uuid,
        actor: String,
        patch: AnchorOverridePatch,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rationale: Option<String>,
    },
    #[serde(rename = "cue.accept_suggestion")]
    CueAcceptSuggestion {
        suggestion: CueSfxSuggestion,
        actor: String,
    },
    #[serde(rename = "variants.rebase")]
    VariantsRebase { variant_ids: Vec<Uuid> },
    #[serde(rename = "timeline.set_color_grade")]
    TimelineSetColorGrade {
        #[serde(rename = "colorGrade")]
        color_grade: Option<ColorGradeSpec>,
    },
}

/// Typed anchor override patch. Only `label`, `startMicros`, `endMicros` and `bbox` are
/// writable; confidence, source identity, observation kind and run data never change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnchorOverridePatch {
    pub operations: Vec<AnchorOverrideOperation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorOverridePath {
    Label,
    StartMicros,
    EndMicros,
    Bbox,
}

impl AnchorOverridePath {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Label => "/label",
            Self::StartMicros => "/startMicros",
            Self::EndMicros => "/endMicros",
            Self::Bbox => "/bbox",
        }
    }
}

/// One writable anchor override.
///
/// Every field/path/value combination the command schema accepts has its own variant, so an
/// operation cannot be parsed and then checked later: `add /label`, `remove /startMicros`, a
/// JSON-number time value or an out-of-bounds bbox never deserialize at all.
#[derive(Debug, Clone, PartialEq)]
pub enum AnchorOverrideOperation {
    ReplaceLabel { label: String },
    ReplaceStartMicros { time_micros: I64Micros },
    ReplaceEndMicros { time_micros: I64Micros },
    ReplaceBbox { bbox: PerceptionRect },
    AddBbox { bbox: PerceptionRect },
    RemoveBbox,
}

impl AnchorOverrideOperation {
    pub fn path(&self) -> AnchorOverridePath {
        match self {
            Self::ReplaceLabel { .. } => AnchorOverridePath::Label,
            Self::ReplaceStartMicros { .. } => AnchorOverridePath::StartMicros,
            Self::ReplaceEndMicros { .. } => AnchorOverridePath::EndMicros,
            Self::ReplaceBbox { .. } | Self::AddBbox { .. } | Self::RemoveBbox => {
                AnchorOverridePath::Bbox
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum AnchorOverrideOpTag {
    Replace,
    Add,
    Remove,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
enum AnchorOverridePathTag {
    #[serde(rename = "/label")]
    Label,
    #[serde(rename = "/startMicros")]
    StartMicros,
    #[serde(rename = "/endMicros")]
    EndMicros,
    #[serde(rename = "/bbox")]
    Bbox,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AnchorOverrideOperationWire {
    op: AnchorOverrideOpTag,
    path: AnchorOverridePathTag,
    #[serde(default, deserialize_with = "crate::common::deserialize_present")]
    value: Option<Value>,
}

const NON_CANONICAL_MICROS: &str = "expected a canonical i64 microsecond string";
const EMPTY_LABEL: &str = "expected a non-empty label";
const INVALID_BBOX: &str = "expected a bounded perception rectangle";

fn label_value(value: Option<Value>) -> Result<String, ContractValueError> {
    match value {
        Some(Value::String(label)) if !label.is_empty() => Ok(label),
        _ => Err(ContractValueError::new(EMPTY_LABEL)),
    }
}

fn micros_value(value: Option<Value>) -> Result<I64Micros, ContractValueError> {
    match value {
        Some(Value::String(text)) => text
            .parse::<I64Micros>()
            .map_err(|_| ContractValueError::new(NON_CANONICAL_MICROS)),
        _ => Err(ContractValueError::new(NON_CANONICAL_MICROS)),
    }
}

fn bbox_value(value: Option<Value>) -> Result<PerceptionRect, ContractValueError> {
    match value {
        Some(value) => {
            serde_json::from_value(value).map_err(|_| ContractValueError::new(INVALID_BBOX))
        }
        None => Err(ContractValueError::new(INVALID_BBOX)),
    }
}

impl TryFrom<AnchorOverrideOperationWire> for AnchorOverrideOperation {
    type Error = ContractValueError;

    fn try_from(wire: AnchorOverrideOperationWire) -> Result<Self, Self::Error> {
        use AnchorOverrideOpTag::{Add, Remove, Replace};
        use AnchorOverridePathTag::{Bbox, EndMicros, Label, StartMicros};
        match (wire.op, wire.path) {
            (Replace, Label) => Ok(Self::ReplaceLabel {
                label: label_value(wire.value)?,
            }),
            (Replace, StartMicros) => Ok(Self::ReplaceStartMicros {
                time_micros: micros_value(wire.value)?,
            }),
            (Replace, EndMicros) => Ok(Self::ReplaceEndMicros {
                time_micros: micros_value(wire.value)?,
            }),
            (Replace, Bbox) => Ok(Self::ReplaceBbox {
                bbox: bbox_value(wire.value)?,
            }),
            (Add, Bbox) => Ok(Self::AddBbox {
                bbox: bbox_value(wire.value)?,
            }),
            (Remove, Bbox) => match wire.value {
                Some(_) => Err(ContractValueError::new(
                    "a remove operation must not carry a value",
                )),
                None => Ok(Self::RemoveBbox),
            },
            (_, _) => Err(ContractValueError::new(
                "unsupported anchor override operation",
            )),
        }
    }
}

impl<'de> Deserialize<'de> for AnchorOverrideOperation {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        AnchorOverrideOperationWire::deserialize(deserializer)?
            .try_into()
            .map_err(serde::de::Error::custom)
    }
}

impl Serialize for AnchorOverrideOperation {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(3))?;
        match self {
            Self::ReplaceLabel { label } => {
                map.serialize_entry("op", "replace")?;
                map.serialize_entry("path", self.path().as_str())?;
                map.serialize_entry("value", label)?;
            }
            Self::ReplaceStartMicros { time_micros } | Self::ReplaceEndMicros { time_micros } => {
                map.serialize_entry("op", "replace")?;
                map.serialize_entry("path", self.path().as_str())?;
                map.serialize_entry("value", time_micros)?;
            }
            Self::ReplaceBbox { bbox } => {
                map.serialize_entry("op", "replace")?;
                map.serialize_entry("path", self.path().as_str())?;
                map.serialize_entry("value", bbox)?;
            }
            Self::AddBbox { bbox } => {
                map.serialize_entry("op", "add")?;
                map.serialize_entry("path", self.path().as_str())?;
                map.serialize_entry("value", bbox)?;
            }
            Self::RemoveBbox => {
                map.serialize_entry("op", "remove")?;
                map.serialize_entry("path", self.path().as_str())?;
            }
        }
        map.end()
    }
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
    pub depth_layer: Option<crate::project::MgDepthLayer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_scene: Option<crate::project::WebSceneRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overrides: Option<Vec<crate::project::MgOverride>>,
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
