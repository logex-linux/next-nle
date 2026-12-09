#![cfg(feature = "external-tools")]
use nle_media::{Ffmpeg, MediaConfig, ProjectRoot, RenderEngine};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::time::Instant;

struct Scratch(std::path::PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        if std::env::var_os("NLE_KEEP_LONG_EXPORT").is_some() {
            eprintln!("Kept long-export fixture: {}", self.0.display());
        } else {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }
}
#[test]
fn ten_minute_plus_export_keeps_audio_pts_and_bounded_receipts() {
    let path = std::env::temp_dir().join(format!("nle-long-export-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let scratch = Scratch(path);
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = Ffmpeg::discover(MediaConfig::default()).unwrap();
    ffmpeg
        .run(
            &[
                "-n".into(),
                "-f".into(),
                "lavfi".into(),
                "-i".into(),
                "sine=frequency=997:duration=601:sample_rate=48000".into(),
                "-ac".into(),
                "2".into(),
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                "96k".into(),
                root.output("tone.m4a").unwrap().into(),
            ],
            None,
            1024,
        )
        .unwrap();
    let hash = nle_media::hash_file(&root.resolve("tone.m4a").unwrap()).unwrap();
    let mut project: Value = serde_json::from_str(include_str!(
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
        project[key] = json!([]);
    }
    project["canvases"] = json!([project["canvases"][0].clone()]);
    project["canvases"][0]["width"] = 16.into();
    project["canvases"][0]["height"] = 16.into();
    project["timebase"]["fps"] = json!({"numerator":10,"denominator":1});
    project["assets"] = json!([{"id":"99999999-9999-4999-8999-999999999999","kind":"audio","relativePath":"tone.m4a","contentHash":hash}]);
    project["tracks"] = json!([{"id":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","kind":"audio","name":"Long tone","muted":false,"locked":false,"clips":[{"type":"audio","id":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","name":"Tone","startMicros":"0","durationMicros":"601000000","sourceInMicros":"0","assetId":"99999999-9999-4999-8999-999999999999","gainDb":0,"pan":0}]}]);
    let editor = nle_core::Editor::new(project.clone()).unwrap();
    let engine = RenderEngine::new(root.clone(), ffmpeg.clone(), 1024 * 1024);
    let snapshot = engine.snapshot(editor.snapshot(), None).unwrap();
    let started = Instant::now();
    let result = engine
        .export_lossless(&snapshot, "long.mkv", 0, 601_000_000)
        .expect("601-second programmes must be exportable without full PCM/frame-hash retention");
    assert_eq!(result["frameCount"], 6010);
    assert_eq!(result["mixedPcmBytes"], 601u64 * 48_000 * 8);
    assert!(
        !root.path().join(".analysis").exists(),
        "direct export chunks must not create a persistent PCM cache"
    );
    let expected_seam = ffmpeg
        .run(
            &[
                "-i".into(),
                root.resolve("tone.m4a").unwrap().into(),
                "-ss".into(),
                "29".into(),
                "-t".into(),
                "2".into(),
                "-ac".into(),
                "2".into(),
                "-ar".into(),
                "48000".into(),
                "-f".into(),
                "f32le".into(),
                "pipe:1".into(),
            ],
            None,
            2 * 48_000 * 8,
        )
        .unwrap();
    let read_seam = |locator: &str| {
        nle_media::audio::decode(
            &engine,
            locator,
            &nle_media::hash_file(&root.resolve(locator).unwrap()).unwrap(),
            29_000_000,
            2_000_000,
        )
        .unwrap()
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>()
    };
    assert_eq!(expected_seam.len(), 2 * 48_000 * 8);
    assert!(
        read_seam("long.mkv") == expected_seam,
        "AAC export introduced a sample discontinuity at the 30 s seam"
    );
    let timing = ffmpeg.video_timing(&root, "long.mkv").unwrap();
    assert_eq!(timing.pts.len(), 6010);
    assert_eq!(timing.pts.last(), Some(&600_900_000));
    assert_eq!(result["producerFrameLimit"], 1);
    assert_eq!(result["referenceSpoolBytes"], 0);
    assert_eq!(result["frameHashes"].as_array().unwrap().len(), 4096);
    assert_eq!(result["frameHashesComplete"], false);
    assert_eq!(result["audioChunkMicros"], 30_000_000);
    assert_eq!(result["audioPreparation"]["preparationCount"], 0);
    assert_eq!(result["audioPreparation"]["preparedChunkReads"], 0);
    assert_eq!(result["audioPreparation"]["directSourceDecodes"], 21);

    let mut expected_sequence = Sha256::new();
    let mut expected_prefix = Vec::with_capacity(4096);
    for index in 0..6010u64 {
        let frame = engine
            .render_frame(
                &snapshot,
                nle_media::export::frame_time(0, index, &snapshot.project["timebase"]["fps"])
                    .unwrap(),
            )
            .unwrap();
        let hash = frame.hash();
        expected_sequence.update(hash.as_bytes());
        if index < 4096 {
            expected_prefix.push(json!(hash));
        }
    }
    assert_eq!(result["frameHashes"], json!(expected_prefix));
    let expected_sequence = format!(
        "sha256:{}",
        expected_sequence
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    assert_eq!(result["referenceFrameHashSequence"], expected_sequence);
    let parity = engine
        .export_parity(nle_media::consistency::ParityRequest {
            snapshot: &snapshot,
            locator: "long.mkv",
            start_us: 0,
            times_us: &[600_000_000, 600_900_000],
            profile: nle_media::export::ExportProfile::Ffv1,
            audio_end_us: None,
        })
        .unwrap();
    let reference =
        nle_media::audio::mix_project(&engine, &snapshot, 600_000_000, 601_000_000, &[]).unwrap();
    let decoded = nle_media::audio::decode(
        &engine,
        "long.mkv",
        &nle_media::hash_file(&root.resolve("long.mkv").unwrap()).unwrap(),
        600_000_000,
        1_000_000,
    )
    .unwrap();
    let audio = nle_media::consistency::audio_alignment(&reference, &decoded);

    let long_hash = nle_media::hash_file(&root.resolve("long.mkv").unwrap()).unwrap();
    let mut ebml_project = project.clone();
    ebml_project["assets"][0]["relativePath"] = "long.mkv".into();
    ebml_project["assets"][0]["contentHash"] = long_hash.into();
    let ebml_editor = nle_core::Editor::new(ebml_project.clone()).unwrap();
    let ebml_snapshot = engine.snapshot(ebml_editor.snapshot(), None).unwrap();
    let ebml_started = Instant::now();
    let ebml_result = engine
        .export_lossless(&ebml_snapshot, "ebml-audio-source.mkv", 0, 601_000_000)
        .expect("601-second EBML audio source must use one prepared window");
    assert_eq!(ebml_result["frameCount"], 6010);
    let ebml_timing = ffmpeg.video_timing(&root, "ebml-audio-source.mkv").unwrap();
    assert_eq!(ebml_timing.pts.len(), 6010);
    assert_eq!(ebml_timing.pts.last(), Some(&600_900_000));
    let preparation = &ebml_result["audioPreparation"];
    assert_eq!(preparation["preparationCount"], 1);
    assert_eq!(preparation["bytes"], 601u64 * 48_000 * 8);
    assert_eq!(preparation["diskLimitBytes"], 8u64 * 1024 * 1024 * 1024);
    assert_eq!(preparation["seekPolicy"]["ebml"], "output-seek-once");
    assert_eq!(preparation["seekPolicy"]["nonEbml"], "input-seek");
    assert_eq!(preparation["preparedChunkReads"], 21);
    assert_eq!(preparation["pcmBytesRead"], 601u64 * 48_000 * 8);
    assert_eq!(preparation["directSourceDecodes"], 0);
    assert_eq!(
        std::fs::read_dir(root.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(".tmp-"))
            .count(),
        0,
        "successful export must remove all temporary PCM/staging paths"
    );
    let ebml_parity = engine
        .export_parity(nle_media::consistency::ParityRequest {
            snapshot: &ebml_snapshot,
            locator: "ebml-audio-source.mkv",
            start_us: 0,
            times_us: &[600_000_000, 600_900_000],
            profile: nle_media::export::ExportProfile::Ffv1,
            audio_end_us: None,
        })
        .unwrap();
    let ebml_reference =
        nle_media::audio::mix_project(&engine, &ebml_snapshot, 600_000_000, 601_000_000, &[])
            .unwrap();
    let ebml_decoded = nle_media::audio::decode(
        &engine,
        "ebml-audio-source.mkv",
        &nle_media::hash_file(&root.resolve("ebml-audio-source.mkv").unwrap()).unwrap(),
        600_000_000,
        1_000_000,
    )
    .unwrap();
    let ebml_audio = nle_media::consistency::audio_alignment(&ebml_reference, &ebml_decoded);
    assert!(
        read_seam("ebml-audio-source.mkv") == expected_seam,
        "EBML export introduced a sample discontinuity at the 30 s seam"
    );
    for receipt in [&parity, &ebml_parity] {
        let frames = receipt["frames"].as_array().unwrap();
        assert_eq!(frames.len(), 2);
        for frame in frames {
            assert_eq!(frame["referenceHash"], frame["decodedHash"]);
            assert_eq!(frame["ptsWithinContainerTick"], true);
        }
    }
    let clip = &mut ebml_project["tracks"][0]["clips"][0];
    clip["startMicros"] = json!("911");
    clip["durationMicros"] = json!("31000101");
    clip["sourceInMicros"] = json!("9600007");
    let fractional = nle_core::Editor::new(ebml_project).unwrap();
    let fractional = engine.snapshot(fractional.snapshot(), None).unwrap();
    let end = 31_001_012;
    let reference = nle_media::audio::mix_project(&engine, &fractional, 0, end, &[]).unwrap();
    let receipt = engine
        .export_lossless(&fractional, "fractional.mkv", 0, end)
        .unwrap();
    assert_eq!(receipt["audioPreparation"]["preparedChunkReads"], 2);
    let actual = nle_media::audio::decode(
        &engine,
        "fractional.mkv",
        &nle_media::hash_file(&root.resolve("fractional.mkv").unwrap()).unwrap(),
        0,
        end,
    )
    .unwrap();
    assert!(
        reference == actual,
        "fractional EBML clip timing must be invariant to audio chunking"
    );

    let evidence = json!({"durationMicros":"601000000","canvas":[16,16],"fps":10,"seconds":started.elapsed().as_secs_f64(),"export":result,"decodedFrameCount":timing.pts.len(),"lastPtsMicros":timing.pts.last(),"tailAudio":audio,"parity":parity,"referenceFrameHashCount":6010,"retainedFrameHashCount":4096,"referenceFrameHashSequence":expected_sequence,"ebmlSeconds":ebml_started.elapsed().as_secs_f64(),"ebmlExport":ebml_result,"ebmlDecodedFrameCount":ebml_timing.pts.len(),"ebmlLastPtsMicros":ebml_timing.pts.last(),"ebmlTailAudio":ebml_audio,"ebmlParity":ebml_parity,"scope":"real small-canvas10min+ export and EBML-audio-source proof, not10min1080p performance certification"});
    if let Some(output) = std::env::var_os("NLE_LONG_EXPORT_EVIDENCE") {
        std::fs::write(output, serde_json::to_vec_pretty(&evidence).unwrap()).unwrap();
    }
    assert!(
        nle_media::consistency::audio_parity_passes(&audio),
        "{audio}"
    );
    assert!(
        nle_media::consistency::audio_parity_passes(&ebml_audio),
        "{ebml_audio}"
    );
}
