use crate::{cache, MediaError, RenderEngine, RenderSnapshot, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const SAMPLE_RATE: u32 = 48_000;
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceInterval {
    pub clip_id: String,
    pub start_micros: next_nle_contracts::I64Micros,
    pub end_micros: next_nle_contracts::I64Micros,
}
pub fn decode(
    engine: &RenderEngine,
    locator: &str,
    hash: &str,
    source_us: i64,
    duration_us: i64,
) -> Result<Vec<f32>> {
    if source_us < 0 || duration_us <= 0 || duration_us > 300_000_000 {
        return Err(MediaError::new(
            "RESOURCE_LIMIT",
            "audio decode range must be 0..300 seconds",
        ));
    }
    let path = engine.root.resolve(locator)?;
    if crate::hash_file(&path)? != hash {
        return Err(MediaError::new(
            "SOURCE_CHANGED",
            "audio source hash mismatch",
        ));
    }
    let key = crate::digest(format!("pcm-stereo-v1:{hash}:{source_us}:{duration_us}").as_bytes());
    let cached = engine.root.output(&format!(".analysis/{key}.pcm"))?;
    let bytes = if cached.exists() {
        std::fs::read(cached)?
    } else {
        let args = vec![
            "-ss".into(),
            crate::seconds(source_us).into(),
            "-protocol_whitelist".into(),
            "file,pipe".into(),
            "-i".into(),
            path.into(),
            "-t".into(),
            crate::seconds(duration_us).into(),
            "-vn".into(),
            "-ac".into(),
            "2".into(),
            "-ar".into(),
            SAMPLE_RATE.to_string().into(),
            "-f".into(),
            "f32le".into(),
            "pipe:1".into(),
        ];
        let bytes = engine.ffmpeg.run(&args, None, 128 * 1024 * 1024)?;
        cache::atomic_write(&cached, &bytes)?;
        bytes
    };
    if bytes.len() % 8 != 0 {
        return Err(MediaError::new(
            "INVALID_PCM",
            "incomplete stereo PCM samples",
        ));
    }
    let samples: Vec<f32> = bytes
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
        .collect();
    if samples.iter().any(|v| !v.is_finite()) {
        return Err(MediaError::new("INVALID_PCM", "nonfinite audio"));
    }
    Ok(samples)
}
fn sample_at(us: i64) -> usize {
    ((i128::from(us).max(0) * i128::from(SAMPLE_RATE)) / 1_000_000) as usize
}
pub fn duck_gain(
    time_us: i64,
    intervals: &[(i64, i64)],
    attenuation_db: f32,
    attack_us: i64,
    release_us: i64,
) -> f32 {
    let floor = 10f32.powf(attenuation_db.min(0.0) / 20.0);
    let mut amount = 0.0f32;
    for &(start, end) in intervals {
        let envelope = if time_us >= start && time_us < end {
            1.0
        } else if time_us < start && attack_us > 0 && time_us >= start.saturating_sub(attack_us) {
            1.0 - (start - time_us) as f32 / attack_us as f32
        } else if time_us >= end && release_us > 0 && time_us < end.saturating_add(release_us) {
            1.0 - (time_us - end) as f32 / release_us as f32
        } else {
            0.0
        };
        amount = amount.max(envelope);
    }
    1.0 - (1.0 - floor) * amount
}
pub fn mix_project(
    engine: &RenderEngine,
    snapshot: &RenderSnapshot,
    start_us: i64,
    end_us: i64,
    voice: &[VoiceInterval],
) -> Result<Vec<f32>> {
    if start_us < 0 || end_us <= start_us || end_us - start_us > 300_000_000 {
        return Err(MediaError::new(
            "RESOURCE_LIMIT",
            "mix range must be <=300 seconds",
        ));
    }
    let mut output = vec![0.0f32; sample_at(end_us - start_us) * 2];
    let mut intervals = Vec::new();
    let mut voice_ids = BTreeSet::new();
    for v in voice {
        let start = v.start_micros.as_i64();
        let end = v.end_micros.as_i64();
        if start < 0 || end < start {
            return Err(MediaError::new(
                "INVALID_VOICE_RANGE",
                "inverted voice interval",
            ));
        }
        intervals.push((start, end));
        voice_ids.insert(v.clip_id.as_str());
    }
    let mut add = |pcm: &[f32], at: i64, gain: f32, pan: f32, duck: bool| {
        let destination = sample_at((at - start_us).max(0));
        let skip = sample_at((start_us - at).max(0));
        for (i, pair) in pcm.chunks_exact(2).skip(skip).enumerate() {
            let sample = destination + i;
            if sample >= output.len() / 2 {
                break;
            }
            let us = start_us + (sample as i64 * 1_000_000 / i64::from(SAMPLE_RATE));
            let envelope = if duck {
                duck_gain(us, &intervals, -12.0, 20_000, 150_000)
            } else {
                1.0
            };
            output[sample * 2] += pair[0] * gain * envelope * (1.0 - pan.max(0.0));
            output[sample * 2 + 1] += pair[1] * gain * envelope * (1.0 + pan.min(0.0));
        }
    };
    for track in snapshot.project["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["muted"] != true)
    {
        for c in track["clips"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["type"] == "audio")
        {
            let at = nle_core::timeline::micros(&c["startMicros"])?;
            let duration = nle_core::timeline::micros(&c["durationMicros"])?;
            if at >= end_us || at + duration <= start_us {
                continue;
            }
            let asset = snapshot.project["assets"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["id"] == c["assetId"])
                .unwrap();
            let offset = (start_us - at).max(0);
            let length = (at + duration).min(end_us) - (at + offset);
            let pcm = decode(
                engine,
                asset["relativePath"].as_str().unwrap(),
                asset["contentHash"].as_str().unwrap(),
                nle_core::timeline::micros(&c["sourceInMicros"])? + offset,
                length,
            )?;
            add(
                &pcm,
                at + offset,
                10f32.powf(c["gainDb"].as_f64().unwrap() as f32 / 20.0),
                c["pan"].as_f64().unwrap_or(0.0) as f32,
                !voice_ids.contains(c["id"].as_str().unwrap()),
            );
        }
    }
    for c in snapshot.project["cueToSfx"].as_array().unwrap() {
        let at = nle_core::timeline::micros(&c["atMicros"])?;
        if at >= end_us {
            continue;
        }
        let asset = snapshot.project["assets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == c["sfxAssetId"])
            .unwrap();
        let offset = (start_us - at).max(0);
        let pcm = decode(
            engine,
            asset["relativePath"].as_str().unwrap(),
            asset["contentHash"].as_str().unwrap(),
            offset,
            end_us - (at + offset),
        )?;
        add(
            &pcm,
            at + offset,
            10f32.powf(c["gainDb"].as_f64().unwrap() as f32 / 20.0),
            0.0,
            false,
        );
    }
    for sample in &mut output {
        if !sample.is_finite() {
            return Err(MediaError::new("INVALID_GAIN", "mix overflow"));
        }
        *sample = sample.clamp(-1.0, 1.0);
    }
    Ok(output)
}
#[derive(Debug, Clone, Copy)]
pub enum CueSound {
    Click,
    Whoosh,
    Impact,
}
pub fn synthesize(kind: CueSound, duration_us: i64, seed: u32) -> Result<Vec<f32>> {
    if duration_us <= 0 || duration_us > 10_000_000 {
        return Err(MediaError::new(
            "INVALID_TIME",
            "procedural SFX duration must be <=10 seconds",
        ));
    }
    let count = sample_at(duration_us);
    let mut samples = Vec::with_capacity(count * 2);
    let mut state = seed;
    for i in 0..count {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = (state >> 16) as i32 - 32768;
        let triangle = (((i * 997) % 48000) as i32 - 24000).abs() * 2 - 24000;
        let signal = match kind {
            CueSound::Click => {
                if i < 480 {
                    noise
                } else {
                    0
                }
            }
            CueSound::Whoosh => noise,
            CueSound::Impact => (noise + triangle) / 2,
        };
        let sample = (i64::from(signal) * (count - i) as i64 / count as i64) as f32 / 65536.0;
        samples.extend([sample, sample]);
    }
    Ok(samples)
}
