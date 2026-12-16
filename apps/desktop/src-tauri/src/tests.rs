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

/// Native-only `media_proxy_prepare` boundary: strict input, active-session
/// guard and exact-case confined source admission.
mod proxy_command {
    use super::{fixture, Scratch};
    use crate::backend::ManagedBackend;
    use crate::commands::{
        optional_envelope_arg, parse_input, proxy_response, required_session_id, ProxyInput,
    };
    use serde_json::json;
    use tauri::ipc::InvokeBody;

    fn input(value: serde_json::Value) -> ProxyInput {
        parse_input(value).unwrap()
    }

    #[test]
    fn proxy_envelope_is_strict_camel_case_and_rejects_null_or_coerced_width() {
        let params = json!({"locator":"media/source.mkv"});
        let omitted = input(params.clone());
        assert!(omitted.max_width.is_none());
        let sized = input(json!({"locator":"media/source.mkv","maxWidth":320}));
        assert_eq!(sized.max_width, Some(320));

        let read_hash =
            |body| optional_envelope_arg::<String>(&InvokeBody::Json(body), "expectedSourceHash");
        assert_eq!(read_hash(json!({"input":params})).unwrap(), None);
        let hash = format!("sha256:{}", "a".repeat(64));
        assert_eq!(
            read_hash(json!({"input":params,"expectedSourceHash":hash})).unwrap(),
            Some(hash.clone())
        );
        for invalid in [json!(null), json!(7)] {
            let error =
                read_hash(json!({"input":params,"expectedSourceHash":invalid})).unwrap_err();
            assert_eq!(error.code, "VALIDATION_FAILED", "{invalid}");
            assert_eq!(error.data["path"], "/expectedSourceHash");
        }
        for invalid in [
            json!({"locator":"media/source.mkv","unexpected":true}),
            json!({"maxWidth":320}),
            json!({"locator":"media/source.mkv","maxWidth":null}),
            json!({"locator":"media/source.mkv","maxWidth":"320"}),
            json!({"locator":"media/source.mkv","maxWidth":-1}),
            json!({"locator":"media/source.mkv","maxWidth":1.5}),
            json!({"locator":"media/source.mkv","maxWidth":4294967296u64}),
            json!({"locator":7}),
            json!({"locator":"media/source.mkv","expectedSourceHash":hash}),
            json!({"locator":"media/source.mkv","expected_source_hash":"sha256:00"}),
        ] {
            let error = parse_input::<ProxyInput>(invalid.clone()).unwrap_err();
            assert_eq!(error.code, "VALIDATION_FAILED", "{invalid}");
        }
        // Snake case is not the approved wire spelling.
        assert_eq!(
            parse_input::<ProxyInput>(json!({"locator":"media/source.mkv","max_width":320}))
                .unwrap_err()
                .code,
            "VALIDATION_FAILED"
        );
    }

    #[test]
    fn proxy_requires_a_session_id_and_rejects_unknown_or_stale_activation_before_work() {
        let missing = required_session_id(None).unwrap_err();
        assert_eq!(missing.code, "VALIDATION_FAILED");
        assert_eq!(missing.data["path"], "/expectedSessionId");
        assert_eq!(
            required_session_id(Some("active".into())).unwrap(),
            "active"
        );

        let scratch = Scratch::new();
        let backend = ManagedBackend::default();
        backend
            .activate(scratch.root(), Some(fixture()), None, None)
            .unwrap();
        let current = backend.session().unwrap().session_id().to_owned();
        let unknown = backend
            .with_active_session("not-the-active-activation", |session| {
                proxy_response(session, input(json!({"locator":"media/source.mkv"})), None)
            })
            .unwrap_err();
        assert_eq!(unknown.code, "SESSION_CONFLICT");
        assert!(!scratch.0.join(".proxies").exists());

        // Same project, same revision, fresh activation: the old id is stale.
        backend
            .with_session(|session| session.save("project.json", 3, None))
            .unwrap();
        backend
            .activate(scratch.root(), Some(fixture()), None, None)
            .unwrap();
        assert_ne!(backend.session().unwrap().session_id(), current);
        let stale = backend
            .with_active_session(&current, |session| {
                proxy_response(session, input(json!({"locator":"media/source.mkv"})), None)
            })
            .unwrap_err();
        assert_eq!(stale.code, "SESSION_CONFLICT");
        assert!(!scratch.0.join(".proxies").exists());
    }

