#![cfg(feature = "external-tools")]
#[path = "../../../tests/benchmarks/fixtures.rs"]
mod fixtures;
use nle_media::{ProjectRoot, RenderEngine};
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};
struct Scratch(std::path::PathBuf);
impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let p = std::env::temp_dir().join(format!(
            "nle-e2e-{}-{}",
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
#[test]
fn real_probe_hardware_fallback_and_zero_tolerance_pts_seek() {
    let s = Scratch::new();
    let root = ProjectRoot::new(&s.0).unwrap();
    let ffmpeg = fixtures::tools();
    fixtures::generate_av(&ffmpeg, &root, "素材/采访.mp4");
    let probe = ffmpeg.probe(&root, "素材/采访.mp4").unwrap();
    assert!(probe["streams"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["codec"] == "h264"));
    assert!(probe["streams"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["codec"] == "aac"));
    let copy = ffmpeg.prepare(&root, "素材/采访.mp4", None).unwrap();
    assert_eq!(copy["encoder"], "copy");
    let proxy = ffmpeg.prepare(&root, "素材/采访.mp4", Some(32)).unwrap();
    assert!(root
        .resolve(proxy["relativePath"].as_str().unwrap())
        .unwrap()
        .exists());
    let hash = nle_media::hash_file(&root.resolve("素材/采访.mp4").unwrap()).unwrap();
    let engine = RenderEngine::new(root.clone(), ffmpeg.clone(), 1024 * 1024);
    let all = ffmpeg
        .run(
            &[
                "-i".into(),
                root.resolve("素材/采访.mp4").unwrap().into(),
                "-map".into(),
                "0:v:0".into(),
                "-vf".into(),
                "scale=64:36:flags=bitexact+accurate_rnd".into(),
                "-pix_fmt".into(),
                "rgba".into(),
                "-fps_mode".into(),
                "passthrough".into(),
                "-f".into(),
                "rawvideo".into(),
                "pipe:1".into(),
            ],
            None,
            64 * 36 * 4 * 30,
        )
        .unwrap();
    for (time, index) in [
        (0, 0),
        (1, 0),
        (33_333, 0),
        (33_334, 1),
        (100_000, 3),
        (999_999, 29),
        (33_334, 1),
    ] {
        let frame = engine
            .decode_frame("素材/采访.mp4", &hash, time, 64, 36)
            .unwrap();
        let bytes = 64 * 36 * 4;
        assert_eq!(
            frame.rgba.as_ref(),
            &all[index * bytes..(index + 1) * bytes],
            "seek {time}"
        );
    }
    let frame = fixtures::rgba_frames(64, 36, 1).remove(0);
    engine.write_png(&frame, "素材/图像.png").unwrap();
    let image = ffmpeg.probe(&root, "素材/图像.png").unwrap();
    assert_eq!(image["streams"][0]["codec"], "png");
    assert!(ffmpeg.peak_processes() <= 2);
    assert!(engine.cache_stats().bytes <= 1024 * 1024);
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(root.resolve("素材/采访.mp4").unwrap())
        .unwrap();
    use std::io::Write;
    file.write_all(b"changed").unwrap();
    assert_eq!(
        engine
            .decode_frame("素材/采访.mp4", &hash, 0, 64, 36)
            .unwrap_err()
            .code,
        "SOURCE_CHANGED"
    );
}
#[test]
fn transparent_cache_preview_frame_and_export_are_byte_identical() {
    let s = Scratch::new();
    let root = ProjectRoot::new(&s.0).unwrap();
    let ffmpeg = fixtures::tools();
    let mut p = fixtures::project(64, 36);
    let key = fixtures::mg_key(&p);
    let frames = fixtures::rgba_frames(64, 36, 30);
    let cached = nle_media::mg::bake_rgba(&root, &ffmpeg, key.clone(), frames.clone()).unwrap();
    assert_eq!(cached.encoded_codec, "ffv1");
    assert_eq!(cached.frame(&root, 7).unwrap().rgba, frames[7].rgba);
    let same = nle_media::mg::bake_rgba(&root, &ffmpeg, key.clone(), frames.clone()).unwrap();
    assert_eq!(same.key, cached.key);
    let mut bad = frames.clone();
    bad[0] = nle_media::Frame::new(64, 36, vec![0; 64 * 36 * 4]).unwrap();
    assert_eq!(
        nle_media::mg::bake_rgba(&root, &ffmpeg, key, bad)
            .unwrap_err()
            .code,
        "NONDETERMINISTIC_MG"
    );
    fixtures::add_mg(&mut p, &cached.determinants);
    let editor = nle_core::Editor::new(p).unwrap();
    let engine = RenderEngine::new(root.clone(), ffmpeg.clone(), 1024 * 1024);
    engine.bind_mg(
        "55555555-5555-4555-8555-555555555556".into(),
        cached.clone(),
    );
    let snapshot = engine.snapshot(editor.snapshot(), None).unwrap();
    let preview = engine.render_frame(&snapshot, 233_333).unwrap();
    assert_eq!(preview.rgba, frames[6].rgba);
    let export = engine
        .export_lossless(&snapshot, "exports/透明.mkv", 0, 1_000_000)
        .unwrap();
    assert_eq!(export["frameCount"], 30);
    let decoded = ffmpeg
        .run(
            &[
                "-i".into(),
                root.resolve("exports/透明.mkv").unwrap().into(),
                "-map".into(),
                "0:v:0".into(),
                "-pix_fmt".into(),
                "rgba".into(),
                "-fps_mode".into(),
                "passthrough".into(),
                "-f".into(),
                "rawvideo".into(),
                "pipe:1".into(),
            ],
            None,
            64 * 36 * 4 * 30,
        )
        .unwrap();
    for (i, frame) in decoded.chunks_exact(64 * 36 * 4).enumerate() {
        assert_eq!(frame, frames[i].rgba.as_ref(), "export frame {i}");
        assert_eq!(
            export["frameHashes"][i],
            format!("sha256:{}", nle_media::digest(frame))
        );
    }
    let sheet = engine
        .contact_sheet(&snapshot, &[0, 250_000, 500_000, 999_999], 2, "contact.png")
        .unwrap();
    assert_eq!(
        sheet["timesMicros"],
        json!(["0", "250000", "500000", "999999"])
    );
    let analysis = engine.analyze_composite(&snapshot, 250_000).unwrap();
    assert_eq!(analysis["subjectDetection"], "heuristic-not-semantic");
    let encoded_key = fixtures::mg_key(&fixtures::project(64, 36));
    let imported = nle_media::mg::bake_video(
        &root,
        &ffmpeg,
        encoded_key,
        cached.encoded_relative_path.as_str(),
    )
    .unwrap();
    assert_eq!(imported.frame_hashes, cached.frame_hashes);
}

#[test]
fn native_alpha_profile_roundtrip_preserves_corners_and_straight_edges() {
    let s = Scratch::new();
    let root = ProjectRoot::new(&s.0).unwrap();
    let ffmpeg = fixtures::tools();
    let mut key = fixtures::mg_key(&fixtures::project(64, 64));
    key.codec = "hevc-alpha".into();
    key.duration_micros = Some(next_nle_contracts::I64Micros::from_i64(100_000));
    let frames: Vec<_> = (0..3)
        .map(|i| {
            let mut rgba = Vec::new();
            for y in 0..64 {
                for x in 0..64 {
                    let alpha = if !(4..60).contains(&x) || !(4..60).contains(&y) {
                        0
                    } else if x < 10 || y < 10 {
                        128
                    } else {
                        255
                    };
                    rgba.extend([140, 80 + i * 5, 210, alpha]);
                }
            }
            nle_media::Frame::new(64, 64, rgba).unwrap()
        })
        .collect();
    let cache = nle_media::mg::bake_rgba(&root, &ffmpeg, key.clone(), frames.clone()).unwrap();
    let before = std::fs::metadata(root.resolve(&cache.encoded_relative_path).unwrap())
        .unwrap()
        .modified()
        .unwrap();
    let same = nle_media::mg::bake_rgba(&root, &ffmpeg, key, frames.clone()).unwrap();
    assert_eq!(same.key, cache.key);
    assert_eq!(
        before,
        std::fs::metadata(root.resolve(&same.encoded_relative_path).unwrap())
            .unwrap()
            .modified()
            .unwrap()
    );
    let mut args = vec![
        "-i".into(),
        root.resolve(&cache.encoded_relative_path).unwrap().into(),
    ];
    if cache.encoded_codec != "ffv1" {
        args.extend([
            "-vf".into(),
            "scale=in_color_matrix=bt709:in_range=tv:out_range=pc".into(),
        ]);
        assert_eq!(cache.codec_validation["status"], "pass");
    } else {
        assert!(!cache.fallbacks.is_empty());
    }
    args.extend([
        "-pix_fmt".into(),
        "rgba".into(),
        "-fps_mode".into(),
        "passthrough".into(),
        "-f".into(),
        "rawvideo".into(),
        "pipe:1".into(),
    ]);
    let bytes = ffmpeg.run(&args, None, 64 * 64 * 4 * 3).unwrap();
    assert_eq!(bytes.len(), 64 * 64 * 4 * 3);
    for (expected, decoded) in frames.iter().zip(bytes.chunks_exact(64 * 64 * 4)) {
        let actual = nle_media::Frame::new(64, 64, decoded.to_vec()).unwrap();
        let metric = nle_media::consistency::compare(expected, &actual, 8).unwrap();
        assert!(
            metric.rgb_mae <= 2.0 && metric.alpha_mae <= 1.0,
            "{metric:?}"
        );
        assert_eq!(
            metric.transparent_pixels,
            metric.transparent_pixels_preserved
        );
        assert!(metric.black_composite_mae <= 2.0 && metric.white_composite_mae <= 2.0);
    }
}

#[test]
fn pipelined_lossless_and_hardware_delivery_report_real_pts_pixel_and_audio_parity() {
    use nle_media::consistency::ParityRequest;
    use nle_media::export::{ExportProfile, ExportRequest};
    let s = Scratch::new();
    let root = ProjectRoot::new(&s.0).unwrap();
    let engine = nle_media::RenderEngine::new(root.clone(), fixtures::tools(), 1024);
    let mut project = fixtures::project(64, 64);
    let key = fixtures::mg_key(&project);
    fixtures::add_mg(&mut project, &key);
    let cache = nle_media::mg::bake_rgba(
        &root,
        &engine.ffmpeg,
        key,
        fixtures::rgba_frames(64, 64, 30),
    )
    .unwrap();
    engine.bind_mg("55555555-5555-4555-8555-555555555556".into(), cache);
    let snapshot = engine
        .snapshot(
            nle_core::Editor::new(project.clone()).unwrap().snapshot(),
            None,
        )
        .unwrap();
    let mut changed = project;
    changed["revision"] = 1.into();
    let next = engine
        .snapshot(nle_core::Editor::new(changed).unwrap().snapshot(), None)
        .unwrap();
    assert_ne!(snapshot.determinant, next.determinant);
    assert_eq!(snapshot.project["revision"], 0);
    for (profile, locator) in [
        (ExportProfile::Ffv1, "lossless.mkv"),
        (ExportProfile::H264, "delivery.mkv"),
    ] {
        let result = engine
            .export_profile(
                ExportRequest {
                    snapshot: &snapshot,
                    locator,
                    start_us: 0,
                    end_us: 1_000_000,
                    voice: &[],
                    profile,
                },
                |_, _, _| {},
            )
            .unwrap();
        assert_eq!(result["frameCount"], 30);
        assert_eq!(result["referenceSpoolBytes"], 0);
        assert_eq!(result["snapshotHash"], snapshot.determinant);
        let parity = engine
            .export_parity(ParityRequest {
                snapshot: &snapshot,
                locator,
                start_us: 0,
                times_us: &[0, 333334, 966667],
                profile,
                audio_end_us: Some(1_000_000),
            })
            .unwrap();
        assert_eq!(parity["frames"].as_array().unwrap().len(), 3);
        assert_eq!(parity["audio"]["sampleCountDeltaFrames"], 0);
        assert!(parity["audio"]["sampleOffsetFrames"].is_null());
        for sample in parity["frames"].as_array().unwrap() {
            assert_eq!(sample["ptsWithinContainerTick"], true);
            if profile == ExportProfile::Ffv1 {
                assert_eq!(sample["pixels"]["rgbMae"], 0.0);
                assert_eq!(sample["pixels"]["alphaMae"], 0.0);
                assert_eq!(sample["referenceHash"], sample["decodedHash"]);
            } else {
                assert!(sample["pixels"]["rgbMae"].as_f64().unwrap().is_finite());
            }
        }
        assert!(root
            .resolve(parity["relativePath"].as_str().unwrap())
            .unwrap()
            .is_file());
    }
}
