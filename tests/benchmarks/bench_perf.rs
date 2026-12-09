#[path = "bridge_perf.rs"]
mod bridge_perf;
#[path = "fixtures.rs"]
mod fixtures;
#[path = "resources.rs"]
mod resources;
use nle_media::{ProjectRoot, RenderEngine};
use serde_json::{json, Value};
use std::time::Instant;
fn summary(mut samples: Vec<f64>) -> Value {
    samples.sort_by(f64::total_cmp);
    let q = |p: f64| {
        samples[((samples.len() as f64 * p).ceil() as usize)
            .saturating_sub(1)
            .min(samples.len() - 1)]
    };
    json!({"samples":samples.len(),"p50":q(0.5),"p95":q(0.95),"p99":q(0.99),"max":samples.last(),"unit":"ms","quantile":"nearest-rank"})
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("supply a new benchmark project directory")?;
    std::fs::create_dir(&path)?;
    let root = ProjectRoot::new(&path)?;
    let monitor = resources::Monitor::start();
    let bridge = bridge_perf::measure(&root)?;
    let fixture: Value = serde_json::from_str(include_str!(
        "../../packages/contracts/fixtures/project.valid.json"
    ))?;
    let mut editor = nle_core::Editor::new(fixture)?;
    let mut batch = Vec::new();
    for i in 0..110 {
        let commands:Vec<_>=(0..100).map(|n|json!({"type":"project.patch","patch":{"operations":[{"op":"replace","path":"/tracks/0/name","value":format!("track {n}")}]}})).collect();
        let command = json!({"commandId":format!("aaaaaaaa-aaaa-4aaa-8aaa-{i:012x}"),"expectedRevision":editor.revision(),"body":{"type":"transaction.apply","mode":"all_or_nothing","commands":commands}});
        let start = Instant::now();
        editor.apply(command)?;
        if i >= 10 {
            batch.push(start.elapsed().as_secs_f64() * 1000.0);
        }
    }
    let ffmpeg = fixtures::tools();
    fixtures::generate_av(&ffmpeg, &root, "fixture.mp4");
    let probe = ffmpeg.probe(&root, "fixture.mp4")?;
    let proxy = ffmpeg.prepare(&root, "fixture.mp4", Some(32))?;
    let mut p = fixtures::project(1920, 1080);
    p["timebase"]["fps"] = json!({"numerator":60,"denominator":1});
    let key = fixtures::mg_key(&p);
    let start = Instant::now();
    let cache = nle_media::mg::bake_frames(
        &root,
        &ffmpeg,
        key,
        (0..60).map(|i| Ok(fixtures::rgba_at(1920, 1080, i))),
    )?;
    let bake_ms = start.elapsed().as_secs_f64() * 1000.0;
    fixtures::add_mg(&mut p, &cache.determinants);
    let project = nle_core::Editor::new(p)?;
    let engine = RenderEngine::new(root.clone(), ffmpeg.clone(), 128 * 1024 * 1024);
    engine.bind_mg("55555555-5555-4555-8555-555555555556".into(), cache.clone());
    let snapshot = engine.snapshot(project.snapshot(), None)?;
    let mut render = Vec::new();
    let mut frame_hashes = Vec::new();
    for i in 0..120 {
        let time = (i % 60) * 1_000_000 / 60 + 1;
        let start = Instant::now();
        let frame = engine.render_frame(&snapshot, time)?;
        render.push(start.elapsed().as_secs_f64() * 1000.0);
        if i < 60 {
            frame_hashes.push(frame.hash());
        }
    }
    engine.write_png(&engine.render_frame(&snapshot, 0)?, "golden.png")?;
    let start = Instant::now();
    let export = engine.export_lossless(&snapshot, "golden.mkv", 0, 1_000_000)?;
    let export_s = start.elapsed().as_secs_f64();
    let pts = ffmpeg.timestamps(&root, "golden.mkv")?;
    let mut parity = nle_media::stream::DecoderPool::new(1, std::time::Duration::from_secs(30));
    for i in 0..60 {
        let frame = parity.get(nle_media::stream::DecodeRequest {
            key: "golden",
            executable: &ffmpeg.executable,
            input: &root.resolve("golden.mkv")?,
            index: i,
            pts: &pts,
            width: 1920,
            height: 1080,
        })?;
        assert_eq!(export["frameHashes"][i], frame.hash());
    }
    let source_hash = nle_media::hash_file(&root.resolve("fixture.mp4")?)?;
    let mut seek = Vec::new();
    for i in 0..90 {
        let start = Instant::now();
        engine.decode_frame(
            "fixture.mp4",
            &source_hash,
            (i % 30) * 1_000_000 / 30 + 1,
            64,
            36,
        )?;
        seek.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    let raw_bytes = std::fs::metadata(root.resolve(&cache.relative_path)?)?.len();
    let compressed_bytes = std::fs::metadata(root.resolve(&cache.encoded_relative_path)?)?.len();
    let preferred_key = {
        let mut k = fixtures::mg_key(&fixtures::project(64, 36));
        k.codec = "preferred".into();
        k
    };
    let preferred = nle_media::mg::bake_rgba(
        &root,
        &ffmpeg,
        preferred_key,
        fixtures::rgba_frames(64, 36, 30),
    )?;
    let report = json!({"platform":std::env::consts::OS,"arch":std::env::consts::ARCH,"profile":if cfg!(debug_assertions){"debug"}else{"release"},"bridge":bridge,"processResources":monitor.finish(),"batch100":summary(batch),"renderFrame1080p60":summary(render),"decodeSeek64x36MixedWarmCold":summary(seek),"mgBake":{"frames":60,"dimensions":[1920,1080],"milliseconds":bake_ms,"rawBytes":raw_bytes,"encodedBytes":compressed_bytes,"rawToEncodedRatio":raw_bytes as f64/compressed_bytes as f64,"codec":cache.encoded_codec},"preferredAlphaCodec":preferred.encoded_codec,"preferredAlphaFallbacks":preferred.fallbacks,"export":{"frames":60,"seconds":export_s,"framesPerSecond":60.0/export_s,"pixelParity":"60/60 hashes equal decoded FFV1"},"resources":engine.resource_stats(),"probeBackend":if ffmpeg.ffprobe.is_some(){"ffprobe"}else{"ffmpeg-diagnostic-degraded"},"probe":probe,"proxy":proxy,"notRun":["Whisper-model","semantic-subject-model","long-hour-soak"],"artifactProject":path});
    std::fs::write(
        root.output("performance.json")?,
        serde_json::to_vec_pretty(&report)?,
    )?;
    println!("{report}");
    Ok(())
}
