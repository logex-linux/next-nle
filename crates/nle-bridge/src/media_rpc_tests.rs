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

#[test]
fn a07_scoped_ingest_pin_and_revision_checks_are_case_exact_and_variant_aware() {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = fixtures::tools();
    let mut project = fixtures::project(64, 36);
    let variant = "88888888-8888-4888-8888-888888888888";
    project["variants"] = json!([{
        "id": variant,
        "name": "Equal-valued variant",
        "baseRevision": 0,
        "enabled": true,
        "overrides": []
    }]);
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
    call(&service, "core.project.open", json!({"project":project}));
    let frames = fixtures::rgba_frames(64, 36, 30);
    let raw: Vec<u8> = frames.iter().flat_map(|f| f.rgba.iter().copied()).collect();
    std::fs::write(root.output("provider.rgba").unwrap(), &raw).unwrap();
    let clip = "55555555-5555-4555-8555-555555555556";
    let params = json!({"clipId":clip,"key":key,"locator":"Provider.rgba","expectedRevision":0});
    let denied = service.handle(request(json!(1), "media.cache.ingest", params.clone()));
    assert_eq!(
        denied["error"]["data"]["commandError"]["code"],
        "INVALID_PATH"
    );
    let mut exact = params;
    exact["locator"] = "provider.rgba".into();
    let receipt = call(&service, "media.cache.ingest", exact);
    assert_eq!(receipt["frameCount"], 30);

    let pinned = service.pin_render_snapshot(0, None, None).unwrap();
    assert_eq!(pinned.mg.len(), 1);
    assert_eq!(pinned.variant, "base:");
    assert_eq!(pinned.determinant.len(), 64);
    assert_eq!(
        service
            .pin_render_snapshot(0, None, None)
            .unwrap()
            .determinant,
        pinned.determinant
    );
    // The same evaluated content under a variant keeps a distinct identity and
    // does not inherit the base-variant binding.
    let variant_pin = service.pin_render_snapshot(0, Some(variant), None).unwrap();
    assert_ne!(variant_pin.determinant, pinned.determinant);
    assert!(variant_pin.mg.is_empty());

    assert!(service.check_render_revision(0).is_ok());
    assert_eq!(
        service.check_render_revision(1).unwrap_err().code,
        "REVISION_CONFLICT"
    );
    assert_eq!(
        service.pin_render_snapshot(1, None, None).unwrap_err().code,
        "REVISION_CONFLICT"
    );
    assert_eq!(
        service
            .pin_render_snapshot(0, None, Some("22222222-2222-4222-8222-222222222224"))
            .unwrap_err()
            .code,
        "NOT_FOUND"
    );
}

fn no_ingest_staging(root: &ProjectRoot) -> bool {
    std::fs::read_dir(root.path()).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".ingest-")
    })
}

#[test]
fn a07_ingest_reads_one_confined_copy_and_rejects_foreign_providers() {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = fixtures::tools();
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
    call(&service, "core.project.open", json!({"project":project}));
    let clip = "55555555-5555-4555-8555-555555555556";
    let frames = fixtures::rgba_frames(64, 36, 30);
    let raw: Vec<u8> = frames.iter().flat_map(|f| f.rgba.iter().copied()).collect();
    std::fs::write(root.output("safe.rgba").unwrap(), &raw).unwrap();
    std::fs::write(root.output("provider.bin").unwrap(), &raw).unwrap();
    std::fs::write(root.output("empty.rgba").unwrap(), b"").unwrap();
    // A project-local link is still refused: ingest never follows links.
    std::os::unix::fs::symlink(
        root.output("safe.rgba").unwrap(),
        root.output("link.rgba").unwrap(),
    )
    .unwrap();
    let base = |locator: &str, video: bool| json!({"clipId":clip,"key":key,"locator":locator,"expectedRevision":0,"video":video});
    let code = |value: &Value| {
        value["error"]["data"]["commandError"]["code"]
            .as_str()
            .or_else(|| value["error"]["data"]["cause"]["code"].as_str())
            .unwrap_or_else(|| panic!("unexpected ingest response: {value}"))
            .to_owned()
    };
    let ingest = |locator: &str, video: bool| {
        service.handle(request(
            json!(1),
            "media.cache.ingest",
            base(locator, video),
        ))
    };

    assert_eq!(code(&ingest("link.rgba", false)), "INVALID_PATH");
    assert_eq!(code(&ingest("provider.bin", false)), "INVALID_PATH");
    assert_eq!(code(&ingest("empty.rgba", false)), "INVALID_PATH");
    // A raw still sequence is not a directly supported video container.
    assert_eq!(code(&ingest("safe.rgba", true)), "INVALID_PATH");
    // Protocol/subfile-style locators are not project files.
    assert_eq!(code(&ingest("x.mp4:1", true)), "VALIDATION_FAILED");
    // Every rejected attempt removed its private staging copy.
    assert!(no_ingest_staging(&root));

    // Allowed boundary: a directly supported local container is copied, hashed
    // and decoded from the private staging copy only.
    fixtures::generate_av(&ffmpeg, &root, "clip.mp4");
    let receipt = call(&service, "media.cache.ingest", base("clip.mp4", true));
    assert_eq!(receipt["frameCount"], 30);
    assert!(no_ingest_staging(&root));
}
