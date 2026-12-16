//! M4 Sprint 2B Phase 1 — P1-03/P1-01 regression evidence.
//!
//! A `hybrid_aroll_package` compile only releases a command while every approved anchor's
//! recorded plate-domain run still measures the live plate. The bridge recomputes the run
//! fingerprint from the non-MG plate snapshot (`plate_snapshot_for`), so:
//!
//! * fresh fixtures with a real, decodable footage asset and real plate run fingerprints
//!   compile into exactly one atomic transaction;
//! * a tampered `run.inputFingerprint`, a changed asset content hash, corrupted footage
//!   bytes or a changed plate transform/plate picture fail closed with `ANCHOR_NOT_APPROVED`
//!   and never return a command;
//! * a stale MG cache binding (or an MG clip without any binding) can never block the plate
//!   re-verification, because MG state is stripped before the plate snapshot is derived.
use nle_bridge::{request, Service, ToolTier};
use nle_media::{MediaConfig, ProjectRoot, RenderEngine};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const CANVAS_16_9: &str = "22222222-2222-4222-8222-222222222222";
const CANVAS_9_16: &str = "22222222-2222-4222-8222-222222222223";
const FOOTAGE_CLIP: &str = "55555555-5555-4555-8555-555555555555";
const FOOTAGE_ASSET: &str = "33333333-3333-4333-8333-333333333333";
const FOOTAGE_LOCATOR: &str = "media/interview.mp4";
const MG_CLIP: &str = "55555555-5555-4555-8555-555555555556";
const ANCHOR_16_9: &str = "55555555-5555-4555-8555-5555555555a1";
const ANCHOR_9_16: &str = "55555555-5555-4555-8555-5555555555a2";
const RUN_16_9: &str = "44444444-4444-4444-8444-4444444444a1";
const RUN_9_16: &str = "44444444-4444-4444-8444-4444444444a2";
const OBS_16_9: &str = "44444444-4444-4444-8444-4444444444b1";
const OBS_9_16: &str = "44444444-4444-4444-8444-4444444444b2";

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nle-m4-p1-evidence-{}-{}",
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

fn fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project.valid.json"
    ))
    .unwrap()
}

fn run_template() -> Value {
    let project: Value = serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project-v12.valid.json"
    ))
    .unwrap();
    project["perceptionRuns"][0].clone()
}

fn base_project() -> Value {
    let mut project = fixture();
    project["schemaVersion"] = json!("1.3.0");
    project["revision"] = json!(1);
    project
}

/// Materialize the smallest real, decodable footage the plate snapshot can render.
fn ensure_footage(root: &Path) -> String {
    let path = root.join(FOOTAGE_LOCATOR);
    if !path.is_file() {
        std::fs::create_dir_all(root.join("media")).unwrap();
        let ffmpeg = nle_media::Ffmpeg::discover(MediaConfig::default()).unwrap();
        let status = Command::new(&ffmpeg.executable)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=64x36:rate=30",
                "-t",
                "10",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-g",
                "30",
            ])
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success(), "ffmpeg footage fixture generation failed");
    }
    nle_media::hash_file(&path).unwrap()
}

fn plate_run(
    project_id: &str,
    id: &str,
    canvas: &str,
    observation: &str,
    domain: Option<&str>,
) -> Value {
    let mut run = run_template();
    run["id"] = json!(id);
    run["projectId"] = json!(project_id);
    run["canvasId"] = json!(canvas);
    run["sourceRevision"] = json!(0);
    run["analysisMicros"] = json!("1000000");
    run["selection"] = json!({"kind":"base"});
    run.as_object_mut().unwrap().remove("windowTimesMicros");
    if let Some(domain) = domain {
        run["evidenceDomain"] = json!(domain);
    } else {
        run.as_object_mut().unwrap().remove("evidenceDomain");
    }
    run["observations"] = json!([{
        "observationId": observation,
        "kind": "subject",
        "label": "performer",
        "startMicros": "0",
        "endMicros": "4000000",
        "confidence": 0.9,
        "bbox": {"x":0.1,"y":0.2,"width":0.3,"height":0.4},
        "classification": "semantic"
    }]);
    run
}

fn approved_anchor(id: &str, run: &str, observation: &str) -> Value {
    json!({
        "id": id,
        "kind": "subject",
        "label": "performer",
        "startMicros": "0",
        "endMicros": "4000000",
        "bbox": {"x":0.1,"y":0.2,"width":0.3,"height":0.4},
        "confidence": 0.9,
        "source": {"runId": run, "observationId": observation},
        "review": {"status": "approved", "actor": "editor"}
    })
}

