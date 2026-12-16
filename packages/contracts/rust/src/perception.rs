//! M3 v1.2 perception domain types shared by the project, command and RPC contracts.
//!
//! These are pure data types. They never read a clock, a random source, the network or any
//! ambient state; `nle-core` owns the invariants that JSON Schema cannot express (protected
//! truth, approval chains, total rectangle bounds and canonical time).

use crate::common::{assert_unit_interval_number, ContractValueError, I64Micros, Uuid};
use crate::project::{NormalizedRect, SemanticAnchorKind};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};

/// Opaque reference to a bounded, process-local admitted run. Never persisted.
pub type RunHandle = String;

/// Normalized perception rectangle with checked construction.
///
/// The wire shape is the same four-number DTO as [`NormalizedRect`], but a value can only
/// exist after `x`, `y`, `width` and `height` were proven finite, inside `[0, 1]`, strictly
/// positive and inside the unit square (`x + width <= 1`, `y + height <= 1`). Both [`new`]
/// and [`Deserialize`] run the same checks, so an invalid perception measurement cannot be
/// constructed or parsed on the Rust path.
///
/// [`new`]: PerceptionRect::new
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerceptionRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PerceptionRectWire {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl PerceptionRect {
    /// Validate and construct a perception rectangle.
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Result<Self, ContractValueError> {
        assert_unit_interval_number(x)?;
        assert_unit_interval_number(y)?;
        assert_unit_interval_number(width)?;
        assert_unit_interval_number(height)?;
        if width <= 0.0 || height <= 0.0 {
            return Err(ContractValueError::new(
                "expected a positive width and height",
            ));
        }
        if x + width > 1.0 {
            return Err(ContractValueError::new("x + width exceeds 1"));
        }
        if y + height > 1.0 {
            return Err(ContractValueError::new("y + height exceeds 1"));
        }
        Ok(Self {
            x,
            y,
            width,
            height,
        })
    }

    pub fn x(&self) -> f64 {
        self.x
    }

    pub fn y(&self) -> f64 {
        self.y
    }

    pub fn width(&self) -> f64 {
        self.width
    }

    pub fn height(&self) -> f64 {
        self.height
    }
}

impl<'de> Deserialize<'de> for PerceptionRect {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let wire = PerceptionRectWire::deserialize(deserializer)?;
        Self::new(wire.x, wire.y, wire.width, wire.height).map_err(D::Error::custom)
    }
}

impl TryFrom<NormalizedRect> for PerceptionRect {
    type Error = ContractValueError;

