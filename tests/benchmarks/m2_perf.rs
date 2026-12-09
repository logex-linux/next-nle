//! M2 release evidence. All media is written beneath the fresh external ProjectRoot
//! supplied by bench_perf; this module never chooses a repository artifact path.
use super::fixtures;
use next_nle_contracts::I64Micros;
use nle_media::capture::CaptureOptions;
use nle_media::consistency::ParityRequest;
use nle_media::export::{ExportProfile, ExportRequest};
use nle_media::mg::{MgCache, MgKey};
use nle_media::quality::QualityOptions;
use nle_media::{Ffmpeg, Frame, MediaError, ProjectRoot, RenderEngine, RenderSnapshot, Result};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Instant;

const FIXTURE_WIDTH: u32 = 1920;
const FIXTURE_HEIGHT: u32 = 1080;
const FIXTURE_FRAMES: u32 = 60;
const PARITY_FRAME_INDICES: [u64; 6] = [0, 1, 15, 30, 45, 59];

pub fn fresh_external_root(path: &str) -> Result<ProjectRoot> {
    let supplied = Path::new(path);
    let name = supplied.file_name().ok_or_else(|| {
        MediaError::new(
            "INVALID_BENCHMARK_ROOT",
            "supply a fresh benchmark directory name, not a filesystem root",
        )
    })?;
    let absolute = if supplied.is_absolute() {
        supplied.to_path_buf()
    } else {
        std::env::current_dir()?.join(supplied)
    };
    let parent = absolute.parent().ok_or_else(|| {
        MediaError::new(
            "INVALID_BENCHMARK_ROOT",
            "benchmark directory has no parent",
        )
    })?;
    let parent = parent.canonicalize()?;
    let candidate = parent.join(name);
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|path| path.join(".git").exists())
        .ok_or_else(|| {
            MediaError::new(
                "BENCHMARK_ROOT_UNVERIFIED",
                "cannot locate repository root; refusing to create benchmark artifacts",
            )
        })?
        .canonicalize()?;
    if candidate.starts_with(&repository) {
        return Err(MediaError::new(
            "BENCHMARK_ROOT_IN_REPOSITORY",
            "benchmark artifacts must use a fresh directory outside the repository",
        ));
    }
    std::fs::create_dir(&candidate)?;
    ProjectRoot::new(candidate)
}

fn fixture_frames(width: u32, height: u32, count: u32) -> impl Iterator<Item = Result<Frame>> {
    (0..count).map(move |frame| Ok(fixtures::rgba_at(width, height, frame)))
}