    #[test]
    fn proxy_locator_is_exact_case_symlink_free_confined_and_width_bounded() {
        let scratch = Scratch::new();
        let backend = ManagedBackend::default();
        backend
            .activate(scratch.root(), Some(fixture()), None, None)
            .unwrap();
        let session = backend.session().unwrap();
        std::fs::create_dir_all(scratch.0.join("media")).unwrap();
        std::fs::write(scratch.0.join("media/source.mkv"), b"not media").unwrap();
        std::os::unix::fs::symlink(
            scratch.0.join("media/source.mkv"),
            scratch.0.join("media/link.mkv"),
        )
        .unwrap();
        let reject = |locator: &str| {
            proxy_response(session.as_ref(), input(json!({"locator":locator})), None).unwrap_err()
        };
        // Case aliases, links, directories and missing components never reach
        // the RPC; only the exact on-disk spelling is admitted.
        assert_eq!(reject("Media/source.mkv").code, "INVALID_PATH");
        assert_eq!(reject("media/Link.mkv").code, "INVALID_PATH");
        assert_eq!(reject("media/link.mkv").code, "INVALID_PATH");
        assert_eq!(reject("media").code, "INVALID_PATH");
        assert_eq!(reject("missing/source.mkv").code, "INVALID_PATH");
        assert_eq!(reject("../source.mkv").code, "VALIDATION_FAILED");
        assert_eq!(reject("/abs/source.mkv").code, "VALIDATION_FAILED");
        assert_eq!(reject("media\\source.mkv").code, "VALIDATION_FAILED");
        // The Full schema still bounds the optional width before provider work.
        for width in [0, 1, 8193] {
            let error = proxy_response(
                session.as_ref(),
                input(json!({"locator":"media/source.mkv","maxWidth":width})),
                None,
            )
            .unwrap_err();
            assert_eq!(error.code, "VALIDATION_FAILED", "maxWidth {width}");
        }
        assert!(!scratch.0.join(".proxies").exists());
    }

    #[test]
    fn proxy_expected_source_hash_mismatch_is_rejected_before_any_artifact_is_published() {
        let scratch = Scratch::new();
        let backend = ManagedBackend::default();
        backend
            .activate(scratch.root(), Some(fixture()), None, None)
            .unwrap();
        let session = backend.session().unwrap();
        std::fs::create_dir_all(scratch.0.join("media")).unwrap();
        let source = scratch.0.join("media/source.mkv");
        std::fs::write(&source, b"not media").unwrap();
        let admitted = nle_media::hash_file(&source).unwrap();
        // A caller-supplied original identity that is not the admitted source
        // bytes is a stale-receipt race, not a cache miss.
        let error = proxy_response(
            session.as_ref(),
            input(json!({"locator":"media/source.mkv"})),
            Some(&format!("sha256:{}", "0".repeat(64))),
        )
        .unwrap_err();
        assert_eq!(error.code, "SOURCE_CHANGED");
        assert!(!error.retryable);
        // Nothing was derived or published for the rejected identity.
        assert!(!scratch.0.join(".proxies").exists());
        assert!(!scratch.0.join(".transcoded").exists());
        // A malformed identity is rejected before any source admission.
        for malformed in ["", "sha256:", "sha256:xyz", &"a".repeat(64)] {
            let error = proxy_response(
                session.as_ref(),
                input(json!({"locator":"media/source.mkv"})),
                Some(malformed),
            )
            .unwrap_err();
            assert_eq!(error.code, "INVALID_HASH", "{malformed}");
        }
        // The source itself is untouched, so a later honest prepare still sees
        // the original admitted bytes.
        assert_eq!(nle_media::hash_file(&source).unwrap(), admitted);
    }
}

/// Native `project_save` accepts an optional session envelope. When present it
/// must name the active activation and is checked under the same guard before
/// the save runs; when omitted the historical unguarded save is kept.
mod save_command {
    use super::{fixture, Scratch};
    use crate::backend::ManagedBackend;
    use crate::commands::{parse_input, save_response, SaveInput};
    use serde_json::json;

