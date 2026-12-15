use crate::common::{AspectRatio, I64Micros, JsonObject, JsonSchema};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotDefinition {
    pub shot_id: String,
    pub version: String,
    pub title: String,
    pub category: ShotCategory,
    pub narrative_role: NarrativeRole,
    pub semantic_tags: Vec<String>,
    pub description: String,
    pub props_schema: JsonSchema,
    pub handoff_schema: JsonSchema,
    pub supported_orientations: Vec<AspectRatio>,
    pub default_props: JsonObject,
    pub default_handoff: JsonObject,
    pub continuity: ContinuityContract,
    pub render_hints: RenderHints,
    pub quality_requirements: QualityRequirements,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotLibrary {
    pub schema_version: String,
    pub name: String,
    pub version: String,
    pub shots: Vec<ShotDefinition>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShotCategory {
    Product,
    People,
    Typography,
    Data,
    Environment,
    Abstract,
    Transition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NarrativeRole {
    Hook,
    Input,
    Action,
    Response,
    Result,
    Handoff,
    Callout,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContinuityContract {
    pub reset_policy: String,
    pub accepts_handoff: bool,
    pub produces_handoff: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderHints {
    pub default_duration_micros: I64Micros,
    pub renderer: Renderer,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_style: Option<MotionStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<Camera>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Renderer {
    #[serde(rename = "react-svg")]
    ReactSvg,
    #[serde(rename = "react-canvas")]
    ReactCanvas,
    Hybrid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionStyle {
    Kinetic,
    Elastic,
    Linear,
    Spring,
    Cinematic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Camera {
    Static,
    #[serde(rename = "push-in")]
    PushIn,
    #[serde(rename = "pull-out")]
    PullOut,
    Pan,
    Orbit,
    Handheld,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QualityRequirements {
    pub representative_frames: u32,
    pub motion_windows: u32,
    pub contact_sheet: bool,
    pub final_freeze_frame: bool,
}
