use crate::common::{JsonObject, JsonSchema};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RequestId {
    String(String),
    Integer(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RpcMethod {
    #[serde(rename = "core.health")]
    CoreHealth,
    #[serde(rename = "core.project.open")]
    CoreProjectOpen,
    #[serde(rename = "core.project.get")]
    CoreProjectGet,
    #[serde(rename = "core.command.apply")]
    CoreCommandApply,
    #[serde(rename = "core.command.undo")]
    CoreCommandUndo,
    #[serde(rename = "core.command.redo")]
    CoreCommandRedo,
    #[serde(rename = "core.timeline.inspect")]
    CoreTimelineInspect,
    #[serde(rename = "motion.preview.frame")]
    MotionPreviewFrame,
    #[serde(rename = "motion.preview.window")]
    MotionPreviewWindow,
    #[serde(rename = "motion.shots.list")]
    MotionShotsList,
    #[serde(rename = "motion.shots.get")]
    MotionShotsGet,
    #[serde(rename = "motion.audit.run")]
    MotionAuditRun,
    #[serde(rename = "motion.composite.compile")]
    MotionCompositeCompile,
    #[serde(rename = "media.probe")]
    MediaProbe,
    #[serde(rename = "media.proxy.prepare")]
    MediaProxyPrepare,
    #[serde(rename = "media.cache.ingest")]
    MediaCacheIngest,
    #[serde(rename = "media.export.start")]
    MediaExportStart,
    #[serde(rename = "media.export.status")]
    MediaExportStatus,
    #[serde(rename = "perception.analyze.frame")]
    PerceptionAnalyzeFrame,
    #[serde(rename = "perception.anchors.list")]
    PerceptionAnchorsList,
    #[serde(rename = "perception.variants.evaluate")]
    PerceptionVariantsEvaluate,
    #[serde(rename = "full.session.capabilities")]
    FullSessionCapabilities,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RpcRequest {
    pub jsonrpc: String,
    pub id: RequestId,
    pub method: RpcMethod,
    pub params: JsonObject,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RpcResponse {
    pub jsonrpc: String,
    pub id: RequestId,
    pub result: JsonObject,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RpcError {
    pub jsonrpc: String,
    pub id: RequestId,
    pub error: RpcErrorObject,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RpcErrorObject {
    pub code: i64,
    pub message: String,
    pub data: Option<JsonObject>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolTier {
    Core,
    Motion,
    Full,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TierPolicy {
    pub core: Vec<RpcMethod>,
    pub motion: Vec<RpcMethod>,
    pub full: Vec<RpcMethod>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpTool {
    pub name: String,
    pub tier: ToolTier,
    pub method: RpcMethod,
    pub description: String,
    pub input_schema: JsonSchema,
    pub output_schema: JsonSchema,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolsetCatalog {
    pub schema_version: String,
    pub server_name: String,
    pub server_version: String,
    pub tiers: TierPolicy,
    pub tools: Vec<McpTool>,
}
