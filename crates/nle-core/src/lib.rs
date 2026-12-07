//! UI-free editing kernel boundary.
//!
//! Agent A owns command application, optimistic locking, transactions, undo/redo,
//! semantic anchors, and variant overlays. This crate must not depend on Tauri,
//! DOM, OS media APIs, or platform-specific paths.

pub use next_nle_contracts::{CommandBody, CommandError, EditorCommand, Project};

/// Current kernel contract revision. Increment only through an approved contract change.
pub const CONTRACT_VERSION: &str = "1.0.0";
