//! Resident, project-scoped NLE service shared by CLI, MCP and Tauri.
#[cfg(not(target_os = "macos"))]
compile_error!("nle-bridge supports macOS only");
pub use next_nle_contracts::{McpToolsetCatalog, RpcMethod, RpcRequest, RpcResponse, ToolTier};
use serde_json::{json, Value};
#[cfg(test)]
mod capture_tests;
pub mod catalog;
pub mod cli;
pub mod composite;
pub mod exports;
#[cfg(test)]
mod exports_tests;
#[cfg(all(test, feature = "external-tools"))]
mod media_rpc_tests;
pub mod service;
#[cfg(test)]
mod tests;
pub mod transport;
pub use service::Service;
pub const BRIDGE_CONTRACT_VERSION: &str = "1.1.0";
pub const MAX_RPC_BYTES: usize = 16 * 1024 * 1024;
pub fn tier(text: &str) -> nle_core::Result<ToolTier> {
    match text {
        "core" => Ok(ToolTier::Core),
        "motion" => Ok(ToolTier::Motion),
        "full" => Ok(ToolTier::Full),
        _ => Err(nle_core::EditError::new(
            "VALIDATION_FAILED",
            "toolset must be core|motion|full",
            "/toolset",
        )),
    }
}
pub fn health(tier: ToolTier) -> Value {
    json!({"schemaVersion":BRIDGE_CONTRACT_VERSION,"service":"next-nle","version":env!("CARGO_PKG_VERSION"),"toolset":tier,"timeWire":"canonical-i64-decimal-string","locator":"project-relative-posix","mediaInitialized":false})
}
pub fn error(id: Value, code: i64, message: &str, data: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message,"data":data}})
}
pub fn request(id: Value, method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
}
pub fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for b in bytes.chunks(3) {
        let a = b[0];
        let c = b.get(1).copied().unwrap_or(0);
        let d = b.get(2).copied().unwrap_or(0);
        out.push(ABC[(a >> 2) as usize] as char);
        out.push(ABC[(((a & 3) << 4) | (c >> 4)) as usize] as char);
        out.push(if b.len() > 1 {
            ABC[(((c & 15) << 2) | (d >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if b.len() > 2 {
            ABC[(d & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}