    fn save(locator: &str, revision: u64) -> SaveInput {
        parse_input(json!({"locator": locator, "expectedRevision": revision})).unwrap()
    }

    #[test]
    fn project_save_optional_session_envelope_is_guarded_before_saving() {
        let scratch = Scratch::new();
        let backend = ManagedBackend::default();
        backend
            .activate(scratch.root(), Some(fixture()), None, None)
            .unwrap();
        let first = backend.session().unwrap().session_id().to_owned();

        // Omitted envelope keeps the legacy unguarded save semantics.
        let legacy = save_response(&backend, save("project.json", 3), None).unwrap();
        assert!(legacy["contentHash"]
            .as_str()
            .unwrap()
            .starts_with("sha256:"));

        // A present, matching session id saves through the active-session guard.
        let guarded =
            save_response(&backend, save("guarded.json", 3), Some(first.clone())).unwrap();
        assert!(guarded["contentHash"].is_string());
        assert!(scratch.0.join("guarded.json").is_file());

        // An unknown/stale id is rejected before any file is written.
        let stale =
            save_response(&backend, save("stale.json", 3), Some("not-active".into())).unwrap_err();
        assert_eq!(stale.code, "SESSION_CONFLICT");
        assert!(!scratch.0.join("stale.json").exists());

        // Same project, same revision, fresh activation: the old id is stale.
        backend
            .with_session(|session| session.save("guarded.json", 3, None))
            .unwrap();
        backend
            .activate(scratch.root(), Some(fixture()), None, None)
            .unwrap();
        assert_ne!(backend.session().unwrap().session_id(), first);
        let stale = save_response(&backend, save("stale.json", 3), Some(first)).unwrap_err();
        assert_eq!(stale.code, "SESSION_CONFLICT");
        assert!(!scratch.0.join("stale.json").exists());
    }

    #[test]
    fn stale_activation_never_overwrites_bytes_at_the_same_root_uuid_and_revision() {
        let scratch = Scratch::new();
        let backend = ManagedBackend::default();
        let created = backend
            .activate(scratch.root(), Some(fixture()), None, None)
            .unwrap();
        let first = backend.session().unwrap().session_id().to_owned();
        save_response(&backend, save("project.json", 3), Some(first.clone())).unwrap();
        let saved_path = scratch.0.join("project.json");
        let saved_bytes = std::fs::read(&saved_path).unwrap();
        let saved_hash = nle_media::hash_file(&saved_path).unwrap();

        // Same root, same project UUID, same revision: only the activation
        // identity differs, which is exactly the race the receipt must catch.
        let reopened = backend
            .activate(scratch.root(), None, Some("project.json".into()), None)
            .unwrap();
        assert_eq!(reopened["projectId"], created["projectId"]);
        assert_eq!(reopened["revision"], 3);
        let current = backend.session().unwrap().session_id().to_owned();
        assert_ne!(current, first);

        // The old receipt is stale even though every other coordinate matches,
        // and it must not touch the file that receipt was minted against.
        let stale =
            save_response(&backend, save("project.json", 3), Some(first.clone())).unwrap_err();
        assert_eq!(stale.code, "SESSION_CONFLICT");
        assert_eq!(std::fs::read(&saved_path).unwrap(), saved_bytes);
        assert_eq!(nle_media::hash_file(&saved_path).unwrap(), saved_hash);

        // The live activation still saves the same locator at the same revision.
        save_response(&backend, save("project.json", 3), Some(current)).unwrap();
        assert_eq!(nle_media::hash_file(&saved_path).unwrap(), saved_hash);
    }
}

/// Opt-in activation identity: `project_create`/`project_open` echo the ID of
/// the activation transaction that produced the receipt, and only when asked.
mod activation_identity {
    use super::{fixture, tiny_project, Scratch};
    use crate::backend::ManagedBackend;
    use crate::commands::{
        attach_session_id, optional_envelope_arg, parse_input, CreateInput, OpenInput,
    };
    use serde_json::{json, Value};
    use tauri::ipc::InvokeBody;