fn review_event(event_id: &str, anchor_id: &str, run_id: &str, observation: &str) -> Value {
    let values = json!({
        "label":"performer",
        "startMicros":"0",
        "endMicros":"4000000",
        "bbox":{"x":0.1,"y":0.2,"width":0.3,"height":0.4}
    });
    json!({
        "eventId": event_id,
        "anchorId": anchor_id,
        "runId": run_id,
        "observationId": observation,
        "actor": "editor",
        "expectedRevision": 0,
        "appliedRevision": 1,
        "status": "approved",
        "fields": [],
        "before": values,
        "after": values,
        "rationale": "reviewed"
    })
}

/// Recompute every plate-domain run fingerprint from the live plate exactly like the
/// bridge does, using the same default media configuration as the service under test.
fn seal_plate_runs(root: &Path, project: &mut Value) {
    let engine = RenderEngine::new(
        ProjectRoot::new(root).unwrap(),
        nle_media::Ffmpeg::discover(MediaConfig::default()).unwrap(),
        128 * 1024 * 1024,
    );
    let snapshot = nle_core::Editor::new(project.clone()).unwrap().snapshot();
    let mut sealed = Vec::new();
    for run in project["perceptionRuns"].as_array().unwrap() {
        let canvas = run["canvasId"].as_str().unwrap();
        let plate = engine
            .plate_snapshot_for(snapshot.clone(), Some(canvas), None)
            .unwrap_or_else(|e| panic!("plate snapshot for {canvas}: {} {}", e.code, e.message));
        let fingerprint = nle_media::perception::recorded_run_plate_input_fingerprint_with_engine(
            &engine, &plate, run,
        )
        .unwrap();
        let mut run = run.clone();
        run["inputFingerprint"] = json!(fingerprint);
        sealed.push(run);
    }
    project["perceptionRuns"] = json!(sealed);
}

/// A real two-canvas hybrid project with real footage, approved plate anchors and plate run
/// fingerprints that measure the live plate.
fn hybrid_project(root: &Path) -> Value {
    let footage_hash = ensure_footage(root);
    let mut project = base_project();
    project["canvases"] = json!([
        {
            "id": CANVAS_16_9,
            "aspectRatio": "16:9",
            "width": 64,
            "height": 36,
            "safeArea": {"top":0.05,"right":0.05,"bottom":0.05,"left":0.05}
        },
        {
            "id": CANVAS_9_16,
            "aspectRatio": "9:16",
            "width": 36,
            "height": 64,
            "safeArea": {"top":0.12,"right":0.08,"bottom":0.16,"left":0.08}
        },
        {
            "id": "22222222-2222-4222-8222-222222222224",
            "aspectRatio": "1:1",
            "width": 36,
            "height": 36,
            "safeArea": {"top":0.08,"right":0.08,"bottom":0.08,"left":0.08}
        }
    ]);
    let asset = project["assets"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|asset| asset["id"] == FOOTAGE_ASSET)
        .unwrap();
    asset["relativePath"] = json!(FOOTAGE_LOCATOR);
    asset["contentHash"] = json!(footage_hash);
    asset["probe"] = json!({
        "container": "mov",
        "durationMicros": "10000000",
        "streams": [
            {"index":0,"kind":"video","codec":"h264","width":64,"height":36}
        ]
    });
    // The plate snapshot keeps every non-MG layer; drop the fixture caption so the recorded
    // plate frame needs only the live-action footage. The MG track stays: plate analysis
    // must strip MG clips and never depend on an MG cache binding.
    project["tracks"]
        .as_array_mut()
        .unwrap()
        .retain(|track| track["kind"] != "subtitle");
    let project_id = project["id"].as_str().unwrap().to_owned();
    project["perceptionRuns"] = json!([
        plate_run(&project_id, RUN_16_9, CANVAS_16_9, OBS_16_9, Some("plate")),
        plate_run(&project_id, RUN_9_16, CANVAS_9_16, OBS_9_16, Some("plate")),
    ]);
    let mut anchors = project["semanticAnchors"].as_array().unwrap().clone();
    anchors.push(approved_anchor(ANCHOR_16_9, RUN_16_9, OBS_16_9));
    anchors.push(approved_anchor(ANCHOR_9_16, RUN_9_16, OBS_9_16));
    project["semanticAnchors"] = json!(anchors);
    project["perceptionReviewEvents"] = json!([
        review_event(
            "99999999-9999-4999-8999-9999999999a1",
            ANCHOR_16_9,
            RUN_16_9,
            OBS_16_9
        ),
        review_event(
            "99999999-9999-4999-8999-9999999999a2",
            ANCHOR_9_16,
            RUN_9_16,
            OBS_9_16
        ),
    ]);
    seal_plate_runs(root, &mut project);
    project
}

