pub mod command;
pub mod common;
pub mod perception;
pub mod project;
pub mod quality_audit;
pub mod rpc_mcp;
pub mod shot_library;

pub use command::{
    AnchorOverrideOperation, AnchorOverridePatch, AnchorOverridePath, CommandBody, CommandClip,
    CommandClipType, CommandError, EditorCommand, JsonPatchOp, JsonPatchOperation, ProjectPatch,
    RevisionConflictData, RippleEdge, TransactionMode,
};
pub use common::{
    assert_confidence, assert_unit_interval_number, is_confidence, is_unit_interval_number,
    AspectRatio, ContractValueError, I64Micros, JsonObject, JsonSchema, JsonSchemaType,
    ParseI64MicrosError, Rational, Uuid,
};
pub use perception::{
    AnchorReview, AnchorReviewDecision, AnchorReviewStatus, AnchorSource, CueApproval,
    CueSfxSuggestion, CueSource, PerceptionAnchorField, PerceptionAnchorValues, PerceptionBackend,
    PerceptionCacheHit, PerceptionClassification, PerceptionComputeUnit, PerceptionDeterminism,
    PerceptionDeterminismStatus, PerceptionEnvironment, PerceptionEvidenceDomain,
    PerceptionObservation, PerceptionPlatform, PerceptionProvenance, PerceptionRect,
    PerceptionReviewEvent, PerceptionRun, PerceptionTrial, RunHandle, VariantSelection,
};
pub use project::{
    AnchorRef, AnchorRefMode, Asset, AssetKind, AudioClip, CanvasSpec, Checkpoint, Clip,
    ColorGradePreset, ColorGradeSpec, CueToSfx, FootageClip, MediaProbe, MediaStream,
    MediaStreamKind, MgClip, MgDepthLayer, MgOverride, MgOverrideProperty, MgOverrideTarget,
    NormalizedRect, OverlayClip, Project, SafeArea, SemanticAnchor, SemanticAnchorKind,
    SubtitleClip, Timebase, Track, TrackKind, VariantOverlay, VariantOverride, VariantOverrideOp,
    WebSceneGraphics, WebSceneMotionBlur, WebSceneRef,
};
pub use quality_audit::{
    ArtifactFrame, AuditStatus, AuditSummary, ContactSheet, FramePurpose, MotionMetrics,
    MotionWindow, Platform, QualityAudit, QualityCategory, QualityCheck, QualityCheckStatus,
    QualitySeverity, RendererReceipt, RepresentativeFrame, SubjectEvidence, SubjectEvidenceClass,
};
pub use rpc_mcp::{
    ContractVersion, McpClientInfo, McpInitializeMethod, McpInitializeParams, McpInitializeRequest,
    McpTool, McpToolsetCatalog, NonLoopbackPolicy, PerceptionCapabilities,
    PerceptionCapabilitiesParams, PerceptionCapability, PerceptionCuesSuggestParams,
    PerceptionFallback, PerceptionRunResult, PerceptionRunsAnalyzeParams,
    PerceptionVariantsEvaluateMatrixParams, ProjectLocator, RequestId, RpcError, RpcErrorObject,
    RpcMethod, RpcRequest, RpcResponse, SessionCapabilitiesResult, TierPolicy, TimeWire, ToolTier,
    VariantConflict, VariantConflictReason, VariantMatrixConflict, VariantMatrixEvaluated,
    VariantMatrixLayer, VariantMatrixResult, VariantMatrixStatus,
};
pub use shot_library::{
    Camera, ContinuityContract, MotionStyle, NarrativeRole, QualityRequirements, RenderHints,
    Renderer, ShotCategory, ShotDefinition, ShotLibrary,
};

pub const CONTRACT_VERSION: &str = "1.3.0";
pub const MIN_COMPATIBLE_CONTRACT_VERSION: &str = "1.0.0";