fn milliseconds(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn error_value(error: &MediaError) -> Value {
    json!({"code":error.code,"message":error.message})
}

fn bake_once(root: &ProjectRoot, ffmpeg: &Ffmpeg, key: MgKey) -> Result<(MgCache, f64)> {
    let start = Instant::now();
    let cache = nle_media::mg::bake_frames(
        root,
        ffmpeg,
        key,
        fixture_frames(FIXTURE_WIDTH, FIXTURE_HEIGHT, FIXTURE_FRAMES),
    )?;
    Ok((cache, milliseconds(start)))
}

fn alpha_validation(cache: &MgCache) -> Value {
    let raw = &cache.codec_validation;
    let (status, note) = if raw["status"] == "pass" {
        (
            "PASS",
            "first/middle/last real RGBA roundtrip passed the bake API's alpha limits",
        )
    } else if raw["method"] == "lossless-codec-reference" {
        (
            "UNVERIFIED",
            "bake API used a lossless-codec reference and did not execute an alpha roundtrip; external-tools regression is referenced but not run by this benchmark",
        )
    } else {
        (
            "UNVERIFIED",
            "bake API returned no successful alpha-validation receipt",
        )
    };
    json!({"status":status,"note":note,"raw":raw})
}

fn mg_profile(
    requested: &str,
    bake: Result<(MgCache, f64)>,
    reuse: Option<Result<(MgCache, f64)>>,
) -> Value {
    let (cache, bake_ms) = match bake {
        Ok(value) => value,
        Err(error) => {
            return json!({
                "requestedCodec":requested,
                "status":"FAIL",
                "bake":{"status":"FAIL","milliseconds":null,"error":error_value(&error)},
                "reuse":{"status":"BLOCKED","reason":"initial bake failed"},
                "actualAdmittedCodec":null,
                "fallbacks":null,
                "fallbackCount":null,
                "alphaValidation":{"status":"BLOCKED","reason":"initial bake failed"}
            })
        }
    };
    let expected = match requested {
        "ffv1" => "ffv1",
        "preferred" => "hevc_videotoolbox",
        "hevc-alpha" => "hevc_videotoolbox",
        "prores4444" => "prores_ks",
        _ => "unknown",
    };
    let admitted_as_requested = cache.encoded_codec == expected;
    let fallback_count = cache.fallbacks.len();
    let validation = alpha_validation(&cache);
    let mut reasons: Vec<String> = Vec::new();
    if !admitted_as_requested {
        reasons.push(format!(
            "requested {requested}, actual admitted codec was {}",
            cache.encoded_codec
        ));
    }
    if fallback_count > 0 {
        reasons.push(format!(
            "{fallback_count} bake fallback attempt(s) recorded"
        ));
    }
    if validation["status"] == "UNVERIFIED" {
        reasons.push("alpha roundtrip was not executed for the admitted codec".into());
    }
    let admission_status = if admitted_as_requested && fallback_count == 0 {
        "PASS"
    } else {
        "DEGRADED"
    };
    let reuse = match reuse {
        Some(Ok((reused, reuse_ms))) => json!({
            "status":"PASS",
            "milliseconds":reuse_ms,
            "cacheKey":reused.key,
            "frameCount":reused.frame_count,
            "validatedFrameHashes":true,
            "includesFixtureFrameRegeneration":true
        }),
        Some(Err(error)) => {
            reasons.push("cache reuse validation failed".into());
            json!({"status":"FAIL","milliseconds":null,"error":error_value(&error),"includesFixtureFrameRegeneration":true})
        }
        None => {
            reasons.push("cache reuse was not attempted".into());
            json!({"status":"BLOCKED","milliseconds":null,"reason":"no successful initial bake"})
        }
    };
    let status = if reuse["status"] == "FAIL" || reuse["status"] == "BLOCKED" {
        "FAIL"
    } else if reasons.is_empty() {
        "PASS"
    } else {
        "DEGRADED"
    };
    let compression_ratio = if cache.encoded_bytes == 0 {
        Value::Null
    } else {
        json!(cache.raw_bytes as f64 / cache.encoded_bytes as f64)
    };
    json!({
        "requestedCodec":requested,
        "status":status,
        "bake":{
            "status":"PASS",
            "milliseconds":bake_ms,
            "includesFixtureFrameRegeneration":true,
            "includesEncodingAndAnyRequestedAlphaValidation":true
        },
        "reuse":reuse,
        "actualAdmittedCodec":cache.encoded_codec,
        "admission":{
            "status":admission_status,
            "expectedFirstChoiceCodec":expected,
            "admittedAsRequested":admitted_as_requested,
            "encodeAcceleration":"not-reported-by-mg-cache"
        },
        "alphaValidation":validation,
        "codecValidation":cache.codec_validation,
        "fallbacks":cache.fallbacks,
        "fallbackCount":fallback_count,
        "compression":{
            "rawBytes":cache.raw_bytes,
            "encodedBytes":cache.encoded_bytes,
            "rawToEncodedRatio":compression_ratio
        },
        "cacheKey":cache.key,
        "frameCount":cache.frame_count,
        "frameHashCount":cache.frame_hashes.len(),
        "rawRelativePath":cache.relative_path,
        "encodedRelativePath":cache.encoded_relative_path,
        "fixtureSequence":fixture_sequence(),
        "degradedReasons":reasons
    })
}

pub fn mg_codec_profiles(
    root: &ProjectRoot,
    ffmpeg: &Ffmpeg,
    baseline_key: &MgKey,
    baseline_cache: &MgCache,
    baseline_bake_ms: f64,
) -> Value {
    let mut profiles = serde_json::Map::new();
    // The M1 baseline key uses the accepted "lossless" alias. Its actual admitted
    // codec is FFV1, so reuse that measured cold bake instead of baking it twice.
    let ffv1_reuse = bake_once(root, ffmpeg, baseline_cache.determinants.clone());
    profiles.insert(
        "ffv1".into(),
        mg_profile(
            "ffv1",
            Ok((baseline_cache.clone(), baseline_bake_ms)),
            Some(ffv1_reuse),
        ),
    );
    profiles["ffv1"]["baselineRequestAlias"] = "lossless".into();
    for requested in ["preferred", "hevc-alpha", "prores4444"] {
        let mut key = baseline_key.clone();
        key.codec = requested.into();
        let bake = bake_once(root, ffmpeg, key);
        let reuse = match &bake {
            Ok((cache, _)) => Some(bake_once(root, ffmpeg, cache.determinants.clone())),
            Err(_) => None,
        };
        profiles.insert(requested.into(), mg_profile(requested, bake, reuse));
    }
    json!({
        "status":profile_set_status(&profiles),
        "fixtureSequence":fixture_sequence(),
        "frameGenerationPolicy":"one RGBA frame live at a time; no 60-frame Vec is retained",
        "reusePolicy":"same determinant key and freshly regenerated frame hashes; reuse time includes fixture frame regeneration and cache integrity checks",
        "profiles":profiles
    })
}

fn fixture_sequence() -> Value {
    json!({
        "frames":FIXTURE_FRAMES,
        "width":FIXTURE_WIDTH,
        "height":FIXTURE_HEIGHT,
        "fps":{"numerator":60,"denominator":1},
        "generator":"fixtures::rgba_at",
        "retainedRgbaFrames":1
    })
}

fn profile_set_status(profiles: &serde_json::Map<String, Value>) -> &'static str {
    if profiles.values().any(|profile| profile["status"] == "FAIL") {
        "FAIL"
    } else if profiles
        .values()
        .any(|profile| profile["status"] == "DEGRADED")
    {
        "DEGRADED"
    } else {
        "PASS"
    }
}

