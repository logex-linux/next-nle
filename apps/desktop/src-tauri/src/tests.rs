use crate::backend::{rpc, ManagedBackend};
#[test]
fn revision_event_uses_the_open_receipt_identity_even_if_a_later_session_is_active() {
    let opened = json!({"projectId":"11111111-1111-4111-8111-111111111111","revision":3});
    let event =
        crate::commands::revision_event("22222222-2222-4222-8222-222222222222", &opened, "open");
    assert_eq!(event["projectId"], opened["projectId"]);
    let applied = json!({"revision":4,"event":{"commandId":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","revision":4,"commandType":"history.undo"}});
    let event = crate::commands::revision_event(
        "11111111-1111-4111-8111-111111111111",
        &applied,
        "dispatch",
    );
    assert_eq!(event["projectId"], opened["projectId"]);
    assert_eq!(event["commandId"], applied["event"]["commandId"]);
}
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
struct Scratch(std::path::PathBuf);
impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nle-native-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn root(&self) -> String {
        self.0.to_str().unwrap().into()
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}
fn fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../../../packages/contracts/fixtures/project-v11.valid.json"
    ))
    .unwrap()
}
fn change(revision: u64, name: &str) -> Value {
    json!({"commandId":format!("aaaaaaaa-aaaa-4aaa-8aaa-{revision:012x}"),"expectedRevision":revision,"body":{"type":"project.patch","patch":{"operations":[{"op":"replace","path":"/name","value":name}]}}})
}
#[test]
fn managed_create_save_open_is_lossless_and_rejects_dirty_replacement() {
    let scratch = Scratch::new();
    let backend = ManagedBackend::default();
    let original = fixture();
    let created = backend
        .activate(scratch.root(), Some(original.clone()), None, None)
        .unwrap();
    assert_eq!(created["project"], original);
    assert_eq!(
        backend
            .activate(scratch.root(), Some(original.clone()), None, None)
            .unwrap_err()
            .code,
        "TRANSACTION_CONFLICT"
    );
    let session = backend.session().unwrap();
    let saved = session.save("工程/项目.json", 3, None).unwrap();
    assert!(saved["contentHash"]
        .as_str()
        .unwrap()
        .starts_with("sha256:"));
    let reopened = ManagedBackend::default();
    assert_eq!(
        reopened
            .activate(scratch.root(), None, Some("工程/项目.json".into()), None)
            .unwrap()["project"],
        original
    );
    rpc(
        &session.service,
        "core.command.apply",
        json!({"command":change(3,"中文改动")}),
    )
    .unwrap();
    assert_eq!(
        session.save("工程/项目.json", 3, None).unwrap_err().code,
        "REVISION_CONFLICT"
    );
    assert_eq!(
        backend
            .activate(scratch.root(), None, Some("工程/项目.json".into()), None)
            .unwrap_err()
            .code,
        "TRANSACTION_CONFLICT"
    );
    session.save("工程/项目.json", 4, None).unwrap();
    assert_eq!(
        backend
            .activate(scratch.root(), None, Some("工程/项目.json".into()), None)
            .unwrap()["project"]["name"],
        "中文改动"
    );
}
#[test]
fn native_errors_preserve_revision_and_transaction_coordinates() {
    let scratch = Scratch::new();
    let backend = ManagedBackend::default();
    backend
        .activate(scratch.root(), Some(fixture()), None, None)
        .unwrap();
    let session = backend.session().unwrap();
    let stale = rpc(
        &session.service,
        "core.command.apply",
        json!({"command":change(0,"stale")}),
    )
    .unwrap_err();
    let value = serde_json::to_value(stale).unwrap();
    assert_eq!(value["code"], "REVISION_CONFLICT");
    assert_eq!(value["data"]["actualRevision"], 3);
    assert_eq!(value["retryable"], false);
    let command = json!({"commandId":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","expectedRevision":3,"body":{"type":"transaction.apply","mode":"all_or_nothing","commands":[change(3,"discard")["body"].clone(),{"type":"timeline.remove_clip","clipId":"00000000-0000-4000-8000-000000000001"}]}});
    let error = rpc(
        &session.service,
        "core.command.apply",
        json!({"command":command}),
    )
    .unwrap_err();
    assert_eq!(error.data["commandPath"], json!([1]));
    assert_eq!(
        session.service.project_snapshot(None).unwrap().as_ref(),
        &fixture()
    );
}
#[test]
fn native_footage_import_uses_contract_asset_kind_and_validates_before_probe() {
    let scratch = Scratch::new();
    let backend = ManagedBackend::default();
    backend
        .activate(scratch.root(), Some(fixture()), None, None)
        .unwrap();
    let session = backend.session().unwrap();
    let error = session
        .import_probe(
            "missing.mp4",
            "cccccccc-cccc-4ccc-8ccc-cccccccccccc",
            "footage",
            "dddddddd-dddd-4ddd-8ddd-dddddddddddd",
            3,
        )
        .unwrap_err();
    assert_ne!(
        error.data["path"], "/kind",
        "footage is an approved Asset.kind, not video"
    );
    assert_eq!(
        session
            .import_probe(
                "missing.mp4",
                "cccccccc-cccc-4ccc-8ccc-cccccccccccc",
                "video",
                "dddddddd-dddd-4ddd-8ddd-dddddddddddd",
                3
            )
            .unwrap_err()
            .data["path"],
        "/kind"
    );
}
#[test]
fn invocation_dtos_reject_extra_fields_and_numeric_microseconds_with_native_errors() {
    use crate::commands::{parse_input, FrameInput, SaveInput};
    let error = parse_input::<FrameInput>(json!({"timeMicros":1}))
        .err()
        .unwrap();
    assert_eq!(error.code, "VALIDATION_FAILED");
    assert!(parse_input::<FrameInput>(json!({"timeMicros":"1"})).is_ok());
    let error = parse_input::<SaveInput>(
        json!({"locator":"x.json","expectedRevision":3,"unexpected":true}),
    )
    .err()
    .unwrap();
    assert_eq!(error.data["path"], "/input");
}
#[test]
fn active_session_lease_prevents_replacement_from_losing_a_concurrent_edit() {
    let scratch = Scratch::new();
    let backend = ManagedBackend::default();
    backend
        .activate(scratch.root(), Some(fixture()), None, None)
        .unwrap();
    backend
        .with_session(|s| s.save("project.json", 3, None))
        .unwrap();
    let (entered, ready) = std::sync::mpsc::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let editor = backend.clone();
    let editing = std::thread::spawn(move || {
        editor.with_session(|s| {
            entered.send(()).unwrap();
            wait.recv().unwrap();
            rpc(
                &s.service,
                "core.command.apply",
                json!({"command":change(3,"keep concurrent edit")}),
            )
        })
    });
    ready.recv().unwrap();
    let replacing = backend.clone();
    let root = scratch.root();
    let opening = std::thread::spawn(move || {
        replacing.activate(root, None, Some("project.json".into()), None)
    });
    release.send(()).unwrap();
    editing.join().unwrap().unwrap();
    assert_eq!(
        opening.join().unwrap().unwrap_err().code,
        "TRANSACTION_CONFLICT"
    );
    assert_eq!(
        backend
            .with_session(|s| Ok(s.service.project_snapshot(None)?["name"].clone()))
            .unwrap(),
        "keep concurrent edit"
    );
}
#[test]
fn native_motion_dtos_preserve_defaults_and_reject_unknown_or_numeric_time_fields() {
    use crate::commands::parse_input;
    use nle_media::{capture::CaptureOptions, quality::QualityOptions};
    let capture: CaptureOptions =
        parse_input(json!({"startMicros":"0","endMicros":"100000"})).unwrap();
    let wire = serde_json::to_value(capture).unwrap();
    assert!(wire.get("variantId").is_none());
    assert_eq!(wire["sampleCount"], 12);
    for value in [json!({"startMicros":0}), json!({"unexpected":true})] {
        assert_eq!(
            parse_input::<CaptureOptions>(value).unwrap_err().code,
            "VALIDATION_FAILED"
        );
    }
    assert!(parse_input::<QualityOptions>(json!({"capture":{"timesMicros":[0]}})).is_err());
    assert!(parse_input::<QualityOptions>(json!({"exportProfile":"vp9"})).is_err());
    let profile: nle_bridge::exports::ExportSpec = parse_input(json!({"locator":"exports/delivery.mp4","startMicros":"0","endMicros":"100000","profile":"h264"})).unwrap();
    assert_eq!(profile.profile, nle_media::export::ExportProfile::H264);
}
#[test]
fn managed_motion_capture_audit_and_revision_errors_use_the_native_rpc_envelope() {
    let scratch = Scratch::new();
    let backend = ManagedBackend::default();
    let mut project = fixture();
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
    project["canvases"][0]["width"] = 96.into();
    project["canvases"][0]["height"] = 54.into();
    backend
        .activate(scratch.root(), Some(project), None, None)
        .unwrap();
    let input: nle_media::capture::CaptureOptions = crate::commands::parse_input(
        json!({"startMicros":"0","endMicros":"100000","expectedRevision":3,"thumbnailWidth":96}),
    )
    .unwrap();
    let wire = serde_json::to_value(input).unwrap();
    let captured = backend
        .with_session(|s| rpc(&s.service, "motion.preview.window", wire.clone()))
        .unwrap();
    assert_eq!(captured["revision"], 3);
    assert!(scratch
        .0
        .join(captured["contactSheets"][0]["path"].as_str().unwrap())
        .is_file());
    let hit = backend
        .with_session(|s| rpc(&s.service, "motion.preview.window", wire.clone()))
        .unwrap();
    assert_eq!(hit["cacheHit"], true);
    let audited = backend
        .with_session(|s| rpc(&s.service, "motion.audit.run", json!({"capture":wire})))
        .unwrap();
    nle_core::schema::contract(nle_core::schema::Contract::Audit)
        .validate(&audited["audit"])
        .unwrap();
    assert_eq!(audited["audit"]["status"], "fail");
    let stale = backend
        .with_session(|s| {
            rpc(
                &s.service,
                "motion.preview.window",
                json!({"startMicros":"0","endMicros":"100000","expectedRevision":999}),
            )
        })
        .unwrap_err();
    assert_eq!(stale.code, "REVISION_CONFLICT");
    assert_eq!(
        backend
            .with_session(|s| Ok(s.service.project_snapshot(None)?["revision"].clone()))
            .unwrap(),
        3
    );
}
#[cfg(feature = "external-tools")]
#[test]
fn actual_media_import_appends_a_hashed_asset_and_advances_revision_once() {
    let scratch = Scratch::new();
    let root = nle_media::ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = nle_media::Ffmpeg::discover(nle_media::MediaConfig {
        ffmpeg: std::env::var_os("NLE_FFMPEG").map(Into::into),
        ffprobe: std::env::var_os("NLE_FFPROBE").map(Into::into),
        ..nle_media::MediaConfig::default()
    })
    .unwrap();
    let source = root.output("媒体/素材.mkv").unwrap();
    ffmpeg
        .run(
            &[
                "-n".into(),
                "-f".into(),
                "lavfi".into(),
                "-i".into(),
                "testsrc2=size=16x16:rate=30".into(),
                "-t".into(),
                "0.1".into(),
                "-c:v".into(),
                "ffv1".into(),
                source.as_os_str().to_owned(),
            ],
            None,
            1024,
        )
        .unwrap();
    let backend = ManagedBackend::default();
    backend
        .activate(scratch.root(), Some(fixture()), None, None)
        .unwrap();
    let imported = backend
        .with_session(|s| {
            s.import_probe(
                "媒体/素材.mkv",
                "cccccccc-cccc-4ccc-8ccc-cccccccccccc",
                "footage",
                "dddddddd-dddd-4ddd-8ddd-dddddddddddd",
                3,
            )
        })
        .unwrap();
    assert_eq!(imported["commandResult"]["revision"], 4);
    assert_eq!(
        imported["asset"]["contentHash"],
        nle_media::hash_file(&source).unwrap()
    );
    assert_eq!(imported["asset"]["kind"], "footage");
    backend
        .with_session(|s| {
            let project = s.service.project_snapshot(None)?;
            assert_eq!(
                project["assets"].as_array().unwrap().last().unwrap(),
                &imported["asset"]
            );
            assert_eq!(
                s.import_probe(
                    "媒体/素材.mkv",
                    "eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee",
                    "footage",
                    "ffffffff-ffff-4fff-8fff-ffffffffffff",
                    3
                )
                .unwrap_err()
                .code,
                "REVISION_CONFLICT"
            );
            Ok(())
        })
        .unwrap();
}
