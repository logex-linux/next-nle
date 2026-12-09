pub mod command;
pub mod common;
pub mod project;
pub mod quality_audit;
pub mod rpc_mcp;
pub mod shot_library;

pub use command::{
    CommandBody, CommandClip, CommandClipType, CommandError, EditorCommand, JsonPatchOp,
    JsonPatchOperation, ProjectPatch, RevisionConflictData, RippleEdge, TransactionMode,
};
pub use common::{
    AspectRatio, I64Micros, JsonObject, JsonSchema, ParseI64MicrosError, Rational, Uuid,
};
pub use project::{
    AnchorRef, AnchorRefMode, Asset, AssetKind, AudioClip, CanvasSpec, Checkpoint, Clip, CueToSfx,
    FootageClip, MediaProbe, MediaStream, MediaStreamKind, MgClip, NormalizedRect, OverlayClip,
    Project, SafeArea, SemanticAnchor, SemanticAnchorKind, SubtitleClip, Timebase, Track,
    TrackKind, VariantOverlay, VariantOverride, VariantOverrideOp,
};
pub use quality_audit::{
    ArtifactFrame, AuditStatus, AuditSummary, ContactSheet, FramePurpose, MotionMetrics,
    MotionWindow, Platform, QualityAudit, QualityCategory, QualityCheck, QualityCheckStatus,
    QualitySeverity, RendererReceipt, RepresentativeFrame,
};
pub use rpc_mcp::{
    McpTool, McpToolsetCatalog, RequestId, RpcError, RpcErrorObject, RpcMethod, RpcRequest,
    RpcResponse, TierPolicy, ToolTier,
};
pub use shot_library::{
    Camera, ContinuityContract, MotionStyle, NarrativeRole, QualityRequirements, RenderHints,
    Renderer, ShotCategory, ShotDefinition, ShotLibrary,
};

pub const CONTRACT_VERSION: &str = "1.1.0";
pub const MIN_COMPATIBLE_CONTRACT_VERSION: &str = "1.0.0";
