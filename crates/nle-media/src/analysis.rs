//! Deterministic local heuristics. Saliency is not a semantic/person detector.
use crate::{cache, Frame, MediaError, RenderEngine, RenderSnapshot, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct WhisperConfig {
    pub executable: PathBuf,
    pub model: PathBuf,
}
pub fn transcribe_local(
    engine: &RenderEngine,
    locator: &str,
    config: &WhisperConfig,
) -> Result<Value> {
    if !config.executable.is_file() || !config.model.is_file() {
        return Err(MediaError::new(
            "WHISPER_UNAVAILABLE",
            "configure an installed whisper.cpp CLI and local model",
        ));
    }
    let input = engine.root.resolve(locator)?;
    let source = crate::hash_file(&input)?;
    let model = crate::hash_file(&config.model)?;
    let binary = crate::hash_file(&config.executable)?;
    let hash = crate::digest(format!("whisper-words-v1:{source}:{model}:{binary}").as_bytes());
    let cache = engine
        .root
        .output(&format!(".analysis/{hash}.words.json"))?;
    if cache.exists() {
        return Ok(serde_json::from_slice(&std::fs::read(cache)?)?);
    }
    let wav = engine.root.output(&format!(".analysis/.tmp-{hash}.wav"))?;
    let base = engine
        .root
        .output(&format!(".analysis/.tmp-{hash}-whisper"))?;
    let result = (|| {
        engine.ffmpeg.run(
            &[
                "-n".into(),
                "-protocol_whitelist".into(),
                "file,pipe".into(),
                "-i".into(),
                input.into(),
                "-vn".into(),
                "-ar".into(),
                "16000".into(),
                "-ac".into(),
                "1".into(),
                "-c:a".into(),
                "pcm_s16le".into(),
                wav.as_os_str().to_owned(),
            ],
            None,
            1024,
        )?;
        engine.ffmpeg.run_executable(
            &config.executable,
            &[
                "-m".into(),
                config.model.as_os_str().to_owned(),
                "-f".into(),
                wav.as_os_str().to_owned(),
                "-ojf".into(),
                "-of".into(),
                base.as_os_str().to_owned(),
                "-ml".into(),
                "1".into(),
            ],
            None,
            16 * 1024 * 1024,
        )?;
        let raw: Value = serde_json::from_slice(&std::fs::read(base.with_extension("json"))?)?;
        let segments = raw["transcription"].as_array().ok_or_else(|| {
            MediaError::new(
                "WHISPER_OUTPUT_INVALID",
                "expected whisper.cpp transcription array",
            )
        })?;
        let mut words = Vec::new();
        for segment in segments {
            let text = segment["text"]
                .as_str()
                .ok_or_else(|| MediaError::new("WHISPER_OUTPUT_INVALID", "word text missing"))?
                .trim();
            let start = segment["offsets"]["from"]
                .as_i64()
                .and_then(|n| n.checked_mul(1000))
                .ok_or_else(|| {
                    MediaError::new("WHISPER_OUTPUT_INVALID", "word start milliseconds missing")
                })?;
            let end = segment["offsets"]["to"]
                .as_i64()
                .and_then(|n| n.checked_mul(1000))
                .ok_or_else(|| {
                    MediaError::new("WHISPER_OUTPUT_INVALID", "word end milliseconds missing")
                })?;
            if start < 0 || end < start {
                return Err(MediaError::new(
                    "WHISPER_OUTPUT_INVALID",
                    "inverted word interval",
                ));
            }
            if !text.is_empty() {
                words.push(json!({"text":text,"startMicros":start.to_string(),"endMicros":end.to_string()}));
            }
        }
        let result = json!({"sourceHash":source,"modelHash":model,"engineHash":binary,"words":words,"determinism":"model-and-backend-dependent","provider":"local-whisper.cpp"});
        cache::atomic_write(&cache, &serde_json::to_vec(&result)?)?;
        Ok(result)
    })();
    for path in [&wav, &base.with_extension("json")] {
        if path.exists() {
            std::fs::remove_file(path)?;
        }
    }
    result
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioAnalysisConfig {
    pub sample_rate: u32,
    pub silence_db: f64,
    pub min_silence_micros: next_nle_contracts::I64Micros,
    pub hop_samples: usize,
}
impl Default for AudioAnalysisConfig {
    fn default() -> Self {
        Self {
            sample_rate: 48_000,
            silence_db: -45.0,
            min_silence_micros: next_nle_contracts::I64Micros::from_i64(100_000),
            hop_samples: 480,
        }
    }
}
pub fn analyze_pcm(stereo: &[f32], config: &AudioAnalysisConfig) -> Result<Value> {
    if config.sample_rate == 0
        || config.hop_samples == 0
        || !config.silence_db.is_finite()
        || stereo.len() % 2 != 0
        || stereo.iter().any(|s| !s.is_finite())
    {
        return Err(MediaError::new("INVALID_ANALYSIS", "invalid PCM/config"));
    }
    let count = stereo.len() / 2;
    let micros =
        |s: usize| ((s as u128 * 1_000_000 / u128::from(config.sample_rate)) as u64).to_string();
    let mut envelopes = Vec::new();
    let mut energy = 0.0f64;
    let mut peak = 0.0f64;
    for chunk in stereo.chunks(config.hop_samples * 2) {
        let e = chunk.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>();
        energy += e;
        for sample in chunk {
            peak = peak.max(f64::from(*sample).abs());
        }
        envelopes.push((e / chunk.len() as f64).sqrt());
    }
    let threshold = 10f64.powf(config.silence_db / 20.0);
    let mut silence = Vec::new();
    let mut start = None;
    for (i, rms) in envelopes
        .iter()
        .copied()
        .chain(std::iter::once(1.0))
        .enumerate()
    {
        if rms < threshold && start.is_none() {
            start = Some(i * config.hop_samples);
        }
        if rms >= threshold {
            if let Some(s) = start.take() {
                let end = (i * config.hop_samples).min(count);
                if (end - s) as u128 * 1_000_000 / u128::from(config.sample_rate)
                    >= config.min_silence_micros.as_i64().max(0) as u128
                {
                    silence.push(json!({"startMicros":micros(s),"endMicros":micros(end)}));
                }
            }
        }
    }
    let flux: Vec<f64> = envelopes
        .windows(2)
        .map(|w| (w[1] - w[0]).max(0.0))
        .collect();
    let mean = flux.iter().sum::<f64>() / flux.len().max(1) as f64;
    let mut beats = Vec::new();
    let mut last = 0usize;
    for i in 1..flux.len().saturating_sub(1) {
        if flux[i] > mean * 3.0
            && flux[i] > 0.01
            && flux[i] >= flux[i - 1]
            && flux[i] > flux[i + 1]
            && (beats.is_empty()
                || i - last >= config.sample_rate as usize / (config.hop_samples * 10).max(1))
        {
            beats.push(json!({"atMicros":micros((i+1)*config.hop_samples),"confidence":(flux[i]/(mean*6.0+0.001)).min(1.0)}));
            last = i;
        }
    }
    let db = |v: f64| if v > 0.0 { 20.0 * v.log10() } else { -120.0 };
    Ok(
        json!({"algorithm":"energy-flux-v1","durationMicros":micros(count),"rmsDbFs":db((energy/stereo.len().max(1) as f64).sqrt()),"peakDbFs":db(peak),"silence":silence,"beats":beats,"voiceDetection":"not-performed"}),
    )
}
pub fn analyze_frame(frame: &Frame) -> Value {
    let mut colors: BTreeMap<u16, (u64, [u64; 3])> = BTreeMap::new();
    let mut complexity = 0u64;
    let mut count = 0u64;
    let mut uniform = 0u64;
    let mut bounds = (frame.width, frame.height, 0, 0);
    for y in 0..frame.height {
        for x in 0..frame.width {
            let i = ((y * frame.width + x) * 4) as usize;
            let c = &frame.rgba[i..i + 4];
            if c[3] == 0 {
                continue;
            }
            let key =
                (u16::from(c[0] >> 4) << 8) | (u16::from(c[1] >> 4) << 4) | u16::from(c[2] >> 4);
            let b = colors.entry(key).or_insert((0, [0; 3]));
            b.0 += 1;
            for (sum, &channel) in b.1.iter_mut().zip(c) {
                *sum += u64::from(channel);
            }
            let gradient = if x > 0 {
                (0..3)
                    .map(|k| c[k].abs_diff(frame.rgba[i - 4 + k]) as u64)
                    .sum::<u64>()
            } else {
                0
            };
            complexity += gradient;
            count += 1;
            if gradient < 12 {
                uniform += 1;
            } else {
                bounds.0 = bounds.0.min(x);
                bounds.1 = bounds.1.min(y);
                bounds.2 = bounds.2.max(x + 1);
                bounds.3 = bounds.3.max(y + 1);
            }
        }
    }
    let mut palette: Vec<_> = colors.into_values().collect();
    palette.sort_by_key(|p| std::cmp::Reverse(p.0));
    let palette:Vec<Value>=palette.into_iter().take(5).map(|(n,c)|json!({"color":format!("#{:02x}{:02x}{:02x}",c[0]/n,c[1]/n,c[2]/n),"coverage":n as f64/count.max(1) as f64})).collect();
    let bbox = if bounds.2 > bounds.0 && bounds.3 > bounds.1 {
        json!({"x":f64::from(bounds.0)/f64::from(frame.width),"y":f64::from(bounds.1)/f64::from(frame.height),"width":f64::from(bounds.2-bounds.0)/f64::from(frame.width),"height":f64::from(bounds.3-bounds.1)/f64::from(frame.height)})
    } else {
        Value::Null
    };
    json!({"algorithm":"rgba-edge-saliency-v1","rgbaHash":frame.hash(),"palette":palette,"complexity":complexity as f64/(count.max(1) as f64*765.0),"uniformAreaRatio":uniform as f64/count.max(1) as f64,"salientRegion":{"bbox":bbox,"confidence":if count>0{0.35}else{0.0},"semanticClass":null},"subjectDetection":"heuristic-not-semantic"})
}
impl RenderEngine {
    pub fn scene_cuts(&self, locator: &str, hash: &str, threshold: u8) -> Result<Value> {
        if threshold > 100 {
            return Err(MediaError::new(
                "INVALID_CONFIG",
                "scene threshold must be 0..100",
            ));
        }
        let input = self.root.resolve(locator)?;
        if crate::hash_file(&input)? != hash {
            return Err(MediaError::new(
                "SOURCE_CHANGED",
                "scene source hash mismatch",
            ));
        }
        let key = crate::digest(format!("scdet-v1:{hash}:{threshold}").as_bytes());
        let path = self.root.output(&format!(".analysis/{key}.cuts.json"))?;
        if path.exists() {
            return Ok(serde_json::from_slice(&std::fs::read(path)?)?);
        }
        let args = vec![
            "-protocol_whitelist".into(),
            "file,pipe".into(),
            "-i".into(),
            input.into(),
            "-an".into(),
            "-vf".into(),
            format!("scdet=threshold={threshold},metadata=print:file=-").into(),
            "-f".into(),
            "null".into(),
            "-".into(),
        ];
        let bytes = self.ffmpeg.run(&args, None, 16 * 1024 * 1024)?;
        let text = String::from_utf8(bytes)
            .map_err(|_| MediaError::new("INVALID_UTF8", "scene metadata"))?;
        let cuts: Vec<_> = text
            .lines()
            .filter_map(|line| line.strip_prefix("lavfi.scd.time="))
            .map(|time| {
                crate::parse_seconds(time)
                    .map(|t| json!({"atMicros":t.to_string(),"algorithm":"ffmpeg-scdet"}))
            })
            .collect::<Result<_>>()?;
        let result = json!({"sourceHash":hash,"threshold":threshold,"cuts":cuts});
        cache::atomic_write(&path, &serde_json::to_vec(&result)?)?;
        Ok(result)
    }
    pub fn loudness_lufs(&self, locator: &str) -> Result<Value> {
        let input = self.root.resolve(locator)?;
        let args = vec![
            "-protocol_whitelist".into(),
            "file,pipe".into(),
            "-i".into(),
            input.into(),
            "-vn".into(),
            "-af".into(),
            "ebur128=metadata=1,ametadata=print:file=-".into(),
            "-f".into(),
            "null".into(),
            "-".into(),
        ];
        let data = self.ffmpeg.run(&args, None, 16 * 1024 * 1024)?;
        let text = String::from_utf8(data)
            .map_err(|_| MediaError::new("INVALID_UTF8", "loudness metadata"))?;
        let integrated = text
            .lines()
            .filter_map(|line| line.strip_prefix("lavfi.r128.I="))
            .next_back()
            .and_then(|n| n.parse::<f64>().ok())
            .ok_or_else(|| MediaError::new("ANALYSIS_FAILED", "no integrated LUFS measurement"))?;
        Ok(json!({"integratedLufs":integrated,"algorithm":"ffmpeg-ebur128"}))
    }
    pub fn contact_sheet(
        &self,
        snapshot: &RenderSnapshot,
        times: &[i64],
        columns: u32,
        locator: &str,
    ) -> Result<Value> {
        if times.is_empty() || times.len() > 64 || columns == 0 || columns > 8 {
            return Err(MediaError::new(
                "RESOURCE_LIMIT",
                "contact sheet supports 1..64 frames, 1..8 columns",
            ));
        }
        let tw = 192u32;
        let th = (u64::from(tw) * snapshot.canvas["height"].as_u64().unwrap()
            / snapshot.canvas["width"].as_u64().unwrap())
        .clamp(1, 384) as u32;
        let width = tw * columns;
        let height = (th + 16) * (times.len() as u32).div_ceil(columns);
        let mut pixels = vec![0; crate::render::frame_bytes(width, height)?];
        const DIGITS: [[u8; 5]; 10] = [
            [7, 5, 5, 5, 7],
            [2, 6, 2, 2, 7],
            [7, 1, 7, 4, 7],
            [7, 1, 7, 1, 7],
            [5, 5, 7, 1, 1],
            [7, 4, 7, 1, 7],
            [7, 4, 7, 5, 7],
            [7, 1, 1, 1, 1],
            [7, 5, 7, 5, 7],
            [7, 5, 7, 1, 7],
        ];
        for (i, &time) in times.iter().enumerate() {
            let frame = self.render_frame(snapshot, time)?;
            let x = i as u32 % columns * tw;
            let y = i as u32 / columns * (th + 16);
            for ty in 0..th {
                for tx in 0..tw {
                    let si = (((ty * frame.height / th) * frame.width + tx * frame.width / tw) * 4)
                        as usize;
                    let di = (((y + ty) * width + x + tx) * 4) as usize;
                    pixels[di..di + 4].copy_from_slice(&frame.rgba[si..si + 4]);
                }
            }
            for (digit, c) in time.to_string().bytes().enumerate() {
                if !c.is_ascii_digit() {
                    continue;
                }
                for (row, &bits) in DIGITS[(c - b'0') as usize].iter().enumerate() {
                    for col in 0..3 {
                        if bits & (1 << (2 - col)) != 0 {
                            let di = (((y + th + 4 + row as u32) * width
                                + x
                                + 4
                                + digit as u32 * 4
                                + col)
                                * 4) as usize;
                            if di + 4 <= pixels.len() {
                                pixels[di..di + 4].copy_from_slice(&[255, 255, 255, 255]);
                            }
                        }
                    }
                }
            }
        }
        let frame = Frame::new(width, height, pixels)?;
        let png = self.write_png(&frame, locator)?;
        let sidecar = self.root.output(&format!("{locator}.json"))?;
        let result = json!({"artifact":png,"timebase":"microsecond","timesMicros":times.iter().map(i64::to_string).collect::<Vec<_>>(),"revision":snapshot.project["revision"]});
        cache::atomic_write(&sidecar, &serde_json::to_vec(&result)?)?;
        Ok(result)
    }

    pub fn analyze_composite(&self, snapshot: &RenderSnapshot, time_us: i64) -> Result<Value> {
        let frame = self.render_frame(snapshot, time_us)?;
        let source_hashes: Vec<_> = snapshot.project["assets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["contentHash"].clone())
            .collect();
        let key = crate::digest(&serde_json::to_vec(
            &json!({"algorithm":1,"sources":source_hashes,"frame":frame.hash(),"timeMicros":time_us.to_string()}),
        )?);
        let path = self.root.output(&format!(".analysis/{key}.frame.json"))?;
        if path.try_exists()? {
            // The payload file is content addressed by the immutable input; its checksum
            // sidecar makes a tampered or truncated measurement corruption, not a measurement.
            let sidecar = path.with_extension("json.sha256");
            if sidecar.try_exists()? {
                return cache::read_receipt(&path);
            }
            // Pre-sidecar (M2) caches remain readable: recompute the deterministic measurement
            // and adopt the legacy bytes only when they match, then establish the sidecar.
            let bytes = std::fs::read(&path)?;
            let legacy: Value = serde_json::from_slice(&bytes).map_err(|_| {
                MediaError::new("CACHE_CORRUPT", "invalid legacy analysis cache receipt")
            })?;
            let fresh = analyze_frame(&frame);
            if legacy != fresh {
                return Err(MediaError::new(
                    "CACHE_CORRUPT",
                    "legacy analysis cache does not match the recomputed measurement",
                ));
            }
            let checksum = format!("sha256:{}", crate::digest(&bytes));
            cache::atomic_write(&sidecar, checksum.as_bytes())?;
            return Ok(fresh);
        }
        let result = analyze_frame(&frame);
        if let Some(winner) = cache::publish_receipt(&path, &result)? {
            return Ok(winner);
        }
        Ok(result)
    }
    pub fn analyze_audio(
        &self,
        locator: &str,
        hash: &str,
        duration_us: i64,
        config: &AudioAnalysisConfig,
    ) -> Result<Value> {
        let pcm = crate::audio::decode(self, locator, hash, 0, duration_us)?;
        if config.sample_rate != 48_000 {
            return Err(MediaError::new(
                "INVALID_CONFIG",
                "analysis PCM is resampled to 48000 Hz",
            ));
        }
        let key = crate::digest(&serde_json::to_vec(
            &json!({"sourceHash":hash,"durationMicros":duration_us.to_string(),"config":config}),
        )?);
        let path = self.root.output(&format!(".analysis/{key}.audio.json"))?;
        if path.exists() {
            return Ok(serde_json::from_slice(&std::fs::read(path)?)?);
        }
        let result = analyze_pcm(&pcm, config)?;
        cache::atomic_write(&path, &serde_json::to_vec(&result)?)?;
        Ok(result)
    }
}
