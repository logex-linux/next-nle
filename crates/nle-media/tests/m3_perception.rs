//! M3 Sprint 1 — the deterministic Rust analysis backend (`nle-media`).
//!
//! Everything here goes through the public `nle_media` surface. No external tool is executed:
//! the engine is built with a deliberately non-media executable, so a case that needed FFmpeg
//! to decode anything would fail loudly instead of silently degrading.
//!
//! The fresh-process determinism proof is real: the parent re-executes *this* test binary with
//! the media probe marker set. The probe entry point installed by `nle_media::perception` runs
//! the actual `rgba-edge-saliency-v1` analyzer over the exact RGBA bytes on stdin and exits
//! before `main`, so a trial can never be a loop iteration or a test-local stub.
use next_nle_contracts::{
    I64Micros, PerceptionBackend, PerceptionDeterminismStatus, PerceptionPlatform, VariantSelection,
};
use nle_media::perception::{
    analyze_frame_payload_hash, perception_capabilities, saliency_observations, PROBE_ENV,
    PROBE_INPUT_TAG, PROBE_OUTPUT_TAG,
};
use nle_media::{Frame, MediaConfig, ProjectRoot, RenderEngine};
use serde_json::{json, Value};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nle-m3-perception-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A fixed, non-random RGBA frame: the same bytes on every host and every process.
fn fixed_frame(width: u32, height: u32) -> Frame {
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    for y in 0..height {
        for x in 0..width {
            let index = ((y * width + x) * 4) as usize;
            let inside = (width / 4..width * 3 / 4).contains(&x)
                && (height / 4..height * 3 / 4).contains(&y);
            pixels[index..index + 4].copy_from_slice(&[
                if inside { 220 } else { 16 },
                if inside { 40 + (x % 32) as u8 } else { 16 },
                if inside { 90 + (y % 32) as u8 } else { 24 },
                if (x + y) % 5 == 0 { 96 } else { 255 },
            ]);
        }
    }
    Frame::new(width, height, pixels).unwrap()
}