fn parity_times(snapshot: &RenderSnapshot) -> Vec<i64> {
    let fps = &snapshot.project["timebase"]["fps"];
    PARITY_FRAME_INDICES
        .into_iter()
        .map(|index| {
            nle_media::export::frame_time(0, index, fps)
                .expect("benchmark fixture has a valid 60fps timebase")
        })
        .collect()
}

fn actual_acceleration(reported: &Value) -> &'static str {
    match reported.as_str() {
        Some("hardware-required") => "hardware",
        Some("software") => "software",
        Some("software-allowed") => "unverified-hardware-or-software",
        _ => "not-reported",
    }
}

fn acceleration_evidence(reported: &Value) -> &'static str {
    match reported.as_str() {
        Some("hardware-required") => {
            "VideoToolbox encoder succeeded with allow_sw=0"
        }
        Some("software-allowed") => {
            "VideoToolbox encoder succeeded with allow_sw=1; the receipt cannot distinguish hardware from software execution"
        }
        Some("software") => "software encoder admitted",
        _ => "export API did not report acceleration",
    }
}

fn export_identity(
    engine: &RenderEngine,
    snapshot: &RenderSnapshot,
    locator: &str,
    result: &Value,
    wall_seconds: f64,
    profile: ExportProfile,
) -> Value {
    let file_bytes = engine
        .root
        .resolve(locator)
        .ok()
        .and_then(|path| std::fs::metadata(path).ok())
        .map(|metadata| metadata.len());
    let lossless = profile == ExportProfile::Ffv1;
    json!({
        "outputRelativePath":locator,
        "fileBytes":file_bytes,
        "contentHash":result["contentHash"],
        "snapshotHash":snapshot.determinant,
        "frameCount":result["frameCount"],
        "frameHashCount":result["frameHashes"].as_array().map(Vec::len),
        "codec":result["codec"],
        "profile":if result["profile"].is_null(){json!(profile)}else{result["profile"].clone()},
        "pipeline":result["pipeline"],
        "seconds":wall_seconds,
        "reportedSeconds":result["seconds"],
        "framesPerSecond":if wall_seconds > 0.0 {json!(result["frameCount"].as_u64().unwrap_or(0) as f64/wall_seconds)} else {Value::Null},
        "lossless":lossless,
        "comparisonClass":if lossless {"lossless-straight-rgba"} else {"lossy-opaque-black-delivery"},
        "deliveryWarning":if lossless {Value::Null} else {json!("H264/HEVC delivery is lossy and alpha is composited to opaque black; its timing is not a lossless improvement claim")}
    })
}

fn measure_streaming_export(
    engine: &RenderEngine,
    snapshot: &RenderSnapshot,
    profile: ExportProfile,
    locator: &str,
    times_us: &[i64],
) -> Value {
    let start = Instant::now();
    let result = engine.export_profile(
        ExportRequest {
            snapshot,
            locator,
            start_us: 0,
            end_us: 1_000_000,
            voice: &[],
            profile,
        },
        |_, _, _| {},
    );
    let wall_seconds = milliseconds(start) / 1000.0;
    let result = match result {
        Ok(result) => result,
        Err(error) => {
            return json!({
                "status":"FAIL",
                "exportStatus":"FAIL",
                "profile":profile,
                "outputRelativePath":locator,
                "lossless":profile == ExportProfile::Ffv1,
                "error":error_value(&error),
                "parity":{"status":"BLOCKED","reason":"export failed"}
            })
        }
    };
    let mut record = export_identity(engine, snapshot, locator, &result, wall_seconds, profile);
    let reported_acceleration = result["acceleration"].clone();
    let fallbacks = result["fallbacks"].clone();
    let fallback_count = fallbacks.as_array().map(Vec::len).unwrap_or(0);
    record["exportStatus"] = "PASS".into();
    record["reportedAcceleration"] = reported_acceleration.clone();
    record["actualAcceleration"] = actual_acceleration(&reported_acceleration).into();
    record["accelerationEvidence"] = acceleration_evidence(&reported_acceleration).into();
    record["fallbacks"] = fallbacks;
    record["fallbackCount"] = fallback_count.into();
    record["alphaPolicy"] = result["alphaPolicy"].clone();
    record["spoolBufferBounds"] = json!({
        "referenceSpoolBytes":result["referenceSpoolBytes"],
        "producerFrameLimit":result["producerFrameLimit"],
        "writerBufferBytes":result["writerBufferBytes"],
        "spooled":false
    });
    match engine.export_parity(ParityRequest {
        snapshot,
        locator,
        start_us: 0,
        times_us,
        profile,
        audio_end_us: None,
    }) {
        Ok(parity_report) => {
            let parity = parity_summary(&parity_report);
            record["parityReport"] = parity_report;
            record["parity"] = parity.clone();
            if profile == ExportProfile::Ffv1 {
                record["losslessParityPassed"] = parity["losslessParityPassed"].clone();
            } else {
                record["losslessParityPassed"] = Value::Null;
            }
            let mut reasons: Vec<String> = Vec::new();
            if parity["status"] != "PASS" {
                reasons.push("preview/export parity failed".into());
            }
            if fallback_count > 0 {
                reasons.push("export encoder fallback(s) recorded".into());
            }
            if reported_acceleration == "software-allowed" {
                reasons.push(
                    "actual hardware acceleration is not distinguishable from the export receipt"
                        .into(),
                );
            }
            record["degradedReasons"] = reasons.clone().into();
            record["status"] = if parity["status"] != "PASS" {
                "FAIL"
            } else if reasons.is_empty() {
                "PASS"
            } else {
                "DEGRADED"
            }
            .into();
        }
        Err(error) => {
            record["parity"] = json!({"status":"FAIL","error":error_value(&error)});
            record["losslessParityPassed"] = Value::Null;
            record["degradedReasons"] = json!(["preview/export parity could not be measured"]);
            record["status"] = "FAIL".into();
        }
    }
    record
}

