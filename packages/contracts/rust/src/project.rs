use crate::common::{AspectRatio, ContractValueError, I64Micros, JsonObject, Rational, Uuid};
use crate::perception::{
    AnchorReview, AnchorSource, CueApproval, CueSource, PerceptionRect, PerceptionReviewEvent,
    PerceptionRun,
};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub perception_runs: Option<Vec<PerceptionRun>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub perception_review_events: Option<Vec<PerceptionReviewEvent>>,
    #[serde(
        rename = "colorGrade",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub color_grade: Option<ColorGradeSpec>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth_layer: Option<MgDepthLayer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_scene: Option<WebSceneRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overrides: Option<Vec<MgOverride>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MgDepthLayer {
    AboveSubject,
    BehindSubject,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WebSceneRef {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graphics: Option<WebSceneGraphics>,
    #[serde(
        rename = "motionBlur",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub motion_blur: Option<WebSceneMotionBlur>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WebSceneGraphics {
    #[serde(rename = "dom")]
    Dom,
    #[serde(rename = "canvas2d")]
    Canvas2d,
    #[serde(rename = "webgl")]
    Webgl,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WebSceneMotionBlur {
    pub enabled: bool,
    pub samples: u32,
    #[serde(rename = "shutterAngle")]
    pub shutter_angle: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorGradePreset {
    CleanEditorial,
    CineWarm,
    TealOrange,
    Kodak2383,
    NoirMono,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ColorGradeSpec {
    pub enabled: bool,
    pub preset: ColorGradePreset,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposure: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contrast: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saturation: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlights: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadows: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vignette: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grain: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MgOverride {
    pub target: MgOverrideTarget,
    pub key: String,
    pub property: MgOverrideProperty,
    pub value: serde_json::Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MgOverrideTarget {
    Template,
    Scene,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MgOverrideProperty {
    Value,
    Text,
    X,
    Y,
    Width,
    Height,
    FontSize,
    Color,
    Opacity,
    Rotation,
    Scale,
    Visible,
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

impl NormalizedRect {
    /// Promote a legacy placement rectangle to a checked perception measurement.
    ///
    /// Legacy `NormalizedRect` values keep their original zero-size semantics; only a
    /// perception measurement requires positive size and total bounds.
    pub fn to_perception_rect(&self) -> Result<PerceptionRect, ContractValueError> {
        PerceptionRect::new(self.x, self.y, self.width, self.height)
    }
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

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SemanticAnchor {
    pub id: Uuid,
    pub kind: SemanticAnchorKind,
    pub label: String,
    pub start_micros: I64Micros,
    pub end_micros: I64Micros,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bbox: Option<NormalizedRect>,
    pub confidence: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<JsonObject>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<AnchorSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<AnchorReview>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SemanticAnchorWire {
    id: Uuid,
    kind: SemanticAnchorKind,
    label: String,
    start_micros: I64Micros,
    end_micros: I64Micros,
    #[serde(default, deserialize_with = "crate::common::deserialize_present")]
    bbox: Option<NormalizedRect>,
    confidence: f64,
    #[serde(default, deserialize_with = "crate::common::deserialize_present")]
    metadata: Option<JsonObject>,
    #[serde(default)]
    source: Option<AnchorSource>,
    #[serde(default)]
    review: Option<AnchorReview>,
}

impl TryFrom<SemanticAnchorWire> for SemanticAnchor {
    type Error = ContractValueError;

    /// Mirror the project schema source conditional: a sourced anchor carries review state,
    /// a present bbox must be a valid perception rectangle, and a sourced subject requires a
    /// bbox. Unsourced legacy anchors keep their original bbox semantics.
    fn try_from(wire: SemanticAnchorWire) -> Result<Self, Self::Error> {
        if !wire.confidence.is_finite() || !(0.0..=1.0).contains(&wire.confidence) {
            return Err(ContractValueError::new(
                "confidence must be a finite number in [0, 1]",
            ));
        }
        if wire.source.is_some() {
            if wire.review.is_none() {
                return Err(ContractValueError::new(
                    "a sourced anchor requires review state",
                ));
            }
            match &wire.bbox {
                Some(bbox) => {
                    bbox.to_perception_rect()?;
                }
                None if wire.kind == SemanticAnchorKind::Subject => {
                    return Err(ContractValueError::new(
                        "a sourced subject anchor requires a bbox",
                    ));
                }
                None => {}
            }
        }
        Ok(SemanticAnchor {
            id: wire.id,
            kind: wire.kind,
            label: wire.label,
            start_micros: wire.start_micros,
            end_micros: wire.end_micros,
            bbox: wire.bbox,
            confidence: wire.confidence,
            metadata: wire.metadata,
            source: wire.source,
            review: wire.review,
        })
    }
}

impl<'de> Deserialize<'de> for SemanticAnchor {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        SemanticAnchorWire::deserialize(deserializer)?
            .try_into()
            .map_err(D::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CueToSfx {
    pub id: Uuid,
    pub cue_id: String,
    pub at_micros: I64Micros,
    pub sfx_asset_id: Uuid,
    pub gain_db: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<CueSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<CueApproval>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
