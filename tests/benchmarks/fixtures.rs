use nle_media::{Ffmpeg, Frame, MediaConfig, ProjectRoot};
use serde_json::{json, Value};
pub fn project(width: u32, height: u32) -> Value {
    let mut p: Value = serde_json::from_str(include_str!(
        "../../packages/contracts/fixtures/project.valid.json"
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
pub fn tools() -> Ffmpeg {
    let config = MediaConfig {
        ffmpeg: std::env::var_os("NLE_FFMPEG").map(Into::into),
        ffprobe: std::env::var_os("NLE_FFPROBE").map(Into::into),
        ..MediaConfig::default()
    };
    Ffmpeg::discover(config).expect("external-tools gate requires configured FFmpeg")
}
pub fn generate_av(ffmpeg: &Ffmpeg, root: &ProjectRoot, locator: &str) {
    let path = root.output(locator).unwrap();
    ffmpeg
        .run(
            &[
                "-n".into(),
                "-f".into(),
                "lavfi".into(),
                "-i".into(),
                "testsrc2=size=64x36:rate=30".into(),
                "-f".into(),
                "lavfi".into(),
                "-i".into(),
                "sine=frequency=997:sample_rate=48000".into(),
                "-t".into(),
                "1".into(),
                "-c:v".into(),
                "libx264".into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
                "-c:a".into(),
                "aac".into(),
                "-threads".into(),
                "2".into(),
                path.into(),
            ],
            None,
            1024,
        )
        .unwrap();
}
pub fn rgba_frames(width: u32, height: u32, count: u32) -> Vec<Frame> {
    (0..count)
        .map(|frame| rgba_at(width, height, frame))
        .collect()
}
pub fn rgba_at(width: u32, height: u32, frame: u32) -> Frame {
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
pub fn mg_key(p: &Value) -> nle_media::mg::MgKey {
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
        duration_micros: Some(next_nle_contracts::I64Micros::from_i64(1_000_000)),
        overrides: None,
        web_scene: None,
    }
}
pub fn add_mg(p: &mut Value, key: &nle_media::mg::MgKey) {
    p["tracks"] = json!([{"id":"44444444-4444-4444-8444-444444444445","kind":"mg","name":"MG","muted":false,"locked":false,"clips":[{"type":"mg","id":"55555555-5555-4555-8555-555555555556","name":"MG cache fixture","startMicros":"0","durationMicros":"1000000","shotId":key.shot_id,"seed":key.seed,"props":key.props,"handoff":key.handoff_in}]}]);
}
