//! Deterministic diagnostic evidence, not semantic segmentation or text/OCR certification.
use crate::capture::CaptureOptions;
use crate::{MediaError, RenderEngine, RenderSnapshot, Result};
use next_nle_contracts::{
    I64Micros, PerceptionRect, SubjectEvidence, SubjectEvidenceClass, VariantSelection,
};
use serde::de::Error as DeError;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io::Read;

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
    /// v1.2 discriminated subject evidence: an approved anchor id, or an explicit reviewed
    /// manual box with actor and rationale. Mutually exclusive with the legacy `subjectBox`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "strict_subject_evidence"
    )]
    pub subject_evidence: Option<SubjectEvidence>,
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
/// Strict parse of the discriminated evidence field: the exact key set of the selected mode is
/// required, manual evidence needs a non-empty actor and rationale, and nothing else is
/// accepted next to it.
fn strict_subject_evidence<'de, D>(
    deserializer: D,
) -> std::result::Result<Option<SubjectEvidence>, D::Error>
where
    D: Deserializer<'de>,
{
    let Some(value) = Option::<Value>::deserialize(deserializer)? else {
        return Ok(None);
    };
    let object = value
        .as_object()
        .ok_or_else(|| D::Error::custom("subjectEvidence must be an object"))?;
    let keys: BTreeSet<&str> = object.keys().map(String::as_str).collect();
    let expected: BTreeSet<&str> = match object.get("mode").and_then(Value::as_str) {
        Some("approved_anchor") => ["anchorId", "mode"].into_iter().collect(),
        Some("manual") => ["actor", "box", "mode", "rationale"].into_iter().collect(),
        _ => {
            return Err(D::Error::custom(
                "subjectEvidence mode must be approved_anchor or manual",
            ))
        }
    };
    if keys != expected {
        return Err(D::Error::custom(
            "subjectEvidence carries unknown, missing or conflicting fields",
        ));
    }
    let evidence: SubjectEvidence =
        serde_json::from_value(value).map_err(|error| D::Error::custom(error.to_string()))?;
    if let SubjectEvidence::Manual {
        actor, rationale, ..
    } = &evidence
    {
        if actor.trim().is_empty() || rationale.trim().is_empty() {
            return Err(D::Error::custom(
                "manual subject evidence requires a non-empty actor and rationale",
            ));
        }
    }
    Ok(Some(evidence))
}

/// Which subject measurement an audit actually consumed.
#[derive(Debug, Clone)]
enum SubjectSource {
    /// No v1.2 evidence field: the legacy `subjectBox` and the legacy heuristic fallback.
    Legacy { box_value: Option<Value> },
    Approved {
        anchor_id: String,
        resolved: ApprovedSubject,
    },
    Manual {
        bounds: Value,
        actor: String,
        rationale: String,
    },
    /// Evidence was requested but cannot be resolved. Blocked; never substituted.
    Unresolved { reason: String },
}

fn micros_of(value: &Value) -> Option<i64> {
    value.as_str().and_then(|text| text.parse::<i64>().ok())
}

/// A reviewed rectangle is only measurement when it is a real, bounded perception rectangle.
fn checked_bounds(value: &Value) -> Option<Value> {
    let rect = PerceptionRect::new(
        value["x"].as_f64()?,
        value["y"].as_f64()?,
        value["width"].as_f64()?,
        value["height"].as_f64()?,
    )
    .ok()?;
    serde_json::to_value(rect).ok()
}

/// The audit target's tagged selection comes from the pinned snapshot itself:
/// `base:` is the base program and `variant:<id>` is the single-variant program.
/// The native Program/QC/export lane has no matrix identity (Sprint 1), so a
/// matrix target is not evidence for it and a matrix run never aliases a single
/// variant. A run recorded under any other selection identity stays blocked.
fn snapshot_selection(snapshot: &RenderSnapshot) -> Option<VariantSelection> {
    if snapshot.variant == "base:" {
        return Some(VariantSelection::Base);
    }
    snapshot
        .variant
        .strip_prefix("variant:")
        .filter(|id| !id.is_empty())
        .map(|id| VariantSelection::Single {
            variant_id: id.to_owned(),
        })
}

