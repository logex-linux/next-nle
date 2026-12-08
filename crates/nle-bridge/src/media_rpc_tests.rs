use super::*;
use nle_media::{MediaConfig, ProjectRoot};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc, Arc,
};
use std::time::Duration;
#[path = "../../../tests/benchmarks/fixtures.rs"]
mod fixtures;
struct Scratch(std::path::PathBuf);
impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nle-rpc-media-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}
fn call(service: &Service, method: &str, params: Value) -> Value {
    let value = service.handle(request(json!(1), method, params));
    assert!(value.get("result").is_some(), "{method}: {value}");
    value["result"].clone()
}
#[test]
fn approved_public_media_rpc_import_cache_frame_and_async_export_use_real_tools() {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = fixtures::tools();
    fixtures::generate_av(&ffmpeg, &root, "素材.mp4");
    let mut project = fixtures::project(64, 36);
    let mut key = fixtures::mg_key(&project);
    key.codec = "ffv1".into();
    fixtures::add_mg(&mut project, &key);
    let service = Service::new(
        root.clone(),
        ToolTier::Full,
        MediaConfig {
            ffmpeg: Some(ffmpeg.executable.clone()),
            ffprobe: ffmpeg.ffprobe.clone(),
            ..MediaConfig::default()
        },
    );
    let (tx, rx) = mpsc::channel();
    service
        .set_job_observer(Arc::new(move |event| {
            tx.send(event).unwrap();
        }))
        .unwrap();
    call(&service, "core.project.open", json!({"project":project}));
    let probe = call(&service, "media.probe", json!({"locator":"素材.mp4"}));
    assert_eq!(
        probe["contentHash"],
        nle_media::hash_file(&root.resolve("素材.mp4").unwrap()).unwrap()
    );
    assert!(probe["probe"]["streams"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["kind"] == "video"));
    let proxy = call(
        &service,
        "media.proxy.prepare",
        json!({"locator":"素材.mp4","maxWidth":32}),
    );
    assert!(root
        .resolve(proxy["relativePath"].as_str().unwrap())
        .unwrap()
        .is_file());
    let frames = fixtures::rgba_frames(64, 36, 30);
    let raw: Vec<u8> = frames.iter().flat_map(|f| f.rgba.iter().copied()).collect();
    std::fs::write(root.output("provider.rgba").unwrap(), raw).unwrap();
    let params = json!({"clipId":"55555555-5555-4555-8555-555555555556","key":key,"locator":"provider.rgba","expectedRevision":0});
    let cache = call(&service, "media.cache.ingest", params.clone());
    assert_eq!(cache["frameCount"], 30);
    let mut stale = params;
    stale["key"]["seed"] = 0.into();
    let denied = service.handle(request(json!(1), "media.cache.ingest", stale));
    assert_eq!(
        denied["error"]["data"]["commandError"]["code"],
        "MG_CACHE_STALE"
    );
    let frame = call(
        &service,
        "motion.preview.frame",
        json!({"timeMicros":"233333","inline":true}),
    );
    assert_eq!(frame["rgbaHash"], frames[6].hash());
    assert_eq!(
        service
            .frame_bytes(frame["rgbaLocator"].as_str().unwrap())
            .unwrap(),
        frames[6].rgba.as_ref()
    );
    let started = call(
        &service,
        "media.export.start",
        json!({"expectedRevision":0,"exports":[{"locator":"exports/合成.mkv","startMicros":"0","endMicros":"1000000"}]}),
    );
    let id = started["jobIds"][0].as_str().unwrap();
    let mut rendered = false;
    loop {
        let event = rx.recv_timeout(Duration::from_secs(30)).unwrap();
        assert_eq!(event["revision"], 0);
        assert_eq!(event["projectId"], project["id"]);
        if event["phase"] == "render" && event["completedFrames"] == 30 {
            rendered = true;
        }
        if event["state"] == "SUCCEEDED" {
            assert_eq!(
                event["result"]["frameHashes"].as_array().unwrap(),
                &frames.iter().map(|f| json!(f.hash())).collect::<Vec<_>>()
            );
            break;
        }
        assert_ne!(event["state"], "FAILED", "{event}");
    }
    assert!(rendered);
    assert_eq!(
        call(&service, "media.export.status", json!({"jobId":id}))["state"],
        "SUCCEEDED"
    );
    assert_eq!(
        service.set_job_observer(Arc::new(|_| {})).unwrap_err().code,
        "TRANSACTION_CONFLICT"
    );
}
#[test]
fn export_destination_race_never_overwrites_and_cleans_its_spool() {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let engine = nle_media::RenderEngine::new(root.clone(), fixtures::tools(), 1024);
    let project = nle_core::Editor::new(fixtures::project(16, 16)).unwrap();
    let snapshot = engine.snapshot(project.snapshot(), None).unwrap();
    let output = root.output("exports/race.mkv").unwrap();
    let error = engine
        .export_with_progress(
            &snapshot,
            "exports/race.mkv",
            0,
            1000,
            &[],
            |phase, _, _| {
                if phase == "encode" {
                    std::fs::write(&output, b"user output created concurrently").unwrap();
                }
            },
        )
        .unwrap_err();
    assert_eq!(error.code, "OUTPUT_EXISTS");
    assert_eq!(
        std::fs::read(output).unwrap(),
        b"user output created concurrently"
    );
    assert_eq!(
        std::fs::read_dir(scratch.0.join("exports"))
            .unwrap()
            .count(),
        1
    );
}
