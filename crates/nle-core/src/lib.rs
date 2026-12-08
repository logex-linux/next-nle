//! Deterministic, UI-free editing kernel. Validated JSON is the lossless persistence
//! authority; shared v1.1 CommandClip projections retain wire fields and extensions.
pub use next_nle_contracts::{CommandBody, CommandClip, CommandError, EditorCommand, Project};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub mod anchors;
pub mod editor;
pub mod patch;
mod ripple;
pub mod schema;
pub mod timeline;
pub use editor::{Editor, Event, Snapshot};
pub const CONTRACT_VERSION: &str = "1.1.0";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditError {
    pub code: String,
    pub message: String,
    pub data: Value,
    pub retryable: bool,
}
impl EditError {
    pub fn new(code: &str, message: impl Into<String>, path: &str) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            data: json!({"path":path}),
            retryable: false,
        }
    }
}
impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for EditError {}
pub type Result<T> = std::result::Result<T, EditError>;

pub fn project_round_trip(input: &str) -> Result<Value> {
    let value: Value = serde_json::from_str(input)
        .map_err(|e| EditError::new("VALIDATION_FAILED", e.to_string(), ""))?;
    timeline::validate_project(&value)?;
    Ok(value)
}

/// Validate, never repair, a contract-relative POSIX locator on every platform.
pub fn normalize_locator(path: &str) -> Result<String> {
    if path.is_empty()
        || path.starts_with('/')
        || path.contains(['\\', ':'])
        || path.chars().any(|c| c.is_control())
        || path
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == ".." || p.ends_with(['.', ' ']))
    {
        return Err(EditError::new(
            "VALIDATION_FAILED",
            "unsafe or non-canonical project locator",
            "/relativePath",
        ));
    }
    for component in path.split('/') {
        let stem = component
            .split('.')
            .next()
            .unwrap_or("")
            .to_ascii_uppercase();
        if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && matches!(stem.as_bytes()[3], b'1'..=b'9'))
            || component.contains(['<', '>', '"', '|', '?', '*'])
        {
            return Err(EditError::new(
                "VALIDATION_FAILED",
                "locator is not portable to Windows",
                "/relativePath",
            ));
        }
    }
    Ok(path.to_owned())
}