fn measure_spooled_export(
    engine: &RenderEngine,
    snapshot: &RenderSnapshot,
    times_us: &[i64],
) -> Value {
    let locator = "m2-reference-spooled.mkv";
    let start = Instant::now();
    let result =
        engine.export_reference_spooled(snapshot, locator, 0, 1_000_000, &[], |_, _, _| {});
    let wall_seconds = milliseconds(start) / 1000.0;
    let result = match result {
        Ok(result) => result,
        Err(error) => {
            return json!({
                "status":"FAIL",
                "exportStatus":"FAIL",
                "profile":"ffv1",
                "outputRelativePath":locator,
                "lossless":true,
                "error":error_value(&error),
                "parity":{"status":"BLOCKED","reason":"export failed"}
            })
        }
    };
    let mut record = export_identity(
        engine,
        snapshot,
        locator,
        &result,
        wall_seconds,
        ExportProfile::Ffv1,
    );
    record["exportStatus"] = "PASS".into();
    record["reportedAcceleration"] = "not-reported".into();
    record["actualAcceleration"] = "software".into();
    record["accelerationEvidence"] =
        "fixed FFV1 reference encoder; no hardware encoder path".into();
    record["fallbacks"] = json!([]);
    record["fallbackCount"] = 0.into();
    record["fallbackSemantics"] =
        "reference_spooled has no encoder fallback path; an FFmpeg failure fails the profile"
            .into();
    record["alphaPolicy"] = "straight-rgba".into();
    record["spoolBufferBounds"] = json!({
        "referenceSpoolBytes":result["referenceSpoolBytes"],
        "producerFrameLimit":1,
        "writerBufferBytes":null,
        "writerBufferBytesReported":false,
        "rawSpoolLimitBytes":8u64*1024*1024*1024,
        "frameLimit":100000,
        "audioSpool":"temporary stereo f32le sibling; removed before return",
        "spooled":true
    });
    match engine.export_parity(ParityRequest {
        snapshot,
        locator,
        start_us: 0,
        times_us,
        profile: ExportProfile::Ffv1,
        audio_end_us: None,
    }) {
        Ok(parity_report) => {
            let parity = parity_summary(&parity_report);
            record["parityReport"] = parity_report;
            record["losslessParityPassed"] = parity["losslessParityPassed"].clone();
            record["parity"] = parity.clone();
            record["degradedReasons"] = json!([]);
            record["status"] = if parity["status"] == "PASS" {
                "PASS"
            } else {
                "FAIL"
            }
            .into();
        }
        Err(error) => {
            record["parity"] = json!({"status":"FAIL","error":error_value(&error)});
            record["losslessParityPassed"] = Value::Null;
            record["degradedReasons"] = json!(["preview/export parity could not be measured"]);
            record["status"] = "FAIL".into();
        }
    }
    record
}