fn hybrid_params() -> Value {
    json!({
        "commandId": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
        "expectedRevision": 1,
        "recipe": {
            "type": "hybrid_aroll_package",
            "packageId": "pkg-p1",
            "footageClipId": FOOTAGE_CLIP,
            "startMicros": "1000000",
            "durationMicros": "3000000",
            "title": "Hybrid A-roll",
            "subtitle": "deterministic subtitle",
            "callout": {"label":"Agent status","detail":"callout detail"},
            "approvedAnchors": [
                {"canvasId": CANVAS_16_9, "anchorId": ANCHOR_16_9},
                {"canvasId": CANVAS_9_16, "anchorId": ANCHOR_9_16}
            ],
            "webScenePath": "scenes/hybrid.html",
            "speaker": {"name":"Narrator","role":"Host","chapterIndex":2,"chapterTotal":5,"chapterLabel":"Intro"},
            "palette": "ink",
            "seed": 7
        }
    })
}

fn make_service(root: &Path) -> Service {
    Service::new(
        ProjectRoot::new(root).unwrap(),
        ToolTier::Full,
        MediaConfig::default(),
    )
}

fn call(service: &Service, method: &str, params: Value) -> Value {
    let mut request = request(json!(1), method, params);
    request["contractVersion"] = json!("1.3.0");
    service.handle(request)
}

fn command_error(response: &Value) -> &Value {
    &response["error"]["data"]["commandError"]
}

fn open_locator(service: &Service, scratch: &Scratch, name: &str, project: &Value) {
    let path = scratch.0.join(name);
    std::fs::write(&path, serde_json::to_vec_pretty(project).unwrap()).unwrap();
    let opened = call(service, "core.project.open", json!({"locator": name}));
    assert!(opened.get("result").is_some(), "{opened}");
}

fn compile(service: &Service, params: Value) -> Value {
    call(service, "motion.composite.compile", params)
}

/// A deliberately stale MG cache baked for a different shot/viewport than the live clip.
fn stale_mg_cache(canvas: &Value) -> nle_media::mg::MgCache {
    let key: nle_media::mg::MgKey = serde_json::from_value(json!({
        "shotId": "stale-shot",
        "sourceHash": format!("sha256:{}", nle_media::digest(b"stale-source")),
        "props": {"headline": "stale"},
        "viewport": canvas,
        "seed": 7,
        "handoffIn": {},
        "handoffOut": {},
        "codec": "ffv1",
        "fps": {"numerator": 30, "denominator": 1}
    }))
    .unwrap();
    let hash = key.hash().unwrap();
    serde_json::from_value(json!({
        "key": hash,
        "determinants": key,
        "frameCount": 60,
        "relativePath": ".mg-cache/stale/frames.rgba",
        "encodedRelativePath": ".mg-cache/stale/frames.mkv",
        "encodedCodec": "ffv1",
        "rawBytes": 0,
        "encodedBytes": 0,
        "frameHashes": [],
        "fallbacks": [],
        "codecValidation": {}
    }))
    .unwrap()
}

#[test]
fn fresh_plate_fixture_compiles_into_one_atomic_transaction() {
    let scratch = Scratch::new();
    let project = hybrid_project(&scratch.0);
    let service = make_service(&scratch.0);
    open_locator(&service, &scratch, "project.json", &project);

    let compiled = compile(&service, hybrid_params());
    assert!(compiled.get("result").is_some(), "{compiled}");
    let command = compiled["result"]["command"].clone();
    assert_eq!(command["body"]["type"], "transaction.apply");
    assert_eq!(command["body"]["mode"], "all_or_nothing");
    assert!(command["body"]["commands"].is_array());
    // The fixture carries an MG clip with no MG cache binding: the compile succeeding proves
    // the hybrid anchor re-verification never consults MG layers or MG bindings.
    assert_eq!(project["tracks"][1]["kind"], "mg");
}

