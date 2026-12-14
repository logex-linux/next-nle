//! Deterministic diagnostic evidence, not semantic segmentation or text/OCR certification.
use crate::capture::CaptureOptions;
use crate::{MediaError, RenderEngine, RenderSnapshot, Result};
use next_nle_contracts::I64Micros;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
fn jump() -> f64 {
    0.12
}
fn overlap() -> f64 {
    0.25
}
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QualityOptions {
    #[serde(default)]
    pub capture: CaptureOptions,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub export_locator: Option<String>,
    #[serde(default)]
    pub export_profile: crate::export::ExportProfile,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub export_start_micros: Option<I64Micros>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub export_audio_end_micros: Option<I64Micros>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub export_times_micros: Option<Vec<I64Micros>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subject_box: Option<Value>,
    #[serde(default = "jump")]
    pub max_layout_jump: f64,
    #[serde(default = "overlap")]
    pub max_subject_overlap: f64,
}
impl Default for QualityOptions {
    fn default() -> Self {
        Self::defaults()
    }
}
impl QualityOptions {
    pub fn defaults() -> Self {
        serde_json::from_value(json!({})).unwrap()
    }
}
fn audit_time() -> Result<String> {
    let date = std::process::Command::new("/bin/date")
        .args(["-u", "+%Y-%m-%dT%H:%M:%SZ"])
        .output()?;
    if !date.status.success() {
        return Err(MediaError::new(
            "CLOCK_FAILED",
            "could not read UTC audit time",
        ));
    }
    String::from_utf8(date.stdout)
        .map_err(|_| MediaError::new("INVALID_UTF8", "audit clock not UTF8"))
}
fn audit_id(hash: &str) -> String {
    format!(
        "{}-{}-4{}-8{}-{}",
        &hash[..8],
        &hash[8..12],
        &hash[13..16],
        &hash[17..20],
        &hash[20..32]
    )
}
fn check(
    category: &str,
    status: &str,
    severity: &str,
    message: String,
    paths: &[Value],
    id: &str,
) -> Value {
    json!({"checkId":format!("{category}-{id}"),"category":category,"severity":severity,"status":status,"message":message,"evidencePaths":paths,"windowId":id})
}
/// Layout delta compares distinct sample times, including times in one nominal frame.
fn layout_is_measured(sampled: u64) -> bool {
    sampled >= 2
}
impl RenderEngine {
    pub fn quality_audit(
        &self,
        snapshot: &RenderSnapshot,
        options: &QualityOptions,
    ) -> Result<Value> {
        self.quality_audit_with_clock(snapshot, options, audit_time)
    }