pub fn export_comparisons(engine: &RenderEngine, snapshot: &RenderSnapshot) -> Value {
    let times_us = parity_times(snapshot);
    let reference = measure_spooled_export(engine, snapshot, &times_us);
    let streaming = measure_streaming_export(
        engine,
        snapshot,
        ExportProfile::Ffv1,
        "m2-streaming-ffv1.mkv",
        &times_us,
    );
    let h264 = measure_streaming_export(
        engine,
        snapshot,
        ExportProfile::H264,
        "m2-delivery-h264.mkv",
        &times_us,
    );
    let hevc = measure_streaming_export(
        engine,
        snapshot,
        ExportProfile::Hevc,
        "m2-delivery-hevc.mkv",
        &times_us,
    );
    let both_lossless_parity_passed =
        reference["losslessParityPassed"] == true && streaming["losslessParityPassed"] == true;
    let ratio = if both_lossless_parity_passed {
        match (reference["seconds"].as_f64(), streaming["seconds"].as_f64()) {
            (Some(reference), Some(streaming)) if reference > 0.0 && streaming > 0.0 => {
                json!(reference / streaming)
            }
            _ => Value::Null,
        }
    } else {
        Value::Null
    };
    let profiles = json!({
        "referenceSpooled":reference,
        "streamingFfv1":streaming,
        "h264Delivery":h264,
        "hevcDelivery":hevc
    });
    let status = profile_set_status(profiles.as_object().expect("profile object"));
    json!({
        "status":status,
        "range":{"startMicros":"0","endMicros":"1000000","frames":60},
        "paritySampleFrameIndices":PARITY_FRAME_INDICES,
        "paritySampleTimesMicros":times_us.iter().map(|time|time.to_string()).collect::<Vec<_>>(),
        "executionOrder":["referenceSpooled","streamingFfv1","h264Delivery","hevcDelivery"],
        "sampleCountPerProfile":1,
        "cachePolicy":"fresh adjacent exports of the same immutable snapshot; OS caches are not flushed",
        "profiles":profiles,
        "losslessComparison":{
            "baseline":"referenceSpooled",
            "candidate":"streamingFfv1",
            "wallTimeRatioReferenceOverStreaming":ratio,
            "ratioGreaterThanOneMeans":"streaming FFV1 was faster",
            "bothLosslessParityPassed":both_lossless_parity_passed
        },
        "deliveryPolicy":"H264/HEVC are reported only as lossy opaque-black delivery. No lossy timing is presented as a lossless improvement.",
        "accelerationPolicy":"hardware-required proves VideoToolbox hardware execution; software-allowed is recorded as unverified hardware-or-software because the API receipt cannot distinguish them"
    })
}

fn metric(value: &Value, key: &str) -> f64 {
    value[key].as_f64().unwrap_or(f64::NAN)
}

fn worst_frame(frames: &[Value], value: impl Fn(&Value) -> f64) -> Value {
    let (frame, worst) = frames
        .iter()
        .map(|frame| (frame, value(frame)))
        .max_by(|left, right| left.1.total_cmp(&right.1))
        .expect("nonempty parity samples");
    json!({"frame":frame["frame"],"timeMicros":frame["alignedTimeMicros"],"value":worst})
}

