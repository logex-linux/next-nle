//! M4 Sprint 2A — bridge v1.3 surface, hybrid A-roll composite and Web Scene admissions.
use nle_bridge::{catalog, request, ContractVersion, Service, ToolTier};
use nle_core::schema::{contract, Contract, Validator};
use nle_media::{MediaConfig, ProjectRoot, RenderEngine};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex,
};

const CANVAS_16_9: &str = "22222222-2222-4222-8222-222222222222";
const CANVAS_9_16: &str = "22222222-2222-4222-8222-222222222223";
const FOOTAGE_CLIP: &str = "55555555-5555-4555-8555-555555555555";
const ANCHOR_16_9: &str = "55555555-5555-4555-8555-5555555555a1";
const ANCHOR_9_16: &str = "55555555-5555-4555-8555-5555555555a2";
const RUN_16_9: &str = "44444444-4444-4444-8444-4444444444a1";
const RUN_9_16: &str = "44444444-4444-4444-8444-4444444444a2";
const OBS_16_9: &str = "44444444-4444-4444-8444-4444444444b1";
const OBS_9_16: &str = "44444444-4444-4444-8444-4444444444b2";
const WEB_CLIP: &str = "55555555-5555-4555-8555-555555555551";
const FOOTAGE_ASSET: &str = "33333333-3333-4333-8333-333333333333";
const FOOTAGE_LOCATOR: &str = "media/interview.mp4";
static WEB_SCENE_ENV_LOCK: Mutex<()> = Mutex::new(());

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nle-m4-sprint2a-{}-{}",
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
    project
}

