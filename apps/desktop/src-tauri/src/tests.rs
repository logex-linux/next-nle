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
/// 96x54 project with no assets or clips: pinning and FFV1 export stay tiny
/// and never touch a media file.
fn tiny_project() -> Value {
    let mut project = fixture();
    for key in [
        "assets",
        "tracks",
        "semanticAnchors",
        "cueToSfx",
        "variants",
        "checkpoints",
    ] {
        project[key] = json!([]);
    }
    project["canvases"] = json!([project["canvases"][0].clone()]);
    project["canvases"][0]["width"] = 96.into();
    project["canvases"][0]["height"] = 54.into();
    project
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

mod pin_store {
    use crate::backend::{self, PinMeta, PinStore, PIN_LIMIT, PIN_TOTAL_BYTES};
    use crate::commands::{parse_input, IngestInput, SnapshotInput};
    use serde_json::json;

    fn meta(activation: &str, revision: u64, canvas: &str) -> PinMeta {
        PinMeta {
            token: String::new(),
            activation: activation.into(),
            // Bare render determinant, exactly as the artifacts record it.
            snapshot_hash: format!("{revision:064x}"),
            project_id: "11111111-1111-4111-8111-111111111111".into(),
            revision,
            canvas_id: canvas.into(),
            variant_id: None,
            pts_bytes: backend::PIN_PTS_BYTES,
        }
    }

    #[test]
    fn pin_store_keeps_four_live_entries_and_evicts_oldest_lookup() {
        let mut store = PinStore::default();
        let mut tokens = Vec::new();
        for revision in 0..6 {
            tokens.push(store.admit(meta("a".repeat(32).as_str(), revision, "c")));
        }
        assert_eq!(store.len(), PIN_LIMIT);
        assert_eq!(store.retained_bytes(), PIN_LIMIT * backend::PIN_PTS_BYTES);
        assert!(store.retained_bytes() <= PIN_TOTAL_BYTES);
        assert_eq!(store.tokens(), tokens[2..].to_vec());
        // Eviction drops future token lookup only.
        assert!(!store.tokens().contains(&tokens[0]));
        assert!(!store.tokens().contains(&tokens[1]));
        assert!(store.tokens().contains(&tokens[5]));
    }

    #[test]
    fn tokens_are_opaque_activation_scoped_and_distinguish_foreign_activations() {
        let mut store = PinStore::default();
        let local = "b".repeat(32);
        let token = store.admit(meta(&local, 1, "c"));
        assert!(token.starts_with("snap"));
        assert_eq!(backend::token_activation(&token), Some(local.as_str()));
        assert_eq!(backend::token_activation("nonsense"), None);
        let foreign = "c".repeat(32);
        assert_ne!(backend::token_activation(&token), Some(foreign.as_str()));
    }

    #[test]
    fn selectors_must_match_the_pin_exactly_and_omitted_selectors_inherit() {
        let mut pinned = meta("d".repeat(32).as_str(), 7, "canvas-a");
        pinned.variant_id = Some("variant-1".into());
        assert!(backend::selector_conflict(&pinned, None, None, None).is_none());
        assert_eq!(
            backend::selector_conflict(&pinned, Some(8), None, None).map(|e| e.0),
            Some("REVISION_CONFLICT")
        );
        assert_eq!(
            backend::selector_conflict(&pinned, None, Some("canvas-b"), None).map(|e| e.0),
            Some("SNAPSHOT_MISMATCH")
        );
        assert_eq!(
            backend::selector_conflict(&pinned, None, None, Some("base")).map(|e| e.0),
            Some("SNAPSHOT_MISMATCH")
        );
        assert!(
            backend::selector_conflict(&pinned, Some(7), Some("canvas-a"), Some("variant-1"))
                .is_none()
        );
    }

    #[test]
    fn ingest_envelope_rejects_unknown_and_malformed_fields() {
        let valid = json!({
            "clipId": "22222222-2222-4222-8222-222222222222",
            "locator": "cache/shot.rgba",
            "expectedRevision": 3,
            "key": {"shotId": "shot", "sourceHash": "sha256:00"},
        });
        let parsed: IngestInput = parse_input(valid.clone()).unwrap();
        assert_eq!(parsed.expected_revision, 3);
        let mut unknown = valid.clone();
        unknown["extra"] = json!(true);
        assert_eq!(
            parse_input::<IngestInput>(unknown).unwrap_err().code,
            "VALIDATION_FAILED"
        );
        let mut missing = valid;
        missing.as_object_mut().unwrap().remove("key");
        assert_eq!(
            parse_input::<IngestInput>(missing).unwrap_err().code,
            "VALIDATION_FAILED"
        );
        assert_eq!(
            parse_input::<IngestInput>(json!({"clipId": 1}))
                .unwrap_err()
                .code,
            "VALIDATION_FAILED"
        );
    }

    #[test]
    fn snapshot_input_keeps_the_old_shape_when_both_opt_ins_are_absent() {
        let plain: SnapshotInput = parse_input(json!({})).unwrap();
        assert!(plain.include_session_id.is_none());
        assert!(plain.pin_render.is_none());
        let variant: SnapshotInput = parse_input(json!({"variantId":"v"})).unwrap();
        assert_eq!(variant.variant_id.as_deref(), Some("v"));
        assert!(variant.pin_render.is_none());
        assert_eq!(
            parse_input::<SnapshotInput>(json!({"unknown": 1}))
                .unwrap_err()
                .code,
            "VALIDATION_FAILED"
        );
        let pinned: SnapshotInput = parse_input(json!({
            "includeSessionId": true,
            "pinRender": {"expectedSessionId": "s", "expectedRevision": 2}
        }))
        .unwrap();
        assert_eq!(pinned.include_session_id, Some(true));
        assert_eq!(pinned.pin_render.unwrap().expected_revision, 2);
        assert_eq!(
            parse_input::<SnapshotInput>(json!({"pinRender": {"expectedSessionId":"s"}}))
                .unwrap_err()
                .code,
            "VALIDATION_FAILED"
        );
    }
}

mod pinned_commands {
    use crate::backend::PinMeta;
    use crate::commands::{
        check_pinned_export_specs, derive_pinned_parity, verify_audit_parity_digest,
        verify_job_bytes, AuditExplicit,
    };
    use nle_bridge::exports::ExportSpec;
    use nle_media::quality::QualityOptions;
    use serde_json::{json, Value};

    fn meta() -> PinMeta {
        PinMeta {
            token: format!("snap{}{:016x}", "a".repeat(32), 1),
            activation: "a".repeat(32),
            snapshot_hash: "b".repeat(64),
            project_id: "11111111-1111-4111-8111-111111111111".into(),
            revision: 7,
            canvas_id: "canvas-16x9".into(),
            variant_id: Some("variant-1".into()),
            pts_bytes: crate::backend::PIN_PTS_BYTES,
        }
    }

    fn spec(value: Value) -> ExportSpec {
        serde_json::from_value(value).unwrap()
    }

    fn job() -> Value {
        json!({
            "state": "SUCCEEDED",
            "result": {
                "contentHash": format!("sha256:{}", "c".repeat(64)),
                "snapshotHash": "b".repeat(64),
            }
        })
    }

    #[test]
    fn pinned_export_batches_reject_revision_and_explicit_selector_conflicts() {
        let meta = meta();
        let matching = spec(
            json!({"locator":"exports/a.mkv","startMicros":"0","endMicros":"100000","canvasId":"canvas-16x9","variantId":"variant-1","profile":"ffv1"}),
        );
        let inherited =
            spec(json!({"locator":"exports/b.mkv","startMicros":"0","endMicros":"100000"}));
        assert!(check_pinned_export_specs(&meta, 7, &[matching.clone(), inherited]).is_ok());
        assert_eq!(
            check_pinned_export_specs(&meta, 8, std::slice::from_ref(&matching))
                .unwrap_err()
                .code,
            "REVISION_CONFLICT"
        );
        let wrong_canvas = spec(
            json!({"locator":"exports/c.mkv","startMicros":"0","endMicros":"100000","canvasId":"canvas-9x16"}),
        );
        let error =
            check_pinned_export_specs(&meta, 7, &[matching.clone(), wrong_canvas]).unwrap_err();
        assert_eq!(error.code, "SNAPSHOT_MISMATCH");
        assert_eq!(error.data["exportIndex"], 1);
        let wrong_variant = spec(
            json!({"locator":"exports/d.mkv","startMicros":"0","endMicros":"100000","variantId":"variant-2"}),
        );
        assert_eq!(
            check_pinned_export_specs(&meta, 7, &[wrong_variant])
                .unwrap_err()
                .code,
            "SNAPSHOT_MISMATCH"
        );
    }

    #[test]
    fn pinned_audit_derives_parity_from_the_job_and_rejects_conflicting_input() {
        let spec = spec(
            json!({"locator":"exports/delivery.mkv","startMicros":"1000000","endMicros":"3000000","profile":"ffv1"}),
        );
        let mut options = QualityOptions::defaults();
        let (locator, content, snapshot) =
            derive_pinned_parity(&mut options, AuditExplicit::default(), &spec, &job()).unwrap();
        assert_eq!(locator, "exports/delivery.mkv");
        assert_eq!(content, format!("sha256:{}", "c".repeat(64)));
        assert_eq!(snapshot, "b".repeat(64));
        assert_eq!(
            options.export_locator.as_deref(),
            Some("exports/delivery.mkv")
        );
        assert_eq!(
            options.export_profile,
            nle_media::export::ExportProfile::Ffv1
        );
        assert_eq!(
            options.export_start_micros.as_ref().unwrap().as_i64(),
            1_000_000
        );
        assert_eq!(
            options.export_audio_end_micros.as_ref().unwrap().as_i64(),
            3_000_000
        );

        let mut explicit = QualityOptions::defaults();
        explicit.export_locator = Some("exports/other.mkv".into());
        let error = derive_pinned_parity(
            &mut explicit,
            AuditExplicit {
                locator: true,
                ..AuditExplicit::default()
            },
            &spec,
            &job(),
        )
        .unwrap_err();
        assert_eq!(error.code, "SNAPSHOT_MISMATCH");
        assert_eq!(error.data["path"], "/exportLocator");

        let mut profile = QualityOptions::defaults();
        profile.export_profile = nle_media::export::ExportProfile::H264;
        assert_eq!(
            derive_pinned_parity(
                &mut profile,
                AuditExplicit {
                    profile: true,
                    ..AuditExplicit::default()
                },
                &spec,
                &job(),
            )
            .unwrap_err()
            .data["path"],
            "/exportProfile"
        );

        let mut interval = QualityOptions::defaults();
        interval.export_start_micros = Some(next_nle_contracts::I64Micros::from_i64(2_000_000));
        assert_eq!(
            derive_pinned_parity(
                &mut interval,
                AuditExplicit {
                    start: true,
                    ..AuditExplicit::default()
                },
                &spec,
                &job(),
            )
            .unwrap_err()
            .data["path"],
            "/exportStartMicros"
        );

        let mut audio = QualityOptions::defaults();
        audio.export_audio_end_micros = Some(next_nle_contracts::I64Micros::from_i64(2_500_000));
        assert_eq!(
            derive_pinned_parity(
                &mut audio,
                AuditExplicit {
                    audio_end: true,
                    ..AuditExplicit::default()
                },
                &spec,
                &job(),
            )
            .unwrap_err()
            .data["path"],
            "/exportAudioEndMicros"
        );

        let mut samples = QualityOptions::defaults();
        samples.export_times_micros = Some(vec![
            next_nle_contracts::I64Micros::from_i64(999_999),
            next_nle_contracts::I64Micros::from_i64(3_000_000),
        ]);
        let error = derive_pinned_parity(&mut samples, AuditExplicit::default(), &spec, &job())
            .unwrap_err();
        assert_eq!(error.code, "VALIDATION_FAILED");
        assert_eq!(error.data["path"], "/exportTimesMicros");
    }

    #[test]
    fn pinned_audit_requires_a_successful_job_and_anchored_bytes() {
        let spec =
            spec(json!({"locator":"exports/delivery.mkv","startMicros":"0","endMicros":"100000"}));
        let failed =
            json!({"state":"FAILED","result":{"contentHash":"sha256:00","snapshotHash":"00"}});
        assert_eq!(
            derive_pinned_parity(
                &mut QualityOptions::defaults(),
                AuditExplicit::default(),
                &spec,
                &failed
            )
            .unwrap_err()
            .code,
            "TRANSACTION_CONFLICT"
        );
        let expected = format!("sha256:{}", "c".repeat(64));
        assert!(verify_job_bytes(&expected, &expected, &expected, "exports/delivery.mkv").is_ok());
        let error = verify_job_bytes(
            &expected,
            &expected,
            &format!("sha256:{}", "d".repeat(64)),
            "exports/delivery.mkv",
        )
        .unwrap_err();
        assert_eq!(error.code, "SOURCE_CHANGED");
        assert_eq!(error.data["locator"], "exports/delivery.mkv");
        assert_eq!(
            verify_job_bytes(
                &expected,
                &format!("sha256:{}", "d".repeat(64)),
                &expected,
                "exports/delivery.mkv"
            )
            .unwrap_err()
            .code,
            "SOURCE_CHANGED"
        );
        let pinned = "b".repeat(64);
        let audit = json!({"exportParity":{
            "exportLocator":"exports/delivery.mkv",
            "exportHash":expected,
            "snapshotHash":"b".repeat(64),
        }});
        assert!(verify_audit_parity_digest(&audit, &expected, &pinned).is_ok());
        let mut changed = audit.clone();
        changed["exportParity"]["exportHash"] = format!("sha256:{}", "d".repeat(64)).into();
        assert_eq!(
            verify_audit_parity_digest(&changed, &expected, &pinned)
                .unwrap_err()
                .code,
            "SOURCE_CHANGED"
        );
        let mut other_snapshot = audit;
        other_snapshot["exportParity"]["snapshotHash"] = "e".repeat(64).into();
        assert_eq!(
            verify_audit_parity_digest(&other_snapshot, &expected, &pinned)
                .unwrap_err()
                .code,
            "SNAPSHOT_MISMATCH"
        );
    }
}

/// C06 native pin remediation regressions: the pinned receipt must carry the
/// bare artifact determinant, and no failed request may disturb live pins.
mod pinned_native {
    use super::{tiny_project, Scratch};
    use crate::backend::ManagedBackend;
    use crate::commands::{
        audit_response, parse_input, snapshot_response, AuditExplicit, FrameInput, SaveInput,
        SnapshotInput,
    };
    use nle_media::quality::QualityOptions;
    use serde_json::json;

    fn pinned_input(session_id: &str, revision: u64) -> SnapshotInput {
        parse_input(json!({
            "includeSessionId": true,
            "pinRender": {"expectedSessionId": session_id, "expectedRevision": revision},
        }))
        .unwrap()
    }

    fn activated() -> (Scratch, ManagedBackend) {
        let scratch = Scratch::new();
        let backend = ManagedBackend::default();
        backend
            .activate(scratch.root(), Some(tiny_project()), None, None)
            .unwrap();
        (scratch, backend)
    }

    #[test]
    fn pinned_response_hash_is_the_bare_artifact_determinant() {
        let (_scratch, backend) = activated();
        let session = backend.session().unwrap();
        let response = snapshot_response(&session, pinned_input(session.session_id(), 3)).unwrap();
        let pin = response["renderPin"].clone();
        let hash = pin["snapshotHash"].as_str().unwrap();
        // The receipt names the exact determinant the export/capture/audit
        // artifacts write: bare 64 lowercase hex, never a `sha256:` alias.
        assert_eq!(hash.len(), 64);
        assert!(!hash.starts_with("sha256:"));
        let pinned = session
            .resolve_pin(pin["snapshotToken"].as_str().unwrap())
            .unwrap();
        assert_eq!(hash, pinned.snapshot.determinant);
        assert_eq!(pin["revision"], 3);
        assert_eq!(pin["projectId"], json!(session.project_id));
        // The response is built from the pinned plan, not from a live re-read.
        assert_eq!(response["project"], *pinned.snapshot.project);
        assert_eq!(response["revision"], 3);
        assert_eq!(response["sessionId"], json!(session.session_id()));
    }

    #[test]
    fn failed_pin_request_never_admits_or_evicts_a_pin() {
        let (_scratch, backend) = activated();
        let session = backend.session().unwrap();
        let first = snapshot_response(&session, pinned_input(session.session_id(), 3)).unwrap();
        let token = first["renderPin"]["snapshotToken"]
            .as_str()
            .unwrap()
            .to_owned();
        let before = session.pin_store_state().unwrap();
        assert_eq!(before.0, 1);
        let foreign: SnapshotInput = parse_input(json!({
            "pinRender": {"expectedSessionId": "0".repeat(32), "expectedRevision": 3},
        }))
        .unwrap();
        assert_eq!(
            snapshot_response(&session, foreign).unwrap_err().code,
            "SESSION_CONFLICT"
        );
        let stale: SnapshotInput = parse_input(json!({
            "pinRender": {"expectedSessionId": session.session_id(), "expectedRevision": 4},
        }))
        .unwrap();
        let error = snapshot_response(&session, stale).unwrap_err();
        assert_eq!(error.code, "REVISION_CONFLICT");
        assert_eq!(error.data["actualRevision"], 3);
        // Neither failure admitted an entry nor evicted the existing one.
        assert_eq!(session.pin_store_state().unwrap(), before);
        assert!(session.resolve_pin(&token).is_ok());
    }

    #[test]
    fn same_project_same_revision_reactivation_invalidates_old_session_and_pins() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let (scratch, backend) = activated();
        let first = backend.session().unwrap();
        let first_session = first.session_id().to_owned();
        let first_snapshot = snapshot_response(&first, pinned_input(&first_session, 3)).unwrap();
        assert_eq!(first_snapshot["revision"], 3);
        let old_token = first_snapshot["renderPin"]["snapshotToken"]
            .as_str()
            .unwrap()
            .to_owned();
        // Saving at the live revision makes replacing the active session legal;
        // the replacement still opens the same project at the same revision.
        first.save("project.json", 3, None).unwrap();

        let reopened = backend
            .activate(scratch.root(), Some(tiny_project()), None, None)
            .unwrap();
        assert_eq!(reopened["revision"], 3);
        let second = backend.session().unwrap();
        assert_ne!(second.session_id(), first_session);

        // The old activation id is no longer the active session, and the guard
        // rejects it before running any caller closure.
        let executed = AtomicBool::new(false);
        let error = backend
            .with_active_session(&first_session, |_| {
                executed.store(true, Ordering::SeqCst);
                Ok(json!(null))
            })
            .unwrap_err();
        assert_eq!(error.code, "SESSION_CONFLICT");
        assert!(!executed.load(Ordering::SeqCst));

        // A pin token minted by the old activation is foreign to the new one.
        assert_eq!(
            second.resolve_pin(&old_token).err().unwrap().code,
            "SESSION_CONFLICT"
        );
        assert_eq!(
            snapshot_response(&second, pinned_input(&first_session, 3))
                .unwrap_err()
                .code,
            "SESSION_CONFLICT"
        );

        // The replacement session remains fully usable through the same guard.
        let ran = AtomicBool::new(false);
        backend
            .with_active_session(second.session_id(), |session| {
                ran.store(true, Ordering::SeqCst);
                Ok(json!(session.session_id()))
            })
            .unwrap();
        assert!(ran.load(Ordering::SeqCst));
    }

    #[test]
    fn unknown_or_failed_export_job_is_rejected_without_touching_the_pin() {
        let (_scratch, backend) = activated();
        let session = backend.session().unwrap();
        let first = snapshot_response(&session, pinned_input(session.session_id(), 3)).unwrap();
        let token = first["renderPin"]["snapshotToken"]
            .as_str()
            .unwrap()
            .to_owned();
        let before = session.pin_store_state().unwrap();
        let options: QualityOptions = parse_input(json!({
            "capture": {"startMicros": "0", "endMicros": "100000", "expectedRevision": 3},
        }))
        .unwrap();
        let error = audit_response(
            &session,
            Some(token.clone()),
            Some("export-0000000000000000".into()),
            AuditExplicit::from_input(&json!({})),
            options,
        )
        .unwrap_err();
        assert_eq!(error.code, "NOT_FOUND");
        assert_eq!(session.pin_store_state().unwrap(), before);
        assert!(session.resolve_pin(&token).is_ok());
    }

    #[test]
    fn malformed_optional_envelopes_fail_closed() {
        for value in [
            json!({"pinRender": null}),
            json!({"includeSessionId": null}),
            json!({"variantId": null}),
            json!({"pinRender": {"expectedSessionId": "s", "expectedRevision": 2, "canvasId": null}}),
            json!({"pinRender": {"expectedSessionId": "s", "expectedRevision": "2"}}),
            json!({"pinRender": {"expectedSessionId": "s", "expectedRevision": 2, "unknown": 1}}),
        ] {
            assert_eq!(
                parse_input::<SnapshotInput>(value).unwrap_err().code,
                "VALIDATION_FAILED"
            );
        }
        let save = json!({"locator": "p.json", "expectedRevision": 3, "expectedContentHash": null});
        assert_eq!(
            parse_input::<SaveInput>(save).err().unwrap().code,
            "VALIDATION_FAILED"
        );
        for value in [
            json!({"timeMicros": "0", "variantId": null}),
            json!({"timeMicros": "0", "canvasId": null}),
        ] {
            assert_eq!(
                parse_input::<FrameInput>(value).err().unwrap().code,
                "VALIDATION_FAILED"
            );
        }
        // Omission still means "not requested".
        let plain: SnapshotInput = parse_input(json!({})).unwrap();
        assert!(plain.pin_render.is_none());
        assert!(plain.include_session_id.is_none());
        assert!(plain.variant_id.is_none());
    }
}