fn parity_summary(report: &Value) -> Value {
    let frames = match report["frames"].as_array() {
        Some(frames) if !frames.is_empty() => frames,
        _ => return json!({"status":"FAIL","error":"parity report has no frames"}),
    };
    for frame in frames {
        let pixels = &frame["pixels"];
        for key in [
            "rgbMae",
            "alphaMae",
            "maxRgbError",
            "maxAlphaError",
            "overToleranceRatio",
            "blackCompositeMae",
            "whiteCompositeMae",
        ] {
            if !metric(pixels, key).is_finite() {
                return json!({"status":"FAIL","error":format!("missing or nonfinite parity metric {key}")});
            }
        }
        if frame["ptsErrorMicros"]
            .as_str()
            .and_then(|value| value.parse::<i64>().ok())
            .is_none()
        {
            return json!({"status":"FAIL","error":"missing or invalid ptsErrorMicros"});
        }
    }
    let rgb_mae: Vec<_> = frames
        .iter()
        .map(|f| metric(&f["pixels"], "rgbMae"))
        .collect();
    let alpha_mae: Vec<_> = frames
        .iter()
        .map(|f| metric(&f["pixels"], "alphaMae"))
        .collect();
    let max_rgb: Vec<_> = frames
        .iter()
        .map(|f| metric(&f["pixels"], "maxRgbError"))
        .collect();
    let max_alpha: Vec<_> = frames
        .iter()
        .map(|f| metric(&f["pixels"], "maxAlphaError"))
        .collect();
    let over_tolerance: Vec<_> = frames
        .iter()
        .map(|f| metric(&f["pixels"], "overToleranceRatio"))
        .collect();
    let black_composite: Vec<_> = frames
        .iter()
        .map(|f| metric(&f["pixels"], "blackCompositeMae"))
        .collect();
    let white_composite: Vec<_> = frames
        .iter()
        .map(|f| metric(&f["pixels"], "whiteCompositeMae"))
        .collect();
    let mean = |values: &[f64]| values.iter().sum::<f64>() / values.len() as f64;
    let max = |values: &[f64]| values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let pts_values: Vec<_> = frames
        .iter()
        .map(|frame| {
            frame["ptsErrorMicros"]
                .as_str()
                .and_then(|value| value.parse::<i64>().ok())
                .expect("validated PTS")
        })
        .collect();
    let max_pts_error = pts_values
        .iter()
        .map(|value| value.unsigned_abs())
        .max()
        .unwrap_or(0);
    let all_pts_within_tick = frames
        .iter()
        .all(|frame| frame["ptsWithinContainerTick"] == true);
    let transparent: u128 = frames
        .iter()
        .map(|frame| frame["pixels"]["transparentPixels"].as_u64().unwrap_or(0) as u128)
        .sum();
    let preserved: u128 = frames
        .iter()
        .map(|frame| {
            frame["pixels"]["transparentPixelsPreserved"]
                .as_u64()
                .unwrap_or(0) as u128
        })
        .sum();
    let exact = frames.iter().all(|frame| {
        frame["referenceHash"] == frame["decodedHash"]
            && metric(&frame["pixels"], "rgbMae") == 0.0
            && metric(&frame["pixels"], "alphaMae") == 0.0
            && metric(&frame["pixels"], "maxRgbError") == 0.0
            && metric(&frame["pixels"], "maxAlphaError") == 0.0
    });
    let lossless_profile = report["profile"] == "ffv1";
    let lossless_parity_passed = if lossless_profile {
        Some(exact && all_pts_within_tick)
    } else {
        None
    };
    let delivery_quality_passed =
        rgb_mae.iter().all(|value| *value <= 3.0) && alpha_mae.iter().all(|value| *value <= 1.0);
    let status = if all_pts_within_tick
        && if lossless_profile {
            lossless_parity_passed == Some(true)
        } else {
            delivery_quality_passed
        } {
        "PASS"
    } else {
        "FAIL"
    };
    json!({
        "status":status,
        "sampleCount":frames.len(),
        "pts":{
            "maxAbsErrorMicros":max_pts_error,
            "allWithinContainerTick":all_pts_within_tick,
            "outlier":worst_frame(frames, |frame| frame["ptsErrorMicros"].as_str().and_then(|v|v.parse::<i64>().ok()).map(i64::unsigned_abs).unwrap_or(u64::MAX) as f64)
        },
        "rgbMae":{"mean":mean(&rgb_mae),"max":max(&rgb_mae),"outlier":worst_frame(frames, |frame|metric(&frame["pixels"],"rgbMae"))},
        "alphaMae":{"mean":mean(&alpha_mae),"max":max(&alpha_mae),"outlier":worst_frame(frames, |frame|metric(&frame["pixels"],"alphaMae"))},
        "maxRgbError":{"max":max(&max_rgb),"outlier":worst_frame(frames, |frame|metric(&frame["pixels"],"maxRgbError"))},
        "maxAlphaError":{"max":max(&max_alpha),"outlier":worst_frame(frames, |frame|metric(&frame["pixels"],"maxAlphaError"))},
        "overToleranceRatio":{"max":max(&over_tolerance),"outlier":worst_frame(frames, |frame|metric(&frame["pixels"],"overToleranceRatio"))},
        "blackCompositeMae":{"max":max(&black_composite),"outlier":worst_frame(frames, |frame|metric(&frame["pixels"],"blackCompositeMae"))},
        "whiteCompositeMae":{"max":max(&white_composite),"outlier":worst_frame(frames, |frame|metric(&frame["pixels"],"whiteCompositeMae"))},
        "transparentPixelsSampled":transparent,
        "transparentPixelsPreservedSampled":preserved,
        "transparentPixelsPreservedRatio":if transparent == 0 {json!(1.0)} else {json!(preserved as f64/transparent as f64)},
        "thresholdExceedances":{
            "rgbMaeAbove3":rgb_mae.iter().filter(|value|**value > 3.0).count(),
            "alphaMaeAbove1":alpha_mae.iter().filter(|value|**value > 1.0).count(),
            "overToleranceRatioAbove0":over_tolerance.iter().filter(|value|**value > 0.0).count(),
            "ptsOutsideContainerTick":frames.iter().filter(|frame|frame["ptsWithinContainerTick"] != true).count()
        },
        "losslessParityPassed":lossless_parity_passed,
        "qualityThreshold":"RGB MAE <=3 and alpha MAE <=1 are descriptive delivery thresholds, not a lossless claim; FFV1 requires exact hashes and zero RGB/alpha/max error",
        "outlierDefinition":"sampled frame with the maximum value for each metric; no samples are dropped"
    })
}

