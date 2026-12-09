use crate::common::{AspectRatio, I64Micros, JsonObject, Rational, Uuid};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub schema_version: String,
    pub id: Uuid,
    pub name: String,
    pub revision: u64,
    pub created_at: String,
    pub updated_at: String,
    pub timebase: Timebase,
    pub canvases: Vec<CanvasSpec>,
    pub assets: Vec<Asset>,
    pub tracks: Vec<Track>,
    pub semantic_anchors: Vec<SemanticAnchor>,
    pub cue_to_sfx: Vec<CueToSfx>,
    pub variants: Vec<VariantOverlay>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoints: Option<Vec<Checkpoint>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Timebase {
    pub unit: String,
    pub fps: Rational,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SafeArea {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CanvasSpec {
    pub id: Uuid,
    pub aspect_ratio: AspectRatio,
    pub width: u32,
    pub height: u32,
    pub safe_area: SafeArea,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Checkpoint {
    pub id: Uuid,
    pub name: String,
    pub time_micros: I64Micros,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<JsonObject>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnchorRef {
    pub anchor_id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset_micros: Option<I64Micros>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<AnchorRefMode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorRefMode {
    Follow,
    Attach,
    Avoid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Footage,
    Audio,
    Image,
    Font,
    Mg,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Asset {
    pub id: Uuid,
    pub kind: AssetKind,
    pub relative_path: String,
    pub content_hash: String,
    pub probe: Option<MediaProbe>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaProbe {
    pub container: String,
    pub duration_micros: I64Micros,
    pub streams: Vec<MediaStream>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaStream {
    pub index: u32,
    pub kind: MediaStreamKind,
    pub codec: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaStreamKind {
    Video,
    Audio,
    Subtitle,
    Data,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    Video,
    Audio,
    Subtitle,
    Mg,
    Overlay,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: Uuid,
    pub kind: TrackKind,
    pub name: String,
    pub muted: bool,
    pub locked: bool,
    pub clips: Vec<Clip>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Clip {
    Footage(FootageClip),
    Audio(AudioClip),
    Subtitle(SubtitleClip),
    Mg(MgClip),
    Overlay(OverlayClip),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FootageClip {
    pub id: Uuid,
    pub name: String,
    pub start_micros: I64Micros,
    pub duration_micros: I64Micros,
    pub source_in_micros: I64Micros,
    pub asset_id: Uuid,
    pub playback_rate: Rational,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_out_micros: Option<I64Micros>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_group_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<NormalizedRect>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioClip {
    pub id: Uuid,
    pub name: String,
    pub start_micros: I64Micros,
    pub duration_micros: I64Micros,
    pub source_in_micros: I64Micros,
    pub asset_id: Uuid,
    pub gain_db: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_out_micros: Option<I64Micros>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_group_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pan: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleClip {
    pub id: Uuid,
    pub name: String,
    pub start_micros: I64Micros,
    pub duration_micros: I64Micros,
    pub text: String,
    pub language: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_group_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_ref: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MgClip {
    pub id: Uuid,
    pub name: String,
    pub start_micros: I64Micros,
    pub duration_micros: I64Micros,
    pub shot_id: String,
    pub seed: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_group_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_refs: Option<Vec<AnchorRef>>,
    pub props: JsonObject,
    pub handoff: JsonObject,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff_in: Option<JsonObject>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff_out: Option<JsonObject>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayClip {
    pub id: Uuid,
    pub name: String,
    pub start_micros: I64Micros,
    pub duration_micros: I64Micros,
    pub variant_id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_group_id: Option<Uuid>,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NormalizedRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SemanticAnchorKind {
    Subject,
    Object,
    Action,
    Beat,
    Transcript,
    Scene,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SemanticAnchor {
    pub id: Uuid,
    pub kind: SemanticAnchorKind,
    pub label: String,
    pub start_micros: I64Micros,
    pub end_micros: I64Micros,
    pub bbox: Option<NormalizedRect>,
    pub confidence: f64,
    pub metadata: Option<JsonObject>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CueToSfx {
    pub id: Uuid,
    pub cue_id: String,
    pub at_micros: I64Micros,
    pub sfx_asset_id: Uuid,
    pub gain_db: f64,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VariantOverrideOp {
    Add,
    Remove,
    Replace,
    Move,
    Copy,
    Test,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VariantOverride {
    pub op: VariantOverrideOp,
    pub path: String,
    pub from: Option<String>,
    pub value: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VariantOverlay {
    pub id: Uuid,
    pub name: String,
    pub base_revision: u64,
    pub enabled: bool,
    pub overrides: Vec<VariantOverride>,
}
