//! File-backed EBML audio preparation for bounded exports.
//!
//! Matroska seeks can discard audio packets before an indexed video keyframe.
//! Standalone sampled decode therefore keeps FFmpeg's accurate output seek for
//! EBML, but an export must not repeat that prefix decode for every mix chunk.
//! This module decodes each relevant EBML source window once into a temporary
//! f32le file and serves later mix chunks by exact sample offset.

use crate::audio::{self, SAMPLE_RATE};
use crate::{hash_file, MediaError, RenderEngine, RenderSnapshot, Result};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub(crate) const PREPARED_PCM_LIMIT_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const PCM_FRAME_BYTES: u64 = 8;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct WindowSpec {
    locator: String,
    source_hash: String,
    source_us: i64,
    duration_us: i64,
    allow_eof: bool,
}

struct PreparedWindow {
    spec: WindowSpec,
    sample_frames: u64,
    path: PathBuf,
}

pub(crate) struct AudioPreparation {
    directory: Option<PathBuf>,
    windows: Vec<PreparedWindow>,
    bytes: u64,
    prepared_chunk_reads: AtomicU64,
    pcm_bytes_read: AtomicU64,
    direct_source_decodes: AtomicU64,
}

impl Drop for AudioPreparation {
    fn drop(&mut self) {
        if let Some(directory) = self.directory.take() {
            if let Err(error) = fs::remove_dir_all(directory) {
                eprintln!("audio preparation cleanup failed: {error}");
            }
        }
    }
}

impl AudioPreparation {
    pub(crate) fn prepare(
        engine: &RenderEngine,
        snapshot: &RenderSnapshot,
        range: std::ops::Range<i64>,
        temporary_base: &Path,
        disk_budget: u64,
    ) -> Result<Self> {
        let specs = relevant_windows(engine, snapshot, range.start, range.end)?;
        let mut classifications = BTreeMap::new();
        let mut windows = Vec::new();
        let mut bytes = 0u64;

        // Classify and validate every source, and account for the complete
        // physical spool, before creating the first temporary PCM file.
        for spec in specs {
            let source = engine.root.resolve(&spec.locator)?;
            audio::regular_source(&source)?;
            let classification_key = (spec.locator.clone(), spec.source_hash.clone());
            let ebml = if let Some(ebml) = classifications.get(&classification_key) {
                *ebml
            } else {
                if hash_file(&source)? != spec.source_hash {
                    return Err(MediaError::new(
                        "SOURCE_CHANGED",
                        "audio source hash mismatch",
                    ));
                }
                let ebml = audio::is_ebml(&source)?;
                classifications.insert(classification_key, ebml);
                ebml
            };
            if !ebml {
                continue;
            }
            let sample_frames = u64::try_from(audio::sample_at(spec.duration_us))
                .map_err(|_| MediaError::new("RESOURCE_LIMIT", "audio sample count overflow"))?;
            if sample_frames == 0 {
                continue;
            }
            let window_bytes = sample_frames.checked_mul(PCM_FRAME_BYTES).ok_or_else(|| {
                MediaError::new("RESOURCE_LIMIT", "prepared audio byte count overflow")
            })?;
            bytes = bytes.checked_add(window_bytes).ok_or_else(|| {
                MediaError::new("RESOURCE_LIMIT", "prepared audio byte count overflow")
            })?;
            if bytes > PREPARED_PCM_LIMIT_BYTES {
                return Err(MediaError::new(
                    "RESOURCE_LIMIT",
                    format!(
                        "prepared audio PCM exceeds {} GiB disk budget",
                        PREPARED_PCM_LIMIT_BYTES / (1024 * 1024 * 1024)
                    ),
                ));
            }
            if bytes > disk_budget {
                return Err(MediaError::new(
                    "RESOURCE_LIMIT",
                    "insufficient disk space for prepared PCM",
                ));
            }
            windows.push((spec, source, sample_frames, window_bytes));
        }

        let directory = if windows.is_empty() {
            None
        } else {
            Some(create_temporary_directory(temporary_base)?)
        };
        let mut preparation = Self {
            directory,
            windows: Vec::with_capacity(windows.len()),
            bytes: 0,
            prepared_chunk_reads: AtomicU64::new(0),
            pcm_bytes_read: AtomicU64::new(0),
            direct_source_decodes: AtomicU64::new(0),
        };
        if windows.is_empty() {
            return Ok(preparation);
        }
        let directory = preparation
            .directory
            .as_ref()
            .expect("nonempty prepared windows have a temporary directory");
        for (index, (spec, source, sample_frames, window_bytes)) in windows.into_iter().enumerate()
        {
            let path = directory.join(format!("{index:06}.f32le"));
            let sample_frames = prepare_window(
                &engine.ffmpeg,
                &source,
                &spec,
                &path,
                sample_frames,
                window_bytes,
                engine.ffmpeg.process_timeout(),
            )?;
            if hash_file(&source)? != spec.source_hash {
                return Err(MediaError::new(
                    "SOURCE_CHANGED",
                    "audio source changed during preparation",
                ));
            }
            preparation.windows.push(PreparedWindow {
                spec,
                sample_frames,
                path,
            });
            preparation.bytes = preparation
                .bytes
                .checked_add(sample_frames * PCM_FRAME_BYTES)
                .ok_or_else(|| {
                    MediaError::new("RESOURCE_LIMIT", "prepared audio byte count overflow")
                })?;
        }
        Ok(preparation)
    }