fn empty_timeline() -> Value {
    let mut project = base_project();
    for key in [
        "assets",
        "tracks",
        "semanticAnchors",
        "cueToSfx",
        "variants",
        "perceptionRuns",
    ] {
        project[key] = json!([]);
    }
    project["timebase"]["fps"] = json!({"numerator":30,"denominator":1});
    project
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

/// Materialize the smallest real, decodable footage the plate snapshot can render.
///
/// The bridge re-verifies every recorded plate run against the live plate, so the fixture
/// must carry a source whose bytes really hash to the asset `contentHash` and whose PTS
/// index covers the fixture footage clip (`sourceInMicros + durationMicros = 9s`).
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

/// Recompute every plate-domain run fingerprint from the live plate exactly like the
/// bridge does (`plate_snapshot_for` + `recorded_run_plate_input_fingerprint_with_engine`),
/// using the same default media configuration as the service under test.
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

fn hybrid_project(root: &Path) -> Value {
    let footage_hash = ensure_footage(root);
    let mut project = base_project();
    project["revision"] = json!(1);
    // Small real canvases keep the plate decode fast and deterministic.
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
    // The plate snapshot keeps every non-MG layer, and a caption layer needs an explicit
    // subtitle renderer at the recorded analysis time. The hybrid plate therefore carries
    // the live-action footage only; the MG track stays to prove plate analysis strips it.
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
            "packageId": "pkg-001",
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

fn make_service(root: &Path, real_ffmpeg: bool) -> Service {
    let config = if real_ffmpeg {
        MediaConfig::default()
    } else {
        MediaConfig {
            ffmpeg: Some(std::env::current_exe().unwrap()),
            ..MediaConfig::default()
        }
    };
    Service::new(ProjectRoot::new(root).unwrap(), ToolTier::Full, config)
}

fn call(service: &Service, version: Option<&str>, method: &str, params: Value) -> Value {
    let mut request = request(json!(1), method, params);
    if let Some(version) = version {
        request["contractVersion"] = json!(version);
    }
    service.handle(request)
}

fn command_error(response: &Value) -> &Value {
    &response["error"]["data"]["commandError"]
}

fn open_locator(service: &Service, scratch: &Scratch, name: &str, project: &Value) {
    let path = scratch.0.join(name);
    std::fs::write(&path, serde_json::to_vec_pretty(project).unwrap()).unwrap();
    let opened = call(
        service,
        Some("1.3.0"),
        "core.project.open",
        json!({"locator": name}),
    );
    assert!(opened.get("result").is_some(), "{opened}");
}

fn project_of(service: &Service) -> Value {
    let got = call(service, Some("1.3.0"), "core.project.get", json!({}));
    assert!(got.get("result").is_some(), "{got}");
    got["result"]["project"].clone()
}

fn mg_clips(project: &Value) -> Vec<Value> {
    project["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|track| track["clips"].as_array().unwrap())
        .filter(|clip| clip["type"] == "mg")
        .cloned()
        .collect()
}

fn clip_with_shot<'a>(project: &'a Value, shot_id: &str) -> Option<&'a Value> {
    project["tracks"]
        .as_array()?
        .iter()
        .flat_map(|track| track["clips"].as_array().unwrap())
        .find(|clip| clip["shotId"] == shot_id)
}

#[test]
fn catalog_v13_surface_is_additive_and_old_surfaces_reject_v13_features() {
    let v13 = catalog::catalog_for(ToolTier::Full, ContractVersion::V1_3_0);
    assert_eq!(v13["schemaVersion"], "1.3.0");
    assert_eq!(v13["tools"].as_array().unwrap().len(), 27);
    contract(Contract::Rpc).validate(&v13).unwrap();
    let tool = v13["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["method"] == "motion.webscene.render")
        .expect("v1.3 catalog carries motion.webscene.render");
    Validator::new(tool["inputSchema"].clone()).unwrap();
    Validator::new(tool["outputSchema"].clone()).unwrap();
    assert!(catalog::requires_v13("motion.webscene.render"));
    assert_eq!(
        catalog::params_definition("motion.webscene.render"),
        Some("WebSceneRenderParams")
    );
    assert_eq!(
        catalog::result_definition("motion.webscene.render"),
        Some("WebSceneRenderResult")
    );
    for tool in v13["tools"].as_array().unwrap() {
        Validator::new(tool["inputSchema"].clone()).unwrap();
    }

    let v12 = catalog::catalog_for(ToolTier::Full, ContractVersion::V1_2_0);
    assert_eq!(v12["tools"].as_array().unwrap().len(), 26);
    assert!(v12["tools"]
        .as_array()
        .unwrap()
        .iter()
        .all(|tool| tool["method"] != "motion.webscene.render"));
    assert!(!catalog::allowed_for(
        ToolTier::Full,
        ContractVersion::V1_2_0,
        "motion.webscene.render"
    ));

    // Old surface schemas stay free of v1.3-only arms/fields.
    let composite_12 =
        catalog::input_schema_for("motion.composite.compile", ContractVersion::V1_2_0);
    assert_eq!(
        composite_12["properties"]["recipe"]["oneOf"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    let composite_13 =
        catalog::input_schema_for("motion.composite.compile", ContractVersion::V1_3_0);
    assert_eq!(
        composite_13["properties"]["recipe"]["oneOf"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
    assert!(
        !catalog::input_schema_for("motion.preview.window", ContractVersion::V1_2_0)
            .to_string()
            .contains("waveform")
    );
    assert!(
        catalog::input_schema_for("motion.preview.window", ContractVersion::V1_3_0)
            .to_string()
            .contains("waveform")
    );
    assert!(
        !catalog::input_schema_for("media.cache.ingest", ContractVersion::V1_2_0)
            .to_string()
            .contains("admissionId")
    );
    assert!(
        catalog::input_schema_for("media.cache.ingest", ContractVersion::V1_3_0)
            .to_string()
            .contains("admissionId")
    );

    let scratch = Scratch::new();
    let service = make_service(&scratch.0, false);
    let project = empty_timeline();
    let opened = call(
        &service,
        Some("1.3.0"),
        "core.project.open",
        json!({"project": project}),
    );
    assert!(opened.get("result").is_some(), "{opened}");

    let analyze = json!({
        "expectedRevision":0,"analysisMicros":"0","canvasId":CANVAS_16_9,
        "selection":{"kind":"base"},"evidenceDomain":"plate"
    });
    assert_eq!(
        call(&service, Some("1.2.0"), "perception.runs.analyze", analyze)["error"]["code"],
        -32601
    );
    let audit = json!({"capture": {"timesMicros":["0"], "waveform": true}});
    assert_eq!(
        call(&service, Some("1.2.0"), "motion.audit.run", audit)["error"]["code"],
        -32601
    );
    let ingest = json!({
        "clipId": WEB_CLIP,
        "key": {
            "shotId":"web-scene",
            "sourceHash":format!("sha256:{}", "0".repeat(64)),
            "props":{},
            "viewport": project["canvases"][0],
            "seed":1,
            "handoffIn":{},
            "handoffOut":{},
            "codec":"ffv1",
            "fps":{"numerator":30,"denominator":1}
        },
        "locator":"media/frames.rgba",
        "expectedRevision":0,
        "admissionId":"77777777-7777-4777-8777-777777777777"
    });
    assert_eq!(
        call(&service, Some("1.2.0"), "media.cache.ingest", ingest)["error"]["code"],
        -32601
    );
    assert_eq!(
        call(
            &service,
            Some("1.2.0"),
            "motion.composite.compile",
            hybrid_params()
        )["error"]["code"],
        -32601
    );
    let command = json!({
        "commandId":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
        "expectedRevision":0,
        "body":{"type":"timeline.insert_clip","trackId":"44444444-4444-4444-8444-444444444444","clip":{
            "type":"mg","id":WEB_CLIP,"name":"Web Scene","startMicros":"0","durationMicros":"1000000",
            "shotId":"web-scene","seed":1,"props":{},"handoff":{},"webScene":{"path":"scenes/test.html"}
        }}
    });
    assert_eq!(
        call(
            &service,
            Some("1.2.0"),
            "core.command.apply",
            json!({"command": command})
        )["error"]["code"],
        -32601
    );

    // A v1.3-only document is refused on the old surface even from a confined locator.
    let scratch_doc = Scratch::new();
    let mut doc = empty_timeline();
    doc["tracks"] = json!([{
        "id":"44444444-4444-4444-8444-444444444447","kind":"mg","name":"Web Scene",
        "muted":false,"locked":false,
        "clips":[{
            "type":"mg","id":WEB_CLIP,"name":"Web Scene","startMicros":"0","durationMicros":"1000000",
            "shotId":"web-scene","seed":1,"props":{},"handoff":{},
            "webScene":{"path":"scenes/test.html"}
        }]
    }]);
    let old_service = make_service(&scratch_doc.0, false);
    std::fs::write(
        scratch_doc.0.join("project.json"),
        serde_json::to_vec_pretty(&doc).unwrap(),
    )
    .unwrap();
    let refused = call(
        &old_service,
        Some("1.2.0"),
        "core.project.open",
        json!({"locator":"project.json"}),
    );
    assert_eq!(command_error(&refused)["code"], "UNSUPPORTED", "{refused}");
}

#[test]
fn hybrid_aroll_compiles_atomic_plan_and_preserves_recompile_overrides() {
    let scratch = Scratch::new();
    let service = make_service(&scratch.0, true);
    open_locator(
        &service,
        &scratch,
        "project.json",
        &hybrid_project(&scratch.0),
    );

    let compiled = call(
        &service,
        Some("1.3.0"),
        "motion.composite.compile",
        hybrid_params(),
    );
    assert!(compiled.get("result").is_some(), "{compiled}");
    let command = compiled["result"]["command"].clone();
    assert_eq!(command["body"]["type"], "transaction.apply");
    assert_eq!(command["body"]["mode"], "all_or_nothing");

    let applied = call(
        &service,
        Some("1.3.0"),
        "core.command.apply",
        json!({"command": command}),
    );
    assert_eq!(applied["result"]["revision"], 2, "{applied}");
    let project = project_of(&service);

    let title = clip_with_shot(&project, "hero-kinetic-title").expect("title clip");
    assert_eq!(title["depthLayer"], "behind_subject");
    assert_eq!(title["startMicros"], "1000000");
    assert_eq!(title["durationMicros"], "1200000");
    assert_eq!(title["props"]["title"], "Hybrid A-roll");
    let callout = clip_with_shot(&project, "aroll-smart-callout").expect("callout clip");
    assert_eq!(callout["depthLayer"], "above_subject");
    assert_eq!(callout["startMicros"], "2200000");
    assert_eq!(callout["durationMicros"], "1050000");
    let transition = clip_with_shot(&project, "focus-handoff-bridge").expect("transition clip");
    assert_eq!(transition["depthLayer"], "above_subject");
    assert_eq!(transition["startMicros"], "3250000");
    assert_eq!(transition["durationMicros"], "750000");
    let web = clip_with_shot(&project, "web-scene").expect("web scene clip");
    assert_eq!(web["webScene"]["path"], "scenes/hybrid.html");
    assert_eq!(web["depthLayer"], "behind_subject");
    // The behind title owns [1000000, 2200000) on the behind_subject depth, so the
    // web scene only takes the tail of the hybrid window.
    assert_eq!(web["startMicros"], "2200000");
    assert_eq!(web["durationMicros"], "1800000");
    let speaker = clip_with_shot(&project, "speaker-lower-third").expect("speaker clip");
    assert_eq!(speaker["depthLayer"], "above_subject");
    assert_eq!(speaker["props"]["name"], "Narrator");

    // Every template clip validates against its library schema.
    let library = nle_bridge::service::library();
    for clip in mg_clips(&project) {
        let shot_id = clip["shotId"].as_str().unwrap();
        if shot_id == "web-scene" || clip.get("handoffIn").is_none() {
            continue;
        }
        let shot = library["shots"]
            .as_array()
            .unwrap()
            .iter()
            .find(|shot| shot["shotId"] == shot_id)
            .unwrap();
        Validator::new(shot["propsSchema"].clone())
            .unwrap()
            .validate(&clip["props"])
            .unwrap();
        let handoff = Validator::new(shot["handoffSchema"].clone()).unwrap();
        handoff.validate(&clip["handoffIn"]).unwrap();
        handoff.validate(&clip["handoffOut"]).unwrap();
    }
    let callout_schema = library["shots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|shot| shot["shotId"] == "aroll-smart-callout")
        .unwrap();
    if callout_schema["propsSchema"]["properties"]
        .get("tracking")
        .is_some()
    {
        let tracking = &callout["props"]["tracking"];
        assert_eq!(tracking["clipStartMicros"], callout["startMicros"]);
        assert!(tracking["samples"]
            .as_array()
            .is_some_and(|samples| !samples.is_empty()));
    }

    // Undo removes the package; redo replays it.
    let undone = call(
        &service,
        Some("1.3.0"),
        "core.command.undo",
        json!({"commandId":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","expectedRevision":2}),
    );
    assert_eq!(undone["result"]["revision"], 3, "{undone}");
    assert!(clip_with_shot(&project_of(&service), "hero-kinetic-title").is_none());
    let redone = call(
        &service,
        Some("1.3.0"),
        "core.command.redo",
        json!({"commandId":"cccccccc-cccc-4ccc-8ccc-cccccccccccc","expectedRevision":3}),
    );
    assert_eq!(redone["result"]["revision"], 4, "{redone}");
    assert!(clip_with_shot(&project_of(&service), "hero-kinetic-title").is_some());

    // Stale revision is refused.
    let stale = call(
        &service,
        Some("1.3.0"),
        "motion.composite.compile",
        hybrid_params(),
    );
    assert_eq!(
        command_error(&stale)["code"],
        "REVISION_CONFLICT",
        "{stale}"
    );
}

#[test]
fn hybrid_recompile_updates_managed_clips_and_keeps_overrides() {
    let scratch = Scratch::new();
    let service = make_service(&scratch.0, true);
    open_locator(
        &service,
        &scratch,
        "project.json",
        &hybrid_project(&scratch.0),
    );
    let compiled = call(
        &service,
        Some("1.3.0"),
        "motion.composite.compile",
        hybrid_params(),
    );
    let command = compiled["result"]["command"].clone();
    assert_eq!(
        call(
            &service,
            Some("1.3.0"),
            "core.command.apply",
            json!({"command": command})
        )["result"]["revision"],
        2
    );
    let project = project_of(&service);
    let title = clip_with_shot(&project, "hero-kinetic-title").unwrap();
    let title_id = title["id"].as_str().unwrap().to_owned();
    let override_patch = json!({
        "commandId":"dddddddd-dddd-4ddd-8ddd-dddddddddddd",
        "expectedRevision":2,
        "body":{
            "type":"timeline.update_clip",
            "clipId":title_id,
            "patch":{"op":"add","path":"/overrides","value":[{"target":"template","key":"title","property":"value","value":"人工精修"}]}
        }
    });
    let patched = call(
        &service,
        Some("1.3.0"),
        "core.command.apply",
        json!({"command": override_patch}),
    );
    assert_eq!(patched["result"]["revision"], 3, "{patched}");

    let mut params = hybrid_params();
    params["expectedRevision"] = json!(3);
    params["commandId"] = json!("aaaaaaaa-aaaa-4aaa-8aaa-bbbbbbbbbbbb");
    params["recipe"]["title"] = json!("Recompiled title");
    let recompiled = call(&service, Some("1.3.0"), "motion.composite.compile", params);
    assert!(recompiled.get("result").is_some(), "{recompiled}");
    let applied = call(
        &service,
        Some("1.3.0"),
        "core.command.apply",
        json!({"command": recompiled["result"]["command"]}),
    );
    assert_eq!(applied["result"]["revision"], 4, "{applied}");
    let project = project_of(&service);
    let titles: Vec<_> = mg_clips(&project)
        .into_iter()
        .filter(|clip| clip["shotId"] == "hero-kinetic-title")
        .collect();
    assert_eq!(titles.len(), 1, "recompile updates instead of duplicating");
    assert_eq!(titles[0]["props"]["title"], "Recompiled title");
    assert_eq!(
        titles[0]["overrides"],
        json!([{"target":"template","key":"title","property":"value","value":"人工精修"}])
    );
}

#[test]
fn hybrid_pause_intervals_align_the_beat_map() {
    let scratch = Scratch::new();
    let service = make_service(&scratch.0, true);
    open_locator(
        &service,
        &scratch,
        "project.json",
        &hybrid_project(&scratch.0),
    );
    let mut params = hybrid_params();
    params["recipe"]["pauseIntervals"] = json!([
        {"startMicros":"1500000","endMicros":"1600000"},
        {"startMicros":"2500000","endMicros":"2600000"}
    ]);
    let compiled = call(&service, Some("1.3.0"), "motion.composite.compile", params);
    assert!(compiled.get("result").is_some(), "{compiled}");
    let command = compiled["result"]["command"].clone();
    assert_eq!(
        call(
            &service,
            Some("1.3.0"),
            "core.command.apply",
            json!({"command": command})
        )["result"]["revision"],
        2
    );
    let project = project_of(&service);
    let title = clip_with_shot(&project, "hero-kinetic-title").unwrap();
    assert_eq!(title["durationMicros"], "500000");
    let callout = clip_with_shot(&project, "aroll-smart-callout").unwrap();
    assert_eq!(callout["startMicros"], "1500000");
    assert_eq!(callout["durationMicros"], "1000000");
    let transition = clip_with_shot(&project, "focus-handoff-bridge").unwrap();
    assert_eq!(transition["startMicros"], "2500000");
    assert_eq!(transition["durationMicros"], "1500000");
}

#[test]
fn hybrid_compile_fails_closed_on_missing_evidence_and_ranges() {
    type Mutation = Box<dyn Fn(&mut Value)>;
    let scratch = Scratch::new();
    let cases: Vec<(&str, Mutation, Mutation, &str)> = vec![
        (
            "project-unapproved.json",
            Box::new(|project| {
                let anchors = project["semanticAnchors"].as_array_mut().unwrap();
                let anchor = anchors.iter_mut().find(|a| a["id"] == ANCHOR_16_9).unwrap();
                anchor["review"]["status"] = json!("proposed");
                let events = project["perceptionReviewEvents"].as_array_mut().unwrap();
                let event = events
                    .iter_mut()
                    .find(|event| event["anchorId"] == ANCHOR_16_9)
                    .unwrap();
                event["status"] = json!("proposed");
            }),
            Box::new(|_| {}),
            "ANCHOR_NOT_APPROVED",
        ),
        (
            "project-picture.json",
            Box::new(|project| {
                let runs = project["perceptionRuns"].as_array_mut().unwrap();
                let run = runs.iter_mut().find(|r| r["id"] == RUN_16_9).unwrap();
                run.as_object_mut().unwrap().remove("evidenceDomain");
            }),
            Box::new(|_| {}),
            "ANCHOR_EVIDENCE_NOT_PLATE",
        ),
        (
            "project-no-vertical.json",
            Box::new(|project| {
                project["canvases"] = json!([project["canvases"][0]]);
                project["perceptionRuns"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|run| run["id"] != RUN_9_16);
                project["semanticAnchors"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|anchor| anchor["id"] != ANCHOR_9_16);
                project["perceptionReviewEvents"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|event| event["anchorId"] != ANCHOR_9_16);
            }),
            Box::new(|params| {
                params["recipe"]["approvedAnchors"] = json!([
                    {"canvasId": CANVAS_16_9, "anchorId": ANCHOR_16_9}
                ]);
            }),
            "CANVAS_NOT_FOUND",
        ),
        (
            "project-range.json",
            Box::new(|_| {}),
            Box::new(|params| {
                params["recipe"]["durationMicros"] = json!("8000000");
            }),
            "FOOTAGE_RANGE_REQUIRED",
        ),
    ];
    for (name, mutate_project, mutate_params, expected) in cases {
        let mut project = hybrid_project(&scratch.0);
        mutate_project(&mut project);
        let mut params = hybrid_params();
        mutate_params(&mut params);
        let service = make_service(&scratch.0, true);
        open_locator(&service, &scratch, name, &project);
        let compiled = call(&service, Some("1.3.0"), "motion.composite.compile", params);
        assert!(compiled.get("result").is_none(), "{expected}: {compiled}");
        assert_eq!(command_error(&compiled)["code"], expected, "{compiled}");
    }
}

#[test]
fn perception_analyze_accepts_plate_domain_only_on_v13() {
    let scratch = Scratch::new();
    let service = make_service(&scratch.0, false);
    let project = empty_timeline();
    let opened = call(
        &service,
        Some("1.3.0"),
        "core.project.open",
        json!({"project": project}),
    );
    assert!(opened.get("result").is_some(), "{opened}");
    let params = json!({
        "expectedRevision": 0,
        "analysisMicros": "0",
        "canvasId": CANVAS_16_9,
        "backend": "rgba-edge-saliency-v1",
        "selection": {"kind":"base"},
        "evidenceDomain": "plate"
    });
    let plate = call(&service, Some("1.3.0"), "perception.runs.analyze", params);
    assert!(plate.get("result").is_some(), "{plate}");
    assert_eq!(plate["result"]["run"]["evidenceDomain"], "plate");
    contract(Contract::Rpc)
        .definition("PerceptionRun", &plate["result"]["run"])
        .unwrap();
    let picture = call(
        &service,
        Some("1.3.0"),
        "perception.runs.analyze",
        json!({
            "expectedRevision": 0,
            "analysisMicros": "0",
            "canvasId": CANVAS_16_9,
            "backend": "rgba-edge-saliency-v1",
            "selection": {"kind":"base"}
        }),
    );
    assert!(picture.get("result").is_some(), "{picture}");
    assert!(picture["result"]["run"].get("evidenceDomain").is_none());
    assert_ne!(
        plate["result"]["run"]["inputFingerprint"],
        picture["result"]["run"]["inputFingerprint"]
    );
}

fn web_scene_project() -> Value {
    let mut project = empty_timeline();
    project["canvases"] = json!([{
        "id": CANVAS_16_9,
        "aspectRatio": "16:9",
        "width": 64,
        "height": 36,
        "safeArea": {"top":0.05,"right":0.05,"bottom":0.05,"left":0.05}
    }]);
    project["tracks"] = json!([{
        "id":"44444444-4444-4444-8444-444444444447",
        "kind":"mg",
        "name":"Web Scene",
        "muted":false,
        "locked":false,
        "clips":[{
            "type":"mg",
            "id":WEB_CLIP,
            "name":"Web Scene",
            "startMicros":"0",
            "durationMicros":"1000000",
            "shotId":"web-scene",
            "seed":7,
            "props":{},
            "handoff":{},
            "handoffIn":{},
            "handoffOut":{},
            "depthLayer":"behind_subject",
            "webScene":{"path":"scenes/test.html"}
        }]
    }]);
    project
}

const FAKE_HELPER: &str = r#"import { readFileSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
const req = JSON.parse(readFileSync(0, 'utf8'));
const { width, height, frameCount, fps, samples, outputPath } = req;
const frameBytes = width * height * 4;
const frames = Buffer.alloc(frameBytes * frameCount);
const hashes = [];
for (let i = 0; i < frameCount; i++) {
  const off = i * frameBytes;
  // Transparent plate: the behind_subject opacity gate rejects frames whose opaque
  // pixel ratio exceeds 45%, so only a few foreground caption pixels carry alpha=255.
  const foregroundPixels = Math.min(8, width * height);
  for (let p = 0; p < foregroundPixels; p++) {
    const at = off + p * 4;
    frames[at] = (i * 13 + 7) & 0xff;
    frames[at + 1] = (i * 7 + 11) & 0xff;
    frames[at + 2] = (i * 3 + 5) & 0xff;
    frames[at + 3] = 255;
  }
  hashes.push(createHash('sha256').update(frames.subarray(off, off + frameBytes)).digest('hex'));
}
writeFileSync(outputPath, frames);
const timeOf = (index) => {
  const value = BigInt(index) * 1000000n * BigInt(fps.denominator);
  const numerator = BigInt(fps.numerator);
  let q = value / numerator;
  if (value % numerator !== 0n) q += 1n;
  return q.toString();
};
const sampleRecords = samples.map((index) => ({
  timeMicros: timeOf(index),
  frameIndex: index,
  sha256A: hashes[index],
  sha256B: hashes[index],
  equal: true
}));
process.stdout.write(JSON.stringify({
  ok: true,
  frameCount,
  frameHashes: hashes,
  samples: sampleRecords,
  orderA: samples.slice(),
  orderB: samples.slice().reverse(),
  sampledTimesMicros: samples.map(timeOf),
  forbiddenApis: [],
  blockedRequests: [],
  consoleErrors: [],
  fontErrors: [],
  textOverflows: [],
  width,
  height
}));
"#;

#[test]
fn web_scene_render_admission_is_bound_and_consumed_once() {
    let _web_scene_env = WEB_SCENE_ENV_LOCK.lock().unwrap();
    let scratch = Scratch::new();
    std::fs::create_dir_all(scratch.0.join("scenes")).unwrap();
    std::fs::write(
        scratch.0.join("scenes/test.html"),
        "<!doctype html><html><body>ok</body></html>",
    )
    .unwrap();
    let helper = scratch.0.join("fake-helper.mjs");
    let mut file = std::fs::File::create(&helper).unwrap();
    file.write_all(FAKE_HELPER.as_bytes()).unwrap();
    drop(file);
    std::env::set_var("NLE_WEB_SCENE_RENDERER", &helper);

    let service = make_service(&scratch.0, true);
    let opened = call(
        &service,
        Some("1.3.0"),
        "core.project.open",
        json!({"project": web_scene_project()}),
    );
    assert!(opened.get("result").is_some(), "{opened}");

    let rendered = call(
        &service,
        Some("1.3.0"),
        "motion.webscene.render",
        json!({"clipId":WEB_CLIP,"canvasId":CANVAS_16_9,"expectedRevision":0}),
    );
    assert!(rendered.get("result").is_some(), "{rendered}");
    let result = rendered["result"].clone();
    assert_eq!(result["frameCount"], 30);
    assert_eq!(result["key"]["webScene"]["path"], "scenes/test.html");
    assert!(result["admissionId"]
        .as_str()
        .is_some_and(|id| !id.is_empty()));

    let mut ingest = json!({
        "clipId": WEB_CLIP,
        "key": result["key"],
        "locator": result["locator"],
        "expectedRevision": 0
    });
    let missing = call(
        &service,
        Some("1.3.0"),
        "media.cache.ingest",
        ingest.clone(),
    );
    assert_eq!(
        command_error(&missing)["code"],
        "WEB_SCENE_ADMISSION_REQUIRED",
        "{missing}"
    );
    ingest["admissionId"] = result["admissionId"].clone();
    let mut wrong_locator = ingest.clone();
    wrong_locator["locator"] = json!(".web-scene/other/frames.rgba");
    let stale = call(&service, Some("1.3.0"), "media.cache.ingest", wrong_locator);
    assert_eq!(
        command_error(&stale)["code"],
        "WEB_SCENE_ADMISSION_STALE",
        "{stale}"
    );

    // Bump the revision; a token bound to revision 0 must not be accepted at revision 1.
    let rename = json!({
        "commandId":"eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee",
        "expectedRevision":0,
        "body":{"type":"project.patch","patch":{"operations":[{"op":"replace","path":"/name","value":"bumped"}]}}
    });
    assert_eq!(
        call(
            &service,
            Some("1.3.0"),
            "core.command.apply",
            json!({"command": rename})
        )["result"]["revision"],
        1
    );
    let mut old_revision = ingest.clone();
    old_revision["expectedRevision"] = json!(1);
    let stale_revision = call(&service, Some("1.3.0"), "media.cache.ingest", old_revision);
    assert_eq!(
        command_error(&stale_revision)["code"],
        "WEB_SCENE_ADMISSION_STALE",
        "{stale_revision}"
    );

    let rendered = call(
        &service,
        Some("1.3.0"),
        "motion.webscene.render",
        json!({"clipId":WEB_CLIP,"canvasId":CANVAS_16_9,"expectedRevision":1}),
    );
    assert!(rendered.get("result").is_some(), "{rendered}");
    let result = rendered["result"].clone();
    let ingest_ok = json!({
        "clipId": WEB_CLIP,
        "key": result["key"],
        "locator": result["locator"],
        "expectedRevision": 1,
        "admissionId": result["admissionId"]
    });
    let baked = call(
        &service,
        Some("1.3.0"),
        "media.cache.ingest",
        ingest_ok.clone(),
    );
    assert!(baked.get("result").is_some(), "{baked}");
    assert_eq!(baked["result"]["frameCount"], 30);
    assert_eq!(baked["result"]["frameHashes"], result["frameHashes"]);

    // The admission token is consumed exactly once.
    let reused = call(&service, Some("1.3.0"), "media.cache.ingest", ingest_ok);
    assert_eq!(
        command_error(&reused)["code"],
        "WEB_SCENE_ADMISSION_STALE",
        "{reused}"
    );

    // The old surface cannot ingest a Web Scene clip at all.
    let mut old_key = result["key"].clone();
    old_key.as_object_mut().unwrap().remove("webScene");
    old_key.as_object_mut().unwrap().remove("overrides");
    let old_surface = call(
        &service,
        Some("1.2.0"),
        "media.cache.ingest",
        json!({
            "clipId": WEB_CLIP,
            "key": old_key,
            "locator": result["locator"],
            "expectedRevision": 1
        }),
    );
    assert_eq!(
        command_error(&old_surface)["code"],
        "WEB_SCENE_ADMISSION_REQUIRED",
        "{old_surface}"
    );
    std::env::remove_var("NLE_WEB_SCENE_RENDERER");
}

#[test]
fn web_scene_clip_rerender_replaces_stale_cache_without_weakening_snapshot_pinning() {
    let _web_scene_env = WEB_SCENE_ENV_LOCK.lock().unwrap();
    let scratch = Scratch::new();
    std::fs::create_dir_all(scratch.0.join("scenes")).unwrap();
    std::fs::write(
        scratch.0.join("scenes/test.html"),
        "<!doctype html><html><body>ok</body></html>",
    )
    .unwrap();
    let helper = scratch.0.join("fake-helper.mjs");
    let mut file = std::fs::File::create(&helper).unwrap();
    file.write_all(FAKE_HELPER.as_bytes()).unwrap();
    drop(file);
    std::env::set_var("NLE_WEB_SCENE_RENDERER", &helper);

    let service = make_service(&scratch.0, true);
    let opened = call(
        &service,
        Some("1.3.0"),
        "core.project.open",
        json!({"project": web_scene_project()}),
    );
    assert!(opened.get("result").is_some(), "{opened}");

    let render_and_ingest = |expected_revision: u64| {
        let rendered = call(
            &service,
            Some("1.3.0"),
            "motion.webscene.render",
            json!({
                "clipId":WEB_CLIP,
                "canvasId":CANVAS_16_9,
                "expectedRevision":expected_revision
            }),
        );
        assert!(rendered.get("result").is_some(), "{rendered}");
        let result = rendered["result"].clone();
        let ingested = call(
            &service,
            Some("1.3.0"),
            "media.cache.ingest",
            json!({
                "clipId": WEB_CLIP,
                "key": result["key"],
                "locator": result["locator"],
                "expectedRevision": expected_revision,
                "admissionId": result["admissionId"]
            }),
        );
        assert!(ingested.get("result").is_some(), "{ingested}");
    };

    render_and_ingest(0);
    service
        .pin_render_snapshot(0, None, Some(CANVAS_16_9))
        .unwrap();

    // Depth-only edits are caught by expected_web_scene_identity rather than
    // MgCache::matches_clip, so this exercises the second stale-cache gate.
    let depth_patch = json!({
        "commandId":"ffffffff-ffff-4fff-8fff-ffffffffffff",
        "expectedRevision":0,
        "body":{
            "type":"timeline.update_clip",
            "clipId":WEB_CLIP,
            "patch":{"op":"replace","path":"/depthLayer","value":"above_subject"}
        }
    });
    let patched = call(
        &service,
        Some("1.3.0"),
        "core.command.apply",
        json!({"command": depth_patch}),
    );
    assert_eq!(patched["result"]["revision"], 1, "{patched}");
    assert_eq!(
        service
            .pin_render_snapshot(1, None, Some(CANVAS_16_9))
            .unwrap_err()
            .code,
        "MG_CACHE_STALE"
    );
    render_and_ingest(1);
    service
        .pin_render_snapshot(1, None, Some(CANVAS_16_9))
        .unwrap();

    // Structured overrides are part of MgCache::matches_clip. The normal pin
    // remains fail-closed, while the clip-specific rerender lane can replace it.
    let overrides_patch = json!({
        "commandId":"eeeeeeee-eeee-4eee-8eee-eeeeeeeeef01",
        "expectedRevision":1,
        "body":{
            "type":"timeline.update_clip",
            "clipId":WEB_CLIP,
            "patch":{
                "op":"add",
                "path":"/overrides",
                "value":[{
                    "target":"scene",
                    "key":"title",
                    "property":"text",
                    "value":"Updated title"
                }]
            }
        }
    });
    let patched = call(
        &service,
        Some("1.3.0"),
        "core.command.apply",
        json!({"command": overrides_patch}),
    );
    assert_eq!(patched["result"]["revision"], 2, "{patched}");
    assert_eq!(
        service
            .pin_render_snapshot(2, None, Some(CANVAS_16_9))
            .unwrap_err()
            .code,
        "MG_CACHE_STALE"
    );
    render_and_ingest(2);
    service
        .pin_render_snapshot(2, None, Some(CANVAS_16_9))
        .unwrap();

    std::env::remove_var("NLE_WEB_SCENE_RENDERER");
}
