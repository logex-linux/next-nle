//! Reproducible straight-RGBA and delivery-codec error measurements.
use crate::{Frame, MediaError, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PixelMetrics {
    pub rgb_mae: f64,
    pub alpha_mae: f64,
    pub max_rgb_error: u8,
    pub max_alpha_error: u8,
    pub over_tolerance_ratio: f64,
    pub black_composite_mae: f64,
    pub white_composite_mae: f64,
    pub transparent_pixels: usize,
    pub transparent_pixels_preserved: usize,
    pub translucent_pixels: usize,
}
pub fn compare(expected: &Frame, actual: &Frame, tolerance: u8) -> Result<PixelMetrics> {
    if expected.width != actual.width || expected.height != actual.height {
        return Err(MediaError::new(
            "INVALID_FRAME",
            "comparison dimensions differ",
        ));
    }
    let mut rgb = 0u64;
    let mut alpha = 0u64;
    let mut black = 0u64;
    let mut white = 0u64;
    let mut max_rgb = 0;
    let mut max_alpha = 0;
    let mut over = 0usize;
    let mut transparent = 0;
    let mut preserved = 0;
    let mut translucent = 0;
    for (a, b) in expected
        .rgba
        .chunks_exact(4)
        .zip(actual.rgba.chunks_exact(4))
    {
        let ae = a[3].abs_diff(b[3]);
        alpha += u64::from(ae);
        max_alpha = max_alpha.max(ae);
        let mut bad = ae > tolerance;
        transparent += usize::from(a[3] == 0);
        preserved += usize::from(a[3] == 0 && b[3] == 0);
        translucent += usize::from(a[3] > 0 && a[3] < 255);
        for c in 0..3 {
            let delta = a[c].abs_diff(b[c]);
            rgb += u64::from(delta);
            max_rgb = max_rgb.max(delta);
            bad |= delta > tolerance;
            let composite = |p: &[u8], bg: u32| {
                (u32::from(p[c]) * u32::from(p[3]) + bg * (255 - u32::from(p[3])) + 127) / 255
            };
            black += u64::from(composite(a, 0).abs_diff(composite(b, 0)));
            white += u64::from(composite(a, 255).abs_diff(composite(b, 255)));
        }
        over += usize::from(bad);
    }
    let pixels = expected.rgba.len() / 4;
    Ok(PixelMetrics {
        rgb_mae: rgb as f64 / (pixels * 3) as f64,
        alpha_mae: alpha as f64 / pixels as f64,
        max_rgb_error: max_rgb,
        max_alpha_error: max_alpha,
        over_tolerance_ratio: over as f64 / pixels as f64,
        black_composite_mae: black as f64 / (pixels * 3) as f64,
        white_composite_mae: white as f64 / (pixels * 3) as f64,
        transparent_pixels: transparent,
        transparent_pixels_preserved: preserved,
        translucent_pixels: translucent,
    })
}

pub struct ParityRequest<'a> {
    pub snapshot: &'a crate::RenderSnapshot,
    pub locator: &'a str,
    pub start_us: i64,
    pub times_us: &'a [i64],
    pub profile: crate::export::ExportProfile,
    pub audio_end_us: Option<i64>,
}
impl crate::RenderEngine {
    pub fn export_parity(&self, request: ParityRequest<'_>) -> Result<serde_json::Value> {
        use serde_json::json;
        let ParityRequest {
            snapshot,
            locator,
            start_us,
            times_us,
            profile,
            audio_end_us,
        } = request;
        if times_us.is_empty()
            || times_us.len() > 32
            || start_us < 0
            || times_us.iter().any(|t| *t < start_us)
        {
            return Err(MediaError::new(
                "INVALID_PARITY",
                "1..32 nonnegative sample times required",
            ));
        }
        let fps = &snapshot.project["timebase"]["fps"];
        let timing = self.ffmpeg.video_timing(&self.root, locator)?;
        let tick_n = i128::from(timing.timebase_numerator) * 1_000_000;
        let tick_d = i128::from(timing.timebase_denominator);
        let pts_tolerance = u64::try_from((tick_n + tick_d - 1) / tick_d)
            .map_err(|_| MediaError::new("UNSUPPORTED_PTS", "container tick overflow"))?;
        let pts = &timing.pts;
        let (width, height) = crate::render::dimensions(&snapshot.canvas)?;
        let mut samples = Vec::new();
        for requested in times_us {
            let index = (i128::from(requested - start_us)
                * i128::from(fps["numerator"].as_i64().unwrap())
                / (1_000_000 * i128::from(fps["denominator"].as_i64().unwrap())))
                as u64;
            let time = crate::export::frame_time(start_us, index, fps)?;
            let actual_pts = pts.get(index as usize).ok_or_else(|| {
                MediaError::new("SOURCE_GAP", "export has fewer frames than requested")
            })?;
            let mut args = vec![
                "-protocol_whitelist".into(),
                "file,pipe".into(),
                "-i".into(),
                self.root.resolve(locator)?.into(),
                "-vf".into(),
                format!(
                    "select='eq(n,{index})'{}",
                    if profile == crate::export::ExportProfile::Ffv1 {
                        ""
                    } else {
                        ",scale=in_color_matrix=bt709:in_range=tv:out_range=pc"
                    }
                )
                .into(),
            ];
            args.extend([
                "-frames:v".into(),
                "1".into(),
                "-pix_fmt".into(),
                "rgba".into(),
                "-f".into(),
                "rawvideo".into(),
                "pipe:1".into(),
            ]);
            let decoded =
                self.ffmpeg
                    .run(&args, None, crate::render::frame_bytes(width, height)?)?;
            let actual = Frame::new(width, height, decoded)?;
            let reference = self.render_frame(snapshot, time)?;
            let reference = if profile == crate::export::ExportProfile::Ffv1 {
                reference
            } else {
                crate::export::opaque_black(&reference)?
            };
            let metrics = compare(&reference, &actual, 8)?;
            samples.push(json!({"requestedTimeMicros":requested.to_string(),"alignedTimeMicros":time.to_string(),"frame":index,"expectedPtsMicros":(time-start_us).to_string(),"actualPtsMicros":actual_pts.to_string(),"ptsErrorMicros":(actual_pts-(time-start_us)).to_string(),"ptsWithinContainerTick":actual_pts.abs_diff(time-start_us)<=pts_tolerance,"referenceHash":reference.hash(),"decodedHash":actual.hash(),"pixels":metrics}));
        }
        let audio = if let Some(end) = audio_end_us {
            if end <= start_us || end - start_us > 10_000_000 {
                return Err(MediaError::new(
                    "RESOURCE_LIMIT",
                    "audio parity window must be 0..10s",
                ));
            }
            let expected = crate::audio::mix_project(self, snapshot, start_us, end, &[])?;
            let bytes = self.ffmpeg.run(
                &[
                    "-i".into(),
                    self.root.resolve(locator)?.into(),
                    "-t".into(),
                    format!(
                        "{}.{:06}",
                        (end - start_us) / 1_000_000,
                        (end - start_us) % 1_000_000
                    )
                    .into(),
                    "-map".into(),
                    "0:a:0".into(),
                    "-ar".into(),
                    "48000".into(),
                    "-ac".into(),
                    "2".into(),
                    "-f".into(),
                    "f32le".into(),
                    "pipe:1".into(),
                ],
                None,
                10 * 48000 * 2 * 4 + 65536,
            )?;
            if bytes.len() % 8 != 0 {
                return Err(MediaError::new("INVALID_AUDIO", "unaligned decoded PCM"));
            }
            let actual: Vec<_> = bytes
                .chunks_exact(4)
                .map(|p| f32::from_le_bytes(p.try_into().unwrap()))
                .collect();
            if actual.iter().any(|p| !p.is_finite()) {
                return Err(MediaError::new("INVALID_AUDIO", "nonfinite decoded PCM"));
            }
            audio_alignment(&expected, &actual)
        } else {
            json!({"status":"not-requested","sampleOffsetFrames":null})
        };
        let report = json!({"schemaVersion":"1.0","snapshotHash":snapshot.determinant,"exportLocator":locator,"exportHash":crate::hash_file(&self.root.resolve(locator)?)?,"profile":profile,"alphaPolicy":if profile==crate::export::ExportProfile::Ffv1{"straight-rgba"}else{"opaque-black"},"fps":fps,"pixelTolerance":8,"ptsToleranceMicros":pts_tolerance,"ptsTimebase":{"numerator":timing.timebase_numerator,"denominator":timing.timebase_denominator},"ptsTolerancePolicy":"ceil-one-container-tick-to-microseconds","frames":samples,"audio":audio});
        let hash = crate::digest(&crate::canonical_json(&report)?);
        let path = format!(".analysis/{}/parity-{hash}.json", snapshot.determinant);
        crate::cache::atomic_write(&self.root.output(&path)?, &serde_json::to_vec(&report)?)?;
        let mut report = report;
        report["relativePath"] = path.into();
        Ok(report)
    }
}