    fn keys(value: &Value) -> Vec<&str> {
        let mut keys: Vec<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        keys
    }

    #[test]
    fn create_and_open_envelopes_accept_only_the_additive_session_opt_in() {
        let create = json!({"projectRoot":"/tmp/p","project":{}});
        let open = json!({"projectRoot":"/tmp/p","locator":"p.json"});
        parse_input::<CreateInput>(create.clone()).unwrap();
        parse_input::<OpenInput>(open.clone()).unwrap();

        let read_opt_in =
            |body| optional_envelope_arg::<bool>(&InvokeBody::Json(body), "includeSessionId");
        for input in [create, open] {
            assert_eq!(read_opt_in(json!({"input":input})).unwrap(), None);
            for value in [true, false] {
                assert_eq!(
                    read_opt_in(json!({"input":input,"includeSessionId":value})).unwrap(),
                    Some(value)
                );
            }
            for invalid in [json!(null), json!("true"), json!(1)] {
                let error =
                    read_opt_in(json!({"input":input,"includeSessionId":invalid})).unwrap_err();
                assert_eq!(error.code, "VALIDATION_FAILED", "{invalid}");
                assert_eq!(error.data["path"], "/includeSessionId");
            }
        }
        for invalid in [
            json!({"projectRoot":"/tmp/p","project":{},"includeSessionId":true}),
            json!({"projectRoot":"/tmp/p","project":{},"include_session_id":true}),
            json!({"projectRoot":"/tmp/p","project":{},"unknown":1}),
        ] {
            assert_eq!(
                parse_input::<CreateInput>(invalid.clone())
                    .unwrap_err()
                    .code,
                "VALIDATION_FAILED",
                "{invalid}"
            );
        }
        let invalid = json!({"projectRoot":"/tmp/p","locator":"p.json","includeSessionId":true});
        assert_eq!(
            parse_input::<OpenInput>(invalid).unwrap_err().code,
            "VALIDATION_FAILED"
        );
    }

    #[test]
    fn omitted_opt_in_keeps_the_legacy_activation_receipt_shape() {
        let scratch = Scratch::new();
        let backend = ManagedBackend::default();
        let (mut receipt, session) = backend
            .activate_session(scratch.root(), Some(tiny_project()), None, None)
            .unwrap();
        let legacy = ["project", "projectId", "projectRoot", "revision", "saved"];
        assert_eq!(keys(&receipt), legacy);
        assert!(receipt.get("sessionId").is_none());
        // Omitted, explicit false and a pre-opt-in caller all keep the shape.
        attach_session_id(&mut receipt, &session, None);
        assert_eq!(keys(&receipt), legacy);
        attach_session_id(&mut receipt, &session, Some(false));
        assert_eq!(keys(&receipt), legacy);
        attach_session_id(&mut receipt, &session, Some(true));
        assert_eq!(receipt["sessionId"], json!(session.session_id()));
        assert_eq!(
            keys(&receipt),
            [
                "project",
                "projectId",
                "projectRoot",
                "revision",
                "saved",
                "sessionId"
            ]
        );
    }

    #[test]
    fn activation_identity_comes_from_that_transaction_and_is_never_reread_later() {
        let scratch = Scratch::new();
        let backend = ManagedBackend::default();
        let (mut created, first) = backend
            .activate_session(scratch.root(), Some(fixture()), None, None)
            .unwrap();
        first.save("project.json", 3, None).unwrap();
        // A later activation of the same project at the same revision.
        let (mut opened, second) = backend
            .activate_session(scratch.root(), None, Some("project.json".into()), None)
            .unwrap();
        assert_eq!(created["projectId"], opened["projectId"]);
        assert_eq!(opened["revision"], 3);
        assert_ne!(first.session_id(), second.session_id());
        assert_eq!(backend.session().unwrap().session_id(), second.session_id());

        // Attaching after the replacement still names each receipt's own
        // activation, so no receipt can be re-labelled by a later session.
        attach_session_id(&mut created, &first, Some(true));
        attach_session_id(&mut opened, &second, Some(true));
        assert_eq!(created["sessionId"], json!(first.session_id()));
        assert_eq!(opened["sessionId"], json!(second.session_id()));
        assert_ne!(created["sessionId"], opened["sessionId"]);
        // The stale identity is still rejected by the save guard.
        assert_eq!(
            crate::commands::save_response(
                &backend,
                parse_input(json!({"locator":"project.json","expectedRevision":3})).unwrap(),
                Some(first.session_id().to_owned()),
            )
            .unwrap_err()
            .code,
            "SESSION_CONFLICT"
        );
    }
}
/// Real FFV1 -> H.264 proxy: gated on `external-tools` because it drives the
/// actual encoder, and uses `NLE_FFMPEG`/`NLE_FFPROBE` exactly like the app.
#[cfg(feature = "external-tools")]
mod proxy_ffv1_e2e {
    use super::{tiny_project, Scratch};
    use crate::backend::ManagedBackend;
    use crate::commands::{parse_input, proxy_response};
    use nle_media::{Ffmpeg, MediaConfig, ProjectRoot};
    use serde_json::{json, Value};

