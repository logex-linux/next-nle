//! IPC, CLI, secure transfer, and tiered MCP boundary.
//!
//! Agent A owns transport and tool exposure. The public method surface must stay
//! aligned with `rpc-mcp.schema.json`; core/motion/full filtering is mandatory.

pub use next_nle_contracts::{McpToolsetCatalog, RpcMethod, RpcRequest, RpcResponse, ToolTier};

pub const BRIDGE_CONTRACT_VERSION: &str = "1.0.0";