pub fn audio_alignment(expected: &[f32], actual: &[f32]) -> serde_json::Value {
    use serde_json::json;
    let rms = if expected.is_empty() {
        0.0
    } else {
        (expected.iter().map(|p| f64::from(*p).powi(2)).sum::<f64>() / expected.len() as f64).sqrt()
    };
    if rms < 1e-7 {
        return json!({"status":"not-identifiable-silent-reference","sampleOffsetFrames":null,"expectedSampleFrames":expected.len()/2,"decodedSampleFrames":actual.len()/2,"sampleCountDeltaFrames":actual.len() as i64/2-expected.len() as i64/2});
    }
    let step = (expected.len() / 2 / 512).max(1);
    let mut best = (f64::INFINITY, 0i64);
    for shift in -2048i64..=2048 {
        let mut error = 0.0;
        let mut count = 0;
        for frame in (0..expected.len() / 2).step_by(step) {
            let j = frame as i64 + shift;
            if j >= 0 && j < actual.len() as i64 / 2 {
                for channel in 0..2 {
                    let difference = f64::from(expected[frame * 2 + channel])
                        - f64::from(actual[j as usize * 2 + channel]);
                    error += difference * difference;
                    count += 1;
                }
            }
        }
        if count >= 32 {
            let score = error / count as f64;
            if score < best.0 || (score == best.0 && shift.abs() < best.1.abs()) {
                best = (score, shift);
            }
        }
    }
    if !best.0.is_finite() {
        return json!({"status":"insufficient-overlap","sampleOffsetFrames":null});
    }
    let mut channel_errors = [0.0f64; 2];
    let mut channel_reference = [0.0f64; 2];
    let mut channel_count = 0usize;
    for frame in 0..expected.len() / 2 {
        let actual_frame = frame as i64 + best.1;
        if actual_frame >= 0 && actual_frame < actual.len() as i64 / 2 {
            for channel in 0..2 {
                let reference = f64::from(expected[frame * 2 + channel]);
                let difference = reference - f64::from(actual[actual_frame as usize * 2 + channel]);
                channel_errors[channel] += difference * difference;
                channel_reference[channel] += reference * reference;
            }
            channel_count += 1;
        }
    }
    let channels: Vec<_> = (0..2).map(|c| {
        let error=(channel_errors[c]/channel_count as f64).sqrt();
        let reference=(channel_reference[c]/channel_count as f64).sqrt();
        json!({"channel":c,"rmsError":error,"referenceRms":reference,"normalizedRmsError":if reference>1e-7 {Some(error/reference)} else {None}})
    }).collect();
    json!({"status":"measured","sampleOffsetFrames":best.1,"searchRadiusFrames":2048,"sampleRate":48000,"channels":2,"rmsError":best.0.sqrt(),"normalizedRmsError":best.0.sqrt()/rms,"channelMetrics":channels,"referenceRms":rms,"expectedSampleFrames":expected.len()/2,"decodedSampleFrames":actual.len()/2,"sampleCountDeltaFrames":actual.len() as i64/2-expected.len() as i64/2})
}
/// Delivery acceptance is distinct from successful measurement. One sample frame
/// permits quantization; channel-normalized RMS guards against a muted stereo side.
pub fn audio_parity_passes(value: &serde_json::Value) -> bool {
    value["status"] == "measured"
        && value["sampleOffsetFrames"]
            .as_i64()
            .is_some_and(|v| v.unsigned_abs() <= 1)
        && value["sampleCountDeltaFrames"]
            .as_i64()
            .is_some_and(|v| v.unsigned_abs() <= 1)
        && value["channelMetrics"].as_array().is_some_and(|channels| {
            channels.len() == 2
                && channels.iter().all(|channel| {
                    channel["normalizedRmsError"].as_f64().map_or_else(
                        || {
                            channel["referenceRms"].as_f64().is_some_and(|r| r < 1e-7)
                                && channel["rmsError"].as_f64().is_some_and(|r| r < 1e-7)
                        },
                        |error| error.is_finite() && error <= 0.05,
                    )
                })
        })
}
