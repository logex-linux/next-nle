use nle_media::ExportLimits;
use serde_json::json;
use std::ffi::OsString;

#[test]
fn hd_long_form_work_is_not_confused_with_resident_raw_frame_memory() {
    let policy = ExportLimits::default();
    let fps = json!({"numerator":60,"denominator":1});
    let count = policy.frame_count(0, 601_000_000, &fps).unwrap();
    assert_eq!(count, 36060);
    assert!(count * 1920 * 1080 * 4 > 8 * 1024 * 1024 * 1024);
    assert_eq!(policy.frame_count(0, 3_600_000_000, &fps).unwrap(), 216000);
    assert_eq!(policy.encoder_timeout(601_000_000).unwrap().as_secs(), 2404);
    assert_eq!(policy.encoder_timeout(1_000_000).unwrap().as_secs(), 120);
    assert!(policy.frame_count(0, 3_600_000_001, &fps).is_err());
    assert!(policy
        .frame_count(0, 3_600_000_000, &json!({"numerator":1000,"denominator":1}))
        .is_err());
    for (start, end) in [(-1, 1), (0, 0), (1, 0), (0, i64::MAX)] {
        assert!(policy.frame_count(start, end, &fps).is_err());
    }
    assert!(policy.encoder_timeout(-1).is_err());
    let raised = ExportLimits {
        max_duration_seconds: 86_400,
        ..policy.clone()
    };
    let slow = json!({"numerator":1,"denominator":1});
    assert_eq!(
        raised.frame_count(0, 11_184_000_000, &slow).unwrap(),
        11_184
    );
    assert_eq!(
        raised
            .frame_count(0, 11_185_000_000, &slow)
            .unwrap_err()
            .code,
        "RESOURCE_LIMIT"
    );
    assert_eq!(
        policy
            .frame_count(0, 1_000, &json!({"numerator":0,"denominator":1}))
            .unwrap_err()
            .code,
        "INVALID_TIME"
    );
}
#[test]
fn configurable_export_limits_are_checked_not_silently_defaulted() {
    let policy = ExportLimits::from_environment(|key| match key {
        "NLE_EXPORT_MAX_DURATION_SECONDS" => Some(OsString::from("900")),
        "NLE_EXPORT_MAX_FRAMES" => Some(OsString::from("60000")),
        "NLE_EXPORT_ENCODER_TIMEOUT_SECONDS" => Some(OsString::from("3600")),
        _ => None,
    })
    .unwrap();
    assert_eq!(
        policy
            .frame_count(0, 900_000_000, &json!({"numerator":60,"denominator":1}))
            .unwrap(),
        54000
    );
    assert_eq!(policy.encoder_timeout(1).unwrap().as_secs(), 3600);
    for invalid in ["0", "-1", "NaN", "86401", "", "18446744073709551616"] {
        assert!(ExportLimits::from_environment(
            |key| if key == "NLE_EXPORT_MAX_DURATION_SECONDS" {
                Some(OsString::from(invalid))
            } else {
                None
            }
        )
        .is_err());
    }
    assert!(ExportLimits {
        max_frames: 1_000_001,
        ..ExportLimits::default()
    }
    .validate()
    .is_err());
    assert!(ExportLimits {
        encoder_timeout_seconds: Some(0),
        ..ExportLimits::default()
    }
    .validate()
    .is_err());
}

#[test]
fn encoder_timeout_reaps_descendants_and_discards_partial_output() {
    use nle_media::{Ffmpeg, MediaConfig, ProjectRoot, RenderEngine};
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};
    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }
    let path = std::env::temp_dir().join(format!("nle-timeout-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let scratch = Scratch(path);
    let mock = scratch.0.join("timeout-encoder");
    std::fs::write(&mock, b"#!/bin/sh\nfor arg; do [ \"$arg\" != -encoders ] || { echo 'V ffv1'; exit 0; }; done\nprintf 'partial' > \"$arg\"\n/bin/sleep 30 &\nwait\n").unwrap();
    std::fs::set_permissions(&mock, std::fs::Permissions::from_mode(0o700)).unwrap();
    let ffmpeg = Ffmpeg::discover(MediaConfig {
        ffmpeg: Some(mock),
        export_limits: Some(ExportLimits {
            encoder_timeout_seconds: Some(1),
            ..ExportLimits::default()
        }),
        ..MediaConfig::default()
    })
    .unwrap();
    let mut project: serde_json::Value = serde_json::from_str(include_str!(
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
    project["canvases"][0]["width"] = 16.into();
    project["canvases"][0]["height"] = 16.into();
    let editor = nle_core::Editor::new(project).unwrap();
    let engine = RenderEngine::new(ProjectRoot::new(&scratch.0).unwrap(), ffmpeg, 1024);
    let snapshot = engine.snapshot(editor.snapshot(), None).unwrap();
    let at = Instant::now();
    let error = engine
        .export_lossless(&snapshot, "timeout.mkv", 0, 1_000_000)
        .unwrap_err();
    assert_eq!(error.code, "TIMEOUT");
    assert!(at.elapsed() < Duration::from_secs(8));
    assert_eq!(
        std::fs::read_dir(&scratch.0).unwrap().count(),
        1,
        "only the encoder fixture may remain"
    );
}
