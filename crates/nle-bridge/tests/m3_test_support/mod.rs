//! Shared support for the M3 bridge regressions: one test-owned project root, the full-tier
//! service and the confined saved-document lane.
//!
//! Perception truth (runs, the review journal, sourced anchors and cues) is only admitted
//! through a project-relative saved document; an inline `core.project.open` document is the
//! empty creation lane and never carries truth. These helpers publish documents through the
//! confined `ProjectRoot::output` lane and open them through the public RPC, so core validates
//! the whole document on load.
use nle_bridge::{request, Service, ToolTier};
use nle_media::{MediaConfig, ProjectRoot};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

/// A unique, test-owned project root that is removed when the case ends.
pub struct Scratch(std::path::PathBuf);

impl Scratch {
    pub fn new(prefix: &str) -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "{prefix}-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A full-tier service whose executable is deliberately not media: nothing here decodes.
pub fn service_at(scratch: &Scratch) -> Service {
    Service::new(
        ProjectRoot::new(&scratch.0).unwrap(),
        ToolTier::Full,
        MediaConfig {
            ffmpeg: Some(std::env::current_exe().unwrap()),
            ..MediaConfig::default()
        },
    )
}

/// Write one document through the confined project output lane and return its locator.
pub fn save_document(service: &Service, locator: &str, document: &Value) -> String {
    let path = service.root.output(locator).unwrap();
    std::fs::write(path, serde_json::to_vec_pretty(document).unwrap()).unwrap();
    locator.to_owned()
}

/// Open a saved document through its project-relative confined locator.
pub fn open_locator(service: &Service, locator: &str) -> Value {
    service.handle(request(
        json!(0),
        "core.project.open",
        json!({"locator": locator}),
    ))
}
