#![cfg(feature = "external-tools")]
use nle_media::{Ffmpeg, MediaConfig, ProjectRoot, RenderEngine};
struct Scratch(std::path::PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}
#[test]
fn matroska_video_keyframe_seek_preserves_every_audio_sample() {
    let path = std::env::temp_dir().join(format!("nle-audio-keyframe-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let scratch = Scratch(path);
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = Ffmpeg::discover(MediaConfig::default()).unwrap();
    let pcm = root.output("tone.f32").unwrap();
    let mkv = root.output("mux.mkv").unwrap();
    let run = |args: Vec<String>| {
        ffmpeg
            .run(
                &args.into_iter().map(Into::into).collect::<Vec<_>>(),
                None,
                128 * 1024 * 1024,
            )
            .unwrap()
    };
    run(vec![
        "-f".into(),
        "lavfi".into(),
        "-i".into(),
        "sine=frequency=997:duration=12:sample_rate=48000".into(),
        "-ac".into(),
        "2".into(),
        "-f".into(),
        "f32le".into(),
        pcm.to_str().unwrap().into(),
    ]);
    run(vec![
        "-f".into(),
        "lavfi".into(),
        "-i".into(),
        "color=c=black:s=16x16:r=10:d=12".into(),
        "-f".into(),
        "f32le".into(),
        "-ar".into(),
        "48000".into(),
        "-ac".into(),
        "2".into(),
        "-i".into(),
        pcm.to_str().unwrap().into(),
        "-c:v".into(),
        "ffv1".into(),
        "-pix_fmt".into(),
        "bgra".into(),
        "-c:a".into(),
        "pcm_f32le".into(),
        mkv.to_str().unwrap().into(),
    ]);
    let full: Vec<f32> = std::fs::read(pcm)
        .unwrap()
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
        .collect();
    let engine = RenderEngine::new(root.clone(), ffmpeg, 1024 * 1024);
    let seek = nle_media::audio::decode(
        &engine,
        "mux.mkv",
        &nle_media::hash_file(&mkv).unwrap(),
        9_600_000,
        1_000_000,
    )
    .unwrap();
    assert_eq!(seek.len(), 48000 * 2);
    assert_eq!(seek, &full[460800 * 2..508800 * 2]);

    // The EBML header, not the filename extension, selects output seek.
    let renamed = root.output("mux.audio").unwrap();
    std::fs::copy(&mkv, &renamed).unwrap();
    let renamed_seek = nle_media::audio::decode(
        &engine,
        "mux.audio",
        &nle_media::hash_file(&renamed).unwrap(),
        9_600_000,
        1_000_000,
    )
    .unwrap();
    assert_eq!(renamed_seek, seek);
}

#[test]
fn short_ebml_cue_sfx_ends_naturally_without_rejecting_a_longer_programme() {
    let path = std::env::temp_dir().join(format!("nle-audio-cue-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let scratch = Scratch(path);
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = Ffmpeg::discover(MediaConfig::default()).unwrap();
    let source = root.output("cue.mkv").unwrap();
    ffmpeg
        .run(
            &[
                "-f".into(),
                "lavfi".into(),
                "-i".into(),
                "sine=frequency=997:duration=1:sample_rate=48000".into(),
                "-ac".into(),
                "2".into(),
                "-c:a".into(),
                "pcm_f32le".into(),
                source.clone().into(),
            ],
            None,
            1024,
        )
        .unwrap();
    let mut project: serde_json::Value = serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project.valid.json"
    ))
    .unwrap();
    for key in [
        "tracks",
        "assets",
        "semanticAnchors",
        "cueToSfx",
        "variants",
    ] {
        project[key] = serde_json::json!([]);
    }
    project["canvases"] = serde_json::json!([project["canvases"][0].clone()]);
    project["canvases"][0]["width"] = 16.into();
    project["canvases"][0]["height"] = 16.into();
    project["assets"] = serde_json::json!([{"id":"99999999-9999-4999-8999-999999999999","kind":"audio","relativePath":"cue.mkv","contentHash":nle_media::hash_file(&source).unwrap()}]);
    let editor = nle_core::Editor::new(project).unwrap();
    let engine = RenderEngine::new(root, ffmpeg, 1024 * 1024);
    let mut snapshot = engine.snapshot(editor.snapshot(), None).unwrap();
    snapshot.cue_sfx=vec![serde_json::json!({"atMicros":"0","sfxAssetId":"99999999-9999-4999-8999-999999999999","gainDb":0})].into();
    let result = engine
        .export_lossless(&snapshot, "cue-programme.mkv", 0, 3_000_000)
        .unwrap();
    assert_eq!(result["audioPreparation"]["preparationCount"], 1);
    assert_eq!(result["audioPreparation"]["bytes"], 48000 * 8);
    let expected = nle_media::audio::mix_project(&engine, &snapshot, 0, 3_000_000, &[]).unwrap();
    let actual = nle_media::audio::decode(
        &engine,
        "cue-programme.mkv",
        &nle_media::hash_file(&engine.root.resolve("cue-programme.mkv").unwrap()).unwrap(),
        0,
        3_000_000,
    )
    .unwrap();
    assert_eq!(actual, expected);
}

#[test]
fn ebml_export_rejects_truncated_source_and_cleans_preparation() {
    let path = std::env::temp_dir().join(format!("nle-audio-short-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let scratch = Scratch(path);
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = Ffmpeg::discover(MediaConfig::default()).unwrap();
    let source = root.output("source.audio").unwrap();
    ffmpeg
        .run(
            &[
                "-n".into(),
                "-f".into(),
                "lavfi".into(),
                "-i".into(),
                "sine=frequency=997:duration=1:sample_rate=48000".into(),
                "-ac".into(),
                "2".into(),
                "-f".into(),
                "lavfi".into(),
                "-i".into(),
                "color=c=black:s=16x16:r=10:d=1".into(),
                "-c:v".into(),
                "ffv1".into(),
                "-pix_fmt".into(),
                "bgra".into(),
                "-c:a".into(),
                "pcm_f32le".into(),
                "-f".into(),
                "matroska".into(),
                source.to_str().unwrap().into(),
            ],
            None,
            1024,
        )
        .unwrap();
    let hash = nle_media::hash_file(&source).unwrap();
    let mut project: serde_json::Value = serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project.valid.json"
    ))
    .unwrap();
    for key in [
        "tracks",
        "assets",
        "semanticAnchors",
        "cueToSfx",
        "variants",
    ] {
        project[key] = serde_json::json!([]);
    }
    project["canvases"] = serde_json::json!([project["canvases"][0].clone()]);
    project["canvases"][0]["width"] = 16.into();
    project["canvases"][0]["height"] = 16.into();
    project["timebase"]["fps"] = serde_json::json!({"numerator":10,"denominator":1});
    project["assets"] = serde_json::json!([{"id":"99999999-9999-4999-8999-999999999999","kind":"audio","relativePath":"source.audio","contentHash":hash}]);
    project["tracks"] = serde_json::json!([{"id":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","kind":"audio","name":"Short source","muted":false,"locked":false,"clips":[{"type":"audio","id":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","name":"Too long","startMicros":"0","durationMicros":"2000000","sourceInMicros":"0","assetId":"99999999-9999-4999-8999-999999999999","gainDb":0,"pan":0}]}]);
    let editor = nle_core::Editor::new(project).unwrap();
    let engine = RenderEngine::new(root.clone(), ffmpeg, 1024 * 1024);
    let snapshot = engine.snapshot(editor.snapshot(), None).unwrap();
    let error = engine
        .export_lossless(&snapshot, "short.mkv", 0, 2_000_000)
        .unwrap_err();
    assert_eq!(error.code, "INVALID_PCM");
    assert!(!root.path().join("short.mkv").exists());
    assert_eq!(
        std::fs::read_dir(root.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(".tmp-"))
            .count(),
        0,
        "failed preparation must remove partial PCM and staging paths"
    );
}
