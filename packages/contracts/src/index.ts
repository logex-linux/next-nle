export const CONTRACT_VERSION = '1.3.0' as const;
export const MIN_COMPATIBLE_CONTRACT_VERSION = '1.0.0' as const;
export const CONTRACT_VERSIONS = ['1.0.0', '1.1.0', '1.2.0', '1.3.0'] as const;

export type ContractVersion = (typeof CONTRACT_VERSIONS)[number];

export * from './generated/project';
export type { NextNleProject as Project } from './generated/project';
export type {
  NextNleEditorCommand as CommandEnvelope,
  EditorCommand,
  CommandBody,
  CommandError,
  ExpectedRevision,
  ProjectPatch,
  JsonPatchOperation,
  RevisionConflictData,
  Clip as CommandClip,
  AnchorOverridePatch,
  AnchorOverrideOperation,
  CueSfxSuggestion,
} from './generated/command';
export type {
  NextNleRPCAndMCPContract as RpcMcpContract,
  RequestId,
  RpcMethod,
  RpcRequest,
  RpcResponse,
  RpcError,
  ToolTier,
  TierPolicy,
  McpTool,
  McpToolsetCatalog,
  JsonSchema as RpcJsonSchema,
  McpInitializeParams,
  McpInitializeRequest,
  SessionCapabilitiesResult,
  NonLoopbackPolicy,
  PerceptionCapability,
  PerceptionCapabilities,
  PerceptionFallback,
  PerceptionRunResult,
  PerceptionRunsAnalyzeParams,
  PerceptionCuesSuggestParams,
  PerceptionVariantsEvaluateMatrixParams,
  PerceptionCapabilitiesParams,
  VariantMatrixResult,
  VariantMatrixEvaluated,
  VariantMatrixLayer,
  VariantMatrixConflict,
  VariantConflict,
  RunHandle,
  WebSceneRenderParams,
  WebSceneRenderResult,
  WebSceneAdmission,
  WebSceneAdmissionSample,
  ProjectMgOverride,
  ProjectWebSceneRef,
} from './generated/rpc_mcp';
export type { ProjectDocument as EvaluatedProjectDocument } from './generated/rpc_mcp';
export type {
  NextNleShotLibrary as ShotLibraryContract,
  ShotId,
  ShotCategory,
  NarrativeRole,
  ShotDefinition,
  ShotLibrary,
  ContinuityContract,
  QualityRequirements,
  JsonSchema as ShotJsonSchema,
} from './generated/shot_library';
export type {
  NextNleQualityAudit as QualityAudit,
  I64Micros,
  Sha256,
  ArtifactFrame,
  RepresentativeFrame,
  MotionWindow,
  MotionMetrics,
  ContactSheet,
  QualityCheck,
  SubjectBox,
  SubjectEvidence,
  SubjectEvidenceMode,
} from './generated/quality_audit';

export { formatI64Micros, parseI64Micros } from './time';
export {
  ContractBoundaryError,
  assertConfidence,
  assertNormalizedRect,
  assertPerceptionRect,
  isConfidence,
  isNormalizedRect,
  isPerceptionRect,
  isUnitIntervalNumber,
} from './validation';
export type { NormalizedRectCheckOptions } from './validation';