    fn tools() -> Ffmpeg {
        Ffmpeg::discover(MediaConfig {
            ffmpeg: std::env::var_os("NLE_FFMPEG").map(Into::into),
            ffprobe: std::env::var_os("NLE_FFPROBE").map(Into::into),
            ..MediaConfig::default()
        })
        .unwrap()
    }

    fn write_ffv1_source(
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
                    "testsrc2=size=64x36:rate=30".into(),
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

    fn project_with_asset(locator: &str, content_hash: &str) -> Value {
        let mut project = tiny_project();
        project["timebase"]["fps"] = json!({"numerator": 30, "denominator": 1});
        project["assets"] = json!([{
            "id": "33333333-3333-4333-8333-333333333335",
            "kind": "footage",
            "relativePath": locator,
            "contentHash": content_hash,
        }]);
        project
    }

    fn video_stream(probe: &Value) -> &Value {
        probe["streams"]
            .as_array()
            .unwrap()
            .iter()
            .find(|stream| stream["kind"] == "video")
            .unwrap()
    }

    fn prepare(backend: &ManagedBackend, locator: &str, max_width: u32) -> Value {
        attempt(
            backend,
            json!({"locator": locator, "maxWidth": max_width}),
            None,
        )
        .unwrap()
    }

    fn attempt(
        backend: &ManagedBackend,
        input: Value,
        expected_source_hash: Option<&str>,
    ) -> crate::backend::Result<Value> {
        let session = backend.session().unwrap();
        backend.with_active_session(session.session_id(), |session| {
            proxy_response(session, parse_input(input)?, expected_source_hash)
        })
    }

    #[test]
    fn incompatible_ffv1_source_becomes_a_confined_h264_mp4_proxy_without_touching_source_or_revision(
    ) {
        let scratch = Scratch::new();
        let root = ProjectRoot::new(&scratch.0).unwrap();
        let ffmpeg = tools();
        let locator = "media/interview.mkv";
        let (source, source_hash) = write_ffv1_source(&ffmpeg, &root, locator);
        let source_bytes = std::fs::read(&source).unwrap();
        let source_probe = ffmpeg.probe(&root, locator).unwrap();
        assert_eq!(video_stream(&source_probe)["codec"], "ffv1");
        assert_eq!(video_stream(&source_probe)["width"], 64);

        let backend = ManagedBackend::default();
        backend
            .activate(
                scratch.root(),
                Some(project_with_asset(locator, &source_hash)),
                None,
                None,
            )
            .unwrap();
        let session = backend.session().unwrap();
        let before = session.service.project_snapshot(None).unwrap();
        let revision = before["revision"].clone();
        assert_eq!(revision, 3);

        let receipt = prepare(&backend, locator, 32);

        // The receipt is the exact four-field Full RPC result, unchanged.
        let mut keys: Vec<&str> = receipt
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            ["contentHash", "encoder", "fallbacks", "relativePath"]
        );
        let relative = receipt["relativePath"].as_str().unwrap();
        assert!(relative.starts_with(".proxies/"), "{receipt}");
        assert!(relative.ends_with(".mp4"), "{receipt}");
        assert!(
            ["h264_videotoolbox", "libx264", "libopenh264"]
                .contains(&receipt["encoder"].as_str().unwrap()),
            "{receipt}"
        );
        assert!(receipt["fallbacks"].is_array(), "{receipt}");

        // The generated artifact is inside the project and matches its receipt.
        let proxy = root.resolve(relative).unwrap();
        assert!(proxy.is_file());
        assert_eq!(
            receipt["contentHash"],
            nle_media::hash_file(&proxy).unwrap()
        );
        let proxy_probe = ffmpeg.probe(&root, relative).unwrap();
        assert!(
            proxy_probe["container"].as_str().unwrap().contains("mp4"),
            "{proxy_probe}"
        );
        let stream = video_stream(&proxy_probe);
        assert_eq!(stream["codec"], "h264", "{proxy_probe}");
        assert_eq!(stream["width"], 32);
        assert_eq!(stream["height"], 18);

        // The original source identity and the project revision are untouched.
        assert_eq!(nle_media::hash_file(&source).unwrap(), source_hash);
        assert_eq!(std::fs::read(&source).unwrap(), source_bytes);
        let after = session.service.project_snapshot(None).unwrap();
        assert_eq!(after["revision"], revision);
        assert_eq!(after["assets"], before["assets"]);
        assert_eq!(after["assets"][0]["relativePath"], locator);
        assert_eq!(after["assets"][0]["contentHash"], source_hash);

        // The shared confined preparation verifies both keyed cache files
        // before reporting availability: the receipt names the exact keyed
        // artifact and the keyed manifest parses back to that receipt.
        let encoders = session.service.engine().unwrap().ffmpeg.encoders().unwrap();
        let key = nle_media::proxy_cache_key(&source_hash, Some(32), &encoders).unwrap();
        let manifest_path = root.resolve(&format!(".proxies/{key}.json")).unwrap();
        let on_disk: Value =
            serde_json::from_slice(&std::fs::read(&manifest_path).unwrap()).unwrap();
        assert_eq!(on_disk, receipt);
        assert_eq!(relative, format!(".proxies/{key}.mp4"));

        // The approved optional original-source identity accepts exactly the
        // admitted bytes and stays idempotent.
        assert_eq!(
            attempt(
                &backend,
                json!({"locator": locator,"maxWidth": 32}),
                Some(&source_hash),
            )
            .unwrap(),
            receipt
        );

        // Repeating the derived prepare is idempotent and still revision-free.
        assert_eq!(prepare(&backend, locator, 32), receipt);
        assert_eq!(
            session.service.project_snapshot(None).unwrap()["revision"],
            revision
        );
    }
}

