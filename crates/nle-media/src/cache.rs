use crate::{Frame, MediaError, ProjectRoot, Result};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::{ffi::OsStrExt, fs::OpenOptionsExt};
use std::path::Path;

#[derive(Debug, Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheStats {
    pub bytes: usize,
    pub entries: usize,
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
}
pub struct FrameCache {
    entries: BTreeMap<String, (u64, Frame)>,
    lru: BTreeSet<(u64, String)>,
    tick: u64,
    budget: usize,
    stats: CacheStats,
}
impl FrameCache {
    pub fn new(budget: usize) -> Self {
        Self {
            entries: BTreeMap::new(),
            lru: BTreeSet::new(),
            tick: 0,
            budget,
            stats: CacheStats::default(),
        }
    }
    pub fn get(&mut self, key: &str) -> Option<Frame> {
        let Some((age, frame)) = self.entries.get_mut(key) else {
            self.stats.misses += 1;
            return None;
        };
        self.lru.remove(&(*age, key.into()));
        self.tick = self.tick.wrapping_add(1);
        *age = self.tick;
        self.lru.insert((*age, key.into()));
        self.stats.hits += 1;
        Some(frame.clone())
    }
    pub fn insert(&mut self, key: String, frame: Frame) {
        if frame.rgba.len() > self.budget {
            return;
        }
        if let Some((age, old)) = self.entries.remove(&key) {
            self.stats.bytes -= old.rgba.len();
            self.lru.remove(&(age, key.clone()));
        }
        while self.stats.bytes + frame.rgba.len() > self.budget {
            let Some((age, k)) = self.lru.iter().next().cloned() else {
                break;
            };
            self.lru.remove(&(age, k.clone()));
            if let Some((_, old)) = self.entries.remove(&k) {
                self.stats.bytes -= old.rgba.len();
                self.stats.evictions += 1;
            }
        }
        self.tick = self.tick.wrapping_add(1);
        self.stats.bytes += frame.rgba.len();
        self.lru.insert((self.tick, key.clone()));
        self.entries.insert(key, (self.tick, frame));
    }
    pub fn stats(&self) -> CacheStats {
        let mut s = self.stats.clone();
        s.entries = self.entries.len();
        s
    }
}
pub(crate) fn publish_new(staged: &Path, path: &Path) -> io::Result<()> {
    let c_path = |path: &Path| {
        CString::new(path.as_os_str().as_bytes())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))
    };
    let from = c_path(staged)?;
    let to = c_path(path)?;
    // Both C strings remain live for the call. RENAME_EXCL never replaces the target.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if matches!(error.raw_os_error(), Some(libc::ENOTSUP | libc::EINVAL)) {
        fs::hard_link(staged, path)
    } else {
        Err(error)
    }
}

pub(crate) fn lock_entry(path: &Path) -> Result<File> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| MediaError::new("INVALID_UTF8", "cache lock filename"))?;
    // Keep the lock inode in place so all processes agree on the same lock.
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path.with_file_name(format!(".{name}.lock")))?;
    if !lock.metadata()?.is_file() {
        return Err(MediaError::new(
            "INVALID_CACHE",
            "cache lock must be a file",
        ));
    }
    // The live File owns the descriptor and releases the flock when dropped.
    loop {
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) } == 0 {
            return Ok(lock);
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error.into());
        }
    }
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let temp = crate::temporary_sibling(path)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        match publish_new(&temp, path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                if fs::metadata(path)?.len() == bytes.len() as u64 && fs::read(path)? == bytes {
                    Ok(())
                } else {
                    Err(MediaError::new(
                        "CACHE_CONFLICT",
                        "immutable cache key has different bytes",
                    ))
                }
            }
            Err(error) => Err(error.into()),
        }
    })();
    match fs::remove_file(&temp) {
        Ok(()) => result,
        Err(error) if error.kind() == io::ErrorKind::NotFound => result,
        Err(error) => result.and(Err(MediaError::new(
            "CACHE_CLEANUP_FAILED",
            format!("cache content committed but staging cleanup failed: {error}"),
        ))),
    }
}
/// Bounded cache metadata with a separate content checksum; this is integrity checking, not signing.
pub(crate) fn read_receipt(path: &Path) -> Result<serde_json::Value> {
    let corrupt = || MediaError::new("CACHE_CORRUPT", "invalid cache receipt or checksum");
    let checksum = path.with_extension("json.sha256");
    if std::fs::metadata(path)?.len() > 4 * 1024 * 1024
        || std::fs::metadata(&checksum).map_err(|_| corrupt())?.len() > 80
    {
        return Err(corrupt());
    }
    let expected = std::fs::read_to_string(checksum).map_err(|_| corrupt())?;
    if crate::hash_file(path)? != expected {
        return Err(corrupt());
    }
    serde_json::from_slice(&std::fs::read(path)?).map_err(|_| corrupt())
}
pub(crate) fn write_receipt(path: &Path, value: &serde_json::Value) -> Result<()> {
    if let Some(existing) = publish_receipt(path, value)? {
        if existing != *value {
            return Err(MediaError::new(
                "CACHE_CONFLICT",
                "immutable receipt differs",
            ));
        }
    }
    Ok(())
}