/// Measure one frame in a genuinely fresh OS process over the documented probe protocol.
fn probe_in_fresh_process(frame: &Frame) -> (String, String, String) {
    let executable = std::env::current_exe().unwrap();
    let mut child = Command::new(&executable)
        .env(PROBE_ENV, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let process_id = child.id().to_string();
    let mut stdin = child.stdin.take().unwrap();
    let header = format!("{PROBE_INPUT_TAG} 1 {} {}\n", frame.width, frame.height);
    stdin.write_all(header.as_bytes()).unwrap();
    stdin.write_all(&frame.rgba[..]).unwrap();
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "probe child failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let line = stdout
        .lines()
        .find(|line| line.starts_with(PROBE_OUTPUT_TAG))
        .unwrap_or_else(|| panic!("probe child printed no measurement: {stdout}"));
    let measurement: Value =
        serde_json::from_str(line.trim_start_matches(PROBE_OUTPUT_TAG).trim()).unwrap();
    (
        process_id,
        measurement["frameHash"].as_str().unwrap().to_owned(),
        measurement["payloadHash"].as_str().unwrap().to_owned(),
    )
}

#[test]
fn the_probe_child_runs_the_real_analyzer_and_agrees_with_this_process() {
    let frame = fixed_frame(48, 32);
    let local = analyze_frame_payload_hash(&frame).unwrap();
    let mut processes = std::collections::BTreeSet::new();
    for _ in 0..3 {
        let (process_id, frame_hash, payload_hash) = probe_in_fresh_process(&frame);
        assert_eq!(frame_hash, frame.hash(), "the child measured other bytes");
        assert_eq!(
            payload_hash, local,
            "a fresh process must reproduce the payload hash"
        );
        processes.insert(process_id);
    }
    assert_eq!(processes.len(), 3, "three separate OS processes");
}

#[test]
fn fixed_rgba_analysis_is_byte_identical_bounded_and_declares_itself_heuristic() {
    let frame = fixed_frame(64, 64);
    let first = nle_media::analysis::analyze_frame(&frame);
    std::thread::sleep(std::time::Duration::from_millis(20));
    let second = nle_media::analysis::analyze_frame(&frame);
    assert_eq!(first, second, "analysis must not depend on wall-clock time");

    assert_eq!(first["algorithm"], "rgba-edge-saliency-v1");
    assert_eq!(first["rgbaHash"], frame.hash());
    assert_eq!(first["subjectDetection"], "heuristic-not-semantic");
    assert!(
        first["salientRegion"]["semanticClass"].is_null(),
        "the Rust fallback may never claim a semantic class: {first}"
    );
    assert_eq!(first["salientRegion"]["confidence"], 0.35);

    let bbox = &first["salientRegion"]["bbox"];
    let (x, y) = (bbox["x"].as_f64().unwrap(), bbox["y"].as_f64().unwrap());
    let (width, height) = (
        bbox["width"].as_f64().unwrap(),
        bbox["height"].as_f64().unwrap(),
    );
    assert!(width > 0.0 && height > 0.0, "{bbox}");
    assert!(
        x >= 0.0 && y >= 0.0 && x + width <= 1.0 && y + height <= 1.0,
        "{bbox}"
    );

    // No audit or clock field may leak into the measured payload.
    let text = serde_json::to_string(&first).unwrap();
    for banned in ["createdAt", "timestamp", "generatedAt", "\"date\""] {
        assert!(!text.contains(banned), "{banned} in {text}");
    }

    // Different pixels are a different measurement, not a different shape.
    let other = fixed_frame(48, 32);
    let other_payload = nle_media::analysis::analyze_frame(&other);
    assert_eq!(other_payload["rgbaHash"], other.hash());
    assert_ne!(other_payload["rgbaHash"], first["rgbaHash"]);

    // The saliency backend may only ever emit saliency observations.
    let observations = saliency_observations(&first, 0, 33_334, "fixed-fixture-seed").unwrap();
    assert_eq!(observations.len(), 1);
    assert_eq!(
        observations[0].classification,
        next_nle_contracts::PerceptionClassification::Saliency
    );
    assert_eq!(
        observations[0].kind,
        next_nle_contracts::SemanticAnchorKind::Scene
    );
    assert_eq!(observations[0].confidence, 0.35);
    let rect = observations[0].bbox.unwrap();
    assert!(rect.width() > 0.0 && rect.height() > 0.0);
    assert!(rect.x() + rect.width() <= 1.0 && rect.y() + rect.height() <= 1.0);
    // A payload without a measured region produces no invented observation.
    let blank =
        nle_media::analysis::analyze_frame(&Frame::new(16, 16, vec![0; 16 * 16 * 4]).unwrap());
    assert!(saliency_observations(&blank, 0, 33_334, "blank")
        .unwrap()
        .is_empty());
}

#[test]
fn a_probe_that_cannot_be_measured_is_unverified_never_fabricated() {
    let frame = fixed_frame(48, 32);
    let local = analyze_frame_payload_hash(&frame).unwrap();

    // A child that cannot run the probe protocol yields no trials and an explicit reason.
    let evidence = nle_media::perception::measure_fresh_processes(
        std::path::Path::new("/usr/bin/true"),
        &frame,
        &local,
    );
    assert!(evidence.trials.is_empty(), "{evidence:?}");
    assert!(
        evidence
            .failure
            .as_deref()
            .is_some_and(|reason| !reason.is_empty()),
        "{evidence:?}"
    );
    let cache_hit = next_nle_contracts::PerceptionCacheHit {
        payload_hash: local.clone(),
        matched: true,
    };
    let status = nle_media::perception::determinism_of(evidence, &local, cache_hit.clone());
    assert_eq!(
        status.status,
        PerceptionDeterminismStatus::Unverified,
        "zero measured processes is never a determinism claim"
    );

    // Disagreeing measurements are reported as non-deterministic, with their real evidence.
    let mut mismatched = cache_hit;
    mismatched.matched = true;
    let disagreement = nle_media::perception::determinism_of(
        nle_media::perception::FreshProcessEvidence {
            trials: vec![next_nle_contracts::PerceptionTrial {
                trial_id: "fresh-process-1".into(),
                process_id: "424242".into(),
                payload_hash: format!("sha256:{}", "1".repeat(64)),
            }],
            failure: None,
        },
        &local,
        mismatched,
    );
    assert_eq!(
        disagreement.status,
        PerceptionDeterminismStatus::NonDeterministic
    );
    assert_eq!(disagreement.trials.len(), 1);
}

#[test]
fn capabilities_are_measured_on_this_machine_and_semantic_availability_is_honest() {
    let capabilities = perception_capabilities();
    let value = serde_json::to_value(&capabilities).unwrap();
    nle_core::schema::contract(nle_core::schema::Contract::Rpc)
        .definition("PerceptionCapabilities", &value)
        .unwrap_or_else(|error| panic!("{error:?}: {value}"));
    assert_eq!(value["contractVersion"], "1.2.0");
    let entries = value["capabilities"].as_array().unwrap();
    assert_eq!(entries.len(), 3, "{value}");

    let rust = entries
        .iter()
        .find(|entry| entry["backend"] == "rgba-edge-saliency-v1")
        .expect("rust fallback listed");
    assert_eq!(rust["available"], true, "{rust}");
    assert_eq!(rust["determinism"], "deterministic", "{rust}");
    assert_eq!(rust["platform"], "macos-arm64", "{rust}");
    assert_eq!(
        capabilities.capabilities[0].platform,
        PerceptionPlatform::MacosArm64
    );
    assert!(
        rust.get("modelId").is_none(),
        "a heuristic algorithm has no ML model identity: {rust}"
    );

    let coreml = entries
        .iter()
        .find(|entry| entry["backend"] == "coreml")
        .expect("coreml listed");
    assert_eq!(coreml["available"], false, "{coreml}");
    assert_eq!(coreml["determinism"], "unverified", "{coreml}");
    assert!(
        coreml["reason"]
            .as_str()
            .is_some_and(|reason| !reason.is_empty()),
        "an unavailable backend needs an explicit reason: {coreml}"
    );
    assert_eq!(coreml["fallback"]["backend"], "rgba-edge-saliency-v1");
    let vision = entries
        .iter()
        .find(|entry| entry["backend"] == "apple-vision")
        .expect("apple-vision listed");
    assert_eq!(vision["determinism"], "unverified", "{vision}");
    assert_eq!(vision["fallback"]["backend"], "rgba-edge-saliency-v1");
    assert!(vision["fallback"]["reason"]
        .as_str()
        .is_some_and(|reason| !reason.is_empty()));
    let vision_available = vision["available"] == true;
    if vision_available {
        assert_eq!(vision["modelId"], "VNDetectHumanRectangles", "{vision}");
    } else {
        assert!(
            vision["reason"]
                .as_str()
                .is_some_and(|reason| !reason.is_empty()),
            "an unavailable backend needs an explicit reason: {vision}"
        );
    }

    // Explicit semantic analysis either measures the helper or fails closed.
    let scratch = Scratch::new();
    let (engine, _) = engine(&scratch);
    let snapshot = engine
        .snapshot(std::sync::Arc::new(empty_project()), None)
        .unwrap();
    let semantic = engine.analyze_perception_run(
        &snapshot,
        0,
        Some(PerceptionBackend::AppleVision),
        &VariantSelection::Base,
    );
    if vision_available {
        let result = semantic.unwrap_or_else(|error| panic!("{error:?}"));
        assert_eq!(result.run.backend, PerceptionBackend::AppleVision);
        assert_eq!(
            result.run.determinism.status,
            PerceptionDeterminismStatus::Unverified
        );
    } else {
        let error = semantic.unwrap_err();
        assert_eq!(error.code, "PERCEPTION_BACKEND_UNAVAILABLE", "{error:?}");
    }
}

fn empty_project() -> Value {
    let mut project: Value = serde_json::from_str(include_str!(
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
        project[key] = json!([]);
    }
    project["canvases"] = json!([project["canvases"][0].clone()]);
    project["canvases"][0]["width"] = json!(64);
    project["canvases"][0]["height"] = json!(36);
    project["timebase"]["fps"] = json!({"numerator":30,"denominator":1});
    project
}

fn engine(scratch: &Scratch) -> (RenderEngine, ProjectRoot) {
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = nle_media::Ffmpeg::discover(MediaConfig {
        // A deliberately non-media executable: an empty timeline must never need FFmpeg.
        ffmpeg: Some(std::env::current_exe().unwrap()),
        ..MediaConfig::default()
    })
    .unwrap();
    (RenderEngine::new(root.clone(), ffmpeg, 1024 * 1024), root)
}

fn analysis_payloads(root: &ProjectRoot) -> Vec<std::path::PathBuf> {
    let mut paths: Vec<_> = std::fs::read_dir(root.path().join(".analysis"))
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.path())
                .filter(|path| {
                    path.extension().and_then(|e| e.to_str()) == Some("json")
                        && path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n.ends_with(".frame.json"))
                })
                .collect()
        })
        .unwrap_or_default();
    paths.sort();
    paths
}