#[test]
fn stale_mg_binding_cannot_fail_or_change_the_plate_fingerprint() {
    let scratch = Scratch::new();
    let project = hybrid_project(&scratch.0);
    let engine = RenderEngine::new(
        ProjectRoot::new(&scratch.0).unwrap(),
        nle_media::Ffmpeg::discover(MediaConfig::default()).unwrap(),
        128 * 1024 * 1024,
    );
    let canvas = project["canvases"][0].clone();
    assert_eq!(canvas["id"], CANVAS_16_9);
    // The picture snapshot now fails closed on the stale binding...
    engine
        .bind_mg_scoped(MG_CLIP, CANVAS_16_9, None, stale_mg_cache(&canvas))
        .unwrap();
    let snapshot = nle_core::Editor::new(project.clone()).unwrap().snapshot();
    let picture = engine.snapshot_variant(snapshot.clone(), Some(CANVAS_16_9), None);
    assert_eq!(picture.unwrap_err().code, "MG_CACHE_STALE");

    // ...while the plate snapshot ignores the MG clip and its binding entirely.
    let plate = engine
        .plate_snapshot_for(snapshot, Some(CANVAS_16_9), None)
        .expect("a stale MG binding must never fail the plate snapshot");
    assert!(plate.mg.is_empty());
    let run = project["perceptionRuns"]
        .as_array()
        .unwrap()
        .iter()
        .find(|run| run["id"] == RUN_16_9)
        .unwrap();
    let fingerprint = nle_media::perception::recorded_run_plate_input_fingerprint_with_engine(
        &engine, &plate, run,
    )
    .unwrap();
    assert_eq!(fingerprint, run["inputFingerprint"]);
}

#[test]
fn tampered_run_fingerprint_fails_closed_without_a_command() {
    let scratch = Scratch::new();
    let mut project = hybrid_project(&scratch.0);
    let run = project["perceptionRuns"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|run| run["id"] == RUN_16_9)
        .unwrap();
    run["inputFingerprint"] = json!(format!("sha256:{}", "0".repeat(64)));

    let service = make_service(&scratch.0);
    open_locator(&service, &scratch, "tampered.json", &project);
    let compiled = compile(&service, hybrid_params());
    assert!(compiled.get("result").is_none(), "{compiled}");
    let error = command_error(&compiled);
    assert_eq!(error["code"], "ANCHOR_NOT_APPROVED", "{compiled}");
    assert!(
        error["message"]
            .as_str()
            .is_some_and(|message| message.contains("stale")),
        "{compiled}"
    );
    assert_eq!(error["data"]["path"], "/recipe/approvedAnchors");
}

#[test]
fn changed_footage_or_plate_picture_fails_closed_without_a_command() {
    type Mutation = Box<dyn Fn(&Scratch, &mut Value)>;
    let cases: Vec<(&str, Mutation)> = vec![
        (
            "asset-hash.json",
            Box::new(|_, project| {
                project["assets"][0]["contentHash"] = json!(format!("sha256:{}", "f".repeat(64)));
            }),
        ),
        (
            "corrupt-footage.json",
            Box::new(|scratch, _| {
                std::fs::write(scratch.0.join(FOOTAGE_LOCATOR), b"corrupted footage").unwrap();
            }),
        ),
        (
            "plate-transform.json",
            Box::new(|_, project| {
                let tracks = project["tracks"].as_array_mut().unwrap();
                tracks
                    .iter_mut()
                    .flat_map(|track| track["clips"].as_array_mut().unwrap())
                    .find(|clip| clip["id"] == FOOTAGE_CLIP)
                    .unwrap()["transform"]["width"] = json!(0.7);
            }),
        ),
    ];
    for (name, mutate) in cases {
        let scratch = Scratch::new();
        let mut project = hybrid_project(&scratch.0);
        mutate(&scratch, &mut project);
        let service = make_service(&scratch.0);
        open_locator(&service, &scratch, name, &project);
        let compiled = compile(&service, hybrid_params());
        assert!(compiled.get("result").is_none(), "{name}: {compiled}");
        let error = command_error(&compiled);
        assert_eq!(error["code"], "ANCHOR_NOT_APPROVED", "{name}: {compiled}");
        assert!(
            error["message"]
                .as_str()
                .is_some_and(|message| message.contains("stale")),
            "{name}: {compiled}"
        );
        assert_eq!(error["data"]["path"], "/recipe/approvedAnchors", "{name}");
    }
}
