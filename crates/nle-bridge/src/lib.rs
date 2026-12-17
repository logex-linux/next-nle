//! Resident, project-scoped NLE service shared by CLI, MCP and Tauri.
#[cfg(not(target_os = "macos"))]
compile_error!("nle-bridge supports macOS only");
pub use next_nle_contracts::{
    ContractVersion, McpToolsetCatalog, RpcMethod, RpcRequest, RpcResponse, ToolTier,
};
use serde_json::{json, Value};
mod admission;
#[cfg(test)]
mod capture_tests;
pub mod catalog;
pub mod cli;
pub mod composite;
pub mod director;
pub mod director_preview;
pub mod director_store;
pub mod exports;
#[cfg(test)]
mod exports_tests;
#[cfg(all(test, feature = "external-tools"))]
mod media_rpc_tests;
pub mod service;
#[cfg(test)]
mod tests;
pub mod transport;
pub use admission::{Admission, Admissions, ADMISSION_LIMIT};
pub use service::Service;
/// The frozen legacy surface an omitted `contractVersion` keeps.
pub const BRIDGE_CONTRACT_VERSION: &str = "1.1.0";
/// Every contract surface this build serves, oldest first.
pub const SUPPORTED_CONTRACT_VERSIONS: [ContractVersion; 4] = ContractVersion::ALL;
pub const MAX_RPC_BYTES: usize = 16 * 1024 * 1024;

/// The negotiated contract surface of one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Surface {
    pub version: ContractVersion,
    /// `true` when the caller named the version explicitly; the legacy envelope then gains
    /// the negotiated `contractVersion` instead of changing shape silently.
    pub explicit: bool,
}

impl Surface {
    /// The legacy surface an omitted `contractVersion` selects.
    pub const LEGACY: Surface = Surface {
        version: catalog::LEGACY,
        explicit: false,
    };
    pub fn explicit(version: ContractVersion) -> Self {
        Self {
            version,
            explicit: true,
        }
    }
    /// Whether this surface carries the v1.2 methods and command bodies.
    pub fn v12(&self) -> bool {
        self.version >= ContractVersion::V1_2_0
    }
    /// Whether this surface carries the v1.3 methods and additive fields.
    pub fn v13(&self) -> bool {
        self.version >= ContractVersion::V1_3_0
    }
}

/// Parse an explicit `contractVersion`. An unknown value is never negotiated forward.
pub fn version(text: &str) -> Option<ContractVersion> {
    text.parse::<ContractVersion>().ok()
}

/// Every supported surface up to and including `version`, oldest first.
pub fn supported_versions(version: ContractVersion) -> Vec<ContractVersion> {
    SUPPORTED_CONTRACT_VERSIONS
        .into_iter()
        .filter(|candidate| *candidate <= version)
        .collect()
}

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