pub fn capture_quality(engine: &RenderEngine, snapshot: &RenderSnapshot) -> Value {
    let options = CaptureOptions {
        sample_count: 12,
        columns: 4,
        thumbnail_width: 320,
        ..CaptureOptions::defaults()
    };
    let generation_start = Instant::now();
    let generation = engine.capture_window(snapshot, &options);
    let generation_ms = milliseconds(generation_start);
    let (generation, cache_hit) = match generation {
        Ok(generation) => {
            let start = Instant::now();
            let cache_hit = engine.capture_window(snapshot, &options);
            let cache_hit_ms = milliseconds(start);
            let generation_status = if generation["cacheHit"] == false {
                "PASS"
            } else {
                "DEGRADED"
            };
            let generation = json!({
                "status":generation_status,
                "milliseconds":generation_ms,
                "cacheHit":generation["cacheHit"],
                "captureHash":generation["captureHash"],
                "candidateFrameCount":generation["candidateFrameCount"],
                "thumbnailWidth":generation["thumbnailWidth"],
                "contactSheet":generation["contactSheets"][0],
                "relativePath":generation["relativePath"]
            });
            let cache_hit = match cache_hit {
                Ok(cache_hit) => {
                    let stable = generation["captureHash"] == cache_hit["captureHash"]
                        && generation["contactSheet"]["sha256"]
                            == cache_hit["contactSheets"][0]["sha256"];
                    json!({
                        "status":if cache_hit["cacheHit"] == true && stable {"PASS"} else {"FAIL"},
                        "milliseconds":cache_hit_ms,
                        "cacheHit":cache_hit["cacheHit"],
                        "captureHash":cache_hit["captureHash"],
                        "contactSheet":cache_hit["contactSheets"][0],
                        "receiptAndContactSheetHashStable":stable,
                        "includesArtifactHashVerification":true
                    })
                }
                Err(error) => json!({
                    "status":"FAIL",
                    "milliseconds":cache_hit_ms,
                    "cacheHit":null,
                    "error":error_value(&error)
                }),
            };
            (generation, cache_hit)
        }
        Err(error) => (
            json!({"status":"FAIL","milliseconds":generation_ms,"cacheHit":null,"error":error_value(&error)}),
            json!({"status":"BLOCKED","milliseconds":null,"cacheHit":null,"reason":"initial capture failed"}),
        ),
    };
    let speedup = if generation["status"] == "PASS" && cache_hit["status"] == "PASS" {
        match (
            generation["milliseconds"].as_f64(),
            cache_hit["milliseconds"].as_f64(),
        ) {
            (Some(generation), Some(cache_hit)) if generation > 0.0 && cache_hit > 0.0 => {
                json!(generation / cache_hit)
            }
            _ => Value::Null,
        }
    } else {
        Value::Null
    };
    let quality = measure_quality_audit(engine, snapshot, &options);
    let status = if [&generation, &cache_hit, &quality]
        .iter()
        .any(|record| record["status"] == "FAIL")
    {
        "FAIL"
    } else if [&generation, &cache_hit, &quality]
        .iter()
        .any(|record| record["status"] == "DEGRADED")
        || [&generation, &cache_hit, &quality]
            .iter()
            .any(|record| record["status"] == "BLOCKED")
    {
        "DEGRADED"
    } else {
        "PASS"
    };
    json!({
        "status":status,
        "options":options,
        "generation":generation,
        "cacheHit":cache_hit,
        "generationOverCacheHitWallTimeRatio":speedup,
        "qualityAudit":quality
    })
}

fn measure_quality_audit(
    engine: &RenderEngine,
    snapshot: &RenderSnapshot,
    capture: &CaptureOptions,
) -> Value {
    let times = parity_times(snapshot);
    let options = QualityOptions {
        capture: capture.clone(),
        export_locator: Some("golden.mkv".into()),
        export_profile: ExportProfile::Ffv1,
        export_times_micros: Some(times.into_iter().map(I64Micros::from_i64).collect()),
        ..QualityOptions::defaults()
    };
    let start = Instant::now();
    let result = engine.quality_audit(snapshot, &options);
    let elapsed = milliseconds(start);
    let result = match result {
        Ok(result) => result,
        Err(error) => {
            return json!({"status":"FAIL","milliseconds":elapsed,"error":error_value(&error)})
        }
    };
    let audit = &result["audit"];
    let schema = nle_core::schema::contract(nle_core::schema::Contract::Audit).validate(audit);
    let typed =
        serde_json::from_value::<next_nle_contracts::quality_audit::QualityAudit>(audit.clone());
    let schema_validation = json!({
        "status":if schema.is_ok() && typed.is_ok() {"PASS"} else {"FAIL"},
        "jsonSchema":"quality-audit.schema.json",
        "typedContract":"next_nle_contracts::quality_audit::QualityAudit",
        "schemaError":schema.as_ref().err().map(|error|format!("{error:?}")),
        "typedError":typed.as_ref().err().map(|error|error.to_string())
    });
    let status = if schema_validation["status"] == "FAIL" {
        "FAIL"
    } else {
        match audit["status"].as_str() {
            Some("pass") => "PASS",
            Some("fail") => "FAIL",
            Some("blocked") => "BLOCKED",
            _ => "FAIL",
        }
    };
    json!({
        "status":status,
        "milliseconds":elapsed,
        "auditStatus":audit["status"],
        "schemaVersion":audit["schemaVersion"],
        "summary":audit["summary"],
        "checks":audit["checks"],
        "relativePath":result["relativePath"],
        "exportParityRelativePath":result["exportParity"]["relativePath"],
        "schemaValidation":schema_validation,
        "methodology":result["methodology"]
    })
}

