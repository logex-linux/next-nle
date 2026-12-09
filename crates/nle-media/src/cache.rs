use crate::{Frame, MediaError, ProjectRoot, Result};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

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
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    static ID: AtomicU64 = AtomicU64::new(0);
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| MediaError::new("INVALID_UTF8", "cache filename"))?;
    let temp = path.with_file_name(format!(
        ".tmp-{}-{}-{name}",
        std::process::id(),
        ID.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        if path.exists() {
            if std::fs::read(path)? != bytes {
                return Err(MediaError::new(
                    "CACHE_CONFLICT",
                    "immutable cache key has different bytes",
                ));
            }
            std::fs::remove_file(&temp)?;
        } else {
            std::fs::rename(&temp, path)?;
        }
        Ok(())
    })();
    if result.is_err() && temp.exists() {
        std::fs::remove_file(&temp)?;
    }
    result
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
    let bytes = serde_json::to_vec(value)?;
    let checksum = format!("sha256:{}", crate::digest(&bytes));
    atomic_write(&path.with_extension("json.sha256"), checksum.as_bytes())?;
    atomic_write(path, &bytes)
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
