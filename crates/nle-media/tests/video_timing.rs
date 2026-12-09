#![cfg(feature = "external-tools")]

use nle_media::ffmpeg::VideoTiming;
use nle_media::{Ffmpeg, MediaConfig, ProjectRoot};
use serde_json::json;
use std::fs::{self, FileTimes};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nle-video-timing-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn real_ffmpeg_without_ffprobe() -> Ffmpeg {
    let mut ffmpeg = Ffmpeg::discover(MediaConfig {
        ffmpeg: std::env::var_os("NLE_FFMPEG").map(Into::into),
        ..MediaConfig::default()
    })
    .expect("external-tools video timing test requires real FFmpeg");
    ffmpeg.ffprobe = None;
    let version = ffmpeg.run(&["-version".into()], None, 64 * 1024).unwrap();
    assert!(String::from_utf8(version)
        .unwrap()
        .starts_with("ffmpeg version"));
    ffmpeg
}

fn rgb_frames() -> Vec<u8> {
    let mut frames = Vec::with_capacity(16 * 16 * 3 * 4);
    for frame in 0..4_u8 {
        for _ in 0..16 * 16 {
            frames.extend_from_slice(&[frame * 50, 20, 200]);
        }
    }
    frames
}

fn generate_video(ffmpeg: &Ffmpeg, root: &ProjectRoot, locator: &str, mp4: bool) {
    let output = root.output(locator).unwrap();
    let mut args = vec![
        "-n".into(),
        "-protocol_whitelist".into(),
        "file,pipe".into(),
        "-f".into(),
        "rawvideo".into(),
        "-pixel_format".into(),
        "rgb24".into(),
        "-video_size".into(),
        "16x16".into(),
        "-framerate".into(),
        "30".into(),
        "-i".into(),
        "pipe:0".into(),
        "-frames:v".into(),
        "4".into(),
        "-threads".into(),
        "1".into(),
    ];
    if mp4 {
        args.extend(
            [
                "-c:v".into(),
                "libx264".into(),
                "-preset".into(),
                "ultrafast".into(),
                "-bf".into(),
                "0".into(),
                "-g".into(),
                "1".into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
                "-video_track_timescale".into(),
                "90000".into(),
            ]
            .into_iter()
            .chain(["-movflags".into(), "+faststart".into()]),
        );
    } else {
        args.extend([
            "-c:v".into(),
            "ffv1".into(),
            "-pix_fmt".into(),
            "yuv420p".into(),
        ]);
    }
    args.push(output.as_os_str().to_owned());
    ffmpeg.run(&args, Some(rgb_frames()), 1024 * 1024).unwrap();
}

fn only_timing_cache(root: &ProjectRoot) -> PathBuf {
    let mut paths: Vec<_> = fs::read_dir(root.resolve(".analysis").unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".timing.json"))
        })
        .collect();
    assert_eq!(paths.len(), 1, "expected one video timing cache entry");
    paths.pop().unwrap()
}

#[test]
fn exact_container_timebases_preserve_ceil_pts_and_timestamps_compatibility() {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = real_ffmpeg_without_ffprobe();
    generate_video(&ffmpeg, &root, "fixtures/mkv-1000.mkv", false);
    generate_video(&ffmpeg, &root, "fixtures/mp4-90000.mp4", true);

    let mkv_pts = ffmpeg.timestamps(&root, "fixtures/mkv-1000.mkv").unwrap();
    let mkv = ffmpeg.video_timing(&root, "fixtures/mkv-1000.mkv").unwrap();
    assert_eq!(
        (mkv.timebase_numerator, mkv.timebase_denominator),
        (1, 1000)
    );
    assert_eq!(mkv.pts, vec![0, 33_000, 67_000, 100_000]);
    assert_eq!(mkv_pts, mkv.pts);

    let mp4 = ffmpeg
        .video_timing(&root, "fixtures/mp4-90000.mp4")
        .unwrap();
    assert_eq!(mp4.timebase_numerator, 1);
    assert!(mp4.timebase_denominator > 1000);
    assert_eq!(mp4.timebase_denominator, 90_000);
    assert_eq!(mp4.pts, vec![0, 33_334, 66_667, 100_000]);
    assert_eq!(
        ffmpeg.timestamps(&root, "fixtures/mp4-90000.mp4").unwrap(),
        mp4.pts
    );
}

#[test]
fn timing_cache_is_reused_without_rewrite_and_strictly_validated() {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = real_ffmpeg_without_ffprobe();
    generate_video(&ffmpeg, &root, "fixtures/mp4-90000.mp4", true);

    let timing: VideoTiming = ffmpeg
        .video_timing(&root, "fixtures/mp4-90000.mp4")
        .unwrap();
    let cache_path = only_timing_cache(&root);
    let cache_bytes = fs::read(&cache_path).unwrap();
    let cached: serde_json::Value = serde_json::from_slice(&cache_bytes).unwrap();
    assert_eq!(cached.as_object().unwrap().len(), 3);
    assert_eq!(cached["timebase_numerator"], 1);
    assert_eq!(cached["timebase_denominator"], 90_000);

    let old_mtime = UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    fs::OpenOptions::new()
        .write(true)
        .open(&cache_path)
        .unwrap()
        .set_times(FileTimes::new().set_modified(old_mtime))
        .unwrap();
    let mut cache_only = ffmpeg.clone();
    cache_only.executable = "/__nle_missing_ffmpeg_for_cache_test__".into();
    assert_eq!(
        cache_only
            .video_timing(&root, "fixtures/mp4-90000.mp4")
            .unwrap(),
        timing
    );
    assert_eq!(
        cache_only
            .timestamps(&root, "fixtures/mp4-90000.mp4")
            .unwrap(),
        timing.pts
    );
    assert_eq!(fs::read(&cache_path).unwrap(), cache_bytes);
    assert_eq!(
        fs::metadata(&cache_path).unwrap().modified().unwrap(),
        old_mtime
    );

    for invalid in [
        json!({"pts": timing.pts, "timebase_numerator": 1}),
        json!({
            "pts": timing.pts,
            "timebase_numerator": 1,
            "timebase_denominator": 90_000,
            "unexpected": true
        }),
        json!({
            "pts": timing.pts,
            "timebase_numerator": 1,
            "timebase_denominator": 0
        }),
        json!({
            "pts": [0, 0],
            "timebase_numerator": 1,
            "timebase_denominator": 90_000
        }),
    ] {
        let invalid_bytes = serde_json::to_vec(&invalid).unwrap();
        fs::write(&cache_path, &invalid_bytes).unwrap();
        assert!(ffmpeg
            .video_timing(&root, "fixtures/mp4-90000.mp4")
            .is_err());
        assert_eq!(fs::read(&cache_path).unwrap(), invalid_bytes);
    }
}
