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
