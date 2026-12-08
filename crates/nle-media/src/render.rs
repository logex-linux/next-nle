use crate::{cache::FrameCache, Ffmpeg, MediaError, ProjectRoot, Result};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::sync::{Arc, Mutex};

pub fn composite(output: &mut [u8], width: u32, height: u32, source: &Frame, x: u32, y: u32) {
    for sy in 0..source.height.min(height.saturating_sub(y)) {
        for sx in 0..source.width.min(width.saturating_sub(x)) {
            let si = ((sy * source.width + sx) * 4) as usize;
            let di = (((y + sy) * width + x + sx) * 4) as usize;
            let s = &source.rgba[si..si + 4];
            let d = &mut output[di..di + 4];
            let a = u32::from(s[3]);
            let da = u32::from(d[3]);
            if a == 0 {
                continue;
            }
            if a == 255 || da == 0 {
                d.copy_from_slice(s);
                continue;
            }
            let alpha = a * 255 + da * (255 - a);
            for c in 0..3 {
                d[c] = ((u32::from(s[c]) * a * 255 + u32::from(d[c]) * da * (255 - a) + alpha / 2)
                    / alpha) as u8;
            }
            d[3] = ((alpha + 127) / 255) as u8;
        }
    }
}

#[derive(Debug, Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}
impl Frame {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self> {
        let bytes = frame_bytes(width, height)?;
        if rgba.len() != bytes {
            return Err(MediaError::new(
                "INVALID_FRAME",
                "RGBA frame length mismatch",
            ));
        }
        Ok(Self {
            width,
            height,
            rgba: rgba.into(),
        })
    }
    pub fn hash(&self) -> String {
        format!("sha256:{}", crate::digest(&self.rgba))
    }
}
pub fn dimensions(canvas: &Value) -> Result<(u32, u32)> {
    let value = |key: &str| {
        canvas[key]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| MediaError::new("INVALID_CANVAS", "canvas dimensions must fit u32"))
    };
    let (width, height) = (value("width")?, value("height")?);
    frame_bytes(width, height)?;
    Ok((width, height))
}
pub fn frame_bytes(width: u32, height: u32) -> Result<usize> {
    let n = u64::from(width) * u64::from(height) * 4;
    if width == 0 || height == 0 || width > 8192 || height > 8192 || n > 128 * 1024 * 1024 {
        return Err(MediaError::new(
            "RESOURCE_LIMIT",
            "frame must be nonempty and <=128 MiB",
        ));
    }
    Ok(n as usize)
}
#[derive(Clone)]
pub struct RenderSnapshot {
    pub project: nle_core::Snapshot,
    pub canvas: Value,
    pub mg: BTreeMap<String, crate::mg::MgCache>,
}
struct SourceIndex {
    pts: Arc<Vec<i64>>,
    len: u64,
    modified: std::time::SystemTime,
}
pub struct RenderEngine {
    pub root: ProjectRoot,
    pub ffmpeg: Ffmpeg,
    cache: Mutex<FrameCache>,
    decoder: Mutex<crate::stream::DecoderPool>,
    indices: Mutex<BTreeMap<String, SourceIndex>>,
    mg: Mutex<BTreeMap<String, crate::mg::MgCache>>,
}
impl RenderEngine {
    pub fn new(root: ProjectRoot, ffmpeg: Ffmpeg, budget: usize) -> Self {
        Self {
            root,
            ffmpeg,
            cache: Mutex::new(FrameCache::new(budget)),
            decoder: Mutex::new(crate::stream::DecoderPool::new(
                2,
                std::time::Duration::from_secs(30),
            )),
            indices: Mutex::new(BTreeMap::new()),
            mg: Mutex::new(BTreeMap::new()),
        }
    }
    pub fn cache_stats(&self) -> crate::cache::CacheStats {
        self.cache.lock().unwrap().stats()
    }
    pub fn resource_stats(&self) -> Value {
        let p = self.decoder.lock().unwrap();
        json!({"cache":self.cache_stats(),"decoderSessions":p.sessions(),"decoderSessionPeak":p.peak,"decoderRestarts":p.restarts,"decodedFrames":p.frames,"jobProcessPeak":self.ffmpeg.peak_processes(),"decoderQueueFramesPerSession":2,"decoderSessionLimit":2})
    }
    pub fn bind_mg(&self, clip_id: String, cache: crate::mg::MgCache) {
        self.mg.lock().unwrap().insert(clip_id, cache);
    }
    pub fn snapshot(
        &self,
        project: nle_core::Snapshot,
        canvas_id: Option<&str>,
    ) -> Result<RenderSnapshot> {
        nle_core::timeline::validate_project(&project)?;
        let canvas = project["canvases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| canvas_id.map_or(true, |id| c["id"] == id))
            .ok_or_else(|| MediaError::new("NOT_FOUND", "canvas missing"))?
            .clone();
        dimensions(&canvas)?;
        Ok(RenderSnapshot {
            project,
            canvas,
            mg: self.mg.lock().unwrap().clone(),
        })
    }
    pub fn decode_frame(
        &self,
        locator: &str,
        source_hash: &str,
        time_us: i64,
        width: u32,
        height: u32,
    ) -> Result<Frame> {
        let path = self.root.resolve(locator)?;
        let metadata = std::fs::metadata(&path)?;
        let index_key = format!("{locator}:{source_hash}");
        let pts = {
            let mut indices = self.indices.lock().unwrap();
            if let Some(p) = indices.get(&index_key) {
                if p.len != metadata.len() || p.modified != metadata.modified()? {
                    return Err(MediaError::new(
                        "SOURCE_CHANGED",
                        "immutable snapshot source was modified",
                    ));
                }
                p.pts.clone()
            } else {
                if crate::hash_file(&path)? != source_hash {
                    return Err(MediaError::new(
                        "SOURCE_CHANGED",
                        "source content hash mismatch",
                    ));
                }
                let p = Arc::new(self.ffmpeg.timestamps(&self.root, locator)?);
                if p.len() * 8 > 32 * 1024 * 1024 {
                    return Err(MediaError::new(
                        "RESOURCE_LIMIT",
                        "source PTS index exceeds 32 MiB",
                    ));
                }
                if indices.len() >= 64
                    || indices.values().map(|v| v.pts.len() * 8).sum::<usize>() + p.len() * 8
                        > 32 * 1024 * 1024
                {
                    indices.clear();
                }
                indices.insert(
                    index_key,
                    SourceIndex {
                        pts: p.clone(),
                        len: metadata.len(),
                        modified: metadata.modified()?,
                    },
                );
                p
            }
        };
        let index = pts
            .partition_point(|p| *p <= time_us)
            .checked_sub(1)
            .ok_or_else(|| {
                MediaError::new("SOURCE_GAP", "no displayed source frame at requested time")
            })?;
        let key = format!("{source_hash}:{}:{width}:{height}", pts[index]);
        if let Some(frame) = self.cache.lock().unwrap().get(&key) {
            return Ok(frame);
        }
        let frame = self
            .decoder
            .lock()
            .unwrap()
            .get(crate::stream::DecodeRequest {
                key: &format!("{source_hash}:{width}:{height}"),
                executable: &self.ffmpeg.executable,
                input: &path,
                index,
                pts: &pts,
                width,
                height,
            })?;
        self.cache.lock().unwrap().insert(key, frame.clone());
        Ok(frame)
    }
    /// One entry for playback, inspection and export; no UI/motion reimplementation.
    pub fn render_frame(&self, snapshot: &RenderSnapshot, time_us: i64) -> Result<Frame> {
        if time_us < 0 {
            return Err(MediaError::new(
                "INVALID_TIME",
                "negative timeline render time",
            ));
        }
        let (width, height) = dimensions(&snapshot.canvas)?;
        let mut output = vec![0u8; frame_bytes(width, height)?];
        for track in snapshot.project["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["muted"] != true)
        {
            for clip in track["clips"].as_array().unwrap() {
                let start = nle_core::timeline::micros(&clip["startMicros"])?;
                let duration = nle_core::timeline::micros(&clip["durationMicros"])?;
                if time_us < start || time_us >= start + duration {
                    continue;
                }
                match clip["type"].as_str().unwrap(){
                    "footage"=>{
                        let asset=snapshot.project["assets"].as_array().unwrap().iter().find(|a|a["id"]==clip["assetId"]).unwrap();
                        let rate=&clip["playbackRate"];let source=i128::from(nle_core::timeline::micros(&clip["sourceInMicros"])?)+i128::from(time_us-start)*i128::from(rate["numerator"].as_i64().unwrap())/i128::from(rate["denominator"].as_i64().unwrap());
                        let source=i64::try_from(source).map_err(|_|MediaError::new("INVALID_TIME","source overflow"))?;
                        let rect=clip.get("transform");let rw=rect.map_or(width,|r|(r["width"].as_f64().unwrap()*f64::from(width)).round() as u32);let rh=rect.map_or(height,|r|(r["height"].as_f64().unwrap()*f64::from(height)).round() as u32);
                        if rw==0||rh==0{continue;}
                        let frame=self.decode_frame(asset["relativePath"].as_str().unwrap(),asset["contentHash"].as_str().unwrap(),source,rw,rh)?;
                        let x=rect.map_or(0,|r|(r["x"].as_f64().unwrap()*f64::from(width)).round() as u32);let y=rect.map_or(0,|r|(r["y"].as_f64().unwrap()*f64::from(height)).round() as u32);composite(&mut output,width,height,&frame,x,y);
                    }
                    "mg"=>{
                        let cache=snapshot.mg.get(clip["id"].as_str().unwrap()).ok_or_else(||MediaError::new("MG_CACHE_MISSING","B must bake and bind deterministic RGBA output before rendering"))?;
                        cache.matches_clip(clip,&snapshot.canvas,&snapshot.project["timebase"]["fps"])?;
                        let fps=&snapshot.project["timebase"]["fps"];let index=(i128::from(time_us-start)*i128::from(fps["numerator"].as_i64().unwrap())/(1_000_000*i128::from(fps["denominator"].as_i64().unwrap()))) as u64;
                        let frame=cache.frame(&self.root,index)?;composite(&mut output,width,height,&frame,0,0);
                    }
                    "audio"=>{}
                    "overlay" if clip["enabled"]==false=>{}
                    "subtitle"=>return Err(MediaError::new("SUBTITLE_RENDERER_REQUIRED","v1 has no approved subtitle rasterization/style contract; supply B raster output")),
                    "overlay"=>return Err(MediaError::new("OVERLAY_EVALUATION_REQUIRED","evaluate variant explicitly before rendering overlay")),
                    _=>{}
                }
            }
        }
        Frame::new(width, height, output)
    }
    pub fn export_lossless(
        &self,
        snapshot: &RenderSnapshot,
        locator: &str,
        start_us: i64,
        end_us: i64,
    ) -> Result<Value> {
        self.export_lossless_with_voice(snapshot, locator, start_us, end_us, &[])
    }
    pub fn export_lossless_with_voice(
        &self,
        snapshot: &RenderSnapshot,
        locator: &str,
        start_us: i64,
        end_us: i64,
        voice: &[crate::audio::VoiceInterval],
    ) -> Result<Value> {
        self.export_with_progress(snapshot, locator, start_us, end_us, voice, |_, _, _| {})
    }
    pub fn export_with_progress(
        &self,
        snapshot: &RenderSnapshot,
        locator: &str,
        start_us: i64,
        end_us: i64,
        voice: &[crate::audio::VoiceInterval],
        progress: impl Fn(&str, u64, u64),
    ) -> Result<Value> {
        if start_us < 0 || end_us <= start_us || !locator.ends_with(".mkv") {
            return Err(MediaError::new(
                "INVALID_EXPORT",
                "lossless export requires positive range and .mkv destination",
            ));
        }
        let output = self.root.output(locator)?;
        if output.exists() {
            return Err(MediaError::new(
                "OUTPUT_EXISTS",
                "export never overwrites user output",
            ));
        }
        let fps = &snapshot.project["timebase"]["fps"];
        let n = i128::from(fps["numerator"].as_i64().unwrap());
        let d = i128::from(fps["denominator"].as_i64().unwrap());
        let count = ((i128::from(end_us - start_us - 1) * n) / (1_000_000 * d) + 1) as u64;
        let (width, height) = dimensions(&snapshot.canvas)?;
        let bytes = frame_bytes(width, height)?;
        if count > 100_000
            || count
                .checked_mul(bytes as u64)
                .map_or(true, |v| v > 8 * 1024 * 1024 * 1024)
        {
            return Err(MediaError::new(
                "RESOURCE_LIMIT",
                "reference export raw spool exceeds 8 GiB/100000 frames",
            ));
        }
        progress("render", 0, count);
        let raw = crate::temporary_sibling(&output.with_extension("rgba"))?;
        let audio = raw.with_extension("f32le");
        let staged = raw.with_extension("mkv");
        let result = (|| {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&raw)?;
            let mut hashes = Vec::new();
            for k in 0..count {
                let at = start_us
                    + i64::try_from((i128::from(k) * 1_000_000 * d + n - 1) / n)
                        .map_err(|_| MediaError::new("INVALID_TIME", "export time overflow"))?;
                let frame = self.render_frame(snapshot, at)?;
                file.write_all(&frame.rgba)?;
                hashes.push(frame.hash());
                progress("render", k + 1, count);
            }
            file.sync_all()?;
            drop(file);
            progress("mixAudio", count, count);
            let pcm = crate::audio::mix_project(self, snapshot, start_us, end_us, voice)?;
            let mut sound = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&audio)?;
            for sample in pcm {
                sound.write_all(&sample.to_le_bytes())?;
            }
            drop(sound);
            let args = vec![
                "-n".into(),
                "-f".into(),
                "rawvideo".into(),
                "-pixel_format".into(),
                "rgba".into(),
                "-video_size".into(),
                format!("{}x{}", snapshot.canvas["width"], snapshot.canvas["height"]).into(),
                "-framerate".into(),
                format!("{}/{}", fps["numerator"], fps["denominator"]).into(),
                "-i".into(),
                raw.as_os_str().to_owned(),
                "-f".into(),
                "f32le".into(),
                "-ar".into(),
                "48000".into(),
                "-ac".into(),
                "2".into(),
                "-i".into(),
                audio.as_os_str().to_owned(),
                "-c:v".into(),
                "ffv1".into(),
                "-pix_fmt".into(),
                "bgra".into(),
                "-c:a".into(),
                "pcm_f32le".into(),
                "-threads".into(),
                "2".into(),
                "-color_primaries".into(),
                "bt709".into(),
                "-color_trc".into(),
                "iec61966-2-1".into(),
                staged.as_os_str().to_owned(),
            ];
            progress("encode", count, count);
            self.ffmpeg.run(&args, None, 1024)?;
            std::fs::hard_link(&staged, &output).map_err(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    MediaError::new("OUTPUT_EXISTS", "destination appeared during export")
                } else {
                    MediaError::from(e)
                }
            })?;
            progress("complete", count, count);
            Ok(
                json!({"relativePath":locator,"frameCount":count,"frameHashes":hashes,"contentHash":crate::hash_file(&output)?,"revision":snapshot.project["revision"],"pipeline":"preview-frame-export-shared","codec":"ffv1","colorSpace":"sRGB","referenceSpoolBytes":count*bytes as u64}),
            )
        })();
        for path in [&raw, &audio, &staged] {
            if path.exists() {
                std::fs::remove_file(path)?;
            }
        }
        result
    }
    pub fn write_png(&self, frame: &Frame, locator: &str) -> Result<Value> {
        let path = self.root.output(locator)?;
        if path.exists() {
            return Err(MediaError::new("OUTPUT_EXISTS", "PNG destination exists"));
        }
        let args = vec![
            "-n".into(),
            "-f".into(),
            "rawvideo".into(),
            "-pixel_format".into(),
            "rgba".into(),
            "-video_size".into(),
            format!("{}x{}", frame.width, frame.height).into(),
            "-i".into(),
            "pipe:0".into(),
            "-frames:v".into(),
            "1".into(),
            path.as_os_str().to_owned(),
        ];
        self.ffmpeg.run(&args, Some(frame.rgba.to_vec()), 1024)?;
        Ok(
            json!({"relativePath":locator,"sha256":crate::hash_file(&path)?,"rgbaHash":frame.hash(),"width":frame.width,"height":frame.height}),
        )
    }
}