/// Real-FFmpeg parity: a pinned native FFV1 export and its audit must name the
/// same bare snapshot determinant, and the audited bytes must be the exported
/// bytes. Gated on `external-tools` because it drives the actual encoder.
#[cfg(feature = "external-tools")]
mod pinned_ffv1_e2e {
    use super::{tiny_project, Scratch};
    use crate::backend::{self, ManagedBackend, Session};
    use crate::commands::{
        audit_response, exports_response, parse_input, snapshot_response, AuditExplicit,
        ExportInput, SnapshotInput,
    };
    use nle_media::quality::QualityOptions;
    use nle_media::{Ffmpeg, MediaConfig, ProjectRoot};
    use serde_json::{json, Value};

    fn editable_source_project(locator: &str, content_hash: &str) -> Value {
        let mut project = tiny_project();
        project["timebase"]["fps"] = json!({"numerator": 30, "denominator": 1});
        project["assets"] = json!([{
            "id": "33333333-3333-4333-8333-333333333335",
            "kind": "footage",
            "relativePath": locator,
            "contentHash": content_hash,
        }]);
        project["tracks"] = json!([{
            "id": "44444444-4444-4444-8444-444444444448",
            "kind": "video",
            "name": "Pinned actual source",
            "muted": false,
            "locked": false,
            "clips": [{
                "type": "footage",
                "id": "55555555-5555-4555-8555-555555555560",
                "name": "Pinned actual source clip",
                "startMicros": "0",
                "durationMicros": "100000",
                "sourceInMicros": "0",
                "sourceOutMicros": "100000",
                "assetId": "33333333-3333-4333-8333-333333333335",
                "playbackRate": {"numerator": 1, "denominator": 1},
                "transform": {"x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0},
            }],
        }]);
        project
    }

    fn write_actual_source(
        ffmpeg: &Ffmpeg,
        root: &ProjectRoot,
        locator: &str,
    ) -> (std::path::PathBuf, String) {
        let source = root.output(locator).unwrap();
        ffmpeg
            .run(
                &[
                    "-n".into(),
                    "-f".into(),
                    "lavfi".into(),
                    "-i".into(),
                    "testsrc2=size=16x16:rate=30".into(),
                    "-t".into(),
                    "0.2".into(),
                    "-c:v".into(),
                    "ffv1".into(),
                    source.as_os_str().to_owned(),
                ],
                None,
                1024,
            )
            .unwrap();
        let content_hash = nle_media::hash_file(&source).unwrap();
        (source, content_hash)
    }

    fn wait_for_job(session: &Session, job_id: &str) -> Value {
        for _ in 0..600 {
            let job = backend::rpc(
                &session.service,
                "media.export.status",
                json!({"jobId": job_id}),
            )
            .unwrap();
            if matches!(job["state"].as_str(), Some("SUCCEEDED" | "FAILED")) {
                return job;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        panic!("export job {job_id} did not reach a terminal state within 60s");
    }

    #[test]
    fn native_pinned_ffv1_export_and_audit_share_the_bare_snapshot_hash() {
        let scratch = Scratch::new();
        let backend = ManagedBackend::default();
        backend
            .activate(scratch.root(), Some(tiny_project()), None, None)
            .unwrap();
        let session = backend.session().unwrap();
        let pin_input: SnapshotInput = parse_input(json!({
            "includeSessionId": true,
            "pinRender": {
                "expectedSessionId": session.session_id(),
                "expectedRevision": 3,
            },
        }))
        .unwrap();
        let response = snapshot_response(&session, pin_input).unwrap();
        let token = response["renderPin"]["snapshotToken"]
            .as_str()
            .unwrap()
            .to_owned();
        let pin_hash = response["renderPin"]["snapshotHash"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(pin_hash.len(), 64);
        assert_eq!(
            pin_hash,
            session.resolve_pin(&token).unwrap().snapshot.determinant
        );

        let exports: ExportInput = parse_input(json!({
            "expectedRevision": 3,
            "exports": [{"locator": "exports/parity.mkv", "startMicros": "0", "endMicros": "100000", "profile": "ffv1"}],
        }))
        .unwrap();
        let started = exports_response(&session, Some(token.clone()), exports).unwrap();
        assert_eq!(started["snapshotHash"], json!(pin_hash));
        let job_id = started["jobIds"][0].as_str().unwrap().to_owned();
        let job = wait_for_job(&session, &job_id);
        assert_eq!(job["state"], "SUCCEEDED", "{job}");
        assert_eq!(job["result"]["snapshotHash"], json!(pin_hash));
        assert_eq!(job["result"]["codec"], "ffv1");
        let locator = "exports/parity.mkv";
        let bytes = nle_media::hash_file(&session.service.root.resolve(locator).unwrap()).unwrap();
        assert_eq!(job["result"]["contentHash"], json!(bytes));

        let audit_options: QualityOptions = parse_input(json!({
            "capture": {"startMicros": "0", "endMicros": "100000", "expectedRevision": 3, "thumbnailWidth": 96},
        }))
        .unwrap();
        let audit = audit_response(
            &session,
            Some(token.clone()),
            Some(job_id.clone()),
            AuditExplicit::from_input(&json!({})),
            audit_options,
        )
        .unwrap();
        assert_eq!(audit["snapshotHash"], json!(pin_hash));
        assert_eq!(audit["exportParity"]["snapshotHash"], json!(pin_hash));
        assert_eq!(audit["exportParity"]["exportHash"], json!(bytes));
        assert_eq!(audit["exportContentHash"], json!(bytes));
        assert_eq!(audit["exportSnapshotHash"], json!(pin_hash));
        assert_eq!(audit["exportLocator"], json!(locator));

        // A job that was never admitted fails closed and keeps the pin alive.
        let before = session.pin_store_state().unwrap();
        let retry_options: QualityOptions = parse_input(json!({
            "capture": {"startMicros": "0", "endMicros": "100000", "expectedRevision": 3},
        }))
        .unwrap();
        let error = audit_response(
            &session,
            Some(token.clone()),
            Some("export-0000000000000000".into()),
            AuditExplicit::from_input(&json!({})),
            retry_options,
        )
        .unwrap_err();
        assert_eq!(error.code, "NOT_FOUND");
        assert_eq!(session.pin_store_state().unwrap(), before);
        assert!(session.resolve_pin(&token).is_ok());

        // The audited bytes are the exported bytes: mutating the generated
        // fixture after a successful audit must fail closed with SOURCE_CHANGED
        // and never yield a parity success for the same admitted job.
        use std::io::Write;
        let export_path = session.service.root.resolve(locator).unwrap();
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&export_path)
            .unwrap();
        file.write_all(b"tampered-after-audit").unwrap();
        file.sync_all().unwrap();
        drop(file);
        let mutated = nle_media::hash_file(&export_path).unwrap();
        assert_ne!(mutated, bytes);
        let tampered_options: QualityOptions = parse_input(json!({
            "capture": {"startMicros": "0", "endMicros": "100000", "expectedRevision": 3, "thumbnailWidth": 96},
        }))
        .unwrap();
        let error = audit_response(
            &session,
            Some(token.clone()),
            Some(job_id),
            AuditExplicit::from_input(&json!({})),
            tampered_options,
        )
        .unwrap_err();
        assert_eq!(error.code, "SOURCE_CHANGED");
        assert_eq!(error.data["locator"], json!(locator));
        assert_eq!(error.data["expectedContentHash"], json!(bytes));
        assert_eq!(error.data["actualContentHash"], json!(mutated));
        assert!(session.resolve_pin(&token).is_ok());
    }

    #[test]
    fn pinned_job_whose_real_source_disappears_fails_and_audit_rejects_not_ready() {
        let scratch = Scratch::new();
        let root = ProjectRoot::new(&scratch.0).unwrap();
        let ffmpeg = Ffmpeg::discover(MediaConfig {
            ffmpeg: std::env::var_os("NLE_FFMPEG").map(Into::into),
            ffprobe: std::env::var_os("NLE_FFPROBE").map(Into::into),
            ..MediaConfig::default()
        })
        .unwrap();
        let source_locator = "media/actual-pinned.mkv";
        let (source, content_hash) = write_actual_source(&ffmpeg, &root, source_locator);

        let backend = ManagedBackend::default();
        backend
            .activate(
                scratch.root(),
                Some(editable_source_project(source_locator, &content_hash)),
                None,
                None,
            )
            .unwrap();
        let session = backend.session().unwrap();
        let pin_input: SnapshotInput = parse_input(json!({
            "includeSessionId": true,
            "pinRender": {
                "expectedSessionId": session.session_id(),
                "expectedRevision": 3,
            },
        }))
        .unwrap();
        let response = snapshot_response(&session, pin_input).unwrap();
        let token = response["renderPin"]["snapshotToken"]
            .as_str()
            .unwrap()
            .to_owned();
        let pin_hash = response["renderPin"]["snapshotHash"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(
            pin_hash,
            session.resolve_pin(&token).unwrap().snapshot.determinant
        );
        let pinned_state = session.pin_store_state().unwrap();

        // The pin froze the actual source identity. Remove that on-disk fixture
        // before submission: queue admission validates the spec, not the bytes,
        // so the admitted worker must be the thing that discovers the loss.
        std::fs::remove_file(&source).unwrap();
        assert!(!source.exists());

        let exports: ExportInput = parse_input(json!({
            "expectedRevision": 3,
            "exports": [{"locator": "exports/source-gone.mkv", "startMicros": "0", "endMicros": "100000", "profile": "ffv1"}],
        }))
        .unwrap();
        let started = exports_response(&session, Some(token.clone()), exports).unwrap();
        assert_eq!(started["snapshotHash"], json!(pin_hash));
        let job_id = started["jobIds"][0].as_str().unwrap().to_owned();
        let job = wait_for_job(&session, &job_id);
        assert_eq!(job["state"], "FAILED", "{job}");
        assert_eq!(job["error"]["code"], "RENDER_SOURCE_IO", "{job}");
        assert!(job.get("result").is_none(), "{job}");

        // A real audit of the failed admitted job must fail closed before any
        // parity receipt can be produced, and must not disturb the live pin.
        let audit_options: QualityOptions = parse_input(json!({
            "capture": {"startMicros": "0", "endMicros": "100000", "expectedRevision": 3},
        }))
        .unwrap();
        let error = audit_response(
            &session,
            Some(token.clone()),
            Some(job_id),
            AuditExplicit::from_input(&json!({})),
            audit_options,
        )
        .unwrap_err();
        assert_eq!(error.code, "NOT_READY");
        assert_eq!(error.message, "pinned export job has not succeeded");
        let error_wire = serde_json::to_value(&error).unwrap();
        assert!(error_wire.get("exportParity").is_none());
        assert!(error_wire["data"].get("exportParity").is_none());
        assert_eq!(session.pin_store_state().unwrap(), pinned_state);
        assert!(session.resolve_pin(&token).is_ok());
    }
}