pub fn audio_alignment(root: &ProjectRoot, ffmpeg: &Ffmpeg, probe: &Value) -> Value {
    let has_audio = probe["streams"]
        .as_array()
        .map(|streams| streams.iter().any(|stream| stream["kind"] == "audio"))
        .unwrap_or(false);
    if !has_audio {
        return json!({
            "status":"BLOCKED",
            "optional":true,
            "reason":"generated fixture has no audio stream",
            "lossless":false
        });
    }
    let fixture_path = match root.resolve("fixture.mp4") {
        Ok(path) => path,
        Err(error) => {
            return json!({"status":"FAIL","optional":true,"stage":"source-path","error":error_value(&error)})
        }
    };
    let source_hash = match nle_media::hash_file(&fixture_path) {
        Ok(hash) => hash,
        Err(error) => return json!({"status":"FAIL","optional":true,"error":error_value(&error)}),
    };
    let mut project = fixtures::project(64, 36);
    project["assets"] = json!([{
        "id":"99999999-9999-4999-8999-999999999999",
        "kind":"footage",
        "relativePath":"fixture.mp4",
        "contentHash":source_hash,
        "probe":probe
    }]);
    project["tracks"] = json!([
        {
            "id":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaab",
            "kind":"video","name":"Audio alignment video","muted":false,"locked":false,
            "clips":[{
                "type":"footage","id":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
                "name":"Fixture","startMicros":"0","durationMicros":"1000000",
                "sourceInMicros":"0","assetId":"99999999-9999-4999-8999-999999999999",
                "playbackRate":{"numerator":1,"denominator":1}
            }]
        },
        {
            "id":"cccccccc-cccc-4ccc-8ccc-cccccccccccb",
            "kind":"audio","name":"Real fixture audio","muted":false,"locked":false,
            "clips":[{
                "type":"audio","id":"dddddddd-dddd-4ddd-8ddd-dddddddddddb",
                "name":"997Hz sine","startMicros":"0","durationMicros":"1000000",
                "sourceInMicros":"0","assetId":"99999999-9999-4999-8999-999999999999",
                "gainDb":0,"pan":0
            }]
        }
    ]);
    let editor = match nle_core::Editor::new(project) {
        Ok(editor) => editor,
        Err(error) => {
            return json!({"status":"FAIL","optional":true,"stage":"project","error":error})
        }
    };
    let engine = RenderEngine::new(root.clone(), ffmpeg.clone(), 16 * 1024 * 1024);
    let snapshot = match engine.snapshot(editor.snapshot(), None) {
        Ok(snapshot) => snapshot,
        Err(error) => {
            return json!({"status":"FAIL","optional":true,"stage":"snapshot","error":error_value(&error)})
        }
    };
    let locator = "m2-audio-alignment.mp4";
    let start = Instant::now();
    let exported = engine.export_profile(
        ExportRequest {
            snapshot: &snapshot,
            locator,
            start_us: 0,
            end_us: 1_000_000,
            voice: &[],
            profile: ExportProfile::H264,
        },
        |_, _, _| {},
    );
    let export_seconds = milliseconds(start) / 1000.0;
    let exported = match exported {
        Ok(exported) => exported,
        Err(error) => {
            return json!({"status":"FAIL","optional":true,"stage":"export","error":error_value(&error)})
        }
    };
    let parity_report = match engine.export_parity(ParityRequest {
        snapshot: &snapshot,
        locator,
        start_us: 0,
        times_us: &[0, 250_000, 750_000],
        profile: ExportProfile::H264,
        audio_end_us: Some(1_000_000),
    }) {
        Ok(report) => report,
        Err(error) => {
            return json!({
                "status":"FAIL","optional":true,"stage":"parity","error":error_value(&error),
                "export":export_identity(&engine,&snapshot,locator,&exported,export_seconds,ExportProfile::H264)
            })
        }
    };
    let parity = parity_summary(&parity_report);
    let audio = parity_report["audio"].clone();
    let status = if parity["status"] != "PASS" {
        "FAIL"
    } else if nle_media::consistency::audio_parity_passes(&audio) {
        "PASS"
    } else if audio["status"] == "measured" {
        "FAIL"
    } else {
        "DEGRADED"
    };
    json!({
        "status":status,
        "optional":true,
        "fixture":"fixture.mp4",
        "range":{"startMicros":"0","endMicros":"1000000","sampleRate":48000,"channels":2},
        "export":export_identity(&engine,&snapshot,locator,&exported,export_seconds,ExportProfile::H264),
        "reportedAcceleration":exported["acceleration"],
        "actualAcceleration":actual_acceleration(&exported["acceleration"]),
        "fallbacks":exported["fallbacks"],
        "parity":parity,
        "parityReport":parity_report,
        "audio":audio,
        "lossless":false,
        "acceptance":{"maxAbsOffsetFrames":1,"maxAbsSampleCountDeltaFrames":1,"maxChannelNormalizedRmsError":0.05},
        "note":"real sine/AAC delivery alignment; not a lossless audio or video claim"
    })
}