#[test]
fn perception_envelope_requires_an_explicit_v12_surface_and_no_extra_keys() {
    use crate::backend::perception_envelope;
    let ok = perception_envelope(&json!({
        "input": {},
        "expectedSessionId": "session-1",
        "contractVersion": "1.2.0"
    }))
    .unwrap();
    assert_eq!(ok.session_id, "session-1");
    assert_eq!(ok.input, json!({}));
    assert_eq!(ok.contract_version, "1.2.0");

    // The additive v1.3 surface is explicit and carries its own version forward;
    // the legacy v1.2 envelope keeps the exact frozen behavior above.
    let v13 = perception_envelope(&json!({
        "input": {},
        "expectedSessionId": "session-1",
        "contractVersion": "1.3.0"
    }))
    .unwrap();
    assert_eq!(v13.session_id, "session-1");
    assert_eq!(v13.contract_version, "1.3.0");

    for (label, body) in [
        (
            "missing input",
            json!({"expectedSessionId":"s","contractVersion":"1.2.0"}),
        ),
        (
            "missing session",
            json!({"input":{},"contractVersion":"1.2.0"}),
        ),
        (
            "empty session",
            json!({"input":{},"expectedSessionId":"","contractVersion":"1.2.0"}),
        ),
        (
            "missing version",
            json!({"input":{},"expectedSessionId":"s"}),
        ),
        (
            "old version",
            json!({"input":{},"expectedSessionId":"s","contractVersion":"1.1.0"}),
        ),
        (
            "unknown version",
            json!({"input":{},"expectedSessionId":"s","contractVersion":"1.4.0"}),
        ),
        (
            "extra key",
            json!({"input":{},"expectedSessionId":"s","contractVersion":"1.2.0","snapshotToken":"snap"}),
        ),
        (
            "non-object input",
            json!({"input":[],"expectedSessionId":"s","contractVersion":"1.2.0"}),
        ),
        ("non-object body", json!([1, 2, 3])),
    ] {
        let error = perception_envelope(&body)
            .err()
            .unwrap_or_else(|| panic!("{label} accepted"));
        assert_eq!(error.code, "VALIDATION_FAILED", "{label}: {error:?}");
    }
}