    pub(crate) fn decode(
        &self,
        engine: &RenderEngine,
        locator: &str,
        source_hash: &str,
        slice: audio::AudioSlice,
    ) -> Result<Vec<f32>> {
        let audio::AudioSlice {
            anchor_us,
            source_us,
            duration_us,
            allow_eof,
        } = slice;
        if let Some(window) = self.windows.iter().find(|window| {
            window.spec.locator == locator
                && window.spec.source_hash == source_hash
                && window.spec.source_us == anchor_us
                && window.spec.allow_eof == allow_eof
                && (allow_eof
                    || audio::sample_at(source_us - window.spec.source_us)
                        + audio::sample_at(duration_us)
                        <= window.sample_frames as usize)
        }) {
            self.prepared_chunk_reads.fetch_add(1, Ordering::Relaxed);
            let pcm = window.read(source_us, duration_us)?;
            let pcm_bytes = u64::try_from(pcm.len())
                .ok()
                .and_then(|len| len.checked_mul(4))
                .ok_or_else(|| {
                    MediaError::new("RESOURCE_LIMIT", "prepared audio byte count overflow")
                })?;
            self.pcm_bytes_read.fetch_add(pcm_bytes, Ordering::Relaxed);
            return Ok(pcm);
        }

        let source = engine.root.resolve(locator)?;
        if audio::is_ebml(&source)? {
            if hash_file(&source)? != source_hash {
                return Err(MediaError::new(
                    "SOURCE_CHANGED",
                    "audio source hash mismatch",
                ));
            }
            let probe = engine.ffmpeg.probe(&engine.root, locator)?;
            let duration = nle_core::timeline::micros(&probe["durationMicros"])?;
            if source_us >= duration.saturating_add(1_000_000) {
                return Ok(Vec::new());
            }
            if audio::sample_at(duration_us) == 0 {
                return Ok(Vec::new());
            }
            return Err(MediaError::new(
                "INTERNAL",
                "EBML audio mix range was not prepared",
            ));
        }
        self.direct_source_decodes.fetch_add(1, Ordering::Relaxed);
        audio::decode_for_export(engine, locator, source_hash, source_us, duration_us)
    }

    pub(crate) fn receipt(&self) -> Value {
        json!({
            "preparationCount": self.windows.len(),
            "bytes": self.bytes,
            "diskLimitBytes": PREPARED_PCM_LIMIT_BYTES,
            "seekPolicy": {"ebml":"output-seek-once","nonEbml":"input-seek"},
            "preparedChunkReads": self.prepared_chunk_reads.load(Ordering::Relaxed),
            "pcmBytesRead": self.pcm_bytes_read.load(Ordering::Relaxed),
            "directSourceDecodes": self.direct_source_decodes.load(Ordering::Relaxed)
        })
    }

    pub(crate) fn cleanup(mut self) -> Result<()> {
        if let Some(directory) = &self.directory {
            if directory.exists() {
                fs::remove_dir_all(directory)?;
            }
        }
        self.directory = None;
        Ok(())
    }
}