fn perception_payloads(root: &ProjectRoot) -> Vec<std::path::PathBuf> {
    let mut paths: Vec<_> = std::fs::read_dir(root.path().join(".analysis/perception"))
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.path())
                .filter(|path| {
                    path.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.ends_with(".payload.json"))
                })
                .collect()
        })
        .unwrap_or_default();
    paths.sort();
    paths
}

fn run_receipts(root: &ProjectRoot) -> Vec<std::path::PathBuf> {
    let mut paths: Vec<_> = std::fs::read_dir(root.path().join(".analysis/perception"))
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.path())
                .filter(|path| {
                    path.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.ends_with(".run.json"))
                })
                .collect()
        })
        .unwrap_or_default();
    paths.sort();
    paths
}

#[test]
fn analysis_cache_rejects_a_tampered_payload_and_its_key_tracks_the_input() {
    let scratch = Scratch::new();
    let (engine, root) = engine(&scratch);
    let snapshot = engine
        .snapshot(std::sync::Arc::new(empty_project()), None)
        .unwrap();

    let original = engine.analyze_composite(&snapshot, 0).unwrap();
    assert_eq!(original["algorithm"], "rgba-edge-saliency-v1");
    let files = analysis_payloads(&root);
    assert_eq!(files.len(), 1, "{files:?}");
    let sidecar = files[0].with_extension("json.sha256");
    assert!(sidecar.is_file(), "new caches carry a checksum sidecar");

    // A pre-sidecar M2 cache is adopted only when it equals the deterministic recomputation.
    std::fs::remove_file(&sidecar).unwrap();
    assert_eq!(
        engine.analyze_composite(&snapshot, 0).unwrap(),
        original,
        "a legacy cache is readable, not CACHE_CORRUPT"
    );
    assert!(
        sidecar.is_file(),
        "reading a legacy cache migrates its sidecar"
    );

    // A tampered cache entry is corruption, not a measurement.
    let mut tampered = original.clone();
    tampered["complexity"] = json!(0.5);
    assert_ne!(tampered, original, "the tampered payload must differ");
    std::fs::write(&files[0], serde_json::to_vec(&tampered).unwrap()).unwrap();
    let second = engine.analyze_composite(&snapshot, 0);
    match second {
        Err(error) => assert_eq!(error.code, "CACHE_CORRUPT"),
        Ok(payload) => panic!("tampered .analysis payload was served: {payload}"),
    }

    // Re-deriving from the same immutable input reproduces the original payload bytes.
    std::fs::remove_file(&files[0]).unwrap();
    assert_eq!(engine.analyze_composite(&snapshot, 0).unwrap(), original);

    // A different sample time and a different canvas are different cache keys.
    let other_time = engine.analyze_composite(&snapshot, 1_000_000).unwrap();
    let mut resized = empty_project();
    resized["canvases"][0]["width"] = json!(32);
    resized["canvases"][0]["height"] = json!(18);
    let resized_snapshot = engine.snapshot(std::sync::Arc::new(resized), None).unwrap();
    let other_canvas = engine.analyze_composite(&resized_snapshot, 0).unwrap();
    assert_eq!(analysis_payloads(&root).len(), 3);
    assert_eq!(other_time["rgbaHash"], original["rgbaHash"]);
    assert_ne!(other_canvas["rgbaHash"], original["rgbaHash"]);
}

