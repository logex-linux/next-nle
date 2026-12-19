//! Bounded, project-confined macOS media services.
#[cfg(not(target_os = "macos"))]
compile_error!("nle-media supports macOS only");
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
pub mod analysis;
pub mod audio;
mod audio_export;
pub mod cache;
pub mod capture;
pub mod color_grade;
pub mod consistency;
pub mod export;
mod export_limits;
pub use export_limits::ExportLimits;
pub mod ffmpeg;
pub mod matte;
pub mod mg;
pub mod perception;
pub mod quality;
pub mod render;
pub mod stream;
pub mod template_bake;
pub mod web_scene;
pub use ffmpeg::{proxy_cache_key, Ffmpeg, MediaConfig};
pub use render::{Frame, RenderEngine, RenderSnapshot};
pub use web_scene::{render_web_scene, WebSceneRenderOutcome};
pub const MEDIA_CONTRACT_VERSION: &str = "1.0.0";
/// Existing provider-ingest budget for one `media.cache.ingest` copy. This is
/// not a proxy budget: the native proxy path bounds its immutable staging copy
/// by the admitted source length instead of applying a new product cap.
pub const INGEST_MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct MediaError {
    pub code: String,
    pub message: String,
}
impl MediaError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}
impl std::fmt::Display for MediaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for MediaError {}
impl From<std::io::Error> for MediaError {
    fn from(e: std::io::Error) -> Self {
        Self::new("IO", e.to_string())
    }
}
impl From<serde_json::Error> for MediaError {
    fn from(e: serde_json::Error) -> Self {
        Self::new("INVALID_JSON", e.to_string())
    }
}
impl From<nle_core::EditError> for MediaError {
    fn from(e: nle_core::EditError) -> Self {
        Self::new(&e.code, e.message)
    }
}
pub type Result<T> = std::result::Result<T, MediaError>;
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
pub fn digest(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}
pub(crate) fn canonical_json(value: &serde_json::Value) -> Result<Vec<u8>> {
    fn sort(value: &serde_json::Value) -> serde_json::Value {
        match value {
            serde_json::Value::Object(map) => serde_json::Value::Object(
                map.iter()
                    .map(|(k, v)| (k.clone(), sort(v)))
                    .collect::<std::collections::BTreeMap<_, _>>()
                    .into_iter()
                    .collect(),
            ),
            serde_json::Value::Array(items) => {
                serde_json::Value::Array(items.iter().map(sort).collect())
            }
            _ => value.clone(),
        }
    }
    Ok(serde_json::to_vec(&sort(value))?)
}
pub fn hash_reader(mut reader: impl Read) -> Result<String> {
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(format!("sha256:{}", hex(&hash.finalize())))
}
pub fn hash_file(path: &Path) -> Result<String> {
    hash_reader(std::fs::File::open(path)?)
}
#[derive(Debug, Clone)]
pub struct ProjectRoot(PathBuf);
impl ProjectRoot {
    pub fn new(path: impl AsRef<Path>) -> Result<Self> {
        let root = path.as_ref().canonicalize()?;
        if root.to_str().is_none() {
            return Err(MediaError::new("INVALID_UTF8", "project root is not UTF-8"));
        }
        Ok(Self(root))
    }
    pub fn path(&self) -> &Path {
        &self.0
    }
    pub fn resolve(&self, locator: &str) -> Result<PathBuf> {
        nle_core::normalize_locator(locator)?;
        let path = self.0.join(locator).canonicalize()?;
        if !path.starts_with(&self.0) || path.to_str().is_none() {
            return Err(MediaError::new(
                "PATH_ESCAPE",
                "locator escapes project root or is not UTF-8",
            ));
        }
        Ok(path)
    }
    /// Resolve a project-relative provider *file* without accepting case aliases,
    /// symlinks or directories. macOS volumes are commonly case-insensitive, so
    /// `canonicalize` alone would admit `Provider.rgba` for `provider.rgba`.
    pub fn resolve_exact_file(&self, locator: &str) -> Result<PathBuf> {
        nle_core::normalize_locator(locator)?;
        let components: Vec<&str> = locator.split('/').collect();
        let mut current = self.0.clone();
        for (index, name) in components.iter().enumerate() {
            let mut matched: Option<PathBuf> = None;
            for entry in std::fs::read_dir(&current)? {
                let entry = entry?;
                if entry.file_name() == std::ffi::OsStr::new(name) {
                    if matched.is_some() {
                        return Err(MediaError::new(
                            "INVALID_PATH",
                            "ambiguous case-insensitive path component",
                        ));
                    }
                    matched = Some(entry.path());
                }
            }
            let path = matched.ok_or_else(|| {
                MediaError::new(
                    "INVALID_PATH",
                    "provider path component does not match on-disk case",
                )
            })?;
            let metadata = std::fs::symlink_metadata(&path)?;
            if metadata.file_type().is_symlink() {
                return Err(MediaError::new(
                    "INVALID_PATH",
                    "provider path must not contain symlinks",
                ));
            }
            let last = index + 1 == components.len();
            if last {
                if !metadata.is_file() {
                    return Err(MediaError::new(
                        "INVALID_PATH",
                        "provider locator must name a regular file",
                    ));
                }
            } else if !metadata.is_dir() {
                return Err(MediaError::new(
                    "INVALID_PATH",
                    "provider path component must be a directory",
                ));
            }
            current = path;
        }
        if !current.starts_with(&self.0) {
            return Err(MediaError::new(
                "PATH_ESCAPE",
                "provider file escapes project root",
            ));
        }
        Ok(current)
    }
    /// Open a provider *file* through one exact-case, symlink-free path and
    /// verify the returned descriptor really names that project-confined file.
    ///
    /// The descriptor is opened `O_NOFOLLOW`; the caller must consume the
    /// returned `File` rather than re-resolving the locator. `F_GETPATH` on the
    /// held descriptor rejects a parent-directory symlink swap that happened
    /// between resolution and open, and the dev/inode comparison rejects a
    /// final-component replacement.
    pub fn open_confined_exact(&self, locator: &str) -> Result<(std::fs::File, u64)> {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        let exact = self.resolve_exact_file(locator)?;
        let path_meta = std::fs::symlink_metadata(&exact)?;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&exact)
            .map_err(|e| {
                MediaError::new(
                    "INVALID_PATH",
                    format!("provider file cannot be opened without following links: {e}"),
                )
            })?;
        let fd_meta = file.metadata()?;
        if !fd_meta.is_file() {
            return Err(MediaError::new(
                "INVALID_PATH",
                "provider locator must name a regular file",
            ));
        }
        if fd_meta.dev() != path_meta.dev() || fd_meta.ino() != path_meta.ino() {
            return Err(MediaError::new(
                "SOURCE_CHANGED",
                "provider file was replaced between resolution and open",
            ));
        }
        if !opened_path(&file)?.starts_with(&self.0) {
            return Err(MediaError::new(
                "PATH_ESCAPE",
                "opened provider descriptor escapes project root",
            ));
        }
        // Re-run the exact-case walk against the now-held descriptor. A parent
        // directory swapped for a case-alias tree between the first walk and the
        // open no longer names the same inode and is rejected here.
        let confirm_meta = std::fs::symlink_metadata(&self.resolve_exact_file(locator)?)?;
        if confirm_meta.dev() != fd_meta.dev() || confirm_meta.ino() != fd_meta.ino() {
            return Err(MediaError::new(
                "SOURCE_CHANGED",
                "provider file changed while being opened",
            ));
        }
        Ok((file, fd_meta.len()))
    }
    /// Copy a provider file from a held exact-case descriptor into a private,
    /// immutable staging file under the project root.
    ///
    /// Both raw and video ingest decode the copy, never the mutable original, so
    /// a concurrent writer cannot change the bytes between hashing and decode.
    /// The copy is bounded by `max_bytes` and removed when the guard drops.
    pub fn confine_input(&self, locator: &str, max_bytes: u64) -> Result<ConfinedInput> {
        let (mut file, len) = self.open_confined_exact(locator)?;
        if len == 0 {
            return Err(MediaError::new("INVALID_PATH", "provider input is empty"));
        }
        if len > max_bytes {
            return Err(MediaError::new(
                "RESOURCE_LIMIT",
                format!("provider input exceeds {max_bytes} byte ingest budget"),
            ));
        }
        static ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let name = format!(
            ".ingest-{}-{}-{stamp}",
            std::process::id(),
            ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let dir = self.0.join(&name);
        std::fs::create_dir(&dir)?;
        let mut guard = StagingGuard(Some(dir));
        let path = guard.0.as_ref().unwrap().join("input.bin");
        let mut output = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        let mut hash = Sha256::new();
        let mut buffer = [0u8; 65536];
        let mut total = 0u64;
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            if count as u64 > len - total {
                return Err(MediaError::new(
                    "SOURCE_CHANGED",
                    "provider file grew while being copied",
                ));
            }
            total += count as u64;
            hash.update(&buffer[..count]);
            output.write_all(&buffer[..count])?;
        }
        output.sync_all()?;
        drop(output);
        if total != len {
            return Err(MediaError::new(
                "SOURCE_CHANGED",
                "provider file changed size while being copied",
            ));
        }
        let dir = guard.0.take().unwrap();
        Ok(ConfinedInput {
            path: dir.join("input.bin"),
            locator: format!("{name}/input.bin"),
            digest: format!("sha256:{}", hex(&hash.finalize())),
            len: total,
            dir,
        })
    }
    pub fn output(&self, locator: &str) -> Result<PathBuf> {
        nle_core::normalize_locator(locator)?;
        let path = self.0.join(locator);
        let mut ancestor = path.as_path();
        while !ancestor.exists() {
            ancestor = ancestor
                .parent()
                .ok_or_else(|| MediaError::new("PATH_ESCAPE", "missing confined ancestor"))?;
        }
        if !ancestor.canonicalize()?.starts_with(&self.0) {
            return Err(MediaError::new(
                "PATH_ESCAPE",
                "output symlink escapes project",
            ));
        }
        std::fs::create_dir_all(path.parent().unwrap())?;
        Ok(path)
    }
}

