use crate::command::JsonPatchOp;
use crate::common::{ContractValueError, I64Micros, JsonObject, JsonSchema, Uuid};
use crate::perception::{
    PerceptionBackend, PerceptionDeterminismStatus, PerceptionPlatform, PerceptionRun, RunHandle,
    VariantSelection,
};
use crate::project::Project;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::fmt;
use std::str::FromStr;

/// Versioned contract surface.
///
/// An unsupported version cannot be constructed or parsed, so it never negotiates forward to
/// a newer catalog. The version-to-method binding itself remains a bridge runtime rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ContractVersion {
    #[serde(rename = "1.0.0")]
    V1_0_0,
    #[serde(rename = "1.1.0")]
    V1_1_0,
    #[serde(rename = "1.2.0")]
    V1_2_0,
    #[serde(rename = "1.3.0")]
    V1_3_0,
}

impl ContractVersion {
    pub const ALL: [ContractVersion; 4] = [Self::V1_0_0, Self::V1_1_0, Self::V1_2_0, Self::V1_3_0];

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::V1_0_0 => "1.0.0",
            Self::V1_1_0 => "1.1.0",
            Self::V1_2_0 => "1.2.0",
            Self::V1_3_0 => "1.3.0",
        }
    }
}

impl fmt::Display for ContractVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ContractVersion {
    type Err = ContractValueError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "1.0.0" => Ok(Self::V1_0_0),
            "1.1.0" => Ok(Self::V1_1_0),
            "1.2.0" => Ok(Self::V1_2_0),
            "1.3.0" => Ok(Self::V1_3_0),
            _ => Err(ContractValueError::new("unsupported contract version")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    #[serde(rename = "motion.webscene.render")]
    MotionWebsceneRender,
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
    #[serde(rename = "perception.capabilities.get")]
    PerceptionCapabilitiesGet,
    #[serde(rename = "perception.runs.analyze")]
    PerceptionRunsAnalyze,
    #[serde(rename = "perception.cues.suggest")]
    PerceptionCuesSuggest,
    #[serde(rename = "perception.variants.evaluate_matrix")]
    PerceptionVariantsEvaluateMatrix,
    #[serde(rename = "full.session.capabilities")]
    FullSessionCapabilities,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RpcRequest {
    pub jsonrpc: String,
    pub id: RequestId,
    pub method: RpcMethod,
    pub params: JsonObject,
    /// Omitted means the legacy 1.1.0 surface; an explicit version selects that catalog and
    /// rejects methods outside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract_version: Option<ContractVersion>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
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
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RpcErrorObject {
    pub code: i64,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct McpToolsetCatalog {
    pub schema_version: ContractVersion,
    pub server_name: String,
    pub server_version: String,
    pub tiers: TierPolicy,
    pub tools: Vec<McpTool>,
}

/// `initialize` is the only method of the MCP handshake, so any other value is unrepresentable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum McpInitializeMethod {
    #[serde(rename = "initialize")]
    Initialize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct McpClientInfo {
    pub name: String,
    pub version: String,
}

/// MCP initialize negotiation. An omitted `contractVersion` defaults to the legacy 1.1.0
/// surface; the negotiated value selects the catalog returned by `tools/list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct McpInitializeParams {
    pub protocol_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract_version: Option<ContractVersion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<JsonObject>,
    pub client_info: McpClientInfo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct McpInitializeRequest {
    pub jsonrpc: String,
    pub id: RequestId,
    pub method: McpInitializeMethod,
    pub params: McpInitializeParams,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerceptionFallback {
    pub backend: PerceptionBackend,
    pub reason: String,
}

/// Read-only capability entry. SDK detection and executable availability are separate: an
/// unavailable backend reports `available: false` with an explicit reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerceptionCapability {
    pub backend: PerceptionBackend,
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_fingerprint: Option<String>,
    pub determinism: PerceptionDeterminismStatus,
    pub platform: PerceptionPlatform,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<PerceptionFallback>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PerceptionCapabilities {
    pub contract_version: ContractVersion,
    pub capabilities: Vec<PerceptionCapability>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerceptionRunResult {
    pub run: PerceptionRun,
    pub run_handle: RunHandle,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VariantConflictReason {
    MissingVariant,
    MissingBase,
    StaleBase,
    ValueMismatch,
    ArrayIndexDrift,
    ImmutableTarget,
    CrossLayerOverlap,
    DuplicateVariantId,
    UnprovableIdentity,
}

/// Structured rebase/evaluation conflict. Array paths and `from` pointers are resolved
/// through stable IDs before values are compared.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VariantConflict {
    pub variant_id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_variant_id: Option<Uuid>,
    pub base_revision: u64,
    pub target_revision: u64,
    pub op: JsonPatchOp,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub reason: VariantConflictReason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_value: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_value: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VariantMatrixLayer {
    pub variant_id: Uuid,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_operation_count: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PerceptionRunsAnalyzeParams {
    pub expected_revision: u64,
    pub analysis_micros: I64Micros,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_times_micros: Option<Vec<I64Micros>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<PerceptionBackend>,
    pub selection: VariantSelection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_domain: Option<crate::perception::PerceptionEvidenceDomain>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PerceptionCuesSuggestParams {
    pub expected_revision: u64,
    pub run_id: Uuid,
    pub canvas_id: Uuid,
    pub selection: VariantSelection,
    /// Optional explicit ordered candidate list of existing audio assets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sfx_asset_ids: Option<Vec<Uuid>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PerceptionVariantsEvaluateMatrixParams {
    pub expected_revision: u64,
    pub selection: VariantSelection,
}

/// `perception.capabilities.get` takes no arguments; any field is rejected.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PerceptionCapabilitiesParams {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NonLoopbackPolicy {
    pub enabled_by_default: bool,
    pub explicit_opt_in: String,
    pub token_required: bool,
    pub wildcard_bind_allowed: bool,
    pub encryption: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeWire {
    #[serde(rename = "canonical-i64-decimal-string")]
    CanonicalI64DecimalString,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectLocator {
    #[serde(rename = "relative-posix")]
    RelativePosix,
}

/// v1.2 result of `full.session.capabilities`. The negotiated contract version and supported
/// versions are added alongside, not instead of, the legacy native session envelope fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionCapabilitiesResult {
    pub schema_version: ContractVersion,
    pub contract_version: ContractVersion,
    pub supported_schema_versions: Vec<ContractVersion>,
    pub methods: Vec<RpcMethod>,
    pub transports: Vec<String>,
    pub non_loopback_policy: NonLoopbackPolicy,
    pub max_rpc_bytes: u64,
    pub time_wire: TimeWire,
    pub project_locator: ProjectLocator,
    pub native_export: String,
    pub media_initialized: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VariantMatrixStatus {
    Evaluated,
    Conflict,
}

/// Discriminated variant-matrix result.
///
/// The two arms are separate types, so a success cannot carry conflicts and a conflict
/// cannot carry a project, an evaluation hash or a claim that any layer was applied. The
/// successful arm holds the complete typed [`Project`] document rather than an anonymous
/// object.
#[derive(Debug, Clone, PartialEq)]
pub enum VariantMatrixResult {
    Evaluated(VariantMatrixEvaluated),
    Conflict(VariantMatrixConflict),
}

impl VariantMatrixResult {
    pub fn status(&self) -> VariantMatrixStatus {
        match self {
            Self::Evaluated(_) => VariantMatrixStatus::Evaluated,
            Self::Conflict(_) => VariantMatrixStatus::Conflict,
        }
    }

    pub fn evaluated(&self) -> Option<&VariantMatrixEvaluated> {
        match self {
            Self::Evaluated(evaluated) => Some(evaluated),
            Self::Conflict(_) => None,
        }
    }

    pub fn conflict(&self) -> Option<&VariantMatrixConflict> {
        match self {
            Self::Evaluated(_) => None,
            Self::Conflict(conflict) => Some(conflict),
        }
    }
}

/// Successful matrix evaluation. `conflicts` is private and always empty, so the arm cannot
/// be constructed with a conflict through a struct literal.
///
/// The evaluated document is boxed: it is by far the largest member of the result enum, and
/// indirection keeps the successful and conflicted arms comparable in size without an
/// `allow(clippy::large_enum_variant)`. The wire shape is unchanged, because `Box` is
/// transparent to serde and [`VariantMatrixEvaluated::new`] still takes an owned [`Project`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VariantMatrixEvaluated {
    pub project_id: Uuid,
    pub input_revision: u64,
    pub selection: VariantSelection,
    pub project: Box<Project>,
    pub applied_layers: Vec<VariantMatrixLayer>,
    conflicts: Vec<VariantConflict>,
    pub evaluation_hash: String,
}

impl VariantMatrixEvaluated {
    pub fn new(
        project_id: Uuid,
        input_revision: u64,
        selection: VariantSelection,
        project: Project,
        applied_layers: Vec<VariantMatrixLayer>,
        evaluation_hash: String,
    ) -> Self {
        Self {
            project_id,
            input_revision,
            selection,
            project: Box::new(project),
            applied_layers,
            conflicts: Vec::new(),
            evaluation_hash,
        }
    }

    /// Always empty; a successful evaluation cannot report conflicts.
    pub fn conflicts(&self) -> &[VariantConflict] {
        &self.conflicts
    }
}

/// Conflicted matrix evaluation. It carries no project and no evaluation hash, and the
/// constructor refuses an empty conflict list.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VariantMatrixConflict {
    pub project_id: Uuid,
    pub input_revision: u64,
    pub selection: VariantSelection,
    /// Inspection-only layer diagnostics; never a claim that a layer was applied.
    pub applied_layers: Vec<VariantMatrixLayer>,
    conflicts: Vec<VariantConflict>,
}

impl VariantMatrixConflict {
    pub fn new(
        project_id: Uuid,
        input_revision: u64,
        selection: VariantSelection,
        applied_layers: Vec<VariantMatrixLayer>,
        conflicts: Vec<VariantConflict>,
    ) -> Result<Self, ContractValueError> {
        if conflicts.is_empty() {
            return Err(ContractValueError::new(
                "a conflict result requires at least one conflict",
            ));
        }
        Ok(Self {
            project_id,
            input_revision,
            selection,
            applied_layers,
            conflicts,
        })
    }

    pub fn conflicts(&self) -> &[VariantConflict] {
        &self.conflicts
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct VariantMatrixResultWire {
    status: VariantMatrixStatus,
    project_id: Uuid,
    input_revision: u64,
    selection: VariantSelection,
    #[serde(default)]
    project: Option<Project>,
    applied_layers: Vec<VariantMatrixLayer>,
    conflicts: Vec<VariantConflict>,
    #[serde(default)]
    evaluation_hash: Option<String>,
}

impl TryFrom<VariantMatrixResultWire> for VariantMatrixResult {
    type Error = ContractValueError;

    fn try_from(wire: VariantMatrixResultWire) -> Result<Self, Self::Error> {
        match wire.status {
            VariantMatrixStatus::Evaluated => {
                if !wire.conflicts.is_empty() {
                    return Err(ContractValueError::new(
                        "an evaluated result must not carry conflicts",
                    ));
                }
                let project = wire.project.ok_or_else(|| {
                    ContractValueError::new("an evaluated result requires the evaluated project")
                })?;
                let evaluation_hash = wire.evaluation_hash.ok_or_else(|| {
                    ContractValueError::new("an evaluated result requires an evaluation hash")
                })?;
                Ok(Self::Evaluated(VariantMatrixEvaluated::new(
                    wire.project_id,
                    wire.input_revision,
                    wire.selection,
                    project,
                    wire.applied_layers,
                    evaluation_hash,
                )))
            }
            VariantMatrixStatus::Conflict => {
                if wire.project.is_some() {
                    return Err(ContractValueError::new(
                        "a conflict result must not carry a project",
                    ));
                }
                if wire.evaluation_hash.is_some() {
                    return Err(ContractValueError::new(
                        "a conflict result must not carry an evaluation hash",
                    ));
                }
                Ok(Self::Conflict(VariantMatrixConflict::new(
                    wire.project_id,
                    wire.input_revision,
                    wire.selection,
                    wire.applied_layers,
                    wire.conflicts,
                )?))
            }
        }
    }
}

impl<'de> Deserialize<'de> for VariantMatrixResult {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        VariantMatrixResultWire::deserialize(deserializer)?
            .try_into()
            .map_err(D::Error::custom)
    }
}

impl Serialize for VariantMatrixResult {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        #[derive(Serialize)]
        #[serde(tag = "status", rename_all = "snake_case")]
        enum Wire<'a> {
            Evaluated(&'a VariantMatrixEvaluated),
            Conflict(&'a VariantMatrixConflict),
        }
        match self {
            Self::Evaluated(evaluated) => Wire::Evaluated(evaluated).serialize(serializer),
            Self::Conflict(conflict) => Wire::Conflict(conflict).serialize(serializer),
        }
    }
}
