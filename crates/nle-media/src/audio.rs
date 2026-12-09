use crate::{cache, MediaError, RenderEngine, RenderSnapshot, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::File;
use std::io::Read;
use std::path::Path;

#[cfg(test)]
#[path = "audio_tests.rs"]
mod tests;

pub const SAMPLE_RATE: u32 = 48_000;
pub const EXPORT_CHUNK_MICROS: i64 = 30_000_000;

pub(crate) struct AudioSlice {
    pub anchor_us: i64,
    pub source_us: i64,
    pub duration_us: i64,
    pub allow_eof: bool,
}

pub fn mix_project_chunks(
    engine: &RenderEngine,
    snapshot: &RenderSnapshot,
    start_us: i64,
    end_us: i64,
    voice: &[VoiceInterval],
    consume: impl FnMut(&[f32]) -> Result<()>,
) -> Result<()> {
    mix_project_chunks_using(
        engine,
        snapshot,
        start_us,
        end_us,
        voice,
        |locator, hash, slice| decode(engine, locator, hash, slice.source_us, slice.duration_us),
        consume,
    )
}

pub(crate) fn mix_project_chunks_prepared(
    engine: &RenderEngine,
    snapshot: &RenderSnapshot,
    start_us: i64,
    end_us: i64,
    voice: &[VoiceInterval],
    preparation: &crate::audio_export::AudioPreparation,
    consume: impl FnMut(&[f32]) -> Result<()>,
) -> Result<()> {
    mix_project_chunks_using(
        engine,
        snapshot,
        start_us,
        end_us,
        voice,
        |locator, hash, slice| preparation.decode(engine, locator, hash, slice),
        consume,
    )
}

fn mix_project_chunks_using(
    engine: &RenderEngine,
    snapshot: &RenderSnapshot,
    start_us: i64,
    end_us: i64,
    voice: &[VoiceInterval],
    mut decode_audio: impl FnMut(&str, &str, AudioSlice) -> Result<Vec<f32>>,
    mut consume: impl FnMut(&[f32]) -> Result<()>,
) -> Result<()> {
    engine
        .ffmpeg
        .export_limits()
        .validate_duration(start_us, end_us)?;
    let mut at = start_us;
    while at < end_us {
        let next = end_us.min(at.saturating_add(EXPORT_CHUNK_MICROS));
        let pcm = mix_project_using(
            snapshot,
            start_us..end_us,
            at..next,
            voice,
            &mut decode_audio,
        )?;
        consume(&pcm)?;
        at = next;
    }
    Ok(())
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceInterval {
    pub clip_id: String,
    pub start_micros: next_nle_contracts::I64Micros,
    pub end_micros: next_nle_contracts::I64Micros,
}
pub(crate) fn regular_source(path: &Path) -> Result<()> {
    if !std::fs::metadata(path)?.is_file() {
        return Err(MediaError::new(
            "INVALID_PCM",
            "audio source must be a regular file",
        ));
    }
    Ok(())
}

pub(crate) fn is_ebml(path: &Path) -> Result<bool> {
    regular_source(path)?;
    let mut header = [0u8; 4];
    match File::open(path)?.read_exact(&mut header) {
        Ok(()) => Ok(header == [0x1a, 0x45, 0xdf, 0xa3]),
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(error.into()),
    }
}

pub fn decode(
    engine: &RenderEngine,
    locator: &str,
    hash: &str,
    source_us: i64,
    duration_us: i64,
) -> Result<Vec<f32>> {
    decode_with_cache(engine, locator, hash, source_us, duration_us, true)
}

pub(crate) fn decode_for_export(
    engine: &RenderEngine,
    locator: &str,
    hash: &str,
    source_us: i64,
    duration_us: i64,
) -> Result<Vec<f32>> {
    decode_with_cache(engine, locator, hash, source_us, duration_us, false)
}

fn decode_with_cache(
    engine: &RenderEngine,
    locator: &str,
    hash: &str,
    source_us: i64,
    duration_us: i64,
    use_cache: bool,
) -> Result<Vec<f32>> {
    if source_us < 0 || duration_us <= 0 || duration_us > 300_000_000 {
        return Err(MediaError::new(
            "RESOURCE_LIMIT",
            "audio decode range must be 0..300 seconds",
        ));
    }
    let path = engine.root.resolve(locator)?;
    regular_source(&path)?;
    if crate::hash_file(&path)? != hash {
        return Err(MediaError::new(
            "SOURCE_CHANGED",
            "audio source hash mismatch",
        ));
    }
    let cached = if use_cache {
        let key = crate::digest(
            format!("pcm-stereo-v4-preroll:{hash}:{source_us}:{duration_us}").as_bytes(),
        );
        Some(engine.root.output(&format!(".analysis/{key}.pcm"))?)
    } else {
        None
    };
    let byte_limit = (sample_at(duration_us) + 1) * 8;
    let cache_hit = cached.as_ref().filter(|file| file.is_file());
    let bytes = if let Some(file) = cache_hit {
        let mut bytes = Vec::new();
        File::open(file)?
            .take(byte_limit as u64 + 1)
            .read_to_end(&mut bytes)?;
        bytes
    } else {
        let mut args: Vec<OsString> = vec![
            "-xerror".into(),
            "-protocol_whitelist".into(),
            "file,pipe".into(),
        ];
        // EBML must decode its prefix to avoid losing audio at indexed video
        // keyframes. Other containers seek near the target, allowing decoder
        // priming (e.g. AAC) before a final accurate output trim.
        let input_seek = if is_ebml(&path)? {
            0
        } else {
            (source_us - 1_000_000).max(0)
        };
        if input_seek > 0 {
            args.extend(["-ss".into(), crate::seconds(input_seek).into()]);
        }
        args.extend([
            "-i".into(),
            path.into(),
            "-ss".into(),
            crate::seconds(source_us - input_seek).into(),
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
        ]);
        engine.ffmpeg.run(&args, None, byte_limit)?
    };
    if bytes.len() > byte_limit || bytes.len() % 8 != 0 {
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
    if cache_hit.is_none() {
        if let Some(file) = cached {
            cache::atomic_write(&file, &bytes)?;
        }
    }
    Ok(samples)
}
pub(crate) fn sample_at(us: i64) -> usize {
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
    mix_project_using(
        snapshot,
        start_us..end_us,
        start_us..end_us,
        voice,
        |locator, hash, slice| decode(engine, locator, hash, slice.source_us, slice.duration_us),
    )
}

pub(crate) fn micros_at(samples: usize) -> i64 {
    ((samples as u128 * 1_000_000).div_ceil(u128::from(SAMPLE_RATE))) as i64
}

pub(crate) fn programme_samples(
    programme: &std::ops::Range<i64>,
    start: i64,
    end: i64,
) -> Option<(i64, std::ops::Range<usize>)> {
    let start = start.max(programme.start);
    let end = end.min(programme.end);
    if end <= start {
        return None;
    }
    // Quantize both endpoints against the same sample clock, not the interval length.
    let frames = sample_at(start - programme.start)..sample_at(end - programme.start);
    (!frames.is_empty()).then_some((start, frames))
}

pub fn validate_export_voice(snapshot: &RenderSnapshot, voice: &[VoiceInterval]) -> Result<()> {
    if voice.len() > 4096 {
        return Err(MediaError::new(
            "RESOURCE_LIMIT",
            "too many voice intervals",
        ));
    }
    if voice.is_empty() {
        return Ok(());
    }
    let audio_ids: BTreeSet<_> = snapshot.project["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|track| track["clips"].as_array().unwrap())
        .filter(|clip| clip["type"] == "audio")
        .filter_map(|clip| clip["id"].as_str())
        .collect();
    if voice.iter().any(|interval| {
        !audio_ids.contains(interval.clip_id.as_str())
            || interval.start_micros.as_i64() < 0
            || interval.end_micros.as_i64() <= interval.start_micros.as_i64()
    }) {
        return Err(MediaError::new(
            "INVALID_EXPORT",
            "voice interval must reference an audio clip and a positive range",
        ));
    }
    Ok(())
}

fn mix_project_using(
    snapshot: &RenderSnapshot,
    programme: std::ops::Range<i64>,
    chunk: std::ops::Range<i64>,
    voice: &[VoiceInterval],
    mut decode_audio: impl FnMut(&str, &str, AudioSlice) -> Result<Vec<f32>>,
) -> Result<Vec<f32>> {
    if chunk.start < 0 || chunk.end <= chunk.start || chunk.end - chunk.start > 300_000_000 {
        return Err(MediaError::new(
            "RESOURCE_LIMIT",
            "mix range must be <=300 seconds",
        ));
    }
    let lo = sample_at(chunk.start - programme.start);
    let hi = sample_at(chunk.end - programme.start);
    let mut output = vec![0.0f32; (hi - lo) * 2];
    let intersection = |at: i64,
                        end: i64,
                        source: i64,
                        allow_eof: bool|
     -> Result<Option<(usize, AudioSlice, usize)>> {
        let Some((start, frames)) = programme_samples(&programme, at, end) else {
            return Ok(None);
        };
        let from = frames.start.max(lo);
        let to = frames.end.min(hi);
        if to <= from {
            return Ok(None);
        }
        let overflow = || MediaError::new("INVALID_TIME", "audio source time overflow");
        let anchor_us = source.checked_add(start - at).ok_or_else(overflow)?;
        let source_us = anchor_us
            .checked_add(micros_at(from - frames.start))
            .ok_or_else(overflow)?;
        let duration_us = micros_at(to - from);
        Ok(Some((
            from - lo,
            AudioSlice {
                anchor_us,
                source_us,
                duration_us,
                allow_eof,
            },
            to - from,
        )))
    };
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
    let mut add = |pcm: &[f32], destination: usize, gain: f32, pan: f32, duck: bool| {
        for (i, pair) in pcm.chunks_exact(2).enumerate() {
            let sample = destination + i;
            if sample >= output.len() / 2 {
                break;
            }
            let us = programme.start + ((lo + sample) as i64 * 1_000_000 / i64::from(SAMPLE_RATE));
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
            let end = at
                .checked_add(duration)
                .ok_or_else(|| MediaError::new("INVALID_TIME", "audio clip time overflow"))?;
            let source = nle_core::timeline::micros(&c["sourceInMicros"])?;
            let Some((destination, source, count)) = intersection(at, end, source, false)? else {
                continue;
            };
            let asset = snapshot.project["assets"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["id"] == c["assetId"])
                .unwrap();
            let pcm = decode_audio(
                asset["relativePath"].as_str().unwrap(),
                asset["contentHash"].as_str().unwrap(),
                source,
            )?;
            let pcm = pcm.get(..count * 2).ok_or_else(|| {
                MediaError::new(
                    "INVALID_PCM",
                    "audio clip source is shorter than its requested range",
                )
            })?;
            add(
                pcm,
                destination,
                10f32.powf(c["gainDb"].as_f64().unwrap() as f32 / 20.0),
                c["pan"].as_f64().unwrap_or(0.0) as f32,
                !voice_ids.contains(c["id"].as_str().unwrap()),
            );
        }
    }
    for c in snapshot.cue_sfx.iter() {
        let at = nle_core::timeline::micros(&c["atMicros"])?;
        let Some((destination, source, count)) = intersection(at, programme.end, 0, true)? else {
            continue;
        };
        let asset = snapshot.project["assets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == c["sfxAssetId"])
            .unwrap();
        let pcm = decode_audio(
            asset["relativePath"].as_str().unwrap(),
            asset["contentHash"].as_str().unwrap(),
            source,
        )?;
        add(
            &pcm[..pcm.len().min(count * 2)],
            destination,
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
