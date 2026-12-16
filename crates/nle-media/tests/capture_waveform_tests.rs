//! M4 Sprint 2A — opt-in capture contact sheet waveform strip (`nle-media`).
//!
//! The default capture path must stay byte-identical: `waveform` is omitted
//! from every serialized option while false, so `captureHash`, PNG bytes and
//! sheet dimensions are unchanged. Enabling it appends a 40 px waveform strip
//! and window evidence, and the receipt validator accepts the new block.
#![cfg(all(feature = "external-tools", target_os = "macos"))]

use next_nle_contracts::I64Micros;
use nle_media::capture::CaptureOptions;
use nle_media::{Ffmpeg, Frame, MediaConfig, ProjectRoot, RenderEngine};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MG_CLIP_ID: &str = "55555555-5555-4555-8555-555555555556";

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nle-capture-waveform-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn tools() -> Ffmpeg {
    let config = MediaConfig {
        ffmpeg: std::env::var_os("NLE_FFMPEG").map(Into::into),
        ffprobe: std::env::var_os("NLE_FFPROBE").map(Into::into),
        ..MediaConfig::default()
    };
    Ffmpeg::discover(config).expect("external-tools gate requires configured FFmpeg")
}

fn project(width: u32, height: u32) -> Value {
    let mut p: Value = serde_json::from_str(include_str!(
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
        p[key] = json!([]);
    }
    p["canvases"] = json!([p["canvases"][0].clone()]);
    p["canvases"][0]["width"] = width.into();
    p["canvases"][0]["height"] = height.into();
    p["timebase"]["fps"] = json!({"numerator":30,"denominator":1});
    p
}

fn mg_key(p: &Value) -> nle_media::mg::MgKey {
    nle_media::mg::MgKey {
        shot_id: "kinetic-hook-card".into(),
        source_hash: format!(
            "sha256:{}",
            nle_media::digest(b"deterministic-test-runtime-v1")
        ),
        props: json!({"headline":"UTF-8 合成测试","accent":"#5B8CFF"}),
        viewport: p["canvases"][0].clone(),
        seed: 42,
        handoff_in: json!({"focusX":0.5,"focusY":0.4,"momentum":0.65}),
        handoff_out: json!({"focusX":0.6,"focusY":0.4,"momentum":0.5}),
        codec: "lossless".into(),
        fps: p["timebase"]["fps"].clone(),
        duration_micros: Some(I64Micros::from_i64(1_000_000)),
        overrides: None,
        web_scene: None,
    }
}

fn add_mg(p: &mut Value, key: &nle_media::mg::MgKey) {
    p["tracks"] = json!([{"id":"44444444-4444-4444-8444-444444444445","kind":"mg","name":"MG","muted":false,"locked":false,"clips":[{"type":"mg","id":"55555555-5555-4555-8555-555555555556","name":"MG cache fixture","startMicros":"0","durationMicros":"1000000","shotId":key.shot_id,"seed":key.seed,"props":key.props,"handoff":key.handoff_in}]}]);
}

fn rgba_frames(width: u32, height: u32, count: u32) -> Vec<Frame> {
    (0..count)
        .map(|frame| rgba_at(width, height, frame))
        .collect()
}

fn rgba_at(width: u32, height: u32, frame: u32) -> Frame {
    let mut pixels = vec![0; (width * height * 4) as usize];
    for y in 0..height {
        for x in 0..width {
            let i = ((y * width + x) * 4) as usize;
            pixels[i..i + 4].copy_from_slice(&[
                ((x + frame * 3) % 256) as u8,
                ((y * 2 + frame) % 256) as u8,
                ((x + y + frame * 7) % 256) as u8,
                if (x + frame) % 7 == 0 { 64 } else { 255 },
            ]);
        }
    }
    Frame::new(width, height, pixels).unwrap()
}

fn real_tools() -> Ffmpeg {
    let ffmpeg = tools();
    let version = ffmpeg.run(&["-version".into()], None, 64 * 1024).unwrap();
    assert!(String::from_utf8(version)
        .unwrap()
        .starts_with("ffmpeg version"));
    ffmpeg
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AudioKind {
    None,
    /// 0.5 s of a 440 Hz sine inside a 1 s window.
    Tone,
    /// A full 1 s of digital silence.
    Silence,
}

fn generate_wav(ffmpeg: &Ffmpeg, path: &Path, source: &str) {
    ffmpeg
        .run(
            &[
                "-n".into(),
                "-f".into(),
                "lavfi".into(),
                "-i".into(),
                source.into(),
                "-t".into(),
                "1".into(),
                "-c:a".into(),
                "pcm_s16le".into(),
                path.into(),
            ],
            None,
            1024,
        )
        .unwrap();
}

fn fixture(scratch: &Scratch, audio: AudioKind) -> (RenderEngine, nle_media::RenderSnapshot) {
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = real_tools();
    let engine = RenderEngine::new(root.clone(), ffmpeg.clone(), 1024 * 1024);
    let mut project = project(64, 36);
    project["timebase"]["fps"] = json!({"numerator": 30, "denominator": 1});
    let mut key = mg_key(&project);
    key.shot_id = "waveform-mg".into();
    key.codec = "ffv1".into();
    key.duration_micros = Some(I64Micros::from_i64(1_000_000));
    let frames = rgba_frames(64, 36, 30);
    let cache = nle_media::mg::bake_rgba(&root, &ffmpeg, key.clone(), frames).unwrap();
    add_mg(&mut project, &key);
    engine.bind_mg(MG_CLIP_ID.to_owned(), cache);
    if audio != AudioKind::None {
        let locator = "media/waveform-audio.wav";
        let path = root.output(locator).unwrap();
        match audio {
            AudioKind::Tone => generate_wav(&ffmpeg, &path, "sine=frequency=440:sample_rate=48000"),
            AudioKind::Silence => generate_wav(&ffmpeg, &path, "anullsrc=r=48000:cl=stereo"),
            AudioKind::None => unreachable!(),
        }
        let content_hash = nle_media::hash_file(&path).unwrap();
        project["assets"] = json!([{
            "id": "33333333-3333-4333-8333-333333333334",
            "kind": "audio",
            "relativePath": locator,
            "contentHash": content_hash
        }]);
        let duration = match audio {
            AudioKind::Tone => "500000",
            _ => "1000000",
        };
        let mut tracks = project["tracks"].as_array().unwrap().clone();
        tracks.push(json!({
            "id": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
            "kind": "audio",
            "name": "Tone",
            "muted": false,
            "locked": false,
            "clips": [{
                "type": "audio",
                "id": "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
                "name": "Waveform source",
                "startMicros": "0",
                "durationMicros": duration,
                "sourceInMicros": "0",
                "assetId": "33333333-3333-4333-8333-333333333334",
                "gainDb": 0
            }]
        }));
        project["tracks"] = Value::Array(tracks);
    }
    let snapshot = engine
        .snapshot(nle_core::Editor::new(project).unwrap().snapshot(), None)
        .unwrap();
    (engine, snapshot)
}

fn window_options(waveform: Option<bool>) -> Value {
    let mut value = json!({
        "startMicros": "0",
        "endMicros": "1000000",
        "timesMicros": ["0", "500000"],
        "columns": 2,
        "thumbnailWidth": 96
    });
    if let Some(flag) = waveform {
        value["waveform"] = json!(flag);
    }
    value
}

/// Decode one PNG through the real FFmpeg into straight RGBA bytes.
fn decode_rgba(ffmpeg: &Ffmpeg, path: &Path, width: u32, height: u32) -> Vec<u8> {
    let pixels = ffmpeg
        .run(
            &[
                "-i".into(),
                path.as_os_str().to_owned(),
                "-f".into(),
                "rawvideo".into(),
                "-pix_fmt".into(),
                "rgba".into(),
                "pipe:1".into(),
            ],
            None,
            32 * 1024 * 1024,
        )
        .unwrap();
    assert_eq!(pixels.len(), (width * height * 4) as usize);
    pixels
}

fn sheet_size(ffmpeg: &Ffmpeg, root: &ProjectRoot, sheet: &Value) -> (u32, u32) {
    let probe = ffmpeg.probe(root, sheet["path"].as_str().unwrap()).unwrap();
    let video = probe["streams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|stream| stream["kind"] == "video")
        .unwrap();
    (
        video["width"].as_u64().unwrap() as u32,
        video["height"].as_u64().unwrap() as u32,
    )
}

fn pixel(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let offset = ((y * width + x) * 4) as usize;
    pixels[offset..offset + 4].try_into().unwrap()
}

#[test]
fn waveform_is_omitted_from_wire_options_and_keeps_the_default_capture_identity() {
    let scratch = Scratch::new();
    let (engine, snapshot) = fixture(&scratch, AudioKind::None);
    let default_wire = serde_json::to_value(CaptureOptions::defaults()).unwrap();
    assert!(default_wire.get("waveform").is_none());
    let omitted: CaptureOptions = serde_json::from_value(window_options(None)).unwrap();
    let explicit: CaptureOptions = serde_json::from_value(window_options(Some(false))).unwrap();
    assert!(!omitted.waveform);
    assert!(!explicit.waveform);
    assert_eq!(
        serde_json::to_value(&omitted).unwrap(),
        serde_json::to_value(&explicit).unwrap()
    );

    let first = engine.capture_window(&snapshot, &omitted).unwrap();
    let second = engine.capture_window(&snapshot, &explicit).unwrap();
    assert_eq!(first["cacheHit"], false);
    assert_eq!(second["cacheHit"], true);
    assert_eq!(first["captureHash"], second["captureHash"]);
    assert!(first["motionWindows"][0].get("waveform").is_none());
    assert_eq!(second["motionWindows"][0].get("waveform"), None);

    // Sheet dimensions and PNG bytes are the historical no-waveform layout.
    let (width, height) = sheet_size(&real_tools(), &engine.root, &first["contactSheets"][0]);
    assert_eq!((width, height), (192, 74));

    // Explicit waveform:true is a different option set and a different capture key.
    let enabled: CaptureOptions = serde_json::from_value(window_options(Some(true))).unwrap();
    assert!(serde_json::to_value(&enabled).unwrap()["waveform"] == json!(true));
    let with_waveform = engine.capture_window(&snapshot, &enabled).unwrap();
    assert_ne!(first["captureHash"], with_waveform["captureHash"]);
}

#[test]
fn waveform_strip_draws_audio_bars_ticks_labels_and_receipt_evidence() {
    let scratch = Scratch::new();
    let ffmpeg = real_tools();
    let (engine, snapshot) = fixture(&scratch, AudioKind::Tone);
    let options: CaptureOptions = serde_json::from_value(window_options(Some(true))).unwrap();
    let captured = engine.capture_window(&snapshot, &options).unwrap();
    assert_eq!(captured["cacheHit"], false);
    let window = &captured["motionWindows"][0];
    let sheet = &captured["contactSheets"][0];
    let waveform = &window["waveform"];

    assert_eq!(waveform["sheetPath"], window["contactSheetPath"]);
    assert_eq!(waveform["sheetPath"], sheet["path"]);
    assert_eq!(waveform["sheetSha256"], sheet["sha256"]);
    assert_eq!(waveform["startTimeMicros"], "0");
    assert_eq!(waveform["endTimeMicros"], "1000000");
    assert_eq!(waveform["heightPx"], 40);
    assert_eq!(waveform["hasAudio"], true);
    assert_eq!(waveform["silence"], false);
    assert_eq!(waveform["sampleCount"], 48000);
    let peak = waveform["peak"].as_f64().unwrap();
    assert!(peak > 0.05 && peak <= 1.5, "unexpected decoded peak {peak}");

    // Sheet grew by the 40 px waveform strip.
    let (width, height) = sheet_size(&ffmpeg, &engine.root, sheet);
    assert_eq!((width, height), (192, 114));
    let path = engine
        .root
        .resolve(sheet["path"].as_str().unwrap())
        .unwrap();
    assert_eq!(nle_media::hash_file(&path).unwrap(), sheet["sha256"]);
    let pixels = decode_rgba(&ffmpeg, &path, width, height);

    // Strip geometry: top = 74, plot rows 74..=99, center row 87, labels at 102.
    let strip_top = 74_u32;
    let center = strip_top + 13;
    let bar = [95, 168, 255, 255];
    let baseline = [92, 104, 122, 255];
    let tick = [214, 222, 234, 255];
    let label = [232, 238, 245, 255];

    // Tick lines mark the two sampled times (0 us -> x=0, 500000 us -> x=95).
    assert_eq!(pixel(&pixels, width, 0, strip_top), tick);
    assert_eq!(pixel(&pixels, width, 95, strip_top), tick);

    // Sounding half: every bar column covers the center line.
    for x in 1..95 {
        assert_eq!(
            pixel(&pixels, width, x, center),
            bar,
            "sounding column {x} must carry waveform bars"
        );
    }
    // Silent half: only the baseline, never bars.
    for x in 97..width {
        for y in strip_top..strip_top + 26 {
            assert_ne!(
                pixel(&pixels, width, x, y),
                bar,
                "silent column {x} must not draw bars"
            );
        }
        assert_eq!(pixel(&pixels, width, x, center), baseline);
    }
    // Start and end labels are drawn on the left and right of the label row.
    let label_row = strip_top + 30;
    assert!(
        (0..40).any(|x| pixel(&pixels, width, x, label_row) == label),
        "window start label missing"
    );
    assert!(
        (width - 80..width).any(|x| pixel(&pixels, width, x, label_row) == label),
        "window end label missing"
    );
    // The strip is not a single flat color.
    let mut colors = std::collections::BTreeSet::new();
    for y in strip_top..height {
        for x in 0..width {
            colors.insert(pixel(&pixels, width, x, y));
        }
    }
    assert!(
        colors.len() > 3,
        "waveform strip must contain real graphics"
    );

    // Cached repeat validates the waveform evidence block through the receipt.
    let repeat = engine.capture_window(&snapshot, &options).unwrap();
    assert_eq!(repeat["cacheHit"], true);
    let mut expected = captured.clone();
    expected["cacheHit"] = json!(true);
    assert_eq!(repeat, expected);
}

#[test]
fn waveform_marks_missing_and_silent_audio_distinctly() {
    let scratch = Scratch::new();
    let ffmpeg = real_tools();

    // No audio clip at all: explicit silence without pretending there is audio.
    let (engine, snapshot) = fixture(&scratch, AudioKind::None);
    let options: CaptureOptions = serde_json::from_value(window_options(Some(true))).unwrap();
    let captured = engine.capture_window(&snapshot, &options).unwrap();
    let window = &captured["motionWindows"][0];
    assert_eq!(window["waveform"]["hasAudio"], false);
    assert_eq!(window["waveform"]["silence"], true);
    assert_eq!(window["waveform"]["peak"], 0.0);
    assert_eq!(window["waveform"]["sampleCount"], 0);
    let sheet = &captured["contactSheets"][0];
    let (width, height) = sheet_size(&ffmpeg, &engine.root, sheet);
    assert_eq!((width, height), (192, 114));
    let path = engine
        .root
        .resolve(sheet["path"].as_str().unwrap())
        .unwrap();
    let pixels = decode_rgba(&ffmpeg, &path, width, height);
    let bar = [95, 168, 255, 255];
    for y in 74..100 {
        for x in 0..width {
            assert_ne!(pixel(&pixels, width, x, y), bar, "no bars without audio");
        }
    }
    // Baseline and ticks still render.
    assert_eq!(pixel(&pixels, width, 50, 87), [92, 104, 122, 255]);
    assert_eq!(pixel(&pixels, width, 95, 74), [214, 222, 234, 255]);

    // A muted-sounding clip still reports hasAudio:true but silence:true.
    let silent_scratch = Scratch::new();
    let (engine, snapshot) = fixture(&silent_scratch, AudioKind::Silence);
    let captured = engine.capture_window(&snapshot, &options).unwrap();
    let window = &captured["motionWindows"][0];
    assert_eq!(window["waveform"]["hasAudio"], true);
    assert_eq!(window["waveform"]["silence"], true);
    assert_eq!(window["waveform"]["peak"], 0.0);
    assert_eq!(window["waveform"]["sampleCount"], 48000);
}
