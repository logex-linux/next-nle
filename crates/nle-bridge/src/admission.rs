//! Process-local admitted-run receipts.
//!
//! A `runHandle` is an opaque reference to one bounded, process-local admitted run. It is
//! never a payload, never a path and never persisted: the receipt binds the service instance,
//! the native activation (when one is bound), the project root and ID, the source revision,
//! the immutable snapshot identity, the canvas, the tagged selection, the backend identity and
//! the exact run bytes. Capacity is bounded, eviction is FIFO, and there is no wall-clock TTL.
use serde_json::Value;
use std::collections::VecDeque;

/// Bounded capacity of the process-local admission store.
pub const ADMISSION_LIMIT: usize = 128;

/// One admitted run, exactly as the server measured it.
#[derive(Debug, Clone)]
pub struct Admission {
    /// Opaque handle handed to the caller; it is only ever compared, never interpreted.
    pub handle: String,
    /// Native activation bound when the run was admitted (`None` for a direct session).
    pub activation: Option<String>,
    pub project_root: String,
    pub project_id: String,
    pub source_revision: u64,
    /// Immutable snapshot determinant the run was measured against.
    pub snapshot: String,
    pub canvas_id: String,
    /// Tagged `VariantSelection`, exactly as requested.
    pub selection: Value,
    /// Normalized render selector the snapshot was pinned to (`None` is base).
    pub variant_selector: Option<String>,
    pub backend: String,
    pub input_fingerprint: String,
    /// The exact run bytes. This is the only payload a record may materialize.
    pub run: Value,
    pub consumed: bool,
}

/// The bounded admission store of one service instance.
#[derive(Debug, Default)]
pub struct Admissions {
    entries: VecDeque<Admission>,
}

impl Admissions {
    pub fn new() -> Self {
        Self::default()
    }

    /// Drop every pending and consumed receipt: an admitted run never survives an activation
    /// change, a reopen or a new project.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Admit one run, evicting the oldest receipt when the bound is reached.
    pub fn insert(&mut self, admission: Admission) {
        while self.entries.len() >= ADMISSION_LIMIT {
            self.entries.pop_front();
        }
        self.entries.push_back(admission);
    }

    pub fn find(&self, handle: &str) -> Option<&Admission> {
        self.entries.iter().find(|entry| entry.handle == handle)
    }

    /// Consume a receipt once. A second record of the same handle reports `consumed`.
    pub fn consume(&mut self, handle: &str) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.handle == handle) {
            entry.consumed = true;
        }
    }

    /// Handles still admitted (not yet recorded), for diagnostics and tests.
    pub fn pending(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|entry| !entry.consumed)
            .map(|entry| entry.handle.clone())
            .collect()
    }
}