#[test]
fn a_run_is_bound_to_its_input_and_measured_by_three_fresh_processes() {
    let scratch = Scratch::new();
    let (engine, root) = engine(&scratch);
    let snapshot = engine
        .snapshot(std::sync::Arc::new(empty_project()), None)
        .unwrap();

    let analysis = engine
        .analyze_perception_run(&snapshot, 0, None, &VariantSelection::Base)
        .unwrap();
    assert!(
        !analysis.cache_hit,
        "the first analysis is a cold measurement"
    );
    let run = serde_json::to_value(&analysis.run).unwrap();
    nle_core::schema::contract(nle_core::schema::Contract::Rpc)
        .definition("PerceptionRun", &run)
        .unwrap_or_else(|error| panic!("{error:?}: {run}"));

    assert_eq!(run["backend"], "rgba-edge-saliency-v1");
    assert_eq!(run["algorithmId"], "rgba-edge-saliency");
    assert_eq!(run["algorithmVersion"], "1.0.0");
    assert!(run.get("modelId").is_none(), "no ML model identity: {run}");
    assert_eq!(run["sourceRevision"], 0);
    assert_eq!(run["canvasId"], empty_project()["canvases"][0]["id"]);
    assert_eq!(run["selection"], json!({"kind": "base"}));
    assert_eq!(run["analysisMicros"], "0");
    for field in ["backendFingerprint", "inputFingerprint"] {
        let value = run[field].as_str().unwrap();
        assert!(
            value.starts_with("sha256:") && value.len() == 71,
            "{field}={value}"
        );
    }

    // The first run published the payload cache; that publish/read-back is not a warm hit.
    // Fresh-process evidence is still real, but without a pre-existing cache it stays unverified.
    assert_eq!(run["determinism"]["status"], "unverified", "{run}");
    let trials = run["determinism"]["trials"].as_array().unwrap();
    assert!(trials.len() >= 3, "{trials:?}");
    let processes: std::collections::BTreeSet<_> = trials
        .iter()
        .map(|trial| trial["processId"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(processes.len(), trials.len(), "{trials:?}");
    let payloads: std::collections::BTreeSet<_> = trials
        .iter()
        .map(|trial| trial["payloadHash"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(payloads.len(), 1, "{trials:?}");
    assert_eq!(run["determinism"]["cacheHit"]["matched"], false);
    assert_eq!(
        analysis.run.determinism.status,
        PerceptionDeterminismStatus::Unverified
    );

    // An independent fresh process reproduces the same payload hash as the recorded trials.
    let frame = engine.render_frame(&snapshot, 0).unwrap();
    let (_, frame_hash, payload_hash) = probe_in_fresh_process(&frame);
    assert_eq!(frame_hash, frame.hash());
    assert_eq!(Some(&payload_hash), payloads.iter().next());
    assert_eq!(payload_hash, analyze_frame_payload_hash(&frame).unwrap());

    // Provenance names the machine that actually ran.
    assert_eq!(run["provenance"]["platform"], "macos-arm64");
    let environment = &run["provenance"]["environment"];
    for field in ["osVersion", "osBuild", "hardware"] {
        assert!(
            environment[field]
                .as_str()
                .is_some_and(|value| !value.is_empty()),
            "{field}: {environment}"
        );
    }
    assert!(
        ["cpu", "gpu", "ane", "cpu+gpu", "unknown"]
            .contains(&environment["computeUnit"].as_str().unwrap()),
        "{environment}"
    );

    // No clock or audit field may enter a run or its fingerprints.
    let text = serde_json::to_string(&run).unwrap();
    for banned in ["createdAt", "timestamp", "generatedAt", "auditId"] {
        assert!(!text.contains(banned), "{banned} in {text}");
    }

    // A warm run reuses the admitted identity and now has a verified pre-existing payload.
    let again = engine
        .analyze_perception_run(&snapshot, 0, None, &VariantSelection::Base)
        .unwrap();
    assert!(again.cache_hit, "the second analysis reuses the receipt");
    let warm = serde_json::to_value(&again.run).unwrap();
    assert_eq!(warm["id"], run["id"]);
    assert_eq!(warm["inputFingerprint"], run["inputFingerprint"]);
    assert_eq!(warm["observations"], run["observations"]);
    assert_eq!(warm["determinism"]["status"], "deterministic", "{warm}");
    assert_eq!(warm["determinism"]["cacheHit"]["matched"], true);
    assert_eq!(
        again.run.determinism.status,
        PerceptionDeterminismStatus::Deterministic
    );
    assert_eq!(run_receipts(&root).len(), 1);

    // The input fingerprint tracks the sample time, the canvas and the tagged selection.
    let other_time = engine
        .analyze_perception_run(&snapshot, 1_000_000, None, &VariantSelection::Base)
        .unwrap();
    assert_ne!(
        other_time.run.input_fingerprint,
        analysis.run.input_fingerprint
    );
    assert_ne!(other_time.run.id, analysis.run.id);
    let mut resized = empty_project();
    resized["canvases"][0]["width"] = json!(32);
    resized["canvases"][0]["height"] = json!(18);
    let resized_snapshot = engine.snapshot(std::sync::Arc::new(resized), None).unwrap();
    let other_canvas = engine
        .analyze_perception_run(&resized_snapshot, 0, None, &VariantSelection::Base)
        .unwrap();
    assert_ne!(
        other_canvas.run.input_fingerprint,
        analysis.run.input_fingerprint
    );
    let mut selected = empty_project();
    let variant = "aaaaaaaa-0000-4000-8000-000000000001";
    selected["variants"] = json!([{
        "id": variant, "name": "v", "baseRevision": 0, "enabled": true, "overrides": []
    }]);
    let selected_snapshot = engine
        .snapshot(std::sync::Arc::new(selected), None)
        .unwrap();
    let matrix = engine
        .analyze_perception_run(
            &selected_snapshot,
            0,
            None,
            &VariantSelection::Matrix {
                variant_ids: vec![variant.to_owned()],
            },
        )
        .unwrap();
    let single = engine
        .analyze_perception_run(
            &selected_snapshot,
            0,
            None,
            &VariantSelection::Single {
                variant_id: variant.to_owned(),
            },
        )
        .unwrap();
    assert_ne!(
        matrix.run.input_fingerprint, single.run.input_fingerprint,
        "a one-element matrix stays distinct from single"
    );

    // The saliency backend never emits a semantic claim, so a QC subject stays blocked.
    for observation in &analysis.run.observations {
        assert_eq!(
            observation.classification,
            next_nle_contracts::PerceptionClassification::Saliency
        );
    }

    // A rejected selection identity never reaches the analyzer.
    let error = engine
        .analyze_perception_run(
            &snapshot,
            0,
            None,
            &VariantSelection::Matrix {
                variant_ids: Vec::new(),
            },
        )
        .unwrap_err();
    assert_eq!(error.code, "INVALID_SELECTION", "{error:?}");
    let error = engine
        .analyze_perception_run(&snapshot, -1, None, &VariantSelection::Base)
        .unwrap_err();
    assert_eq!(error.code, "INVALID_TIME", "{error:?}");
}

#[test]
fn a_tampered_or_stale_run_receipt_is_never_served() {
    let scratch = Scratch::new();
    let (engine, root) = engine(&scratch);
    let snapshot = engine
        .snapshot(std::sync::Arc::new(empty_project()), None)
        .unwrap();
    let admitted = engine
        .analyze_perception_run(&snapshot, 0, None, &VariantSelection::Base)
        .unwrap();
    let receipts = run_receipts(&root);
    assert_eq!(receipts.len(), 1, "{receipts:?}");
    let path = &receipts[0];

    // (a) A payload rewritten without its checksum is corruption.
    let mut receipt: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    receipt["payloadHash"] = json!(format!("sha256:{}", "0".repeat(64)));
    std::fs::write(path, serde_json::to_vec(&receipt).unwrap()).unwrap();
    match engine.analyze_perception_run(&snapshot, 0, None, &VariantSelection::Base) {
        Err(error) => assert_eq!(error.code, "CACHE_CORRUPT"),
        Ok(analysis) => panic!("tampered run receipt was served: {analysis:?}"),
    }

    // (b) A self-consistent receipt with a rewritten identity is corruption too.
    let mut forged = serde_json::to_value(&admitted.run).unwrap();
    forged["canvasId"] = json!("22222222-2222-4222-8222-222222222223");
    let receipt = json!({
        "cacheVersion": 1,
        "key": "forged",
        "inputFingerprint": admitted.run.input_fingerprint,
        "backend": "rgba-edge-saliency-v1",
        "payloadHash": admitted.run.determinism.cache_hit.as_ref().unwrap().payload_hash,
        "run": forged,
    });
    let bytes = serde_json::to_vec(&receipt).unwrap();
    let checksum = format!("sha256:{}", nle_media::digest(&bytes));
    std::fs::write(path, &bytes).unwrap();
    std::fs::write(path.with_extension("json.sha256"), checksum).unwrap();
    match engine.analyze_perception_run(&snapshot, 0, None, &VariantSelection::Base) {
        Err(error) => assert_eq!(error.code, "CACHE_CORRUPT"),
        Ok(analysis) => panic!("forged run receipt was served: {analysis:?}"),
    }

    // Removing the corrupted receipt re-derives the same measurement.
    std::fs::remove_file(path).unwrap();
    let recovered = engine
        .analyze_perception_run(&snapshot, 0, None, &VariantSelection::Base)
        .unwrap();
    assert_eq!(
        serde_json::to_value(&recovered.run).unwrap()["inputFingerprint"],
        serde_json::to_value(&admitted.run).unwrap()["inputFingerprint"]
    );
    assert_eq!(
        serde_json::to_value(&recovered.run).unwrap()["observations"],
        serde_json::to_value(&admitted.run).unwrap()["observations"]
    );
}

// ---------------------------------------------------------------------------------------
// Approved subject evidence for native QC
// ---------------------------------------------------------------------------------------

const ANCHOR_ID: &str = "55555555-5555-4555-8555-555555555555";

fn qc_project() -> Value {
    let mut project: Value = serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project-v12.valid.json"
    ))
    .unwrap();
    for key in ["assets", "tracks", "cueToSfx"] {
        project[key] = json!([]);
    }
    // The native Program audit target is a base or single-variant snapshot, never a matrix.
    project["perceptionRuns"][0]["selection"] = json!({"kind": "base"});
    project
}

/// Mutate one anchor of the immutable snapshot: the media resolver has to reject unusable
/// evidence even when it arrives at the trust boundary, independently of core's invariants.
fn mutate_anchor(snapshot: &mut nle_media::RenderSnapshot, mutate: impl FnOnce(&mut Value)) {
    let mut anchors: Vec<Value> = snapshot.semantic_anchors.to_vec();
    let anchor = anchors
        .iter_mut()
        .find(|anchor| anchor["id"] == ANCHOR_ID)
        .expect("approved subject anchor present");
    mutate(anchor);
    snapshot.semantic_anchors = std::sync::Arc::from(anchors);
}

/// Mutate the immutable project the audit renders from (a forged or stale program identity).
fn mutate_project(snapshot: &mut nle_media::RenderSnapshot, mutate: impl FnOnce(&mut Value)) {
    let mut project = snapshot.project.as_ref().clone();
    mutate(&mut project);
    snapshot.project = std::sync::Arc::new(project);
}

/// Bind the fixture's recorded run to the picture snapshot under audit. The run's fingerprint
/// covers the picture-only determinant, so this stays valid when review truth is added later.
fn bind_fixture_run(engine: &RenderEngine, snapshot: &mut nle_media::RenderSnapshot) {
    let mut project = snapshot.project.as_ref().clone();
    for run in project["perceptionRuns"].as_array_mut().unwrap() {
        let time = nle_core::timeline::micros(&run["analysisMicros"]).unwrap();
        let frame = engine.render_frame(snapshot, time).unwrap();
        let fingerprint =
            nle_media::perception::recorded_run_input_fingerprint(snapshot, run, &frame).unwrap();
        run["inputFingerprint"] = json!(fingerprint);
    }
    snapshot.project = std::sync::Arc::new(project);
}

fn subject_check(audit: &Value) -> Value {
    audit["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["category"] == "subject_occlusion")
        .cloned()
        .expect("subject_occlusion check present")
}

fn run_audit(project: Value, extra: Value) -> nle_media::Result<Value> {
    run_audit_mutated(project, "base", |_| {}, extra)
}

fn run_audit_mutated(
    project: Value,
    label: &str,
    mutate: impl FnOnce(&mut nle_media::RenderSnapshot),
    extra: Value,
) -> nle_media::Result<Value> {
    let scratch = Scratch::new();
    let (engine, _) = engine(&scratch);
    let mut snapshot = engine.snapshot(std::sync::Arc::new(project), None)?;
    mutate(&mut snapshot);
    bind_fixture_run(&engine, &mut snapshot);
    // A distinct (still canonical) determinant keeps every synthetic input in its own audit
    // cache entry instead of reusing another case's receipt.
    let tag = nle_media::digest(label.as_bytes());
    let keep = snapshot.determinant.len().saturating_sub(8);
    snapshot.determinant = format!("{}{}", &snapshot.determinant[..keep], &tag[..8]);
    let mut params = json!({
        "capture": {"startMicros": "0", "endMicros": "100000",
                    "timesMicros": ["0", "33334"], "thumbnailWidth": 96, "columns": 2}
    });
    for (key, value) in extra.as_object().unwrap() {
        params[key] = value.clone();
    }
    let options: nle_media::quality::QualityOptions = serde_json::from_value(params)
        .map_err(|error| nle_media::MediaError::new("INVALID_AUDIT", error.to_string()))?;
    let response = engine.quality_audit(&snapshot, &options)?;
    let audit = response["audit"].clone();
    nle_core::schema::contract(nle_core::schema::Contract::Audit)
        .validate(&audit)
        .unwrap_or_else(|error| panic!("{error:?}: {audit}"));
    Ok(response)
}

#[test]
fn approved_anchor_evidence_clears_the_blocked_check_and_manual_evidence_is_separate() {
    // No evidence at all stays blocked and says so instead of substituting a heuristic box.
    let audit = run_audit(qc_project(), json!({})).unwrap()["audit"].clone();
    let check = subject_check(&audit);
    assert_eq!(check["status"], "blocked", "{check}");
    assert_eq!(check["subjectEvidence"], "missing", "{check}");
    assert!(audit.get("subjectEvidence").is_none(), "{audit}");

    // An approved, in-window, same-context anchor is measured evidence instead.
    let response = run_audit(
        qc_project(),
        json!({"subjectEvidence": {"mode": "approved_anchor", "anchorId": ANCHOR_ID}}),
    )
    .unwrap();
    let audit = response["audit"].clone();
    assert_eq!(
        audit["subjectEvidence"],
        json!({"mode": "approved_anchor", "anchorId": ANCHOR_ID})
    );
    let check = subject_check(&audit);
    assert_eq!(check["status"], "pass", "{check}");
    assert_eq!(check["subjectEvidence"], "approved_anchor", "{check}");
    // The immutable observation stays raw; the report only cites the reviewed anchor.
    let project = qc_project();
    assert_eq!(
        project["perceptionRuns"][0]["observations"][0]["bbox"],
        json!({"x": 0.1, "y": 0.2, "width": 0.3, "height": 0.4})
    );

    // Proposed, rejected, unsourced, heuristic, wrong canvas/selection and missing-run
    // evidence stays blocked and never claims approved evidence.
    type Case = (&'static str, fn(&mut nle_media::RenderSnapshot));
    let cases: Vec<Case> = vec![
        ("proposed", |snapshot| {
            mutate_anchor(snapshot, |anchor| {
                anchor["review"]["status"] = json!("proposed");
            });
        }),
        ("rejected", |snapshot| {
            mutate_anchor(snapshot, |anchor| {
                anchor["review"]["status"] = json!("rejected");
            });
        }),
        ("unsourced", |snapshot| {
            mutate_anchor(snapshot, |anchor| {
                let anchor = anchor.as_object_mut().unwrap();
                anchor.remove("source");
                anchor.remove("review");
            });
        }),
        ("heuristic observation", |snapshot| {
            mutate_anchor(snapshot, |anchor| {
                anchor["source"]["observationId"] = json!("44444444-4444-4444-8444-444444444446");
            });
        }),
        ("overflowing bbox", |snapshot| {
            mutate_anchor(snapshot, |anchor| {
                anchor["bbox"] = json!({"x": 0.7, "y": 0.3, "width": 0.5, "height": 0.2});
            });
        }),
        ("wrong canvas", |snapshot| {
            mutate_project(snapshot, |project| {
                project["perceptionRuns"][0]["canvasId"] =
                    json!("22222222-2222-4222-8222-222222222223");
            });
        }),
        ("wrong selection", |snapshot| {
            mutate_project(snapshot, |project| {
                project["perceptionRuns"][0]["selection"] = json!({
                    "kind": "matrix",
                    "variantIds": [
                        "aaaaaaaa-0000-4000-8000-000000000001",
                        "aaaaaaaa-0000-4000-8000-000000000002"
                    ]
                });
            });
        }),
        ("missing run", |snapshot| {
            mutate_project(snapshot, |project| {
                project["perceptionRuns"] = json!([]);
            });
        }),
    ];
    for (label, mutate) in cases {
        let audit = run_audit_mutated(
            qc_project(),
            label,
            mutate,
            json!({"subjectEvidence": {"mode": "approved_anchor", "anchorId": ANCHOR_ID}}),
        )
        .unwrap()["audit"]
            .clone();
        let check = subject_check(&audit);
        assert_eq!(check["status"], "blocked", "{label}: {check}");
        assert_ne!(
            check["subjectEvidence"], "approved_anchor",
            "{label} must never claim approved evidence: {check}"
        );
        assert!(audit.get("subjectEvidence").is_none(), "{label}: {audit}");
    }

    // An out-of-window anchor does not apply either.
    let scratch = Scratch::new();
    let (engine, _) = engine(&scratch);
    let snapshot = engine
        .snapshot(std::sync::Arc::new(qc_project()), None)
        .unwrap();
    let options: nle_media::quality::QualityOptions = serde_json::from_value(json!({
        "capture": {"startMicros": "3000000", "endMicros": "3100000",
                    "timesMicros": ["3000000", "3033334"], "thumbnailWidth": 96, "columns": 2},
        "subjectEvidence": {"mode": "approved_anchor", "anchorId": ANCHOR_ID}
    }))
    .unwrap();
    let audit = engine.quality_audit(&snapshot, &options).unwrap()["audit"].clone();
    assert_eq!(subject_check(&audit)["status"], "blocked", "{audit}");

    // The two evidence forms are mutually exclusive; the legacy box keeps its shape.
    let conflict = run_audit(
        qc_project(),
        json!({"subjectEvidence": {"mode": "manual",
                                   "box": {"x": 0.31, "y": 0.2, "width": 0.32, "height": 0.53},
                                   "actor": "reviewer", "rationale": "measured"},
               "subjectBox": {"x": 0.31, "y": 0.2, "width": 0.32, "height": 0.53}}),
    );
    assert_eq!(conflict.unwrap_err().code, "SUBJECT_EVIDENCE_CONFLICT");
    for incomplete in [
        json!({"mode": "manual", "box": {"x": 0.31, "y": 0.2, "width": 0.32, "height": 0.53},
               "actor": " ", "rationale": "measured"}),
        json!({"mode": "manual", "box": {"x": 0.31, "y": 0.2, "width": 0.32, "height": 0.53},
               "actor": "reviewer", "rationale": " "}),
        json!({"mode": "manual", "box": {"x": 0.7, "y": 0.2, "width": 0.5, "height": 0.2},
               "actor": "reviewer", "rationale": "measured"}),
        json!({"mode": "approved_anchor", "anchorId": ANCHOR_ID, "box": {"x": 0.1, "y": 0.1,
                                                                       "width": 0.1, "height": 0.1}}),
    ] {
        let response = run_audit(qc_project(), json!({"subjectEvidence": incomplete}));
        assert!(response.is_err(), "{incomplete} must be rejected");
    }

    let audit = run_audit(
        qc_project(),
        json!({"subjectEvidence": {"mode": "manual",
                                   "box": {"x": 0.31, "y": 0.2, "width": 0.32, "height": 0.53},
                                   "actor": "reviewer", "rationale": "measured on the still"}}),
    )
    .unwrap()["audit"]
        .clone();
    assert_eq!(audit["subjectEvidence"]["mode"], "manual", "{audit}");
    let check = subject_check(&audit);
    assert_eq!(check["status"], "pass", "{check}");
    assert_eq!(check["subjectEvidence"], "manual", "{check}");

    // The legacy manual box keeps its original report shape and wording.
    let audit = run_audit(
        qc_project(),
        json!({"subjectBox": {"x": 0.31, "y": 0.2, "width": 0.32, "height": 0.53}}),
    )
    .unwrap()["audit"]
        .clone();
    let check = subject_check(&audit);
    assert_eq!(check["status"], "pass", "{check}");
    assert!(check.get("subjectEvidence").is_none(), "{check}");
    assert!(
        check["message"]
            .as_str()
            .unwrap()
            .contains("supplied or contrast-saliency subject candidate"),
        "{check}"
    );
    assert!(audit.get("subjectEvidence").is_none(), "{audit}");
}

// ---------------------------------------------------------------------------------------
// P1 regressions: real windows, heuristic evidence, probe reaping, warm cache and MG source
// ---------------------------------------------------------------------------------------

#[test]
fn cold_payload_cache_is_not_a_cache_hit_and_corruption_is_rejected() {
    let scratch = Scratch::new();
    let (engine, root) = engine(&scratch);
    let snapshot = engine
        .snapshot(std::sync::Arc::new(empty_project()), None)
        .unwrap();

    let cold = engine
        .analyze_perception_run(&snapshot, 0, None, &VariantSelection::Base)
        .unwrap();
    assert!(!cold.cache_hit, "the first run published its own payload");
    assert_eq!(
        cold.run.determinism.status,
        PerceptionDeterminismStatus::Unverified
    );
    let payloads = perception_payloads(&root);
    assert_eq!(payloads.len(), 1, "{payloads:?}");

    let warm = engine
        .analyze_perception_run(&snapshot, 0, None, &VariantSelection::Base)
        .unwrap();
    assert!(warm.cache_hit);
    assert_eq!(
        warm.run.determinism.status,
        PerceptionDeterminismStatus::Deterministic
    );
    assert!(warm
        .run
        .determinism
        .cache_hit
        .as_ref()
        .is_some_and(|hit| hit.matched));

    // A corrupted payload cache is corruption, never a warm hit.
    std::fs::write(&payloads[0], b"not a verified payload").unwrap();
    match engine.analyze_perception_run(&snapshot, 0, None, &VariantSelection::Base) {
        Err(error) => assert_eq!(error.code, "CACHE_CORRUPT", "{error:?}"),
        Ok(analysis) => panic!("corrupt payload cache was served: {analysis:?}"),
    }

    // Absence is not a hit either: the next run is cold again and rebuilds the cache.
    std::fs::remove_file(&payloads[0]).unwrap();
    for receipt in run_receipts(&root) {
        std::fs::remove_file(receipt).unwrap();
    }
    let cold_again = engine
        .analyze_perception_run(&snapshot, 0, None, &VariantSelection::Base)
        .unwrap();
    assert!(!cold_again.cache_hit);
    assert_eq!(
        cold_again.run.determinism.status,
        PerceptionDeterminismStatus::Unverified
    );
    assert_eq!(perception_payloads(&root).len(), 1);
}

#[test]
fn default_capture_uses_the_actual_frame_times_for_approved_anchor_evidence() {
    // The old default `(0, 1)` window would accept any anchor that merely touched t=0.
    // Default capture samples the real timeline, and every sampled frame must be covered.
    let audit = run_audit_mutated(
        qc_project(),
        "default-capture-pass",
        |_| {},
        json!({
            "capture": {"thumbnailWidth": 96},
            "subjectEvidence": {"mode": "approved_anchor", "anchorId": ANCHOR_ID}
        }),
    )
    .unwrap()["audit"]
        .clone();
    let check = subject_check(&audit);
    assert_eq!(check["status"], "pass", "{check}");
    assert_eq!(check["subjectEvidence"], "approved_anchor", "{check}");

    // An anchor that stops after the first samples leaves the remaining frames without
    // matching evidence. Partial evidence is blocked, never a full pass.
    let audit = run_audit_mutated(
        qc_project(),
        "default-capture-partial",
        |snapshot| {
            mutate_anchor(snapshot, |anchor| {
                anchor["endMicros"] = json!("10000");
            });
        },
        json!({
            "capture": {"thumbnailWidth": 96},
            "subjectEvidence": {"mode": "approved_anchor", "anchorId": ANCHOR_ID}
        }),
    )
    .unwrap()["audit"]
        .clone();
    let check = subject_check(&audit);
    assert_eq!(check["status"], "blocked", "{check}");
    assert_eq!(check["subjectEvidence"], "missing", "{check}");
    assert!(audit.get("subjectEvidence").is_none(), "{audit}");
}

#[test]
fn a_malformed_probe_child_that_sleeps_is_killed_and_reaped_within_the_budget() {
    let scratch = Scratch::new();
    let pid_file = scratch.0.join("probe-pids");
    let script = scratch.0.join("malformed-probe.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho $$ >> '{}'\nprintf 'NLE-PERCEPTION-PROBE-OUTPUT not-json\\n'\nexec sleep 30\n",
            pid_file.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

    let frame = fixed_frame(48, 32);
    let local = analyze_frame_payload_hash(&frame).unwrap();
    let started = Instant::now();
    let evidence = nle_media::perception::measure_fresh_processes(&script, &frame, &local);
    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_secs(5), "elapsed {elapsed:?}");
    assert!(evidence.trials.is_empty(), "{evidence:?}");
    assert!(
        evidence
            .failure
            .as_deref()
            .is_some_and(|reason| reason.contains("measurement") || reason.contains("stdout")),
        "{evidence:?}"
    );

    // Every child recorded its pid before sleeping. After the bounded kill/reap none survive.
    let pids = std::fs::read_to_string(&pid_file).unwrap();
    for pid in pids.lines().filter(|line| !line.trim().is_empty()) {
        let status = Command::new("/bin/ps")
            .args(["-p", pid.trim()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(!status.success(), "probe child {pid} is still alive");
    }
}

fn mg_project() -> Value {
    let mut project = qc_project();
    project["tracks"] = json!([{
        "id": "66666666-6666-4666-8666-666666666669",
        "kind": "mg",
        "name": "MG",
        "muted": false,
        "locked": false,
        "clips": [{
            "type": "mg",
            "id": "66666666-6666-4666-8666-666666666668",
            "name": "MG clip",
            "startMicros": "0",
            "durationMicros": "1000000",
            "shotId": "shot-mg",
            "seed": 42,
            "props": {},
            "handoff": {}
        }]
    }]);
    project
}

/// Bind a deterministic, manually staged MG cache. No encoder is executed: the raw frames
/// and the manifest are exactly what the renderer reads.
fn bind_test_mg(
    engine: &RenderEngine,
    root: &ProjectRoot,
    project: &Value,
    source_tag: &str,
    offset: u32,
) {
    let canvas = project["canvases"][0].clone();
    let fps = project["timebase"]["fps"].clone();
    let clip = &project["tracks"][0]["clips"][0];
    let clip_id = clip["id"].as_str().unwrap().to_owned();
    let canvas_id = canvas["id"].as_str().unwrap().to_owned();
    let width = canvas["width"].as_u64().unwrap() as u32;
    let height = canvas["height"].as_u64().unwrap() as u32;
    let key = nle_media::mg::MgKey {
        shot_id: clip["shotId"].as_str().unwrap().into(),
        source_hash: format!("sha256:{}", nle_media::digest(source_tag.as_bytes())),
        props: clip["props"].clone(),
        viewport: canvas,
        seed: clip["seed"].as_u64().unwrap() as u32,
        handoff_in: clip["handoff"].clone(),
        handoff_out: json!({}),
        codec: "ffv1".into(),
        fps,
        duration_micros: Some(I64Micros::from_i64(1_000_000)),
        overrides: None,
        web_scene: None,
    };
    let hash = key.hash().unwrap();
    let frame_count = 30u64;
    let mut frames = Vec::new();
    for _ in 0..frame_count {
        let mut rgba = vec![0u8; (width * height * 4) as usize];
        // Opaque content deliberately outside the approved anchor box (0.1,0.2,0.3,0.4).
        let left = 48 + offset % 4;
        for y in 4..12 {
            for x in left..left + 12 {
                let index = ((y * width + x) * 4) as usize;
                rgba[index..index + 4].copy_from_slice(&[200, 80, 40, 255]);
            }
        }
        frames.push(Frame::new(width, height, rgba).unwrap());
    }
    let raw: Vec<u8> = frames
        .iter()
        .flat_map(|frame| frame.rgba.iter().copied())
        .collect();
    let raw_locator = format!(".mg-cache/{hash}.rgba");
    let encoded_locator = format!(".mg-cache/{hash}.mkv");
    std::fs::write(root.output(&raw_locator).unwrap(), &raw).unwrap();
    std::fs::write(root.output(&encoded_locator).unwrap(), b"encoded").unwrap();
    let cache = nle_media::mg::MgCache {
        key: hash.clone(),
        determinants: key,
        frame_count,
        relative_path: raw_locator,
        encoded_relative_path: encoded_locator,
        encoded_codec: "ffv1".into(),
        raw_bytes: raw.len() as u64,
        encoded_bytes: 7,
        frame_hashes: frames.iter().map(Frame::hash).collect(),
        fallbacks: Vec::new(),
        codec_validation: json!({}),
    };
    engine
        .bind_mg_scoped(&clip_id, &canvas_id, None, cache)
        .unwrap();
}

#[test]
fn auto_mg_capture_resolves_approved_anchor_evidence_against_real_mg_window_times() {
    let scratch = Scratch::new();
    let (engine, root) = engine(&scratch);
    let project = mg_project();
    bind_test_mg(&engine, &root, &project, "mg-source-a", 0);
    let mut snapshot = engine.snapshot(std::sync::Arc::new(project), None).unwrap();
    bind_fixture_run(&engine, &mut snapshot);
    let options: nle_media::quality::QualityOptions = serde_json::from_value(json!({
        "capture": {"autoMg": true, "sampleCount": 4, "thumbnailWidth": 96, "columns": 2},
        "subjectEvidence": {"mode": "approved_anchor", "anchorId": ANCHOR_ID}
    }))
    .unwrap();
    let audit = engine.quality_audit(&snapshot, &options).unwrap()["audit"].clone();
    let check = subject_check(&audit);
    assert_eq!(check["status"], "pass", "{check}");
    assert_eq!(check["subjectEvidence"], "approved_anchor", "{check}");

    // The same autoMg window, but the approved anchor ends before its later frames. The
    // review journal is left intact; the media resolver is the boundary under test.
    let mut partial_snapshot = engine
        .snapshot(std::sync::Arc::new(mg_project()), None)
        .unwrap();
    bind_fixture_run(&engine, &mut partial_snapshot);
    mutate_anchor(&mut partial_snapshot, |anchor| {
        anchor["endMicros"] = json!("500000");
    });
    let tag = nle_media::digest(b"auto-mg-partial");
    let keep = partial_snapshot.determinant.len().saturating_sub(8);
    partial_snapshot.determinant =
        format!("{}{}", &partial_snapshot.determinant[..keep], &tag[..8]);
    let audit = engine.quality_audit(&partial_snapshot, &options).unwrap()["audit"].clone();
    let check = subject_check(&audit);
    assert_eq!(check["status"], "blocked", "{check}");
    assert_eq!(check["subjectEvidence"], "missing", "{check}");
}

#[test]
fn approved_anchor_selection_matches_the_pinned_single_variant_program() {
    const VARIANT_B: &str = "aaaaaaaa-0000-4000-8000-000000000002";
    let scratch = Scratch::new();
    let (engine, _) = engine(&scratch);
    let mut project = qc_project();
    project["perceptionRuns"][0]["selection"] = json!({"kind": "single", "variantId": VARIANT_B});
    let mut snapshot = engine
        .snapshot_variant(std::sync::Arc::new(project), None, Some(VARIANT_B))
        .unwrap();
    bind_fixture_run(&engine, &mut snapshot);
    let options: nle_media::quality::QualityOptions = serde_json::from_value(json!({
        "capture": {"startMicros": "0", "endMicros": "100000",
                    "timesMicros": ["0", "33334"], "thumbnailWidth": 96, "columns": 2},
        "subjectEvidence": {"mode": "approved_anchor", "anchorId": ANCHOR_ID}
    }))
    .unwrap();
    let audit = engine.quality_audit(&snapshot, &options).unwrap()["audit"].clone();
    let check = subject_check(&audit);
    assert_eq!(check["status"], "pass", "{check}");
    assert_eq!(check["subjectEvidence"], "approved_anchor", "{check}");

    // A base snapshot never borrows a run that was measured under a single variant.
    let mut mismatch_project = qc_project();
    mismatch_project["perceptionRuns"][0] = snapshot.project["perceptionRuns"][0].clone();
    let mut mismatch = engine
        .snapshot(std::sync::Arc::new(mismatch_project), None)
        .unwrap();
    bind_fixture_run(&engine, &mut mismatch);
    let audit = engine.quality_audit(&mismatch, &options).unwrap()["audit"].clone();
    let check = subject_check(&audit);
    assert_eq!(check["status"], "blocked", "{check}");
    assert_eq!(check["subjectEvidence"], "missing", "{check}");
}

#[test]
fn approved_anchor_is_bound_to_the_actual_mg_picture_snapshot() {
    let scratch = Scratch::new();
    let (engine, root) = engine(&scratch);
    let project = mg_project();
    bind_test_mg(&engine, &root, &project, "mg-source-a", 0);
    let mut snapshot_a = engine
        .snapshot(std::sync::Arc::new(project.clone()), None)
        .unwrap();
    bind_fixture_run(&engine, &mut snapshot_a);
    // The same project, canvas and selection, but a different MG picture source.
    bind_test_mg(&engine, &root, &project, "mg-source-b", 1);
    let snapshot_b = engine
        .snapshot(
            std::sync::Arc::new(snapshot_a.project.as_ref().clone()),
            None,
        )
        .unwrap();
    assert_ne!(
        snapshot_a.picture_determinant, snapshot_b.picture_determinant,
        "the MG source is part of the picture identity"
    );
    let options: nle_media::quality::QualityOptions = serde_json::from_value(json!({
        "capture": {"startMicros": "0", "endMicros": "100000",
                    "timesMicros": ["0", "33334"], "thumbnailWidth": 96, "columns": 2},
        "subjectEvidence": {"mode": "approved_anchor", "anchorId": ANCHOR_ID}
    }))
    .unwrap();

    // The run was measured from snapshot A's MG source, so A resolves the approved anchor.
    let audit = engine.quality_audit(&snapshot_a, &options).unwrap()["audit"].clone();
    let check = subject_check(&audit);
    assert_eq!(check["status"], "pass", "{check}");
    assert_eq!(check["subjectEvidence"], "approved_anchor", "{check}");

    // Snapshot B has the same project/canvas/selection/time but another MG source. The run
    // fingerprint no longer matches, so B stays blocked instead of borrowing A's evidence.
    let audit = engine.quality_audit(&snapshot_b, &options).unwrap()["audit"].clone();
    let check = subject_check(&audit);
    assert_eq!(check["status"], "blocked", "{check}");
    assert_eq!(check["subjectEvidence"], "missing", "{check}");
    assert!(audit.get("subjectEvidence").is_none(), "{audit}");
}
