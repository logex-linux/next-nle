//! Cross-platform media boundary.
//!
//! Agent A owns probing, hardware transcode/proxy, playback composition,
//! transparent MG caching, and perception. Platform paths must be produced by
//! platform path APIs and serialized as project-relative POSIX paths.

pub const MEDIA_CONTRACT_VERSION: &str = "1.0.0";