    fn try_from(value: NormalizedRect) -> Result<Self, Self::Error> {
        Self::new(value.x, value.y, value.width, value.height)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PerceptionBackend {
    #[serde(rename = "rgba-edge-saliency-v1")]
    RgbaEdgeSaliencyV1,
    #[serde(rename = "apple-vision")]
    AppleVision,
    #[serde(rename = "coreml")]
    CoreMl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PerceptionPlatform {
    #[serde(rename = "macos-arm64")]
    MacosArm64,
    #[serde(rename = "macos-x64")]
    MacosX64,
    #[serde(rename = "linux-x64")]
    LinuxX64,
    #[serde(rename = "web")]
    Web,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PerceptionComputeUnit {
    #[serde(rename = "cpu")]
    Cpu,
    #[serde(rename = "gpu")]
    Gpu,
    #[serde(rename = "ane")]
    Ane,
    #[serde(rename = "cpu+gpu")]
    CpuGpu,
    #[serde(rename = "unknown")]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerceptionEnvironment {
    pub os_version: String,
    pub os_build: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sdk: Option<String>,
    pub hardware: String,
    pub compute_unit: PerceptionComputeUnit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerceptionProvenance {
    pub platform: PerceptionPlatform,
    pub environment: PerceptionEnvironment,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerceptionTrial {
    pub trial_id: String,
    pub process_id: String,
    pub payload_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerceptionCacheHit {
    pub payload_hash: String,
    pub matched: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerceptionDeterminismStatus {
    Deterministic,
    NonDeterministic,
    Unverified,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerceptionDeterminism {
    pub status: PerceptionDeterminismStatus,
    pub trials: Vec<PerceptionTrial>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_hit: Option<PerceptionCacheHit>,
}

/// Tagged variant selection. A one-element matrix stays distinct from single and an empty
/// matrix is invalid rather than another spelling of base.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum VariantSelection {
    Base,
    Single { variant_id: Uuid },
    Matrix { variant_ids: Vec<Uuid> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerceptionClassification {
    Semantic,
    Saliency,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerceptionObservation {
    pub observation_id: Uuid,
    pub kind: SemanticAnchorKind,
    pub label: String,
    pub start_micros: I64Micros,
    pub end_micros: I64Micros,
    pub confidence: f64,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::common::deserialize_present"
    )]
    pub bbox: Option<PerceptionRect>,
    pub classification: PerceptionClassification,
}

/// Immutable perception truth. Read-only after `perception.runs.record` commits it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerceptionRun {
    pub id: Uuid,
    pub project_id: Uuid,
    pub backend: PerceptionBackend,
    pub algorithm_id: String,
    pub algorithm_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_fingerprint: Option<String>,
    pub backend_fingerprint: String,
    pub input_fingerprint: String,
    pub source_revision: u64,
    pub canvas_id: Uuid,
    pub analysis_micros: I64Micros,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_times_micros: Option<Vec<I64Micros>>,
    pub selection: VariantSelection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_domain: Option<PerceptionEvidenceDomain>,
    pub provenance: PerceptionProvenance,
    pub determinism: PerceptionDeterminism,
    pub observations: Vec<PerceptionObservation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerceptionEvidenceDomain {
    Picture,
    Plate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorReviewStatus {
    Proposed,
    Approved,
    Rejected,
}

/// Decision accepted by `anchors.review`; a proposal is never authored directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorReviewDecision {
    Approved,
    Rejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PerceptionAnchorField {
    #[serde(rename = "label")]
    Label,
    #[serde(rename = "startMicros")]
    StartMicros,
    #[serde(rename = "endMicros")]
    EndMicros,
    #[serde(rename = "bbox")]
    Bbox,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnchorSource {
    pub run_id: Uuid,
    pub observation_id: Uuid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnchorReview {
    pub status: AnchorReviewStatus,
    pub actor: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overridden_fields: Option<Vec<PerceptionAnchorField>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerceptionAnchorValues {
    pub label: String,
    pub start_micros: I64Micros,
    pub end_micros: I64Micros,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::common::deserialize_present"
    )]
    pub bbox: Option<PerceptionRect>,
}

/// Core-derived review journal entry. `event_id` equals the unique command ID.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerceptionReviewEvent {
    pub event_id: Uuid,
    pub anchor_id: Uuid,
    pub run_id: Uuid,
    pub observation_id: Uuid,
    pub actor: String,
    pub expected_revision: u64,
    pub applied_revision: u64,
    pub status: AnchorReviewStatus,
    pub fields: Vec<PerceptionAnchorField>,
    pub before: PerceptionAnchorValues,
    pub after: PerceptionAnchorValues,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rationale: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CueSource {
    pub run_id: Uuid,
    pub observation_id: Uuid,
    pub anchor_id: Uuid,
    pub suggestion_id: Uuid,
    pub canvas_id: Uuid,
    pub selection: VariantSelection,
    pub suggestion_hash: String,
    pub confidence: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CueApproval {
    pub actor: String,
    pub approved_revision: u64,
}

/// Read-only cue suggestion produced by `perception.cues.suggest` and consumed whole by
/// `cue.accept_suggestion`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CueSfxSuggestion {
    pub suggestion_id: Uuid,
    pub project_id: Uuid,
    pub source_revision: u64,
    pub run_id: Uuid,
    pub observation_id: Uuid,
    pub anchor_id: Uuid,
    pub cue_id: String,
    pub at_micros: I64Micros,
    pub sfx_asset_id: Uuid,
    pub gain_db: f64,
    pub reason: String,
    pub confidence: f64,
    pub canvas_id: Uuid,
    pub selection: VariantSelection,
    pub suggestion_hash: String,
}