#[derive(Debug, Clone)]
struct ApprovedSubject {
    anchor_start: i64,
    anchor_end: i64,
    observation_start: i64,
    observation_end: i64,
    bounds: Value,
}

impl ApprovedSubject {
    /// The reviewed rectangle applies only to a frame time that is inside both the approved
    /// anchor interval and the recorded observation interval.
    fn covers(&self, time: i64) -> bool {
        let start = self.anchor_start.max(self.observation_start);
        let end = self.anchor_end.min(self.observation_end);
        start < end && time >= start && time < end
    }
}

/// Resolve an approved, same-context semantic subject anchor to its reviewed rectangle and
/// bind it to the actual rendered picture. Anything short of complete evidence returns `None`
/// (blocked), never a heuristic or zero-area substitute.
fn resolve_approved_subject(
    engine: &RenderEngine,
    snapshot: &RenderSnapshot,
    anchor_id: &str,
) -> Result<Option<ApprovedSubject>> {
    let Some(anchor) = snapshot
        .semantic_anchors
        .iter()
        .find(|anchor| anchor["id"] == anchor_id)
    else {
        return Ok(None);
    };
    if anchor["review"]["status"] != "approved"
        || anchor["kind"] != "subject"
        || !anchor["review"]["actor"]
            .as_str()
            .is_some_and(|actor| !actor.trim().is_empty())
    {
        return Ok(None);
    }
    let (Some(run_id), Some(observation_id)) = (
        anchor["source"]["runId"].as_str(),
        anchor["source"]["observationId"].as_str(),
    ) else {
        return Ok(None);
    };
    let Some(run) = snapshot.project["perceptionRuns"]
        .as_array()
        .and_then(|runs| runs.iter().find(|run| run["id"] == run_id))
    else {
        return Ok(None);
    };
    if run["projectId"] != snapshot.project["id"] || run["canvasId"] != snapshot.canvas["id"] {
        return Ok(None);
    }
    // A recorded run may be older than the current revision, but it may never be from the
    // future of the project that is being audited.
    let source_revision = run["sourceRevision"].as_u64();
    let project_revision = snapshot.project["revision"].as_u64();
    if source_revision
        .zip(project_revision)
        .map_or(true, |(source, project)| source > project)
    {
        return Ok(None);
    }
    let selection = serde_json::from_value::<VariantSelection>(run["selection"].clone()).ok();
    if selection.is_none() || selection != snapshot_selection(snapshot) {
        return Ok(None);
    }
    // Bind the run to the picture (or live-action plate) it claims to have measured. A
    // different MG source changes the picture determinant even when project/canvas/selection/
    // time are unchanged; a plate-domain run stays valid across MG insertion because its
    // fingerprint covers only the non-MG plate identity and plate frames.
    let fingerprint = match run.get("evidenceDomain") {
        None => {
            crate::perception::recorded_run_input_fingerprint_with_engine(engine, snapshot, run)
        }
        Some(Value::String(domain)) if domain == "picture" => {
            crate::perception::recorded_run_input_fingerprint_with_engine(engine, snapshot, run)
        }
        Some(Value::String(domain)) if domain == "plate" => {
            crate::perception::recorded_run_plate_input_fingerprint_with_engine(
                engine, snapshot, run,
            )
        }
        _ => return Ok(None),
    };
    let Ok(expected) = fingerprint else {
        return Ok(None);
    };
    if run["inputFingerprint"].as_str() != Some(expected.as_str()) {
        return Ok(None);
    }
    let Some(observation) = run["observations"].as_array().and_then(|observations| {
        observations
            .iter()
            .find(|observation| observation["observationId"] == observation_id)
    }) else {
        return Ok(None);
    };
    if observation["classification"] != "semantic" || checked_bounds(&observation["bbox"]).is_none()
    {
        return Ok(None);
    }
    let (Some(observation_start), Some(observation_end)) = (
        micros_of(&observation["startMicros"]),
        micros_of(&observation["endMicros"]),
    ) else {
        return Ok(None);
    };
    let (Some(anchor_start), Some(anchor_end)) = (
        micros_of(&anchor["startMicros"]),
        micros_of(&anchor["endMicros"]),
    ) else {
        return Ok(None);
    };
    if observation_end <= observation_start || anchor_end <= anchor_start {
        return Ok(None);
    }
    let Some(bounds) = checked_bounds(&anchor["bbox"]) else {
        return Ok(None);
    };
    Ok(Some(ApprovedSubject {
        anchor_start,
        anchor_end,
        observation_start,
        observation_end,
        bounds,
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubjectVerdict {
    Pass,
    Fail,
    Blocked,
}

/// A subject check may only pass when every evaluated frame carried the same approved/manual
/// evidence. A heuristic saliency box is never an approved subject, even with zero overlap.
fn subject_verdict(
    source: &SubjectSource,
    measured_frames: usize,
    total_frames: usize,
    occlusions: usize,
) -> SubjectVerdict {
    let complete = total_frames > 0 && measured_frames == total_frames;
    if !complete {
        return SubjectVerdict::Blocked;
    }
    match source {
        SubjectSource::Approved { .. } | SubjectSource::Manual { .. } => {
            if occlusions == 0 {
                SubjectVerdict::Pass
            } else {
                SubjectVerdict::Fail
            }
        }
        // The legacy supplied box keeps M2's manual-measurement behavior.
        SubjectSource::Legacy { box_value: Some(_) } => {
            if occlusions == 0 {
                SubjectVerdict::Pass
            } else {
                SubjectVerdict::Fail
            }
        }
        // Legacy auto-saliency is a heuristic candidate, never an approved subject.
        SubjectSource::Legacy { box_value: None } => SubjectVerdict::Blocked,
        SubjectSource::Unresolved { .. } => SubjectVerdict::Blocked,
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
        if options.subject_evidence.is_some() && options.subject_box.is_some() {
            return Err(MediaError::new(
                "SUBJECT_EVIDENCE_CONFLICT",
                "subjectEvidence and the legacy subjectBox are mutually exclusive",
            ));
        }
        let subject = match &options.subject_evidence {
            None => SubjectSource::Legacy {
                box_value: options.subject_box.clone(),
            },
            Some(SubjectEvidence::ApprovedAnchor { anchor_id }) => {
                match resolve_approved_subject(self, snapshot, anchor_id)? {
                    Some(resolved) => SubjectSource::Approved {
                        anchor_id: anchor_id.clone(),
                        resolved,
                    },
                    None => SubjectSource::Unresolved {
                        reason: "approved-anchor subject evidence could not be resolved against this project/run/canvas/selection/time or the recorded picture snapshot".into(),
                    },
                }
            }
            Some(SubjectEvidence::Manual {
                bounds,
                actor,
                rationale,
            }) => SubjectSource::Manual {
                bounds: serde_json::to_value(bounds)?,
                actor: actor.clone(),
                rationale: rationale.clone(),
            },
        };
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
        self.validate_behind_subject_opacity(snapshot)?;
        let capture = self.capture_window(snapshot, &options.capture)?;
        let export_hash = options
            .export_locator
            .as_ref()
            .map(|p| crate::hash_file(&self.root.resolve(p)?))
            .transpose()?;
        let key = crate::digest(&crate::canonical_json(
            &json!({"version":7,"snapshot":snapshot.determinant,"options":options,"exportHash":export_hash}),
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
        let mut subject_checks = 0usize;
        let mut subject_blocks = 0usize;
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
            let mut measured_frames = 0usize;
            let mut occlusions = 0;
            let mut safe_violations = 0u64;
            let frames = window["frames"].as_array().unwrap();
            for frame in frames {
                let time = nle_core::timeline::micros(&frame["timeMicros"])?;
                let foreground = self.render_foreground_frame(snapshot, time)?;
                let outside = crate::capture::foreground_safe_outside_ratio(
                    &foreground,
                    &snapshot.canvas,
                    options.capture.thumbnail_width,
                )?;
                safe_violations += u64::from(outside > 0.001);
                let bbox = match &subject {
                    SubjectSource::Legacy {
                        box_value: Some(value),
                    } => Some(value.clone()),
                    SubjectSource::Legacy { box_value: None } => {
                        if has_footage {
                            frame["visual"]["salientRegion"]
                                .get("bbox")
                                .filter(|b| !b.is_null())
                                .cloned()
                        } else {
                            None
                        }
                    }
                    // The approved rectangle only applies where both the recorded anchor and
                    // observation intervals really cover the evaluated frame time. No frame
                    // borrows another frame's evidence.
                    SubjectSource::Approved { resolved, .. } => {
                        if resolved.covers(time) {
                            Some(resolved.bounds.clone())
                        } else {
                            None
                        }
                    }
                    SubjectSource::Manual { bounds, .. } => Some(bounds.clone()),
                    SubjectSource::Unresolved { .. } => None,
                };
                if let Some(bbox) = bbox {
                    let score = self.mg_subject_overlap(snapshot, time, &bbox)?;
                    max_overlap = max_overlap.max(score);
                    occlusions += usize::from(score > options.max_subject_overlap);
                    measured_frames += 1;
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
            let total_frames = frames.len();
            let (evidence_class, message) = match (&subject, measured_frames, total_frames) {
                (SubjectSource::Approved { .. }, 0, _) => (
                    Some(SubjectEvidenceClass::Missing),
                    format!("MG alpha overlap={max_overlap:.6}; no evaluated frame had approved-anchor subject evidence matching this project/run/canvas/selection/time, so no subject box was substituted"),
                ),
                (SubjectSource::Approved { .. }, measured, total) if measured < total => (
                    Some(SubjectEvidenceClass::Missing),
                    format!("MG alpha overlap={max_overlap:.6}; only {measured}/{total} evaluated frames had matching approved-anchor subject evidence; missing frames stay blocked"),
                ),
                (SubjectSource::Approved { .. }, _, _) => (
                    Some(SubjectEvidenceClass::ApprovedAnchor),
                    format!("MG alpha overlap={max_overlap:.6}; approved review-anchored subject bounds from a recorded perception run, not semantic segmentation"),
                ),
                (SubjectSource::Manual { .. }, 0, _) => (
                    Some(SubjectEvidenceClass::Missing),
                    format!("MG alpha overlap={max_overlap:.6}; reviewed manual subject bounds could not be measured on any evaluated frame"),
                ),
                (SubjectSource::Manual { .. }, measured, total) if measured < total => (
                    Some(SubjectEvidenceClass::Missing),
                    format!("MG alpha overlap={max_overlap:.6}; only {measured}/{total} evaluated frames carried reviewed manual subject bounds"),
                ),
                (SubjectSource::Manual { .. }, _, _) => (
                    Some(SubjectEvidenceClass::Manual),
                    format!("MG alpha overlap={max_overlap:.6}; reviewed manual subject evidence, not approved perception"),
                ),
                (SubjectSource::Unresolved { reason }, _, _) => (
                    Some(SubjectEvidenceClass::Missing),
                    format!("MG alpha overlap={max_overlap:.6}; approved-anchor subject evidence could not be resolved: {reason}; no subject box was substituted"),
                ),
                (SubjectSource::Legacy { box_value: Some(_) }, 0, _) => (
                    None,
                    format!("MG alpha overlap={max_overlap:.6}; supplied subject candidate could not be measured on any evaluated frame"),
                ),
                (SubjectSource::Legacy { box_value: Some(_) }, measured, total) if measured < total => (
                    None,
                    format!("MG alpha overlap={max_overlap:.6}; supplied subject candidate covered only {measured}/{total} evaluated frames"),
                ),
                (SubjectSource::Legacy { box_value: Some(_) }, _, _) => (
                    None,
                    format!("MG alpha overlap={max_overlap:.6}; supplied or contrast-saliency subject candidate, not semantic segmentation"),
                ),
                (SubjectSource::Legacy { box_value: None }, 0, _) => (
                    Some(SubjectEvidenceClass::Missing),
                    format!("MG alpha overlap={max_overlap:.6}; no footage subject evidence or supplied subjectBox"),
                ),
                (SubjectSource::Legacy { box_value: None }, measured, total) => (
                    Some(SubjectEvidenceClass::Heuristic),
                    format!("MG alpha overlap={max_overlap:.6}; heuristic RGBA saliency on {measured}/{total} evaluated frames is not an approved subject; blocked"),
                ),
            };
            let verdict = subject_verdict(&subject, measured_frames, total_frames, occlusions);
            let mut subject_check = check(
                "subject_occlusion",
                match verdict {
                    SubjectVerdict::Pass => "pass",
                    SubjectVerdict::Fail => "fail",
                    SubjectVerdict::Blocked => "blocked",
                },
                "warning",
                message,
                &evidence,
                id,
            );
            if let Some(class) = evidence_class {
                subject_check["subjectEvidence"] = json!(class);
            }
            subject_checks += 1;
            if subject_check["status"] == "blocked" {
                subject_blocks += 1;
            }
            checks.push(subject_check);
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
        let mut report = json!({"schemaVersion":"1.1.0","auditId":audit_id(&key),"projectId":snapshot.project["id"],"revision":snapshot.project["revision"],"createdAt":created.trim(),"renderer":{"version":"next-nle-media-m2","platform":"macos-arm64","fpsNumerator":fps["numerator"],"fpsDenominator":fps["denominator"],"seed":seed,"handoffDigest":format!("sha256:{}",snapshot.determinant),"pipeline":"preview-frame-export-shared"},"status":if failed>0{"fail"}else if blocked>0{"blocked"}else{"pass"},"summary":{"passed":passed,"failed":failed,"warnings":warnings,"score":100.0*passed as f64/checks.len()as f64},"representativeFrames":representatives,"motionWindows":windows,"contactSheets":capture["contactSheets"],"finalFreezeFrame":capture["finalFreezeFrame"],"checks":checks});
        // The audit names the evidence it actually consumed, and only that.
        match &subject {
            SubjectSource::Approved { anchor_id, .. }
                if subject_checks > 0 && subject_blocks == 0 =>
            {
                report["subjectEvidence"] =
                    json!({"mode": "approved_anchor", "anchorId": anchor_id});
            }
            SubjectSource::Manual {
                bounds,
                actor,
                rationale,
            } if subject_checks > 0 && subject_blocks == 0 => {
                report["subjectEvidence"] = json!({
                    "mode": "manual",
                    "box": bounds,
                    "actor": actor,
                    "rationale": rationale,
                });
            }
            _ => {}
        }
        // A report that names the v1.2 discriminated evidence is a v1.2 document.
        if report.get("subjectEvidence").is_some() {
            report["schemaVersion"] = json!("1.2.0");
        }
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
            .filter(|c| c["type"] == "mg" && mg_occludes_subject(c))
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
    /// Fail-closed native QC guard: every frame of every active
    /// `behind_subject` MG cache must stay within the high-opacity budget.
    fn validate_behind_subject_opacity(&self, snapshot: &RenderSnapshot) -> Result<()> {
        let tracks = snapshot.project["tracks"]
            .as_array()
            .ok_or_else(|| MediaError::new("QC_FAIL", "project tracks must be an array"))?;
        let clips = tracks
            .iter()
            .filter(|track| track["muted"] != true)
            .enumerate()
            .map(|(index, track)| {
                track["clips"].as_array().ok_or_else(|| {
                    MediaError::new("QC_FAIL", format!("tracks[{index}] clips must be an array"))
                })
            })
            .collect::<Result<Vec<_>>>()?;
        for clip in clips
            .into_iter()
            .flatten()
            .filter(|clip| clip["type"] == "mg" && clip["depthLayer"] == "behind_subject")
        {
            let clip_id = clip["id"].as_str().unwrap_or_default();
            let cache = snapshot.mg.get(clip_id).ok_or_else(|| {
                MediaError::new(
                    "QC_FAIL",
                    format!("behind_subject MG clip {clip_id} has no bound MG cache"),
                )
            })?;
            let (width, height) = crate::render::dimensions(&cache.determinants.viewport)?;
            let frame_bytes = crate::render::frame_bytes(width, height)?;
            let total = cache
                .frame_count
                .checked_mul(frame_bytes as u64)
                .ok_or_else(|| {
                    MediaError::new("QC_FAIL", "behind_subject frame budget overflow")
                })?;
            let path = self.root.resolve(&cache.relative_path)?;
            if std::fs::metadata(&path)?.len() != total {
                return Err(MediaError::new(
                    "QC_FAIL",
                    format!("behind_subject MG cache {clip_id} size mismatch"),
                ));
            }
            let mut file = std::fs::File::open(&path)?;
            let mut buffer = vec![0u8; frame_bytes];
            for index in 0..cache.frame_count {
                file.read_exact(&mut buffer)?;
                let hash = format!("sha256:{}", crate::digest(&buffer));
                if cache.frame_hashes.get(index as usize) != Some(&hash) {
                    return Err(MediaError::new(
                        "CACHE_CORRUPT",
                        format!("behind_subject MG cache {clip_id} frame {index} digest mismatch"),
                    ));
                }
                if let Err(error) = crate::render::validate_behind_subject_frame(&buffer, index) {
                    return Err(MediaError::new(
                        "QC_FAIL",
                        format!("{}: {}", error.code, error.message),
                    ));
                }
            }
        }
        Ok(())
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

/// `behind_subject` graphics are composited beneath the reviewed subject matte; they
/// still pass safe-area checks but must not be counted as subject occlusion. `above_subject`
/// (and the legacy absent value) remain subject-occluding. Subject evidence is still required
/// for every evaluated frame even when only behind layers exist (fail-closed).
fn mg_occludes_subject(clip: &Value) -> bool {
    clip["depthLayer"] != "behind_subject"
}

#[cfg(test)]
mod subject_evidence_tests {
    #[test]
    fn behind_subject_layers_do_not_escape_subject_evidence_requirements() {
        assert!(!mg_occludes_subject(
            &serde_json::json!({"type":"mg","depthLayer":"behind_subject"})
        ));
        assert!(mg_occludes_subject(
            &serde_json::json!({"type":"mg","depthLayer":"above_subject"})
        ));
        assert!(mg_occludes_subject(&serde_json::json!({"type":"mg"})));
    }

    use super::*;

    #[test]
    fn heuristic_saliency_never_passes_even_with_zero_occlusions() {
        let source = SubjectSource::Legacy { box_value: None };
        assert_eq!(subject_verdict(&source, 3, 3, 0), SubjectVerdict::Blocked);
    }

    #[test]
    fn approved_and_manual_evidence_pass_only_when_every_frame_is_measured() {
        let approved = SubjectSource::Approved {
            anchor_id: "55555555-5555-4555-8555-555555555555".into(),
            resolved: ApprovedSubject {
                anchor_start: 0,
                anchor_end: 1_000_000,
                observation_start: 0,
                observation_end: 1_000_000,
                bounds: serde_json::json!({"x":0.1,"y":0.1,"width":0.2,"height":0.2}),
            },
        };
        let manual = SubjectSource::Manual {
            bounds: serde_json::json!({"x":0.1,"y":0.1,"width":0.2,"height":0.2}),
            actor: "reviewer".into(),
            rationale: "measured".into(),
        };
        assert_eq!(subject_verdict(&approved, 2, 2, 0), SubjectVerdict::Pass);
        assert_eq!(subject_verdict(&manual, 2, 2, 0), SubjectVerdict::Pass);
        assert_eq!(subject_verdict(&approved, 1, 2, 0), SubjectVerdict::Blocked);
        assert_eq!(subject_verdict(&manual, 0, 2, 0), SubjectVerdict::Blocked);
        assert_eq!(subject_verdict(&approved, 2, 2, 1), SubjectVerdict::Fail);
    }

    #[test]
    fn a_single_frame_observation_cannot_be_stretched_over_later_frames_even_with_a_long_anchor() {
        let resolved = ApprovedSubject {
            anchor_start: 0,
            anchor_end: 6_000_000,
            observation_start: 0,
            observation_end: 2_000_000,
            bounds: serde_json::json!({"x":0.1,"y":0.1,"width":0.2,"height":0.2}),
        };
        assert!(resolved.covers(0));
        assert!(!resolved.covers(2_000_000));
        assert!(!resolved.covers(4_000_000));
    }

    #[test]
    fn the_legacy_supplied_box_keeps_its_manual_pass_and_fail_behavior() {
        let supplied = SubjectSource::Legacy {
            box_value: Some(serde_json::json!({"x":0.1,"y":0.1,"width":0.2,"height":0.2})),
        };
        assert_eq!(subject_verdict(&supplied, 2, 2, 0), SubjectVerdict::Pass);
        assert_eq!(subject_verdict(&supplied, 2, 2, 1), SubjectVerdict::Fail);
        assert_eq!(subject_verdict(&supplied, 1, 2, 0), SubjectVerdict::Blocked);
    }
}