pub(crate) fn publish_receipt(
    path: &Path,
    value: &serde_json::Value,
) -> Result<Option<serde_json::Value>> {
    let _lock = lock_entry(path)?;
    match fs::symlink_metadata(path) {
        Ok(_) => return read_receipt(path).map(Some),
        Err(error) if error.kind() == io::ErrorKind::NotFound => (),
        Err(error) => return Err(error.into()),
    }
    // The JSON is the commit marker. A checksum without it belongs to an
    // interrupted writer. A committed pair is never rewritten.
    let sidecar = path.with_extension("json.sha256");
    match fs::remove_file(&sidecar) {
        Ok(()) => (),
        Err(error) if error.kind() == io::ErrorKind::NotFound => (),
        Err(error) => return Err(error.into()),
    }
    let bytes = serde_json::to_vec(value)?;
    let checksum = format!("sha256:{}", crate::digest(&bytes));
    atomic_write(&sidecar, checksum.as_bytes())?;
    atomic_write(path, &bytes)?;
    Ok(None)
}
/// Only remove regular content-addressed cache files; never follow a symlink.
pub fn prune(root: &ProjectRoot, namespace: &str, budget: u64) -> Result<u64> {
    if !matches!(
        namespace,
        ".mg-cache" | ".analysis" | ".proxies" | ".transcoded"
    ) {
        return Err(MediaError::new("INVALID_CACHE", "unknown cache namespace"));
    }
    let path = root
        .output(&format!("{namespace}/.sentinel"))?
        .parent()
        .unwrap()
        .to_path_buf();
    let mut files = Vec::new();
    let mut total = 0;
    for item in std::fs::read_dir(path)? {
        let item = item?;
        if !item.file_type()?.is_file() {
            continue;
        }
        let name = item.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let stem = name.split('.').next().unwrap_or("");
        if stem.len() != 64
            || !stem
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            continue;
        }
        let meta = item.metadata()?;
        total += meta.len();
        files.push((meta.modified()?, item.path(), meta.len()));
    }
    files.sort();
    let mut freed = 0;
    for (_, path, size) in files {
        if total <= budget {
            break;
        }
        std::fs::remove_file(path)?;
        total -= size;
        freed += size;
    }
    Ok(freed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receipt_reuse_preserves_computed_floating_point_metrics() {
        let directory =
            crate::temporary_sibling(&std::env::temp_dir().join("nle-receipt")).unwrap();
        fs::create_dir(&directory).unwrap();
        let path = directory.join("capture.json");
        // 36,769 units of horizontal RGB change over 1,600 opaque pixels.
        let mut bytes = Vec::new();
        for row in 0..40 {
            let mut red = 0;
            for column in 0..40 {
                if column > 0 {
                    let step = if row * 39 + column <= 889 { 24 } else { 23 };
                    red += if column % 2 == 1 { step } else { -step };
                }
                bytes.extend([red as u8, 0, 0, 255]);
            }
        }
        let frame = Frame::new(40, 40, bytes).unwrap();
        let visual = crate::analysis::analyze_frame(&frame);
        assert_eq!(
            visual["complexity"],
            serde_json::json!(0.030040032679738562)
        );
        write_receipt(&path, &visual).unwrap();
        let reused = write_receipt(&path, &visual);
        let actual = read_receipt(&path);
        fs::remove_dir_all(directory).unwrap();
        reused.unwrap();
        assert_eq!(actual.unwrap(), visual);
    }
}
