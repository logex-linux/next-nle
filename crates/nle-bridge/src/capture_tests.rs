use crate::{request, Service, ToolTier};
use nle_core::schema::{contract, Contract};
use nle_media::{MediaConfig, ProjectRoot};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
struct Scratch(std::path::PathBuf);
impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let p = std::env::temp_dir().join(format!(
            "nle-capture-rpc-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}
fn setup(scratch: &Scratch) -> Service {
    let mut p: Value = serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project.valid.json"
    ))
    .unwrap();
    for key in [
        "assets",
        "tracks",
        "semanticAnchors",
        "cueToSfx",
        "variants",
    ] {
        p[key] = json!([]);
    }
    p["timebase"]["fps"] = json!({"numerator":30,"denominator":1});
    p["canvases"] = json!([p["canvases"][0].clone()]);
    p["canvases"][0]["width"] = 96.into();
    p["canvases"][0]["height"] = 54.into();
    let service = Service::new(
        ProjectRoot::new(&scratch.0).unwrap(),
        ToolTier::Full,
        MediaConfig {
            ffmpeg: Some(std::env::current_exe().unwrap()),
            ..MediaConfig::default()
        },
    );
    service.handle(request(json!(1), "core.project.open", json!({"project":p})));
    service
}
fn call(s: &Service, method: &str, params: Value) -> Value {
    s.handle(request(json!(1), method, params))
}
fn options() -> Value {
    json!({"startMicros":"0","endMicros":"100000","timesMicros":["0","33334","99999"],"thumbnailWidth":96,"columns":2})
}
#[test]
fn capture_cache_verifies_png_hashes_and_preserves_exact_timestamps_without_rewrites() {
    let scratch = Scratch::new();
    let s = setup(&scratch);
    let first = call(&s, "motion.preview.window", options());
    assert!(first.get("error").is_none(), "{first}");
    let r = &first["result"];
    assert_eq!(r["cacheHit"], false);
    let frames = r["representativeFrames"].as_array().unwrap();
    assert_eq!(
        frames
            .iter()
            .map(|f| f["timeMicros"].clone())
            .collect::<Vec<_>>(),
        json!(["0", "33334", "99999"]).as_array().unwrap().clone()
    );
    assert_eq!(
        frames
            .iter()
            .map(|f| f["frame"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
    let path = scratch.0.join(frames[0]["path"].as_str().unwrap());
    assert_eq!(&std::fs::read(&path).unwrap()[..8], b"\x89PNG\r\n\x1a\n");
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    let hit = call(&s, "motion.preview.window", options());
    assert_eq!(hit["result"]["cacheHit"], true);
    assert_eq!(
        modified,
        std::fs::metadata(&path).unwrap().modified().unwrap()
    );
    std::fs::write(&path, b"corrupt PNG").unwrap();
    assert_eq!(
        call(&s, "motion.preview.window", options())["error"]["data"]["commandError"]["code"],
        "CACHE_CORRUPT"
    );
}
#[test]
fn generated_audit_matches_approved_schema_and_never_certifies_blank_or_unknown_subject() {
    let scratch = Scratch::new();
    let s = setup(&scratch);
    let r = call(&s, "motion.audit.run", json!({"capture":options()}));
    assert!(r.get("error").is_none(), "{r}");
    let audit = &r["result"]["audit"];
    contract(Contract::Audit).validate(audit).unwrap();
    assert_eq!(audit["status"], "fail");
    let checks = audit["checks"].as_array().unwrap();
    assert!(checks.iter().any(|c| c["category"] == "continuity"
        && c["severity"] == "error"
        && c["status"] == "fail"));
    assert!(checks
        .iter()
        .any(|c| c["category"] == "subject_occlusion" && c["status"] == "blocked"));
    assert_eq!(audit["representativeFrames"][0]["timeMicros"], "0");
    assert!(scratch
        .0
        .join(r["result"]["relativePath"].as_str().unwrap())
        .is_file());
    assert_eq!(
        r,
        call(&s, "motion.audit.run", json!({"capture":options()}))
    );
}
#[test]
fn malformed_cached_receipts_are_errors_not_success_or_fabricated_passing_audits() {
    let scratch = Scratch::new();
    let s = setup(&scratch);
    let captured = call(&s, "motion.preview.window", options());
    let receipt = scratch
        .0
        .join(captured["result"]["relativePath"].as_str().unwrap());
    let original = std::fs::read(&receipt).unwrap();
    std::fs::write(&receipt, b"{\"artifacts\":[]}").unwrap();
    assert_eq!(
        call(&s, "motion.preview.window", options())["error"]["data"]["commandError"]["code"],
        "CACHE_CORRUPT"
    );
    std::fs::write(&receipt, original).unwrap();
    let audited = call(&s, "motion.audit.run", json!({"capture":options()}));
    let receipt = scratch
        .0
        .join(audited["result"]["relativePath"].as_str().unwrap());
    std::fs::write(receipt, b"{\"audit\":{\"status\":\"pass\"}}").unwrap();
    assert_eq!(
        call(&s, "motion.audit.run", json!({"capture":options()}))["error"]["data"]["commandError"]
            ["code"],
        "CACHE_CORRUPT"
    );
}
#[test]
fn capture_and_audit_reject_stale_revision_outside_samples_and_malformed_dtos() {
    let scratch = Scratch::new();
    let s = setup(&scratch);
    let mut stale = options();
    stale["expectedRevision"] = 999.into();
    assert_eq!(
        call(&s, "motion.preview.window", stale)["error"]["data"]["commandError"]["code"],
        "REVISION_CONFLICT"
    );
    let mut outside = options();
    outside["timesMicros"] = json!(["100000"]);
    assert_eq!(
        call(&s, "motion.preview.window", outside)["error"]["data"]["commandError"]["code"],
        "INVALID_CAPTURE"
    );
    for params in [
        json!({"capture":{"startMicros":0}}),
        json!({"subjectBox":{"x":0,"y":0,"width":1,"height":1,"extra":true}}),
    ] {
        assert!(call(&s, "motion.audit.run", params).get("error").is_some());
    }
    let legacy = call(&s, "motion.preview.window", json!({"timesMicros":["0"]}));
    assert_eq!(legacy["result"]["frames"].as_array().unwrap().len(), 1);
}
fn explicit_times(count: usize) -> Value {
    json!((0..count)
        .map(|index| (index * 1_000).to_string())
        .collect::<Vec<_>>())
}
#[test]
fn new_capture_shape_accepts_sorted_24_explicit_times_and_rejects_25_at_schema_validation() {
    let scratch = Scratch::new();
    let s = setup(&scratch);
    let accepted = call(
        &s,
        "motion.preview.window",
        json!({
            "startMicros": "0",
            "endMicros": "100000",
            "timesMicros": explicit_times(24),
            "thumbnailWidth": 96,
            "columns": 2,
            "expectedRevision": 0
        }),
    );
    assert!(accepted.get("error").is_none(), "{accepted}");
    let frames = accepted["result"]["representativeFrames"]
        .as_array()
        .unwrap();
    assert_eq!(frames.len(), 24);
    assert_eq!(
        frames
            .iter()
            .map(|frame| frame["timeMicros"].clone())
            .collect::<Vec<_>>(),
        explicit_times(24).as_array().unwrap().clone()
    );

    let rejected = call(
        &s,
        "motion.preview.window",
        json!({
            "startMicros": "0",
            "endMicros": "100000",
            "timesMicros": explicit_times(25),
            "thumbnailWidth": 96,
            "columns": 2,
            "expectedRevision": 0
        }),
    );
    assert_eq!(rejected["error"]["code"], -32602, "{rejected}");
}
#[test]
fn legacy_capture_shape_returns_exact_frames_for_64_times_and_rejects_65_at_schema_validation() {
    let scratch = Scratch::new();
    let s = setup(&scratch);
    let accepted = call(
        &s,
        "motion.preview.window",
        json!({"timesMicros": explicit_times(64)}),
    );
    assert!(accepted.get("error").is_none(), "{accepted}");
    let frames = accepted["result"]["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 64);
    assert_eq!(
        frames
            .iter()
            .map(|frame| frame["timeMicros"].clone())
            .collect::<Vec<_>>(),
        explicit_times(64).as_array().unwrap().clone()
    );

    let rejected = call(
        &s,
        "motion.preview.window",
        json!({"timesMicros": explicit_times(65)}),
    );
    assert_eq!(rejected["error"]["code"], -32602, "{rejected}");
}
#[test]
fn new_capture_shape_without_times_remains_valid() {
    let scratch = Scratch::new();
    let s = setup(&scratch);
    let accepted = call(
        &s,
        "motion.preview.window",
        json!({
            "startMicros": "0",
            "endMicros": "100000",
            "sampleCount": 2,
            "thumbnailWidth": 96,
            "columns": 2,
            "expectedRevision": 0
        }),
    );
    assert!(accepted.get("error").is_none(), "{accepted}");
    let frames = accepted["result"]["representativeFrames"]
        .as_array()
        .unwrap();
    assert_eq!(frames.len(), 2);
    assert!(frames.iter().all(|frame| {
        frame["timeMicros"]
            .as_str()
            .unwrap()
            .parse::<i64>()
            .is_ok_and(|time| (0..100_000).contains(&time))
    }));
}