#[test]
fn runs_record_command_only_accepts_one_admitted_run_record_command() {
    use crate::backend::runs_record_command;
    let run = json!({"id": "44444444-4444-4444-8444-444444444444"});
    let full = json!({"command": {
        "commandId": "99999999-9999-4999-8999-999999999930",
        "expectedRevision": 4,
        "body": {"type": "perception.runs.record", "run": run, "runHandle": "handle-1"}
    }});
    let command = runs_record_command(&full).unwrap();
    assert_eq!(command["body"]["type"], "perception.runs.record");
    assert_eq!(command["body"]["runHandle"], "handle-1");
    assert_eq!(command["expectedRevision"], 4);

    // The flat runs-record params build the same single command.
    let flat = json!({
        "commandId": "99999999-9999-4999-8999-999999999931",
        "expectedRevision": 4,
        "run": run,
        "runHandle": "handle-2"
    });
    let command = runs_record_command(&flat).unwrap();
    assert_eq!(command["body"]["runHandle"], "handle-2");
    assert_eq!(command["body"]["type"], "perception.runs.record");

    for (label, body) in [
        (
            "wrong body type",
            json!({"command": {"commandId":"c","expectedRevision":4,
                "body":{"type":"project.patch","runHandle":"h","run":run}}}),
        ),
        (
            "missing handle",
            json!({"command": {"commandId":"c","expectedRevision":4,
                "body":{"type":"perception.runs.record","run":run}}}),
        ),
        (
            "empty handle",
            json!({"command": {"commandId":"c","expectedRevision":4,
                "body":{"type":"perception.runs.record","run":run,"runHandle":""}}}),
        ),
        (
            "missing revision",
            json!({"command": {"commandId":"c",
                "body":{"type":"perception.runs.record","run":run,"runHandle":"h"}}}),
        ),
        (
            "missing run",
            json!({"command": {"commandId":"c","expectedRevision":4,
                "body":{"type":"perception.runs.record","runHandle":"h"}}}),
        ),
        (
            "flat missing handle",
            json!({"commandId":"c","expectedRevision":4,"run":run}),
        ),
    ] {
        let error = runs_record_command(&body)
            .err()
            .unwrap_or_else(|| panic!("{label} accepted"));
        assert_eq!(error.code, "VALIDATION_FAILED", "{label}: {error:?}");
    }
}

#[test]
fn perception_read_validates_before_forwarding_and_keeps_the_legacy_surface_working() {
    let scratch = Scratch::new();
    let backend = ManagedBackend::default();
    backend
        .activate(scratch.root(), Some(fixture()), None, None)
        .unwrap();
    let session = backend.session().unwrap();

    // Malformed analyze input is rejected by the frozen v1.2 params schema before
    // any transport work, so a bad request is always VALIDATION_FAILED.
    let error = crate::backend::perception_read(
        &session,
        "perception.runs.analyze",
        json!({"expectedRevision": 0, "analysisMicros": "01", "selection": {"kind": "base"}}),
    )
    .unwrap_err();
    assert_eq!(error.code, "VALIDATION_FAILED", "{error:?}");

    // An unknown field is rejected rather than coerced.
    let error = crate::backend::perception_read(
        &session,
        "perception.capabilities.get",
        json!({"unexpected": true}),
    )
    .unwrap_err();
    assert_eq!(error.code, "VALIDATION_FAILED", "{error:?}");

    // The versioned request shape stays accepted by the RpcRequest contract; the
    // legacy method still answers under an explicit version.
    let health =
        crate::backend::rpc_versioned(&session.service, "core.health", json!({}), "1.1.0").unwrap();
    assert_eq!(health["schemaVersion"], "1.1.0");
}