    fn quality_audit_with_clock(
        &self,
        snapshot: &RenderSnapshot,
        options: &QualityOptions,
        created_at: impl FnOnce() -> Result<String>,
    ) -> Result<Value> {
        if !(0.0..=1.0).contains(&options.max_layout_jump)
            || !(0.0..=1.0).contains(&options.max_subject_overlap)
        {
            return Err(MediaError::new("INVALID_AUDIT", "thresholds must be0..1"));
        }
        if let Some(end) = options
            .export_audio_end_micros
            .as_ref()
            .map(I64Micros::as_i64)
        {
            let start = options
                .export_start_micros
                .as_ref()
                .map_or(0, I64Micros::as_i64);
            if options.export_locator.is_none()
                || start < 0
                || end <= start
                || end - start > 10_000_000
            {
                return Err(MediaError::new(
                    "INVALID_AUDIT",
                    "audio parity requires exportLocator and a positive at most10s window",
                ));
            }
        }
        if std::env::consts::ARCH != "aarch64" {
            return Err(MediaError::new("UNSUPPORTED_AUDIT_PLATFORM", "approved quality schema has no macOS Intel renderer platform; no fabricated arm64 tag"));
        }
        if let Some(rect) = &options.subject_box {
            if rect.as_object().map_or(true, |r| r.len() != 4)
                || rect["width"].as_f64().map_or(true, |n| n <= 0.0)
                || rect["height"].as_f64().map_or(true, |n| n <= 0.0)
            {
                return Err(MediaError::new(
                    "INVALID_AUDIT",
                    "subjectBox must contain exactly x,y,width,height with positive size",
                ));
            }
            for field in ["x", "y", "width", "height"] {
                if rect[field]
                    .as_f64()
                    .map_or(true, |n| !(0.0..=1.0).contains(&n))
                {
                    return Err(MediaError::new(
                        "INVALID_AUDIT",
                        "invalid normalized subjectBox",
                    ));
                }
            }
            if rect["x"].as_f64().unwrap() + rect["width"].as_f64().unwrap() > 1.0
                || rect["y"].as_f64().unwrap() + rect["height"].as_f64().unwrap() > 1.0
            {
                return Err(MediaError::new(
                    "INVALID_AUDIT",
                    "subjectBox outside viewport",
                ));
            }
        }
        let capture = self.capture_window(snapshot, &options.capture)?;
        let export_hash = options
            .export_locator
            .as_ref()
            .map(|p| crate::hash_file(&self.root.resolve(p)?))
            .transpose()?;
        let key = crate::digest(&crate::canonical_json(
            &json!({"version":6,"snapshot":snapshot.determinant,"options":options,"exportHash":export_hash}),
        )?);
        let path = format!(".analysis/{}/audit-{key}.json", snapshot.determinant);
        let output = self.root.output(&path)?;
        if output.try_exists()? {
            let cached = crate::cache::read_receipt(&output)?;
            self.validate_audit_receipt(&cached, snapshot, &capture, &key, &path)?;
            return Ok(cached);
        }
        let mut checks = Vec::new();
        let mut windows = Vec::new();
        let has_footage = snapshot.project["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|t| t["clips"].as_array().unwrap())
            .any(|c| c["type"] == "footage");
        for window in capture["motionWindows"].as_array().unwrap() {
            let id = window["windowId"].as_str().unwrap();
            let evidence = vec![window["contactSheetPath"].clone()];
            let mut metrics = window["metrics"].clone();
            let mut max_overlap = 0.0f64;
            let mut measured = false;
            let mut occlusions = 0;
            let mut safe_violations = 0u64;
            for frame in window["frames"].as_array().unwrap() {
                let time = nle_core::timeline::micros(&frame["timeMicros"])?;
                let foreground = self.render_foreground_frame(snapshot, time)?;
                let outside = crate::capture::foreground_safe_outside_ratio(
                    &foreground,
                    &snapshot.canvas,
                    options.capture.thumbnail_width,
                )?;
                safe_violations += u64::from(outside > 0.001);
                let bbox = options.subject_box.as_ref().or_else(|| {
                    if has_footage {
                        frame["visual"]["salientRegion"]
                            .get("bbox")
                            .filter(|b| !b.is_null())
                    } else {
                        None
                    }
                });
                if let Some(bbox) = bbox {
                    let score = self.mg_subject_overlap(snapshot, time, bbox)?;
                    max_overlap = max_overlap.max(score);
                    occlusions += usize::from(score > options.max_subject_overlap);
                    measured = true;
                }
            }
            metrics["subjectOverlapScore"] = max_overlap.into();
            metrics["subjectOcclusions"] = occlusions.into();
            metrics["safeAreaViolations"] = safe_violations.into();
            let safe = safe_violations;
            let layout = metrics["layoutJumpScore"].as_f64().unwrap();
            let sampled = window["candidateCount"].as_u64().unwrap_or_default();
            let layout_measured = layout_is_measured(sampled);
            checks.push(check("safe_area",if safe==0{"pass"}else{"fail"},"warning",format!("{safe} sampled foreground-alpha intrusion frames against configured safeArea; foreground intent requires review"),&evidence,id));
            checks.push(check(
                "layout_jump",
                if !layout_measured {
                    "blocked"
                } else if layout <= options.max_layout_jump {
                    "pass"
                } else {
                    "fail"
                },
                "warning",
                if layout_measured {
                    format!(
                        "sampled adjacent RGB layout delta={layout:.6}, limit={:.6}",
                        options.max_layout_jump
                    )
                } else {
                    format!(
                        "{sampled} distinct sample(s) across frames {}..={}, need at least two to measure layout delta (limit={:.6})",
                        window["startFrame"], window["endFrame"], options.max_layout_jump
                    )
                },
                &evidence,
                id,
            ));
            checks.push(check(
                "subject_occlusion",
                if !measured {
                    "blocked"
                } else if occlusions == 0 {
                    "pass"
                } else {
                    "fail"
                },
                "warning",
                format!(
                    "MG alpha overlap={max_overlap:.6}; {}",
                    if measured {
                        "supplied or contrast-saliency subject candidate, not semantic segmentation"
                    } else {
                        "no footage subject evidence or supplied subjectBox"
                    }
                ),
                &evidence,
                id,
            ));
            windows.push(json!({"windowId":window["windowId"],"startFrame":window["startFrame"],"endFrame":window["endFrame"],"startTimeMicros":window["startTimeMicros"],"endTimeMicros":window["endTimeMicros"],"contactSheetPath":window["contactSheetPath"],"metrics":metrics}));
        }
        let mut representatives = capture["representativeFrames"].as_array().unwrap().clone();
        let mut opening_options = CaptureOptions::defaults();
        opening_options.times_micros = Some(vec![I64Micros::from_i64(0)]);
        opening_options.sample_count = 1;
        match self.capture_window(snapshot, &opening_options) {
            Ok(opening) => {
                let frame = &opening["motionWindows"][0]["frames"][0];
                let metrics = &frame["metrics"];
                let readable = metrics["meanLuma"].as_f64().unwrap() >= 0.01
                    && metrics["visibleRatio"].as_f64().unwrap() >= 0.01;
                checks.push(check(
                    "continuity",
                    if readable { "pass" } else { "fail" },
                    "error",
                    format!(
                        "t=0 visibleRatio={}, meanLuma={}; black/empty screening only, not OCR",
                        metrics["visibleRatio"], metrics["meanLuma"]
                    ),
                    &[frame["path"].clone()],
                    "opening",
                ));
                if !representatives.iter().any(|f| f["timeMicros"] == "0") {
                    let mut rep = opening["representativeFrames"][0].clone();
                    rep["frameId"] = "opening-global-0".into();
                    representatives.insert(0, rep);
                }
            }
            Err(error) => checks.push(check(
                "continuity",
                "blocked",
                "error",
                format!("opening capture blocked: {}: {}", error.code, error.message),
                &[],
                "opening",
            )),
        }
        checks.push(check("determinism","pass","info","immutable snapshot, versioned determinants and verified artifact hashes; unchanged requests reuse evidence".into(),&[capture["relativePath"].clone()],"snapshot"));
        let mut parity = Value::Null;
        if let Some(locator) = &options.export_locator {
            let times = if let Some(times) = &options.export_times_micros {
                times.iter().map(I64Micros::as_i64).collect::<Vec<_>>()
            } else {
                representatives
                    .iter()
                    .map(|f| nle_core::timeline::micros(&f["timeMicros"]))
                    .collect::<nle_core::Result<Vec<_>>>()?
            };
            if times.len() > 32 {
                return Err(MediaError::new(
                    "RESOURCE_LIMIT",
                    "specify at most32 exportTimesMicros",
                ));
            }
            parity = self.export_parity(crate::consistency::ParityRequest {
                snapshot,
                locator,
                start_us: options
                    .export_start_micros
                    .as_ref()
                    .map_or(0, I64Micros::as_i64),
                times_us: &times,
                profile: options.export_profile,
                audio_end_us: options
                    .export_audio_end_micros
                    .as_ref()
                    .map(I64Micros::as_i64),
            })?;
            let acceptable = parity["frames"].as_array().unwrap().iter().all(|f| {
                f["ptsWithinContainerTick"] == true
                    && (if options.export_profile == crate::export::ExportProfile::Ffv1 {
                        f["referenceHash"] == f["decodedHash"]
                    } else {
                        f["pixels"]["alphaMae"].as_f64() == Some(0.0)
                            && f["pixels"]["overToleranceRatio"]
                                .as_f64()
                                .is_some_and(|v| v <= 0.05)
                    })
                    && f["pixels"]["rgbMae"].as_f64().unwrap()
                        <= if options.export_profile == crate::export::ExportProfile::Ffv1 {
                            0.0
                        } else {
                            3.0
                        }
            });
            checks.push(check("export_parity",if acceptable{"pass"}else{"fail"},"error","decoded export RGBA hashes for FFV1; RGB MAE/alpha/outlier and PTS limits for delivery; requested default-mix audio alignment is reported separately".into(),&[parity["relativePath"].clone()],"export"));
        }
        let passed = checks.iter().filter(|c| c["status"] == "pass").count();
        let failed = checks.iter().filter(|c| c["status"] == "fail").count();
        let blocked = checks.iter().filter(|c| c["status"] == "blocked").count();
        let warnings = checks
            .iter()
            .filter(|c| c["severity"] == "warning" && c["status"] != "pass")
            .count();
        let created = created_at()?;
        let fps = &snapshot.project["timebase"]["fps"];
        let seed = snapshot.project["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|t| t["clips"].as_array().unwrap())
            .find_map(|c| c["seed"].as_u64())
            .unwrap_or(0);
        let report = json!({"schemaVersion":"1.1.0","auditId":audit_id(&key),"projectId":snapshot.project["id"],"revision":snapshot.project["revision"],"createdAt":created.trim(),"renderer":{"version":"next-nle-media-m2","platform":"macos-arm64","fpsNumerator":fps["numerator"],"fpsDenominator":fps["denominator"],"seed":seed,"handoffDigest":format!("sha256:{}",snapshot.determinant),"pipeline":"preview-frame-export-shared"},"status":if failed>0{"fail"}else if blocked>0{"blocked"}else{"pass"},"summary":{"passed":passed,"failed":failed,"warnings":warnings,"score":100.0*passed as f64/checks.len()as f64},"representativeFrames":representatives,"motionWindows":windows,"contactSheets":capture["contactSheets"],"finalFreezeFrame":capture["finalFreezeFrame"],"checks":checks});
        let result = json!({"audit":report,"snapshotHash":snapshot.determinant,"relativePath":path,"capture":capture,"exportParity":parity,"methodology":"thumbnail-alpha-safe-area + sampled-RGB-jump + nonblack-opening + optional supplied/contrast subject candidate; no OCR or semantic subject model"});
        if let Some(winner) = crate::cache::publish_receipt(&output, &result)? {
            self.validate_audit_receipt(&winner, snapshot, &result["capture"], &key, &path)?;
            let mut comparable = result;
            comparable["audit"]["createdAt"] = winner["audit"]["createdAt"].clone();
            comparable["capture"]["cacheHit"] = winner["capture"]["cacheHit"].clone();
            if comparable != winner {
                return Err(MediaError::new(
                    "CACHE_CONFLICT",
                    "same audit key produced different evidence",
                ));
            }
            return Ok(winner);
        }
        Ok(result)
    }
    fn validate_audit_receipt(
        &self,
        cached: &Value,
        snapshot: &RenderSnapshot,
        capture: &Value,
        key: &str,
        path: &str,
    ) -> Result<()> {
        let report = &cached["audit"];
        let corrupt = || {
            MediaError::new(
                "CACHE_CORRUPT",
                "audit receipt structure or identity differs",
            )
        };
        nle_core::schema::contract(nle_core::schema::Contract::Audit)
            .validate(report)
            .map_err(|_| corrupt())?;
        if cached["snapshotHash"] != snapshot.determinant
            || cached["relativePath"] != path
            || cached["capture"].get("captureHash") != capture.get("captureHash")
            || report["projectId"] != snapshot.project["id"]
            || report["revision"] != snapshot.project["revision"]
            || report["auditId"] != audit_id(key)
        {
            return Err(corrupt());
        }
        for frame in report["representativeFrames"]
            .as_array()
            .unwrap()
            .iter()
            .chain(report["contactSheets"].as_array().unwrap())
            .chain(std::iter::once(&report["finalFreezeFrame"]))
        {
            if crate::hash_file(
                &self
                    .root
                    .resolve(frame["path"].as_str().ok_or_else(corrupt)?)?,
            )? != frame["sha256"].as_str().ok_or_else(corrupt)?
            {
                return Err(corrupt());
            }
        }
        Ok(())
    }
    fn mg_subject_overlap(
        &self,
        snapshot: &RenderSnapshot,
        time: i64,
        bbox: &Value,
    ) -> Result<f64> {
        let mut coverage = 0.0f64;
        for clip in snapshot.project["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["muted"] != true)
            .flat_map(|t| t["clips"].as_array().unwrap())
            .filter(|c| c["type"] == "mg")
        {
            let start = nle_core::timeline::micros(&clip["startMicros"])?;
            let end = start + nle_core::timeline::micros(&clip["durationMicros"])?;
            if time < start || time >= end {
                continue;
            }
            let cache = snapshot
                .mg
                .get(clip["id"].as_str().unwrap())
                .ok_or_else(|| {
                    MediaError::new("MG_CACHE_MISSING", "MG overlap requires bound cache")
                })?;
            let fps = &snapshot.project["timebase"]["fps"];
            let index = (i128::from(time - start) * i128::from(fps["numerator"].as_i64().unwrap())
                / (1_000_000 * i128::from(fps["denominator"].as_i64().unwrap())))
                as u64;
            let frame = cache.frame(&self.root, index)?;
            let x = (bbox["x"].as_f64().unwrap() * f64::from(frame.width)) as u32;
            let y = (bbox["y"].as_f64().unwrap() * f64::from(frame.height)) as u32;
            let right = ((bbox["x"].as_f64().unwrap() + bbox["width"].as_f64().unwrap())
                * f64::from(frame.width))
            .ceil() as u32;
            let bottom = ((bbox["y"].as_f64().unwrap() + bbox["height"].as_f64().unwrap())
                * f64::from(frame.height))
            .ceil() as u32;
            let mut sum = 0u64;
            let mut count = 0u64;
            for py in y..bottom.min(frame.height) {
                for px in x..right.min(frame.width) {
                    sum += u64::from(frame.rgba[((py * frame.width + px) * 4 + 3) as usize]);
                    count += 1;
                }
            }
            let ratio = if count == 0 {
                0.0
            } else {
                sum as f64 / (count as f64 * 255.0)
            };
            coverage = 1.0 - (1.0 - coverage) * (1.0 - ratio);
        }
        Ok(coverage.clamp(0.0, 1.0))
    }
}

#[cfg(all(test, target_arch = "aarch64"))]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn concurrent_cold_audits_reuse_the_same_verified_receipt() {
        let path = crate::temporary_sibling(&std::env::temp_dir().join("nle-audit")).unwrap();
        std::fs::create_dir(&path).unwrap();
        struct Scratch(std::path::PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                std::fs::remove_dir_all(&self.0).unwrap();
            }
        }
        let scratch = Scratch(path);
        let root = crate::ProjectRoot::new(&scratch.0).unwrap();
        let ffmpeg = crate::Ffmpeg::discover(crate::MediaConfig {
            ffmpeg: Some("/usr/bin/true".into()),
            ..crate::MediaConfig::default()
        })
        .unwrap();
        let engine = RenderEngine::new(root, ffmpeg, 1024 * 1024);
        let mut project: Value = serde_json::from_str(include_str!(
            "../../../packages/contracts/fixtures/project.valid.json"
        ))
        .unwrap();
        project["tracks"] = json!([]);
        project["canvases"] = json!([project["canvases"][0].clone()]);
        project["canvases"][0]["width"] = 96.into();
        project["canvases"][0]["height"] = 54.into();
        let snapshot = engine.snapshot(project.into(), None).unwrap();
        let options: QualityOptions = serde_json::from_value(json!({
            "capture": {"startMicros":"0", "endMicros":"100000", "sampleCount":2, "thumbnailWidth":96}
        }))
        .unwrap();
        let deadline = Duration::from_secs(10);
        let (ready_tx, ready_rx) = mpsc::channel();
        let winner = std::thread::scope(|scope| {
            let (release_tx, release_rx) = mpsc::channel();
            let first_ready = ready_tx.clone();
            let snapshot = &snapshot;
            let options = &options;
            let engine = &engine;
            let first = scope.spawn(move || {
                engine.quality_audit_with_clock(snapshot, options, || {
                    first_ready.send(()).unwrap();
                    release_rx.recv_timeout(deadline).unwrap();
                    Ok("2026-12-11T12:00:00Z".into())
                })
            });
            ready_rx.recv_timeout(deadline).unwrap();
            // Both calls miss the audit cache before either publishes.
            let second = engine
                .quality_audit_with_clock(snapshot, options, || Ok("2026-12-11T12:00:01Z".into()));
            release_tx.send(()).unwrap();
            let first = first.join().unwrap().unwrap();
            let second = second.unwrap();
            assert_eq!(first, second);
            assert_eq!(second["audit"]["createdAt"], "2026-12-11T12:00:01Z");
            second
        });
        assert_eq!(engine.quality_audit(&snapshot, &options).unwrap(), winner);

        // Model an interruption after publishing the checksum, before the JSON.
        let receipt = engine
            .root
            .resolve(winner["relativePath"].as_str().unwrap())
            .unwrap();
        std::fs::remove_file(&receipt).unwrap();
        let recovered = engine
            .quality_audit_with_clock(&snapshot, &options, || Ok("2026-12-11T12:00:02Z".into()))
            .unwrap();
        assert_eq!(recovered["audit"]["createdAt"], "2026-12-11T12:00:02Z");
        assert_eq!(
            engine.quality_audit(&snapshot, &options).unwrap(),
            recovered
        );
    }
}

#[cfg(test)]
mod layout_tests {
    use super::layout_is_measured;

    #[test]
    fn one_sample_cannot_measure_layout_delta() {
        assert!(!layout_is_measured(1));
    }

    #[test]
    fn no_samples_cannot_measure_layout_delta() {
        assert!(!layout_is_measured(0));
    }

    #[test]
    fn two_or_more_distinct_samples_measure_the_window() {
        assert!(layout_is_measured(2));
        assert!(layout_is_measured(24));
    }
}