/// Return the canonical path backing an open descriptor (`fcntl(F_GETPATH)`).
fn opened_path(file: &std::fs::File) -> Result<PathBuf> {
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;
    let mut buffer = vec![0 as libc::c_char; libc::PATH_MAX as usize];
    let rc = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, buffer.as_mut_ptr()) };
    if rc < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let bytes = unsafe { std::ffi::CStr::from_ptr(buffer.as_ptr()) }.to_bytes();
    Ok(PathBuf::from(std::ffi::OsStr::from_bytes(bytes)))
}

/// A private, immutable copy of a provider input plus the guard that removes it.
#[derive(Debug)]
pub struct ConfinedInput {
    path: PathBuf,
    locator: String,
    digest: String,
    len: u64,
    dir: PathBuf,
}
impl ConfinedInput {
    pub fn path(&self) -> &Path {
        &self.path
    }
    /// Project-relative locator of the copy, safe to hand to the decoder.
    pub fn locator(&self) -> &str {
        &self.locator
    }
    pub fn digest(&self) -> &str {
        &self.digest
    }
    pub fn len(&self) -> u64 {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}
impl Drop for ConfinedInput {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
struct StagingGuard(Option<PathBuf>);
impl Drop for StagingGuard {
    fn drop(&mut self) {
        if let Some(dir) = self.0.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
pub fn temporary_sibling(path: &Path) -> Result<PathBuf> {
    static ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| MediaError::new("INVALID_UTF8", "temporary filename"))?;
    Ok(path.with_file_name(format!(
        ".tmp-{}-{}-{name}",
        std::process::id(),
        ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )))
}
pub fn rational_micros_ceil(value: i64, numerator: i64, denominator: i64) -> Result<i64> {
    if numerator <= 0 || denominator <= 0 {
        return Err(MediaError::new(
            "INVALID_TIME",
            "nonpositive source timebase",
        ));
    }
    let v = i128::from(value) * i128::from(numerator) * 1_000_000;
    let d = i128::from(denominator);
    let q = v.div_euclid(d) + i128::from(v.rem_euclid(d) != 0);
    i64::try_from(q).map_err(|_| MediaError::new("INVALID_TIME", "source PTS overflow"))
}
pub fn seconds(micros: i64) -> String {
    let value = i128::from(micros);
    let sign = if value < 0 { "-" } else { "" };
    let n = value.abs();
    format!("{sign}{}.{:06}", n / 1_000_000, n % 1_000_000)
}
pub fn parse_seconds(text: &str) -> Result<i64> {
    let (sign, text) = if let Some(rest) = text.strip_prefix('-') {
        (-1i128, rest)
    } else {
        (1i128, text)
    };
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    if whole.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(MediaError::new("INVALID_TIME", "invalid decimal timestamp"));
    }
    let mut padded = fraction.chars().take(6).collect::<String>();
    while padded.len() < 6 {
        padded.push('0');
    }
    let n = whole
        .parse::<i128>()
        .ok()
        .and_then(|w| w.checked_mul(1_000_000))
        .and_then(|w| w.checked_add(padded.parse::<i128>().ok()?))
        .and_then(|w| w.checked_mul(sign))
        .ok_or_else(|| MediaError::new("INVALID_TIME", "timestamp overflow"))?;
    i64::try_from(n).map_err(|_| MediaError::new("INVALID_TIME", "timestamp overflow"))
}
