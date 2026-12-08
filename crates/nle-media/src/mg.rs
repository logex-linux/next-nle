//! Canonical straight RGBA/sRGB cache supplied by Agent B; no motion rendering here.
use crate::{cache, Ffmpeg, Frame, MediaError, ProjectRoot, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{Read, Seek, SeekFrom, Write};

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
        crate::render::dimensions(&self.viewport)?;
        Ok(crate::digest(&serde_json::to_vec(self)?))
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
}
impl MgCache {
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
    key: MgKey,
    frames: impl IntoIterator<Item = Result<Frame>>,
) -> Result<MgCache> {
    let hash = key.hash()?;
    let raw = root.output(&format!(".mg-cache/{hash}.rgba"))?;
    let manifest = root.output(&format!(".mg-cache/{hash}.json"))?;
    let temp = crate::temporary_sibling(&raw)?;
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)?;
    let mut frame_hashes = Vec::new();
    let mut raw_bytes = 0u64;
    let written = (|| -> Result<()> {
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
            file.write_all(&frame.rgba)?;
            frame_hashes.push(frame.hash());
        }
        file.sync_all()?;
        Ok(())
    })();
    drop(file);
    if let Err(e) = written {
        std::fs::remove_file(&temp)?;
        return Err(e);
    }
    if frame_hashes.is_empty() {
        std::fs::remove_file(&temp)?;
        return Err(MediaError::new("INVALID_FRAME", "empty MG sequence"));
    }
    if manifest.exists() {
        let existing: MgCache = serde_json::from_slice(&std::fs::read(&manifest)?)?;
        std::fs::remove_file(&temp)?;
        if existing.frame_hashes != frame_hashes {
            return Err(MediaError::new(
                "NONDETERMINISTIC_MG",
                "same determinants produced different RGBA frames",
            ));
        }
        return Ok(existing);
    }
    if raw.exists() {
        std::fs::remove_file(&temp)?;
    } else {
        std::fs::rename(&temp, &raw)?;
    }
    let encoders = ffmpeg.encoders()?;
    let mut choices = Vec::new();
    if cfg!(target_os = "macos") && key.codec == "preferred" {
        if encoders.iter().any(|e| e == "hevc_videotoolbox") {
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
        let staged = crate::temporary_sibling(&encoded)?;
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
            raw.as_os_str().to_owned(),
            "-c:v".into(),
            codec.into(),
            "-pix_fmt".into(),
            pixfmt.into(),
            "-threads".into(),
            "2".into(),
        ];
        if codec == "hevc_videotoolbox" {
            args.extend(
                ["-allow_sw", "1", "-alpha_quality", "1"]
                    .iter()
                    .map(std::ffi::OsString::from),
            );
        }
        if codec == "prores_ks" {
            args.extend(["-profile:v", "4"].iter().map(std::ffi::OsString::from));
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
                if encoded.exists() {
                    std::fs::remove_file(&staged)?;
                } else {
                    std::fs::rename(&staged, &encoded)?;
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
                };
                cache::atomic_write(&manifest, &serde_json::to_vec(&result)?)?;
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
