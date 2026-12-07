use crate::common::{AspectRatio, I64Micros, Uuid};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QualityAudit {
    pub schema_version: String,
    pub audit_id: Uuid,
    pub project_id: Uuid,
    pub revision: u64,
    pub created_at: String,
    pub renderer: RendererReceipt,
    pub status: AuditStatus,
    pub summary: AuditSummary,
    pub representative_frames: Vec<RepresentativeFrame>,
    pub motion_windows: Vec<MotionWindow>,
    pub contact_sheets: Vec<ContactSheet>,
    pub final_freeze_frame: ArtifactFrame,
    pub checks: Vec<QualityCheck>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RendererReceipt {
    pub version: String,
    pub platform: Platform,
    pub fps_numerator: u32,
    pub fps_denominator: u32,
    pub seed: u32,
    pub handoff_digest: String,
    pub pipeline: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    #[serde(rename = "macos-arm64")]
    MacosArm64,
    #[serde(rename = "windows-x64")]
    WindowsX64,
    #[serde(rename = "linux-x64")]
    LinuxX64,
    Web,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditStatus {
    Pass,
    Fail,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditSummary {
    pub passed: u32,
    pub failed: u32,
    pub warnings: u32,
    pub score: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactFrame {
    pub frame: u64,
    pub time_micros: I64Micros,
    pub path: String,
    pub sha256: String,
    pub orientation: AspectRatio,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepresentativeFrame {
    pub frame_id: String,
    pub purpose: FramePurpose,
    pub frame: u64,
    pub time_micros: I64Micros,
    pub path: String,
    pub sha256: String,
    pub orientation: AspectRatio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FramePurpose {
    Opening,
    Action,
    Response,
    Result,
    Handoff,
    Callout,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionMetrics {
    pub layout_jump_score: f64,
    pub subject_overlap_score: f64,
    pub temporal_stability_score: f64,
    pub safe_area_violations: u32,
    pub subject_occlusions: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionWindow {
    pub window_id: String,
    pub start_frame: u64,
    pub end_frame: u64,
    pub start_time_micros: I64Micros,
    pub end_time_micros: I64Micros,
    pub contact_sheet_path: String,
    pub metrics: MotionMetrics,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactSheet {
    pub sheet_id: String,
    pub window_id: String,
    pub path: String,
    pub sha256: String,
    pub frame_count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityCategory {
    SafeArea,
    SubjectOcclusion,
    LayoutJump,
    Continuity,
    Determinism,
    ExportParity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualitySeverity {
    Error,
    Warning,
    Info,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityCheckStatus {
    Pass,
    Fail,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QualityCheck {
    pub check_id: String,
    pub category: QualityCategory,
    pub severity: QualitySeverity,
    pub status: QualityCheckStatus,
    pub message: String,
    pub evidence_paths: Vec<String>,
    pub window_id: Option<String>,
}