impl PreparedWindow {
    fn read(&self, source_us: i64, duration_us: i64) -> Result<Vec<f32>> {
        if duration_us <= 0 || duration_us > audio::EXPORT_CHUNK_MICROS {
            return Err(MediaError::new(
                "RESOURCE_LIMIT",
                "prepared audio reads are limited to positive 30-second chunks",
            ));
        }
        let offset_us = source_us
            .checked_sub(self.spec.source_us)
            .ok_or_else(|| MediaError::new("INTERNAL", "prepared audio offset underflow"))?;
        let offset_frames = u64::try_from(audio::sample_at(offset_us))
            .map_err(|_| MediaError::new("RESOURCE_LIMIT", "audio sample offset overflow"))?;
        let mut sample_frames = u64::try_from(audio::sample_at(duration_us))
            .map_err(|_| MediaError::new("RESOURCE_LIMIT", "audio sample count overflow"))?;
        if self.spec.allow_eof && offset_frames >= self.sample_frames {
            return Ok(Vec::new());
        }
        if self.spec.allow_eof {
            sample_frames = sample_frames.min(self.sample_frames.saturating_sub(offset_frames));
        }
        let end_frame = offset_frames.checked_add(sample_frames).ok_or_else(|| {
            MediaError::new("RESOURCE_LIMIT", "prepared audio sample range overflow")
        })?;
        if end_frame > self.sample_frames {
            return Err(MediaError::new(
                "INVALID_PCM",
                "prepared audio range is incomplete",
            ));
        }
        let expected_bytes = self
            .sample_frames
            .checked_mul(PCM_FRAME_BYTES)
            .ok_or_else(|| {
                MediaError::new("RESOURCE_LIMIT", "prepared audio byte count overflow")
            })?;
        if fs::metadata(&self.path)?.len() != expected_bytes {
            return Err(MediaError::new(
                "INVALID_PCM",
                "prepared audio file length changed",
            ));
        }
        let byte_offset = offset_frames.checked_mul(PCM_FRAME_BYTES).ok_or_else(|| {
            MediaError::new("RESOURCE_LIMIT", "prepared audio byte offset overflow")
        })?;
        let byte_len = sample_frames.checked_mul(PCM_FRAME_BYTES).ok_or_else(|| {
            MediaError::new("RESOURCE_LIMIT", "prepared audio byte count overflow")
        })?;
        let byte_len = usize::try_from(byte_len)
            .map_err(|_| MediaError::new("RESOURCE_LIMIT", "prepared audio chunk too large"))?;
        let mut file = File::open(&self.path)?;
        file.seek(SeekFrom::Start(byte_offset))?;
        let mut bytes = vec![0u8; byte_len];
        file.read_exact(&mut bytes).map_err(|error| {
            if error.kind() == std::io::ErrorKind::UnexpectedEof {
                MediaError::new("INVALID_PCM", "prepared audio file was truncated")
            } else {
                error.into()
            }
        })?;
        let mut pcm = Vec::with_capacity(byte_len / 4);
        for sample in bytes.chunks_exact(4) {
            let sample = f32::from_le_bytes(sample.try_into().unwrap());
            if !sample.is_finite() {
                return Err(MediaError::new("INVALID_PCM", "nonfinite prepared audio"));
            }
            pcm.push(sample);
        }
        Ok(pcm)
    }
}

