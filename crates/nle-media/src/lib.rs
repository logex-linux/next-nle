//! Bounded, project-confined macOS media services.
#[cfg(not(target_os = "macos"))]
compile_error!("nle-media supports macOS only");
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
pub mod analysis;
pub mod audio;
mod audio_export;
pub mod cache;
pub mod capture;
pub mod consistency;
pub mod export;
mod export_limits;
pub use export_limits::ExportLimits;
pub mod ffmpeg;
pub mod mg;
pub mod quality;
pub mod render;
pub mod stream;
pub use ffmpeg::{Ffmpeg, MediaConfig};
pub use render::{Frame, RenderEngine, RenderSnapshot};
pub const MEDIA_CONTRACT_VERSION: &str = "1.0.0";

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
pub fn hash_file(path: &Path) -> Result<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(format!("sha256:{}", hex(&hash.finalize())))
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
