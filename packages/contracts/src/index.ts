export const CONTRACT_VERSION = '1.1.0' as const;
export const MIN_COMPATIBLE_CONTRACT_VERSION = '1.0.0' as const;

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
} from './generated/rpc_mcp';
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
} from './generated/quality_audit';

export { formatI64Micros, parseI64Micros } from './time';