fn relevant_windows(
    engine: &RenderEngine,
    snapshot: &RenderSnapshot,
    start_us: i64,
    end_us: i64,
) -> Result<Vec<WindowSpec>> {
    let mut windows = BTreeSet::new();
    for track in snapshot.project["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|track| track["muted"] != true)
    {
        for clip in track["clips"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|clip| clip["type"] == "audio")
        {
            let at = nle_core::timeline::micros(&clip["startMicros"])?;
            let duration = nle_core::timeline::micros(&clip["durationMicros"])?;
            let clip_end = at
                .checked_add(duration)
                .ok_or_else(|| MediaError::new("INVALID_TIME", "audio clip time overflow"))?;
            if at >= end_us || clip_end <= start_us {
                continue;
            }
            let offset = (start_us - at).max(0);
            let timeline_start = at
                .checked_add(offset)
                .ok_or_else(|| MediaError::new("INVALID_TIME", "audio clip time overflow"))?;
            let length = clip_end.min(end_us) - timeline_start;
            if length <= 0 {
                continue;
            }
            let source_us = nle_core::timeline::micros(&clip["sourceInMicros"])?
                .checked_add(offset)
                .ok_or_else(|| MediaError::new("INVALID_TIME", "audio source time overflow"))?;
            let asset = snapshot.project["assets"]
                .as_array()
                .unwrap()
                .iter()
                .find(|asset| asset["id"] == clip["assetId"])
                .ok_or_else(|| MediaError::new("NOT_FOUND", "audio asset missing"))?;
            windows.insert(WindowSpec {
                locator: asset["relativePath"].as_str().unwrap().to_owned(),
                source_hash: asset["contentHash"].as_str().unwrap().to_owned(),
                source_us,
                duration_us: length,
                allow_eof: false,
            });
        }
    }
    for cue in snapshot.cue_sfx.iter() {
        let at = nle_core::timeline::micros(&cue["atMicros"])?;
        if at >= end_us {
            continue;
        }
        let offset = (start_us - at).max(0);
        let timeline_start = at
            .checked_add(offset)
            .ok_or_else(|| MediaError::new("INVALID_TIME", "cue time overflow"))?;
        let length = end_us - timeline_start;
        if length <= 0 {
            continue;
        }
        let asset = snapshot.project["assets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|asset| asset["id"] == cue["sfxAssetId"])
            .ok_or_else(|| MediaError::new("NOT_FOUND", "cue SFX asset missing"))?;
        let locator = asset["relativePath"].as_str().unwrap();
        let source = engine.root.resolve(locator)?;
        let length = if audio::is_ebml(&source)? {
            let probe = engine.ffmpeg.probe(&engine.root, locator)?;
            let source_duration = nle_core::timeline::micros(&probe["durationMicros"])?;
            // Probe timestamps may be rounded; decode through natural SFX EOF,
            // but never reserve the entire remaining programme for a short cue.
            length.min(
                source_duration
                    .saturating_add(1_000_000)
                    .saturating_sub(offset),
            )
        } else {
            length
        };
        if length <= 0 {
            continue;
        }
        windows.insert(WindowSpec {
            locator: locator.to_owned(),
            source_hash: asset["contentHash"].as_str().unwrap().to_owned(),
            source_us: offset,
            duration_us: length,
            allow_eof: true,
        });
    }
    Ok(windows.into_iter().collect())
}

fn prepare_window(
    ffmpeg: &crate::Ffmpeg,
    source: &Path,
    spec: &WindowSpec,
    output: &Path,
    sample_frames: u64,
    expected_bytes: u64,
    timeout: Duration,
) -> Result<u64> {
    let args: Vec<OsString> = vec![
        "-n".into(),
        "-xerror".into(),
        "-protocol_whitelist".into(),
        "file,pipe".into(),
        "-i".into(),
        source.as_os_str().to_owned(),
        // EBML output seek is required for bitexact sampled decode. It happens
        // once per relevant source window, never once per 30-second mix chunk.
        "-ss".into(),
        crate::seconds(spec.source_us).into(),
        "-t".into(),
        crate::seconds(audio::micros_at(sample_frames as usize)).into(),
        "-vn".into(),
        "-ac".into(),
        "2".into(),
        "-ar".into(),
        SAMPLE_RATE.to_string().into(),
        "-f".into(),
        "f32le".into(),
        output.as_os_str().to_owned(),
    ];
    ffmpeg
        .with_timeout(timeout)
        .run_file(&args, expected_bytes, |_| Ok(()))?;
    validate_prepared_file(output, sample_frames, spec.allow_eof)
}

fn validate_prepared_file(path: &Path, sample_frames: u64, allow_eof: bool) -> Result<u64> {
    let expected_bytes = sample_frames
        .checked_mul(PCM_FRAME_BYTES)
        .ok_or_else(|| MediaError::new("RESOURCE_LIMIT", "prepared audio byte count overflow"))?;
    let metadata = fs::metadata(path)?;
    if !metadata.is_file()
        || metadata.len() > expected_bytes
        || metadata.len() % PCM_FRAME_BYTES != 0
        || (!allow_eof && metadata.len() != expected_bytes)
    {
        return Err(MediaError::new(
            "INVALID_PCM",
            format!(
                "prepared audio length mismatch: expected {expected_bytes} bytes, found {}",
                metadata.len()
            ),
        ));
    }
    let mut file = File::open(path)?;
    let mut remaining = metadata.len();
    let mut buffer = [0u8; 64 * 1024];
    while remaining > 0 {
        let count = usize::try_from(remaining.min(buffer.len() as u64))
            .map_err(|_| MediaError::new("RESOURCE_LIMIT", "prepared audio chunk too large"))?;
        file.read_exact(&mut buffer[..count]).map_err(|error| {
            if error.kind() == std::io::ErrorKind::UnexpectedEof {
                MediaError::new("INVALID_PCM", "prepared audio file was truncated")
            } else {
                error.into()
            }
        })?;
        for sample in buffer[..count].chunks_exact(4) {
            if !f32::from_le_bytes(sample.try_into().unwrap()).is_finite() {
                return Err(MediaError::new("INVALID_PCM", "nonfinite prepared audio"));
            }
        }
        remaining -= count as u64;
    }
    let mut extra = [0u8; 1];
    if file.read(&mut extra)? != 0 {
        return Err(MediaError::new(
            "INVALID_PCM",
            "prepared audio contains trailing samples",
        ));
    }
    Ok(metadata.len() / PCM_FRAME_BYTES)
}

pub(crate) fn create_temporary_directory(base: &Path) -> Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    for _ in 0..128 {
        let candidate = crate::temporary_sibling(base)?;
        match fs::DirBuilder::new().mode(0o700).create(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Err(MediaError::new(
        "RESOURCE_LIMIT",
        "could not allocate a unique audio preparation directory",
    ))
}
