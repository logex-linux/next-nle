//! Canonical straight RGBA/sRGB cache supplied by Agent B; no motion rendering here.
use crate::{cache, Ffmpeg, Frame, MediaError, ProjectRoot, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{Read, Seek, SeekFrom, Write};

// Epoch 3 binds admission evidence to the encoded artifact's content digest.
// Bump with the key version so pre-checksum manifests can never be reused.
const MG_CACHE_EPOCH: u32 = 3;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MgKey {
    pub shot_id: String,
    pub source_hash: String,
    pub props: Value,
    pub viewport: Value,
    pub seed: u32,
    pub handoff_in: Value,
    pub handoff_out: Value,
    pub codec: String,
    pub fps: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_micros: Option<next_nle_contracts::I64Micros>,
    /// v1.3 structured overrides. Omitted (and therefore absent from the key hash)
    /// for every legacy key, so pre-v1.3 cache bytes stay identical.
    #[serde(default, skip_serializing_if = "option_vec_is_empty")]
    pub overrides: Option<Vec<Value>>,
    /// v1.3 Web Scene identity: path plus scene/context/overrides digests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_scene: Option<Value>,
}

fn option_vec_is_empty(value: &Option<Vec<Value>>) -> bool {
    value.as_ref().map_or(true, Vec::is_empty)
}

fn clip_overrides(clip: &Value) -> Vec<Value> {
    clip.get("overrides")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn web_scene_matches(clip: &Value, key: &MgKey) -> bool {
    match (clip.get("webScene"), key.web_scene.as_ref()) {
        (None, None) => true,
        (Some(scene), Some(web)) => {
            let path_ok = scene
                .get("path")
                .and_then(Value::as_str)
                .is_some_and(|path| web.get("path").and_then(Value::as_str) == Some(path));
            let hashes = ["sha256", "contextHash", "overridesHash"]
                .iter()
                .all(|field| {
                    web.get(*field)
                        .and_then(Value::as_str)
                        .is_some_and(|value| !value.is_empty())
                });
            path_ok && hashes
        }
        _ => false,
    }
}
impl MgKey {
    pub fn hash(&self) -> Result<String> {
        if self.shot_id.is_empty()
            || self.source_hash.len() != 71
            || !self.source_hash.starts_with("sha256:")
            || !self.source_hash[7..]
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
            || !self.props.is_object()
            || !self.handoff_in.is_object()
            || !self.handoff_out.is_object()
        {
            return Err(MediaError::new(
                "INVALID_MG_KEY",
                "invalid render determinants",
            ));
        }
        nle_core::schema::contract(nle_core::schema::Contract::Project)
            .definition("CanvasSpec", &self.viewport)?;
        nle_core::schema::contract(nle_core::schema::Contract::Project)
            .definition("Rational", &self.fps)?;
        if self.fps["numerator"].as_i64().unwrap_or(0) <= 0
            || self.fps["denominator"].as_i64().unwrap_or(0) <= 0
        {
            return Err(MediaError::new(
                "INVALID_MG_KEY",
                "fps must be a positive i64 rational",
            ));
        }
        if self
            .duration_micros
            .as_ref()
            .is_some_and(|d| d.as_i64() <= 0)
            || !["preferred", "hevc-alpha", "prores4444", "ffv1", "lossless"]
                .contains(&self.codec.as_str())
        {
            return Err(MediaError::new(
                "INVALID_MG_KEY",
                "invalid duration/codec profile",
            ));
        }
        if self
            .overrides
            .as_ref()
            .is_some_and(|overrides| overrides.len() > 64)
        {
            return Err(MediaError::new(
                "INVALID_MG_KEY",
                "at most 64 structured overrides",
            ));
        }
        if let Some(scene) = &self.web_scene {
            let well_formed = scene.is_object()
                && scene["path"]
                    .as_str()
                    .is_some_and(|path| !path.is_empty() && path.ends_with(".html"));
            let digest = |field: &str| {
                scene[field].as_str().is_some_and(|value| {
                    value.len() == 71
                        && value.starts_with("sha256:")
                        && value[7..]
                            .bytes()
                            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
                })
            };
            if !well_formed
                || !digest("sha256")
                || !digest("contextHash")
                || !digest("overridesHash")
            {
                return Err(MediaError::new(
                    "INVALID_MG_KEY",
                    "invalid Web Scene identity",
                ));
            }
        }
        crate::render::dimensions(&self.viewport)?;
        let mut key = serde_json::to_value(self)?;
        if self.codec == "lossless" {
            key["codec"] = "ffv1".into();
        }
        Ok(crate::digest(&crate::canonical_json(
            &serde_json::json!({"version":MG_CACHE_EPOCH,"determinants":key}),
        )?))
    }
    /// Whether the v1.3 clip fields (structured overrides and Web Scene identity)
    /// of a live clip match this key. Legacy clips carry neither and match keys
    /// that carry neither, so old bindings keep their exact semantics.
    pub fn matches_clip_features(&self, clip: &Value) -> bool {
        let key_overrides = self.overrides.clone().unwrap_or_default();
        key_overrides == clip_overrides(clip) && web_scene_matches(clip, self)
    }
    pub fn sequence_duration(&self, count: u64) -> Result<i64> {
        if let Some(duration) = &self.duration_micros {
            return Ok(duration.as_i64());
        }
        if count == 0 || count > 100_000 {
            return Err(MediaError::new("INVALID_FRAME", "invalid MG frame count"));
        }
        let n = i128::from(
            self.fps["numerator"]
                .as_i64()
                .filter(|n| *n > 0)
                .ok_or_else(|| MediaError::new("INVALID_MG_KEY", "invalid fps"))?,
        );
        let d = i128::from(
            self.fps["denominator"]
                .as_i64()
                .filter(|n| *n > 0)
                .ok_or_else(|| MediaError::new("INVALID_MG_KEY", "invalid fps"))?,
        );
        i64::try_from((i128::from(count) * 1_000_000 * d + n - 1) / n)
            .map_err(|_| MediaError::new("INVALID_MG_KEY", "duration overflow"))
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MgCache {
    pub key: String,
    pub determinants: MgKey,
    pub frame_count: u64,
    pub relative_path: String,
    pub encoded_relative_path: String,
    pub encoded_codec: String,
    pub raw_bytes: u64,
    pub encoded_bytes: u64,
    pub frame_hashes: Vec<String>,
    pub fallbacks: Vec<Value>,
    #[serde(default)]
    pub codec_validation: Value,
}
impl MgCache {
    // Kept inside the existing validation object to preserve MgCache's public
    // construction API. Old codec-only metadata has neither field and is not
    // valid reuse evidence.
    fn encoded_sha256(&self) -> Option<&str> {
        self.codec_validation
            .get("encodedSha256")
            .and_then(Value::as_str)
    }
    fn verify_encoded(&self, root: &ProjectRoot) -> Result<()> {
        if self
            .codec_validation
            .get("cacheEpoch")
            .and_then(Value::as_u64)
            != Some(u64::from(MG_CACHE_EPOCH))
        {
            return Err(MediaError::new(
                "CACHE_CORRUPT",
                "MG cache epoch does not match integrity policy",
            ));
        }
        let expected = self.encoded_sha256().ok_or_else(|| {
            MediaError::new("CACHE_CORRUPT", "MG encoded content digest is missing")
        })?;
        let encoded = root.resolve(&self.encoded_relative_path)?;
        if std::fs::metadata(&encoded)?.len() != self.encoded_bytes
            || crate::hash_file(&encoded)? != expected
        {
            return Err(MediaError::new(
                "CACHE_CORRUPT",
                "MG encoded artifact size or content digest mismatch",
            ));
        }
        Ok(())
    }
    pub fn frame(&self, root: &ProjectRoot, index: u64) -> Result<Frame> {
        if index >= self.frame_count {
            return Err(MediaError::new(
                "INVALID_FRAME",
                "MG requested frame outside baked range",
            ));
        }
        let (width, height) = crate::render::dimensions(&self.determinants.viewport)?;
        let bytes = crate::render::frame_bytes(width, height)?;
        let mut file = std::fs::File::open(root.resolve(&self.relative_path)?)?;
        file.seek(SeekFrom::Start(
            index
                .checked_mul(bytes as u64)
                .ok_or_else(|| MediaError::new("INVALID_FRAME", "cache offset overflow"))?,
        ))?;
        let mut rgba = vec![0; bytes];
        file.read_exact(&mut rgba)?;
        let frame = Frame::new(width, height, rgba)?;
        if self.frame_hashes.get(index as usize) != Some(&frame.hash()) {
            return Err(MediaError::new(
                "CACHE_CORRUPT",
                "canonical MG frame digest mismatch",
            ));
        }
        Ok(frame)
    }
    pub fn matches_clip(&self, clip: &Value, canvas: &Value, fps: &Value) -> Result<()> {
        let d = &self.determinants;
        let handoff_in = clip.get("handoffIn").unwrap_or(&clip["handoff"]);
        if self.key != d.hash()?
            || clip["shotId"] != d.shot_id
            || clip["props"] != d.props
            || clip["seed"] != d.seed
            || handoff_in != &d.handoff_in
            || clip.get("handoffOut").is_some_and(|h| h != &d.handoff_out)
            || canvas != &d.viewport
            || fps != &d.fps
            || !d.matches_clip_features(clip)
            || nle_core::timeline::micros(&clip["durationMicros"])?
                != d.sequence_duration(self.frame_count)?
        {
            return Err(MediaError::new(
                "MG_CACHE_STALE",
                "cache determinants do not match immutable snapshot",
            ));
        }
        Ok(())
    }
}
pub fn bake_rgba(
    root: &ProjectRoot,
    ffmpeg: &Ffmpeg,
    key: MgKey,
    frames: impl IntoIterator<Item = Frame>,
) -> Result<MgCache> {
    bake_frames(root, ffmpeg, key, frames.into_iter().map(Ok))
}
pub fn bake_video(
    root: &ProjectRoot,
    ffmpeg: &Ffmpeg,
    key: MgKey,
    locator: &str,
) -> Result<MgCache> {
    let source_hash = crate::hash_file(&root.resolve(locator)?)?;
    let pts = ffmpeg.timestamps(root, locator)?;
    let engine = crate::RenderEngine::new(root.clone(), ffmpeg.clone(), 64 * 1024 * 1024);
    let (width, height) = crate::render::dimensions(&key.viewport)?;
    let frames = pts
        .into_iter()
        .map(|time| engine.decode_frame(locator, &source_hash, time, width, height));
    bake_frames(root, ffmpeg, key, frames)
}
pub fn bake_frames(
    root: &ProjectRoot,
    ffmpeg: &Ffmpeg,
    mut key: MgKey,
    frames: impl IntoIterator<Item = Result<Frame>>,
) -> Result<MgCache> {
    let hash = key.hash()?;
    let raw = root.output(&format!(".mg-cache/{hash}.rgba"))?;
    let manifest = root.output(&format!(".mg-cache/{hash}.json"))?;
    let reuse = key.duration_micros.is_some() && manifest.exists();
    let directory = crate::temporary_sibling(&raw)?;
    std::fs::create_dir(&directory)?;
    let staging = BakeStaging(directory);
    let temp = staging.0.join("frames.rgba");
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)?;
    let mut frame_hashes = Vec::new();
    let mut raw_bytes = 0u64;
    for frame in frames {
        let frame = frame?;
        if u64::from(frame.width) != key.viewport["width"].as_u64().unwrap()
            || u64::from(frame.height) != key.viewport["height"].as_u64().unwrap()
        {
            return Err(MediaError::new(
                "INVALID_FRAME",
                "MG dimensions differ from viewport",
            ));
        }
        raw_bytes += frame.rgba.len() as u64;
        if raw_bytes > 4 * 1024 * 1024 * 1024 || frame_hashes.len() >= 100_000 {
            return Err(MediaError::new(
                "RESOURCE_LIMIT",
                "MG bake exceeds 4 GiB/100000 frames",
            ));
        }
        if !reuse {
            file.write_all(&frame.rgba)?;
        }
        frame_hashes.push(frame.hash());
    }
    if !reuse {
        file.sync_all()?;
    }
    drop(file);
    if frame_hashes.is_empty() {
        return Err(MediaError::new("INVALID_FRAME", "empty MG sequence"));
    }
    let duration = key.sequence_duration(frame_hashes.len() as u64)?;
    key.duration_micros = Some(next_nle_contracts::I64Micros::from_i64(duration));
    let n = i128::from(key.fps["numerator"].as_i64().unwrap());
    let d = i128::from(key.fps["denominator"].as_i64().unwrap()) * 1_000_000;
    if i128::from(frame_hashes.len() as u64) < (i128::from(duration) * n + d - 1) / d {
        return Err(MediaError::new(
            "INVALID_FRAME",
            "MG sequence does not cover determinant duration",
        ));
    }
    let hash = key.hash()?;
    let raw = root.output(&format!(".mg-cache/{hash}.rgba"))?;
    let manifest = root.output(&format!(".mg-cache/{hash}.json"))?;
    let _lock = cache::lock_entry(&manifest)?;
    if manifest.try_exists()? {
        let existing = serde_json::from_slice::<MgCache>(&std::fs::read(&manifest)?)?;
        if existing.key != hash || existing.frame_hashes != frame_hashes {
            return Err(MediaError::new(
                "NONDETERMINISTIC_MG",
                "same determinants produced different RGBA frames",
            ));
        }
        if std::fs::metadata(root.resolve(&existing.relative_path)?)?.len() != existing.raw_bytes
            || std::fs::metadata(root.resolve(&existing.encoded_relative_path)?)?.len()
                != existing.encoded_bytes
        {
            return Err(MediaError::new(
                "CACHE_CORRUPT",
                "MG artifacts missing or truncated",
            ));
        }
        // Length equality cannot detect same-size corruption. Admission always
        // requires the content digest recorded after publication, while reuse
        // remains immutable: neither artifact nor manifest is rewritten here.
        existing.verify_encoded(root)?;
        return Ok(existing);
    }
    if reuse {
        return Err(MediaError::new(
            "CACHE_CORRUPT",
            "MG manifest disappeared during bake",
        ));
    }
    if raw.try_exists()? && crate::hash_file(&temp)? != crate::hash_file(&raw)? {
        return Err(MediaError::new(
            "NONDETERMINISTIC_MG",
            "same determinants produced different RGBA frames",
        ));
    }
    // Outer cumulative disk budget: account this sequence before any encode or
    // publish. Stale unprotected cache units are evicted oldest-first; when the
    // budget is still unreachable the bake fails closed here, and the staging
    // directory is removed by `BakeStaging` on the way out. The unit this bake
    // is about to publish stays protected, as does its staged copy (hidden).
    cache::enforce_cache_quota(root, raw_bytes, &[format!(".mg-cache/{hash}")])?;
    let encoders = ffmpeg.encoders()?;
    let mut choices = Vec::new();
    if ["preferred", "hevc-alpha", "prores4444"].contains(&key.codec.as_str()) {
        if key.codec != "prores4444" && encoders.iter().any(|e| e == "hevc_videotoolbox") {
            let help = ffmpeg.run(
                &["-h".into(), "encoder=hevc_videotoolbox".into()],
                None,
                1024 * 1024,
            )?;
            if String::from_utf8(help)
                .map_err(|_| MediaError::new("INVALID_UTF8", "encoder help"))?
                .contains("alpha_quality")
            {
                choices.push(("hevc_videotoolbox", "bgra", "mov"));
            }
        }
        if encoders.iter().any(|e| e == "prores_ks") {
            choices.push(("prores_ks", "yuva444p10le", "mov"));
        }
    }
    choices.extend(
        [("ffv1", "bgra", "mkv"), ("qtrle", "argb", "mov")]
            .into_iter()
            .filter(|(c, _, _)| encoders.iter().any(|e| e == c)),
    );
    let mut fallbacks = Vec::new();
    for (codec, pixfmt, extension) in choices {
        let encoded = root.output(&format!(".mg-cache/{hash}.{extension}"))?;
        let staged = staging.0.join(format!("encoded.{extension}"));
        let mut args = vec![
            "-n".into(),
            "-f".into(),
            "rawvideo".into(),
            "-pixel_format".into(),
            "rgba".into(),
            "-video_size".into(),
            format!("{}x{}", key.viewport["width"], key.viewport["height"]).into(),
            "-framerate".into(),
            format!("{}/{}", key.fps["numerator"], key.fps["denominator"]).into(),
            "-i".into(),
            temp.as_os_str().to_owned(),
            "-c:v".into(),
            codec.into(),
            "-pix_fmt".into(),
            pixfmt.into(),
            "-threads".into(),
            "2".into(),
        ];
        if codec == "hevc_videotoolbox" {
            args.extend(
                [
                    "-allow_sw",
                    if key.codec == "hevc-alpha" { "1" } else { "0" },
                    "-alpha_quality",
                    "1",
                    "-b:v",
                    "64M",
                    "-tag:v",
                    "hvc1",
                ]
                .iter()
                .map(std::ffi::OsString::from),
            );
        }
        if codec == "prores_ks" {
            args.extend(
                [
                    "-profile:v",
                    "4",
                    "-vf",
                    "scale=out_color_matrix=bt709:out_range=tv",
                ]
                .iter()
                .map(std::ffi::OsString::from),
            );
        }
        args.extend(
            [
                "-color_primaries",
                "bt709",
                "-color_trc",
                "iec61966-2-1",
                "-colorspace",
                "bt709",
            ]
            .iter()
            .map(std::ffi::OsString::from),
        );
        args.push(staged.as_os_str().to_owned());
        match ffmpeg.run(&args, None, 1024) {
            Ok(_) => {
                let validation = if codec == "hevc_videotoolbox" || codec == "prores_ks" {
                    match verify_alpha(ffmpeg, &key, &temp, &staged, frame_hashes.len() as u64) {
                        Ok(metrics) => metrics,
                        Err(error) => {
                            std::fs::remove_file(&staged)?;
                            fallbacks.push(serde_json::json!({"codec":codec,"error":error}));
                            continue;
                        }
                    }
                } else {
                    serde_json::json!({"method":"lossless-codec-reference","codec":codec,"roundtrip":"covered-by-external-tools-regression"})
                };
                let mut published = PendingBakeFiles::default();
                if !raw.try_exists()? {
                    published.publish(&temp, &raw)?;
                }
                // Without a manifest this slot has never been admitted. Replace only
                // a regular orphan under the per-key lock, after verifying the raw
                // frames and the newly staged encode.
                match std::fs::symlink_metadata(&encoded) {
                    Ok(metadata) if metadata.is_file() => std::fs::remove_file(&encoded)?,
                    Ok(_) => {
                        return Err(MediaError::new(
                            "IO",
                            "MG encode slot is not a regular file",
                        ))
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                    Err(error) => return Err(error.into()),
                }
                published.publish(&staged, &encoded)?;
                let mut validation = validation;
                let integrity = serde_json::json!({
                    "cacheEpoch": MG_CACHE_EPOCH,
                    "encodedSha256": crate::hash_file(&encoded)?,
                });
                for (field, value) in integrity.as_object().unwrap() {
                    validation[field] = value.clone();
                }
                let result = MgCache {
                    key: hash.clone(),
                    determinants: key,
                    frame_count: frame_hashes.len() as u64,
                    relative_path: format!(".mg-cache/{hash}.rgba"),
                    encoded_relative_path: format!(".mg-cache/{hash}.{extension}"),
                    encoded_codec: codec.into(),
                    raw_bytes,
                    encoded_bytes: std::fs::metadata(&encoded)?.len(),
                    frame_hashes,
                    fallbacks,
                    codec_validation: validation,
                };
                let commit = cache::atomic_write(&manifest, &serde_json::to_vec(&result)?);
                // A cleanup error does not undo a visible manifest.
                if !matches!(&commit, Err(error) if error.code != "CACHE_CLEANUP_FAILED") {
                    published.0.clear();
                }
                commit?;
                return Ok(result);
            }
            Err(e) => {
                if staged.exists() {
                    std::fs::remove_file(&staged)?;
                }
                fallbacks.push(serde_json::to_value(e)?);
            }
        }
    }
    Err(MediaError::new(
        "NO_ALPHA_ENCODER",
        serde_json::to_string(&fallbacks)?,
    ))
}

struct BakeStaging(std::path::PathBuf);
impl Drop for BakeStaging {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct PendingBakeFiles(Vec<std::path::PathBuf>);
impl PendingBakeFiles {
    fn publish(&mut self, staged: &std::path::Path, path: &std::path::Path) -> Result<()> {
        cache::publish_new(staged, path)?;
        self.0.push(path.to_owned());
        Ok(())
    }
}
impl Drop for PendingBakeFiles {
    fn drop(&mut self) {
        // The manifest is the admission record. Roll back only files this bake published.
        for path in &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn verify_alpha(
    ffmpeg: &Ffmpeg,
    key: &MgKey,
    raw: &std::path::Path,
    encoded: &std::path::Path,
    count: u64,
) -> Result<Value> {
    let samples: std::collections::BTreeSet<_> = [0, count / 2, count - 1].into_iter().collect();
    let select = samples
        .iter()
        .map(|n| format!("eq(n,{n})"))
        .collect::<Vec<_>>()
        .join("+");
    let decoded = crate::temporary_sibling(&raw.with_extension("verification.rgba"))?;
    let result = (|| {
        // Hardware HEVC decode drops the auxiliary alpha layer; native software decode preserves it.
        ffmpeg.run(
            &[
                "-n".into(),
                "-protocol_whitelist".into(),
                "file,pipe".into(),
                "-i".into(),
                encoded.as_os_str().to_owned(),
                "-vf".into(),
                format!("select='{select}',scale=in_color_matrix=bt709:in_range=tv:out_range=pc")
                    .into(),
                "-fps_mode".into(),
                "passthrough".into(),
                "-pix_fmt".into(),
                "rgba".into(),
                "-f".into(),
                "rawvideo".into(),
                decoded.as_os_str().to_owned(),
            ],
            None,
            1024,
        )?;
        let (w, h) = crate::render::dimensions(&key.viewport)?;
        let bytes = crate::render::frame_bytes(w, h)?;
        if std::fs::metadata(&decoded)?.len() != samples.len() as u64 * bytes as u64 {
            return Err(MediaError::new(
                "ALPHA_VALIDATION_FAILED",
                "decoded sample count differs",
            ));
        }
        let mut input = std::fs::File::open(raw)?;
        let mut output = std::fs::File::open(&decoded)?;
        let mut metrics = Vec::new();
        for n in samples {
            input.seek(SeekFrom::Start(n * bytes as u64))?;
            let mut a = vec![0; bytes];
            let mut b = vec![0; bytes];
            input.read_exact(&mut a)?;
            output.read_exact(&mut b)?;
            let metric =
                crate::consistency::compare(&Frame::new(w, h, a)?, &Frame::new(w, h, b)?, 8)?;
            if metric.rgb_mae > 2.0
                || metric.alpha_mae > 1.0
                || metric.max_alpha_error > 4
                || metric.black_composite_mae > 2.0
                || metric.white_composite_mae > 2.0
                || metric.transparent_pixels != metric.transparent_pixels_preserved
            {
                return Err(MediaError::new(
                    "ALPHA_VALIDATION_FAILED",
                    serde_json::to_string(&metric)?,
                ));
            }
            metrics.push(serde_json::json!({"frame":n,"metrics":metric}));
        }
        Ok(
            serde_json::json!({"status":"pass","method":"first-middle-last-real-RGBA-roundtrip","decode":"software-alpha-bt709-tv-to-full","samples":metrics,"rgbMaeLimit":2,"alphaMaeLimit":1,"blackAndWhiteCompositeMaeLimit":2,"hardwarePolicy":if key.codec == "preferred" {"required-for-hevc-alpha"} else {"software-allowed"}}),
        )
    })();
    if decoded.exists() {
        std::fs::remove_file(decoded)?;
    }
    result
}
