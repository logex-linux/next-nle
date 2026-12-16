//! M4 Sprint 2B release performance baseline (ignored by default; run with `--ignored`).
//!
//! Real engine + real FFmpeg/ffprobe + packaged Apple Vision helper + embedded Web Scene
//! renderer on the real-person fixture. Every number in the emitted receipt comes from this
//! run; nothing is estimated, copied or synthesised from a previous baseline. Samples are
//! never filtered: only the explicit warm-up calls are discarded, and the sample count is
//! reported next to every percentile.
use nle_bridge::{request, Service, ToolTier};
use nle_media::export::{ExportProfile, ExportRequest};
use nle_media::mg::{self, MgKey};
use nle_media::{Frame, MediaConfig, ProjectRoot, RenderEngine};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

const CANVAS: &str = "22222222-2222-4222-8222-222222222221";
const CANVAS_VERTICAL: &str = "22222222-2222-4222-8222-222222222222";
const TRACK_V1: &str = "44444444-4444-4444-8444-444444444441";
const TRACK_A1: &str = "44444444-4444-4444-8444-444444444442";
const TRACK_MG: &str = "44444444-4444-4444-8444-444444444443";
const FOOTAGE_CLIP: &str = "55555555-5555-4555-8555-555555555551";
const AUDIO_CLIP: &str = "55555555-5555-4555-8555-555555555552";
const CLIP_MG_ALONE: &str = "55555555-5555-4555-8555-5555555555a1";
const CLIP_MG_BEHIND: &str = "55555555-5555-4555-8555-5555555555a2";
const CLIP_WEB: &str = "55555555-5555-4555-8555-5555555555b1";
const CANVAS_W: u32 = 1920;
const CANVAS_H: u32 = 1080;
const MG_FRAMES: u32 = 30;
const MG_DURATION_MICROS: i64 = 1_000_000;
const PROBE_SAMPLES: usize = 30;
const PROXY_COLD_SAMPLES: usize = 10;
const MAIN_SAMPLES: usize = 30;
const EXPORT_SAMPLES: usize = 3;

const WEB_SCENE_HTML: &str = r#"<!doctype html>
<html><head><meta charset="utf-8"><style>
html,body{margin:0;padding:0;width:100%;height:100%;background:transparent;overflow:hidden}
#bar{position:absolute;background:#5B8CFF;border-radius:16px}
#track{position:absolute;background:#F5F7FA;border-radius:8px}
</style></head><body>
<div id="track" data-nle-id="track"></div>
<div id="bar" data-nle-id="bar"></div>
<script>
window.nleScene = {
  frame(t, ctx) {
    const W = ctx.width, H = ctx.height;
    const bar = document.getElementById('bar');
    bar.style.left = Math.round(W * 0.06) + 'px';
    bar.style.top = Math.round(H * 0.42) + 'px';
    bar.style.width = Math.round(W * (0.18 + 0.42 * t)) + 'px';
    bar.style.height = Math.round(H * 0.16) + 'px';
    const track = document.getElementById('track');
    track.style.left = Math.round(W * 0.06) + 'px';
    track.style.top = Math.round(H * 0.60) + 'px';
    track.style.width = Math.round(W * 0.88) + 'px';
    track.style.height = Math.round(H * 0.02) + 'px';
  }
};
</script></body></html>"#;

// ---------------------------------------------------------------------------------------
// Measurement helpers
// ---------------------------------------------------------------------------------------

fn stage(label: &str) {
    println!("[m4-perf] {label}");
    let _ = std::io::stdout().flush();
}

fn elapsed_ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

/// Nearest-rank quantiles, identical to `tests/benchmarks/bench_perf.rs`.
fn summary(samples: &[f64]) -> Value {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let q = |p: f64| {
        sorted[((sorted.len() as f64 * p).ceil() as usize)
            .saturating_sub(1)
            .min(sorted.len() - 1)]
    };
    let mean = sorted.iter().sum::<f64>() / sorted.len() as f64;
    json!({
        "samples": sorted.len(),
        "p50": q(0.5),
        "p95": q(0.95),
        "p99": q(0.99),
        "min": sorted[0],
        "max": sorted[sorted.len() - 1],
        "mean": mean,
        "unit": "ms",
        "quantile": "nearest-rank",
        "outliers": "none removed; only explicit warm-up calls are excluded"
    })
}

fn metric(definition: &str, input: Value, warmup: u64, samples: &[f64]) -> Value {
    let mut value = summary(samples);
    value["definition"] = json!(definition);
    value["input"] = input;
    value["warmupDiscarded"] = json!(warmup);
    value
}

/// Parent-process lifetime high-water RSS. On macOS `ru_maxrss` is in bytes.
fn rss_peak_bytes() -> Option<u64> {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } != 0 {
        return None;
    }
    u64::try_from(unsafe { usage.assume_init() }.ru_maxrss).ok()
}

fn shell(name: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(name).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn file_bytes(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

// ---------------------------------------------------------------------------------------
// Fixture helpers
// ---------------------------------------------------------------------------------------

fn call(service: &Service, method: &str, params: Value) -> Value {
    let mut request = request(json!(1), method, params);
    request["contractVersion"] = json!("1.3.0");
    service.handle(request)
}

fn apply_command(service: &Service, command_id: &str, expected: u64, body: Value) -> Value {
    call(
        service,
        "core.command.apply",
        json!({"command": {"commandId": command_id, "expectedRevision": expected, "body": body}}),
    )
}

/// Deterministic RGBA MG reference frames (bounded alpha so depth compositing is visible).
fn rgba_frame(width: u32, height: u32, frame: u32) -> Frame {
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    for y in 0..height {
        for x in 0..width {
            let i = ((y * width + x) * 4) as usize;
            pixels[i] = ((x + frame * 5) % 256) as u8;
            pixels[i + 1] = ((y * 2 + frame * 3) % 256) as u8;
            pixels[i + 2] = ((x ^ y) % 256) as u8;
            pixels[i + 3] = if (x / 8 + frame) % 2 == 0 && y > height / 4 {
                200
            } else {
                40
            };
        }
    }
    Frame::new(width, height, pixels).unwrap()
}

fn mg_key(canvas: &Value, fps: &Value, duration_micros: i64, codec: &str) -> MgKey {
    MgKey {
        shot_id: "kinetic-hook-card".into(),
        source_hash: format!(
            "sha256:{}",
            nle_media::digest(b"m4-sprint2b-perf-deterministic-runtime-v1")
        ),
        props: json!({"headline":"M4 性能基线","accent":"#5B8CFF"}),
        viewport: canvas.clone(),
        seed: 42,
        handoff_in: json!({"focusX":0.5,"focusY":0.4,"momentum":0.65}),
        handoff_out: json!({"focusX":0.6,"focusY":0.4,"momentum":0.5}),
        codec: codec.into(),
        fps: fps.clone(),
        duration_micros: Some(next_nle_contracts::I64Micros::from_i64(duration_micros)),
        overrides: None,
        web_scene: None,
    }
}

fn mg_clip(id: &str, key: &MgKey, start: &str, duration: &str, depth_layer: Option<&str>) -> Value {
    let mut clip = json!({
        "type": "mg",
        "id": id,
        "name": "M4 perf MG",
        "startMicros": start,
        "durationMicros": duration,
        "shotId": key.shot_id,
        "seed": key.seed,
        "props": key.props,
        "handoff": key.handoff_in,
    });
    if let Some(layer) = depth_layer {
        clip["depthLayer"] = json!(layer);
    }
    clip
}

fn mg_only_project(base: &Value, clip: Value) -> Value {
    let mut project = base.clone();
    project["assets"] = json!([]);
    project["variants"] = json!([]);
    project["semanticAnchors"] = json!([]);
    project["tracks"] = json!([{
        "id": TRACK_MG,
        "kind": "mg",
        "name": "MG only",
        "muted": false,
        "locked": false,
        "clips": [clip],
    }]);
    project
}

fn decode_rgba_hashes(ffmpeg: &Path, path: &Path, width: u32, height: u32) -> Vec<String> {
    let output = Command::new(ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
        .output()
        .expect("decode spawned");
    assert!(
        output.status.success(),
        "ffmpeg decode failed for {}: {}",
        path.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    let frame_bytes = (width * height * 4) as usize;
    output
        .stdout
        .chunks_exact(frame_bytes)
        .map(|chunk| format!("sha256:{}", nle_media::digest(chunk)))
        .collect()
}

// ---------------------------------------------------------------------------------------
// Hardware capability matrix
// ---------------------------------------------------------------------------------------

fn run_segment_probe(helper: &Path, frame: &Frame, quality: &str, work: &Path) -> Value {
    let input = work.join(format!("segment-input-{quality}.rgba"));
    let mut bytes = format!(
        "{{\"width\":{},\"height\":{}}}\n",
        frame.width, frame.height
    )
    .into_bytes();
    bytes.extend_from_slice(&frame.rgba);
    std::fs::write(&input, &bytes).unwrap();
    let out_path = work.join(format!("segment-out-{quality}.bin"));
    let run = || -> Value {
        let start = Instant::now();
        let output = Command::new("/usr/bin/time")
            .arg("-l")
            .arg(helper)
            .args(["--segment", quality])
            .stdin(std::fs::File::open(&input).unwrap())
            .stdout(std::fs::File::create(&out_path).unwrap())
            .stderr(Stdio::piped())
            .output()
            .expect("/usr/bin/time spawned");
        let ms = elapsed_ms(start);
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        let rss = stderr
            .lines()
            .find(|line| line.contains("maximum resident set size"))
            .and_then(|line| line.split_whitespace().next())
            .and_then(|value| value.parse::<u64>().ok());
        let out = std::fs::read(&out_path).unwrap();
        let newline = out.iter().position(|byte| *byte == b'\n');
        let header: Option<Value> =
            newline.and_then(|index| serde_json::from_slice(&out[..index]).ok());
        let payload = newline.map(|index| out.len() - index - 1);
        json!({
            "milliseconds": ms,
            "childMaxRssBytes": rss,
            "exitOk": output.status.success(),
            "header": header,
            "payloadBytes": payload,
            "payloadSha256": payload.map(|_| {
                let start = newline.unwrap() + 1;
                format!("sha256:{}", nle_media::digest(&out[start..]))
            }),
        })
    };
    let warmup = run();
    let samples: Vec<Value> = (0..3).map(|_| run()).collect();
    let times: Vec<f64> = samples
        .iter()
        .map(|s| s["milliseconds"].as_f64().unwrap())
        .collect();
    let mut times_sorted = times.clone();
    times_sorted.sort_by(f64::total_cmp);
    json!({
        "quality": quality,
        "inputFrame": {"width": frame.width, "height": frame.height, "sha256": frame.hash()},
        "warmup": warmup,
        "samples": samples,
        "medianMs": times_sorted[times_sorted.len() / 2],
        "minMs": times_sorted[0],
        "maxMs": times_sorted[times_sorted.len() - 1],
        "note": "helper invoked through /usr/bin/time -l; RSS is that child process only",
    })
}

fn capability_matrix(
    ffmpeg: &nle_media::Ffmpeg,
    helper: &Path,
    root: &ProjectRoot,
    service: &Service,
    work: &Path,
    canvas: &Value,
    fps: &Value,
    small_frame: &Frame,
) -> Value {
    stage("capabilities: encoders, helper health/segment, perception, HEVC-alpha");
    let encoders = ffmpeg.encoders().unwrap_or_default();
    let has = |name: &str| encoders.iter().any(|e| e == name);
    let vt = json!({
        "h264_videotoolbox": has("h264_videotoolbox"),
        "hevc_videotoolbox": has("hevc_videotoolbox"),
        "libx264": has("libx264"),
        "libx265": has("libx265"),
        "ffv1": has("ffv1"),
        "prores_ks": has("prores_ks"),
        "encoderCount": encoders.len(),
    });
    let hevc_help = ffmpeg
        .run(
            &["-h".into(), "encoder=hevc_videotoolbox".into()],
            None,
            1024 * 1024,
        )
        .ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).to_string())
        .unwrap_or_default();
    let vision = json!({
        "path": helper.to_str().unwrap_or(""),
        "fingerprint": nle_media::perception::vision_backend_fingerprint().unwrap_or_else(|e| format!("unavailable: {}", e.code)),
        "health": shell(helper.to_str().unwrap(), &["--health"]).and_then(|text| serde_json::from_str::<Value>(&text).ok()),
        "segmentBalanced": run_segment_probe(helper, small_frame, "balanced", work),
        "segmentAccurate": run_segment_probe(helper, small_frame, "accurate", work),
    });
    let capabilities = call(service, "perception.capabilities.get", json!({}));
    let coreml_framework = Path::new("/System/Library/Frameworks/CoreML.framework/CoreML");
    let coreml = json!({
        "frameworkPresent": coreml_framework.is_file(),
        "frameworkPath": "/System/Library/Frameworks/CoreML.framework",
        "status": "unavailable",
        "reason": "CoreML.framework exists on this macOS host, but no CoreML model or binding is shipped in next-nle; model identity would require a content hash. Not fabricated as available.",
        "declaredInPerceptionCapabilities": capabilities["result"]
            .get("capabilities")
            .and_then(|list| list.as_array())
            .and_then(|list| list.iter().find(|entry| entry["backend"] == "coreml"))
            .cloned(),
    });
    // HEVC-alpha preferred-codec request on a tiny 64x36 / 30-frame sequence.
    let mut small_canvas = canvas.clone();
    small_canvas["width"] = json!(64);
    small_canvas["height"] = json!(36);
    let preferred_key = mg_key(&small_canvas, fps, 1_000_000, "preferred");
    let hevc_alpha = match mg::bake_rgba(
        root,
        ffmpeg,
        preferred_key,
        (0..30).map(|index| rgba_frame(64, 36, index)),
    ) {
        Ok(cache) => {
            let degraded = cache.encoded_codec != "hevc_videotoolbox"
                || !cache.fallbacks.is_empty()
                || cache.codec_validation["status"] != "pass";
            json!({
                "status": if degraded { "DEGRADED" } else { "PASS" },
                "requestedCodec": "preferred",
                "encodedCodec": cache.encoded_codec,
                "fallbacks": cache.fallbacks,
                "codecValidation": cache.codec_validation,
                "encodedBytes": cache.encoded_bytes,
                "rawBytes": cache.raw_bytes,
                "note": "preferred requests hardware HEVC-alpha; a fallback to ProRes/FFV1 is reported as DEGRADED, never hidden",
            })
        }
        Err(error) => json!({
            "status": "FAIL",
            "requestedCodec": "preferred",
            "error": {"code": error.code, "message": error.message},
        }),
    };
    let chrome = [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
    ]
    .iter()
    .find(|path| Path::new(path).is_file())
    .map(|path| json!({"path": path, "present": true}))
    .unwrap_or(json!({"present": false}));
    json!({
        "generatedAt": shell("date", &["-u", "+%Y-%m-%dT%H:%M:%SZ"]),
        "host": {
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "osVersion": shell("sw_vers", &["-productVersion"]),
            "osBuild": shell("sw_vers", &["-buildVersion"]),
            "cpu": shell("sysctl", &["-n", "machdep.cpu.brand_string"]),
            "logicalCpus": shell("sysctl", &["-n", "hw.logicalcpu"]),
            "memoryBytes": shell("sysctl", &["-n", "hw.memsize"]),
            "rustc": shell("rustc", &["--version"]),
            "ffmpeg": shell(ffmpeg.executable.to_str().unwrap_or("ffmpeg"), &["-version"])
                .map(|text| text.lines().next().unwrap_or_default().to_string()),
            "ffprobeConfigured": ffmpeg.ffprobe.is_some(),
            "node": shell("node", &["--version"]),
            "chrome": chrome,
        },
        "encoders": vt,
        "hevcVideotoolboxAlphaOption": hevc_help.contains("alpha_quality"),
        "visionHelper": vision,
        "perceptionCapabilitiesRpc": capabilities["result"].clone(),
        "perceptionCapabilitiesRpcError": capabilities.get("error").cloned(),
        "coreml": coreml,
        "hevcAlphaPreferredBake": hevc_alpha,
    })
}

// ---------------------------------------------------------------------------------------
// The benchmark
// ---------------------------------------------------------------------------------------

#[test]
#[ignore = "requires real ffmpeg, Apple Vision helper, Node and Chrome; run explicitly"]
fn m4_sprint2b_perf_bench() {
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let evidence = workspace.join("target/m4-sprint2b/perf");
    std::fs::create_dir_all(&evidence).unwrap();
    let pid = std::process::id();
    let root_path = std::env::temp_dir().join(format!("m4-sprint2b-perf-{pid}"));
    let web_root_path = std::env::temp_dir().join(format!("m4-sprint2b-perf-web-{pid}"));
    let _ = std::fs::remove_dir_all(&root_path);
    let _ = std::fs::remove_dir_all(&web_root_path);
    std::fs::create_dir_all(root_path.join("media")).unwrap();
    std::fs::create_dir_all(root_path.join("scenes")).unwrap();

    stage("setup: tools, fixtures, project");
    for (name, candidate) in [
        ("NLE_FFMPEG", "/opt/homebrew/bin/ffmpeg"),
        ("NLE_FFPROBE", "/opt/homebrew/bin/ffprobe"),
    ] {
        if std::env::var_os(name).is_none() && Path::new(candidate).is_file() {
            std::env::set_var(name, candidate);
        }
    }
    let helper = workspace.join("apps/desktop/src-tauri/resources/nle-vision-helper");
    assert!(
        helper.is_file(),
        "packaged Apple Vision helper missing: {}",
        helper.display()
    );
    std::env::set_var("NLE_VISION_HELPER", &helper);
    let web_scene_renderer_override = std::env::var_os("NLE_WEB_SCENE_RENDERER").is_some();
    if web_scene_renderer_override {
        std::env::remove_var("NLE_WEB_SCENE_RENDERER");
    }
    let config = MediaConfig {
        ffmpeg: std::env::var_os("NLE_FFMPEG").map(Into::into),
        ffprobe: std::env::var_os("NLE_FFPROBE").map(Into::into),
        ..MediaConfig::default()
    };

    let human_src = workspace.join("target/m4-sprint1/e2e/media/human-16x9.mp4");
    let tone_src = workspace.join("target/m4-sprint1/e2e/media/tone-48k.wav");
    assert!(
        human_src.is_file(),
        "fixture missing: {}",
        human_src.display()
    );
    assert!(
        tone_src.is_file(),
        "fixture missing: {}",
        tone_src.display()
    );
    std::fs::copy(&human_src, root_path.join("media/human-16x9.mp4")).unwrap();
    std::fs::copy(&tone_src, root_path.join("media/tone-48k.wav")).unwrap();
    let human_hash = nle_media::hash_file(&root_path.join("media/human-16x9.mp4")).unwrap();
    let tone_hash = nle_media::hash_file(&root_path.join("media/tone-48k.wav")).unwrap();
    let fps = json!({"numerator": 30, "denominator": 1});

    let project = json!({
        "schemaVersion": "1.3.0",
        "id": "11111111-1111-4111-8111-11111111112b",
        "name": "M4 Sprint 2B performance baseline",
        "revision": 0,
        "createdAt": "2026-12-16T00:00:00Z",
        "updatedAt": "2026-12-16T00:00:00Z",
        "timebase": {"unit": "microsecond", "fps": fps},
        "canvases": [
            {"id": CANVAS, "aspectRatio": "16:9", "width": 1920, "height": 1080,
             "safeArea": {"top": 0.05, "right": 0.05, "bottom": 0.05, "left": 0.05}},
            {"id": CANVAS_VERTICAL, "aspectRatio": "9:16", "width": 1080, "height": 1920,
             "safeArea": {"top": 0.05, "right": 0.05, "bottom": 0.05, "left": 0.05}}
        ],
        "assets": [
            {"id": "33333333-3333-4333-8333-333333333331", "kind": "footage",
             "relativePath": "media/human-16x9.mp4", "contentHash": human_hash},
            {"id": "33333333-3333-4333-8333-333333333332", "kind": "audio",
             "relativePath": "media/tone-48k.wav", "contentHash": tone_hash}
        ],
        "tracks": [
            {"id": TRACK_V1, "kind": "video", "name": "V1 real-person", "muted": false, "locked": false,
             "clips": [{"type": "footage", "id": FOOTAGE_CLIP, "name": "human 16x9",
                        "startMicros": "0", "durationMicros": "8500000", "sourceInMicros": "0",
                        "assetId": "33333333-3333-4333-8333-333333333331",
                        "playbackRate": {"numerator": 1, "denominator": 1}}]},
            {"id": TRACK_A1, "kind": "audio", "name": "A1 tone", "muted": false, "locked": false,
             "clips": [{"type": "audio", "id": AUDIO_CLIP, "name": "tone",
                        "startMicros": "0", "durationMicros": "8500000", "sourceInMicros": "0",
                        "assetId": "33333333-3333-4333-8333-333333333332", "gainDb": 0}]},
            {"id": TRACK_MG, "kind": "mg", "name": "MG", "muted": false, "locked": false,
             "clips": []}
        ],
        "semanticAnchors": [],
        "cueToSfx": [],
        "variants": []
    });
    std::fs::write(
        root_path.join("project.json"),
        serde_json::to_vec_pretty(&project).unwrap(),
    )
    .unwrap();
    let canvas = project["canvases"][0].clone();

    let root = ProjectRoot::new(&root_path).unwrap();
    let service = Service::new(root.clone(), ToolTier::Full, config.clone());
    let opened = call(
        &service,
        "core.project.open",
        json!({"locator": "project.json"}),
    );
    assert!(opened.get("result").is_some(), "open failed: {opened}");
    let engine = service.engine().unwrap();
    let ffmpeg = engine.ffmpeg.clone();
    let ffmpeg_path = ffmpeg.executable.clone();

    let mut rss_checkpoints: Vec<Value> = Vec::new();
    let mut checkpoint = |label: &str| {
        rss_checkpoints.push(json!({
            "stage": label,
            "parentPeakRssBytes": rss_peak_bytes(),
        }));
    };

    // -----------------------------------------------------------------------------------
    // Hardware capability matrix
    // -----------------------------------------------------------------------------------
    let small_frame = engine
        .decode_frame("media/human-16x9.mp4", &human_hash, 1_000_000, 512, 384)
        .expect("small probe frame decoded");
    let capability_work = root_path.join("capability-probe");
    std::fs::create_dir_all(&capability_work).unwrap();
    let capabilities = capability_matrix(
        &ffmpeg,
        &helper,
        &root,
        &service,
        &capability_work,
        &canvas,
        &fps,
        &small_frame,
    );
    checkpoint("capabilities");

    // -----------------------------------------------------------------------------------
    // (a) probe
    // -----------------------------------------------------------------------------------
    stage("probe: ffmpeg.probe on media/human-16x9.mp4");
    for _ in 0..5 {
        ffmpeg.probe(&root, "media/human-16x9.mp4").unwrap();
    }
    let mut probe_ms = Vec::with_capacity(PROBE_SAMPLES);
    let mut probe_receipt = Value::Null;
    for _ in 0..PROBE_SAMPLES {
        let start = Instant::now();
        probe_receipt = ffmpeg.probe(&root, "media/human-16x9.mp4").unwrap();
        probe_ms.push(elapsed_ms(start));
    }
    let probe_backend = if ffmpeg.ffprobe.is_some() {
        "ffprobe"
    } else {
        "ffmpeg-diagnostic-degraded"
    };
    let probe_metric = metric(
        "ffmpeg.probe(&root, \"media/human-16x9.mp4\"); read-only metadata + exact PTS index",
        json!({"locator": "media/human-16x9.mp4", "contentHash": human_hash,
               "probeBackend": probe_backend, "processSpawnPerSample": true}),
        5,
        &probe_ms,
    );
    let probe_metric = {
        let mut value = probe_metric;
        value["receipt"] = probe_receipt;
        value
    };
    checkpoint("probe");

    // -----------------------------------------------------------------------------------
    // (b) proxy prepare — cold (fresh root per sample) and cached manifest hit
    // -----------------------------------------------------------------------------------
    stage("proxy: prepare(640) cold on 10 fresh roots + cached manifest hits");
    let proxy_root_base = root_path.join("proxy-roots");
    let mut proxy_cold_ms = Vec::with_capacity(PROXY_COLD_SAMPLES);
    let mut proxy_receipt = Value::Null;
    let mut proxy_root_last: Option<ProjectRoot> = None;
    for index in 0..PROXY_COLD_SAMPLES {
        let sub = proxy_root_base.join(format!("r{index}"));
        std::fs::create_dir_all(sub.join("media")).unwrap();
        std::fs::copy(&human_src, sub.join("media/human-16x9.mp4")).unwrap();
        let sub_root = ProjectRoot::new(&sub).unwrap();
        let start = Instant::now();
        proxy_receipt = ffmpeg
            .prepare(&sub_root, "media/human-16x9.mp4", Some(640))
            .unwrap();
        proxy_cold_ms.push(elapsed_ms(start));
        proxy_root_last = Some(sub_root);
    }
    let proxy_root_last = proxy_root_last.unwrap();
    let proxy_relative = proxy_receipt["relativePath"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let proxy_path = proxy_root_last.resolve(&proxy_relative).unwrap();
    let proxy_bytes = file_bytes(&proxy_path);
    for _ in 0..5 {
        ffmpeg
            .prepare(&proxy_root_last, "media/human-16x9.mp4", Some(640))
            .unwrap();
    }
    let mut proxy_hit_ms = Vec::with_capacity(MAIN_SAMPLES);
    for _ in 0..MAIN_SAMPLES {
        let start = Instant::now();
        ffmpeg
            .prepare(&proxy_root_last, "media/human-16x9.mp4", Some(640))
            .unwrap();
        proxy_hit_ms.push(elapsed_ms(start));
    }
    let proxy_cold = metric(
        "ffmpeg.prepare(&fresh_root, \"media/human-16x9.mp4\", Some(640)) on a NEW project root per sample (transcode + atomic publish); 10 fresh roots because a published proxy is reused",
        json!({"maxWidth": 640, "sourceHash": human_hash, "proxyRelativePath": proxy_relative,
               "proxyBytes": proxy_bytes, "freshRoots": PROXY_COLD_SAMPLES}),
        0,
        &proxy_cold_ms,
    );
    let proxy_hit = metric(
        "ffmpeg.prepare(&root, \"media/human-16x9.mp4\", Some(640)) when the proxy manifest already exists (cache hit, no encode)",
        json!({"maxWidth": 640, "sourceHash": human_hash, "proxyRelativePath": proxy_relative}),
        5,
        &proxy_hit_ms,
    );
    let proxy_metric = json!({"coldPrepare": proxy_cold, "cachedManifestHit": proxy_hit,
                              "receipt": proxy_receipt});
    checkpoint("proxy");

    // -----------------------------------------------------------------------------------
    // (c) playback: footage-only 1920x1080 render_frame
    // -----------------------------------------------------------------------------------
    stage("playback: footage-only render_frame warm decode + cold seek");
    let snapshot_footage = engine
        .snapshot(service.project_snapshot(None).unwrap(), Some(CANVAS))
        .unwrap();
    // Warm decode: one time point, so the frame is served from the engine frame cache.
    let warm_time = 2_000_000i64;
    for _ in 0..5 {
        engine.render_frame(&snapshot_footage, warm_time).unwrap();
    }
    let mut playback_warm_ms = Vec::with_capacity(MAIN_SAMPLES);
    let mut playback_warm_hash = String::new();
    for _ in 0..MAIN_SAMPLES {
        let start = Instant::now();
        let frame = engine.render_frame(&snapshot_footage, warm_time).unwrap();
        playback_warm_ms.push(elapsed_ms(start));
        playback_warm_hash = frame.hash();
    }
    // Cold seek: 30 distinct source frames spread across the 8.5 s clip so the 128 MiB
    // frame cache (15 x 8.29 MiB) is cycled past; OS file caches are NOT flushed.
    let seek_times: Vec<i64> = (0..MAIN_SAMPLES)
        .map(|index| 500_000 + index as i64 * 250_000)
        .collect();
    // Warm-up time points are disjoint from the sample time points and from the warm
    // decode time point, so no sample can be served from the frame cache.
    let seek_warmup_times: Vec<i64> = (0..5).map(|index| 8_000_000 + index * 30_000).collect();
    for time in &seek_warmup_times {
        engine.render_frame(&snapshot_footage, *time).unwrap();
    }
    let mut playback_seek_ms = Vec::with_capacity(MAIN_SAMPLES);
    let mut seek_first_ms = 0.0;
    for (index, time) in seek_times.iter().enumerate() {
        let start = Instant::now();
        engine.render_frame(&snapshot_footage, *time).unwrap();
        let ms = elapsed_ms(start);
        if index == 0 {
            seek_first_ms = ms;
        }
        playback_seek_ms.push(ms);
    }
    let playback_cache_stats_before_mg = engine.resource_stats();
    let playback = json!({
        "warmDecode": metric(
            "engine.render_frame(&footage_snapshot, 2000000) at ONE time point; footage frame served from the engine 128 MiB FrameCache (MG tracks absent, no MG cache bound)",
            json!({"canvas": [1920, 1080], "timelineMicros": warm_time, "frameHash": playback_warm_hash,
                   "sourceHash": human_hash, "cachePolicy": "engine FrameCache warm (same frame)"}),
            5,
            &playback_warm_ms,
        ),
        "coldSeek": metric(
            "engine.render_frame(&footage_snapshot, t) over 30 DISTINCT source frames (t = 500000 + i*250000 us, 0.5 s .. 7.75 s) so each sample decodes a frame the 128 MiB cache does not hold; OS file cache not flushed, decoder session may be reused, first sample includes session start",
            json!({"canvas": [1920, 1080], "timePointsMicros": seek_times, "sourceHash": human_hash,
                   "cachePolicy": "engine FrameCache cold for each sample; OS page cache warm"}),
            5,
            &playback_seek_ms,
        ),
        "firstColdSeekMs": seek_first_ms,
        "seekWarmupTimePointsMicros": seek_warmup_times,
        "engineResourceStatsAfterPlayback": playback_cache_stats_before_mg,
    });
    checkpoint("playback");

    // -----------------------------------------------------------------------------------
    // (d) command apply: 100-command project.patch transaction on nle_core::Editor
    // -----------------------------------------------------------------------------------
    stage("command apply: 100-command transaction x30 (10 warm-up)");
    let editor_fixture: Value =
        serde_json::from_slice(&std::fs::read(root_path.join("project.json")).unwrap()).unwrap();
    let mut editor = nle_core::Editor::new(editor_fixture).unwrap();
    let mut batch_ms = Vec::with_capacity(MAIN_SAMPLES);
    for index in 0..(MAIN_SAMPLES + 10) {
        let commands: Vec<Value> = (0..100)
            .map(|n| {
                json!({"type":"project.patch","patch":{"operations":[{"op":"replace","path":"/tracks/0/name","value":format!("track {n}")}]}})
            })
            .collect();
        let command = json!({
            "commandId": format!("aaaaaaaa-aaaa-4aaa-8aaa-{index:012x}"),
            "expectedRevision": editor.revision(),
            "body": {"type": "transaction.apply", "mode": "all_or_nothing", "commands": commands}
        });
        let start = Instant::now();
        editor.apply(command).unwrap();
        let ms = elapsed_ms(start);
        if index >= 10 {
            batch_ms.push(ms);
        }
    }
    let command_batch = metric(
        "nle_core::Editor::apply(all_or_nothing transaction of 100 project.patch commands replacing /tracks/0/name), core only, no IPC",
        json!({"projectId": project["id"], "commands": 100, "finalRevision": editor.revision()}),
        10,
        &batch_ms,
    );
    checkpoint("command-batch");

    // -----------------------------------------------------------------------------------
    // (e) MG cache bake + pure MG cache-hit render
    // -----------------------------------------------------------------------------------
    stage("MG cache: bake 30 frames 1920x1080 FFV1 + MG-only cache-hit render_frame");
    let key = mg_key(&canvas, &fps, MG_DURATION_MICROS, "lossless");
    let bake_start = Instant::now();
    let cache = mg::bake_rgba(
        &root,
        &ffmpeg,
        key.clone(),
        (0..MG_FRAMES).map(|index| rgba_frame(1920, 1080, index)),
    )
    .expect("MG cache bake");
    let bake_ms = elapsed_ms(bake_start);
    let raw_bytes = file_bytes(&root.resolve(&cache.relative_path).unwrap());
    let encoded_bytes = file_bytes(&root.resolve(&cache.encoded_relative_path).unwrap());
    let mg_bake = json!({
        "frames": MG_FRAMES,
        "dimensions": [1920, 1080],
        "fps": fps,
        "codecRequested": "lossless",
        "encodedCodec": cache.encoded_codec,
        "bakeMilliseconds": bake_ms,
        "rawBytes": raw_bytes,
        "encodedBytes": encoded_bytes,
        "rawToEncodedRatio": raw_bytes as f64 / encoded_bytes as f64,
        "frameHashes": cache.frame_hashes,
        "fallbacks": cache.fallbacks,
        "codecValidation": cache.codec_validation.clone(),
        "cacheKey": cache.key,
        "rawLocator": cache.relative_path,
        "encodedLocator": cache.encoded_relative_path,
        "definition": "nle_media::mg::bake_rgba for 30 deterministic 1920x1080 RGBA frames (FFV1 encode + raw publish); single sample",
    });

    let mg_clip_alone = mg_clip(
        CLIP_MG_ALONE,
        &key,
        "0",
        &MG_DURATION_MICROS.to_string(),
        None,
    );
    let mg_only_value = mg_only_project(&project, mg_clip_alone);
    let editor_mg = nle_core::Editor::new(mg_only_value).unwrap();
    let engine_mg = RenderEngine::new(root.clone(), ffmpeg.clone(), 128 * 1024 * 1024);
    engine_mg
        .bind_mg_scoped(CLIP_MG_ALONE, CANVAS, None, cache.clone())
        .expect("bound MG cache for the MG-only snapshot");
    let snapshot_mg = engine_mg
        .snapshot(editor_mg.snapshot(), Some(CANVAS))
        .unwrap();
    let mg_times: Vec<i64> = (0..MG_FRAMES)
        .map(|index| index as i64 * 1_000_000 / 30 + 1)
        .collect();
    for index in 0..5 {
        engine_mg
            .render_frame(&snapshot_mg, mg_times[index % mg_times.len()])
            .unwrap();
    }
    let mut mg_render_ms = Vec::with_capacity(MAIN_SAMPLES);
    let mut mg_frame_hash = String::new();
    for index in 0..MAIN_SAMPLES {
        let time = mg_times[index % mg_times.len()];
        let start = Instant::now();
        let frame = engine_mg.render_frame(&snapshot_mg, time).unwrap();
        mg_render_ms.push(elapsed_ms(start));
        mg_frame_hash = frame.hash();
    }
    let render_mg = metric(
        "engine.render_frame(&mg_only_snapshot, t) with the bound canonical MG cache hit (frame read from .mg-cache raw RGBA + row-major composite, no bake, no footage); 30 samples cycling the 30 baked frame times",
        json!({"canvas": [1920, 1080], "clipId": CLIP_MG_ALONE, "cacheKey": cache.key,
               "frameCount": MG_FRAMES, "encodedCodec": cache.encoded_codec,
               "frameHashOfLastSample": mg_frame_hash,
               "cachePolicy": "MG binding resolved from MgKey; RGBA frames always read from the on-disk cache and digest-verified per read"}),
        5,
        &mg_render_ms,
    );
    checkpoint("mg-cache-hit");

    // -----------------------------------------------------------------------------------
    // (f) hybrid behind_subject: footage + behind_subject MG + Apple Vision matte
    // -----------------------------------------------------------------------------------
    stage("hybrid behind_subject: insert clip, cold matte then warm render_frame samples");
    let behind_clip = mg_clip(
        CLIP_MG_BEHIND,
        &key,
        "1000000",
        &MG_DURATION_MICROS.to_string(),
        Some("behind_subject"),
    );
    let inserted = apply_command(
        &service,
        "99999999-9999-4999-8999-9999999999c1",
        0,
        json!({"type": "timeline.insert_clip", "trackId": TRACK_MG, "clip": behind_clip}),
    );
    assert!(
        inserted.get("error").is_none(),
        "behind_subject insert failed: {inserted}"
    );
    let revision = inserted["result"]["revision"].as_u64().unwrap();
    engine
        .bind_mg_scoped(CLIP_MG_BEHIND, CANVAS, None, cache.clone())
        .expect("bound MG cache for the behind_subject clip");
    let snapshot_hybrid = engine
        .snapshot(service.project_snapshot(None).unwrap(), Some(CANVAS))
        .unwrap();
    let masks_dir = root_path.join(".analysis/masks");
    let _ = std::fs::remove_dir_all(&masks_dir);
    let cold_time = 1_000_000i64;
    let cold_start = Instant::now();
    let cold_frame = engine
        .render_frame(&snapshot_hybrid, cold_time)
        .expect("cold behind_subject render");
    let cold_ms = elapsed_ms(cold_start);
    let cold_hash = cold_frame.hash();
    let masks_after_cold = std::fs::read_dir(&masks_dir)
        .map(|entries| entries.count())
        .unwrap_or(0);
    let hybrid_times: Vec<i64> = (0..6)
        .map(|index| 1_000_000 + index as i64 * 33_334)
        .collect();
    for time in &hybrid_times {
        engine.render_frame(&snapshot_hybrid, *time).unwrap();
    }
    let masks_after_warmup = std::fs::read_dir(&masks_dir)
        .map(|entries| entries.count())
        .unwrap_or(0);
    let hybrid_samples = 30usize;
    let mut hybrid_warm_ms = Vec::with_capacity(hybrid_samples);
    let mut hybrid_warm_hash = String::new();
    for index in 0..hybrid_samples {
        let time = hybrid_times[index % hybrid_times.len()];
        let start = Instant::now();
        let frame = engine.render_frame(&snapshot_hybrid, time).unwrap();
        hybrid_warm_ms.push(elapsed_ms(start));
        hybrid_warm_hash = frame.hash();
    }
    let masks_after_warm = std::fs::read_dir(&masks_dir)
        .map(|entries| entries.count())
        .unwrap_or(0);
    let segmentation_identity = nle_media::matte::segmentation_identity();
    // Fallback verification. `vision_helper_path()` resolves NLE_VISION_HELPER first and
    // falls back to a helper packaged next to the executable, so merely unsetting the env
    // var can still find `target/release/Resources/nle-vision-helper` on this host. The
    // fail-closed path is therefore exercised by pointing the env var at a missing file,
    // which makes the resolver return None.
    let exe_relative_helper = std::env::current_exe()
        .ok()
        .and_then(|exe| {
            exe.parent()
                .map(|dir| dir.join("../Resources/nle-vision-helper"))
        })
        .map(|path| path.is_file())
        .unwrap_or(false);
    let missing_helper = root_path.join("missing-nle-vision-helper");
    std::env::set_var("NLE_VISION_HELPER", &missing_helper);
    let fallback = match engine.render_frame(&snapshot_hybrid, cold_time) {
        Ok(_) => json!({"status": "UNEXPECTED_SUCCESS", "code": Value::Null}),
        Err(error) => json!({
            "status": if error.code == "SEGMENTATION_UNAVAILABLE" { "SEGMENTATION_UNAVAILABLE" } else { "OTHER_ERROR" },
            "code": error.code,
            "message": error.message,
        }),
    };
    // Removing the env var entirely: records whether an exe-relative packaged helper still
    // resolves on this host (it does here), which is why the missing-path probe above is
    // the one that proves fail-closed behaviour.
    std::env::remove_var("NLE_VISION_HELPER");
    let fallback_without_env = match engine.render_frame(&snapshot_hybrid, cold_time) {
        Ok(frame) => json!({"status": "RESOLVED_EXE_RELATIVE_HELPER", "frameHash": frame.hash()}),
        Err(error) => json!({"status": "ERROR", "code": error.code, "message": error.message}),
    };
    std::env::set_var("NLE_VISION_HELPER", &helper);
    let render_behind = json!({
        "cold": metric(
            "engine.render_frame(&hybrid_snapshot, 1000000) on a project with real 1920x1080 footage + behind_subject MG clip after clearing .analysis/masks; includes Apple Vision helper segmentation, mask publish + SHA-256 verify and bilinear matte compositing (single sample)",
            json!({"canvas": [1920, 1080], "timelineMicros": cold_time, "frameHash": cold_hash,
                   "maskCacheFilesAfterCold": masks_after_cold, "depthLayer": "behind_subject"}),
            0,
            &[cold_ms],
        ),
        "warm": metric(
            "engine.render_frame(&hybrid_snapshot, t) over 6 time points inside 1.0..1.17 s, each warmed once first so the person matte cache entry already exists; matte.rs still runs the packaged helper per frame and re-hashes the cached mask, then bilinear scaling + alpha compositing (footage frames served from the 128 MiB frame cache after warm-up)",
            json!({"canvas": [1920, 1080], "timePointsMicros": hybrid_times, "frameHashOfLastSample": hybrid_warm_hash,
                   "maskCacheFilesAfterWarmup": masks_after_warmup, "maskCacheFilesAfterSamples": masks_after_warm,
                   "segmentationIdentity": segmentation_identity,
                   "cachePolicy": "matte cache hit verified per read; helper still invoked per frame (see matte.rs segment_person_mask)"}),
            hybrid_times.len() as u64,
            &hybrid_warm_ms,
        ),
        "masksDir": ".analysis/masks",
        "masksAfterColdSample": masks_after_cold,
        "masksAfterWarmup": masks_after_warmup,
        "masksAfterWarmSamples": masks_after_warm,
        "masksReusedForEveryWarmSample": masks_after_warm == masks_after_warmup,
        "helperFingerprint": nle_media::perception::vision_backend_fingerprint()
            .unwrap_or_else(|e| format!("unavailable: {}", e.code)),
        "fallbackMissingHelper": fallback,
        "fallbackEnvUnset": fallback_without_env,
        "exeRelativeBundledHelperPresent": exe_relative_helper,
        "fallbackNote": "NLE_VISION_HELPER pointing at a missing file exercises the fail-closed SEGMENTATION_UNAVAILABLE path even though warm masks exist; unsetting the env var still resolves a helper packaged next to the executable on this host, so both probes are recorded",
        "sampleCount": hybrid_samples,
        "projectRevision": revision,
    });
    checkpoint("hybrid-behind-subject");

    // -----------------------------------------------------------------------------------
    // (g) Web Scene: sandbox render + admission + ingest, then cache-hit render_frame
    // -----------------------------------------------------------------------------------
    stage("web scene: sandbox render 3 frames 1920x1080 + ingest + cache-hit render_frame");
    std::fs::create_dir_all(web_root_path.join("scenes")).unwrap();
    std::fs::write(web_root_path.join("scenes/perf.html"), WEB_SCENE_HTML).unwrap();
    let web_clip = json!({
        "type": "mg",
        "id": CLIP_WEB,
        "name": "M4 perf Web Scene",
        "startMicros": "0",
        "durationMicros": "100000",
        "shotId": "web-scene",
        "seed": 7,
        "props": {"palette": "ink"},
        "handoff": {"focusX": 0.5, "focusY": 0.5, "momentum": 0.5},
        "webScene": {"path": "scenes/perf.html"}
    });
    let mut web_project = mg_only_project(&project, web_clip);
    web_project["id"] = json!("11111111-1111-4111-8111-11111111113b");
    web_project["name"] = json!("M4 Sprint 2B Web Scene perf");
    std::fs::write(
        web_root_path.join("project.json"),
        serde_json::to_vec_pretty(&web_project).unwrap(),
    )
    .unwrap();
    let web_root = ProjectRoot::new(&web_root_path).unwrap();
    let web_service = Service::new(web_root.clone(), ToolTier::Full, config.clone());
    let web_opened = call(
        &web_service,
        "core.project.open",
        json!({"locator": "project.json"}),
    );
    assert!(
        web_opened.get("result").is_some(),
        "web scene project open failed: {web_opened}"
    );
    let web_engine = web_service.engine().unwrap();
    let web_render_start = Instant::now();
    let rendered = call(
        &web_service,
        "motion.webscene.render",
        json!({"clipId": CLIP_WEB, "canvasId": CANVAS, "expectedRevision": 0}),
    );
    let web_render_seconds = web_render_start.elapsed().as_secs_f64();
    let web_scene = if rendered.get("result").is_none() {
        json!({
            "status": "BLOCKED",
            "error": rendered.get("error").cloned(),
            "note": "Web Scene sandbox render failed on this host; no numbers fabricated",
        })
    } else {
        let result = rendered["result"].clone();
        let ingested = call(
            &web_service,
            "media.cache.ingest",
            json!({
                "clipId": CLIP_WEB,
                "key": result["key"],
                "locator": result["locator"],
                "expectedRevision": 0,
                "video": false,
                "admissionId": result["admissionId"]
            }),
        );
        assert!(
            ingested.get("error").is_none(),
            "web scene ingest failed: {ingested}"
        );
        let web_snapshot = web_engine
            .snapshot(web_service.project_snapshot(None).unwrap(), Some(CANVAS))
            .unwrap();
        let web_times: Vec<i64> = (0..3)
            .map(|index| index as i64 * 1_000_000 / 30 + 1)
            .collect();
        for _ in 0..5 {
            web_engine
                .render_frame(&web_snapshot, web_times[0])
                .unwrap();
        }
        let mut web_ms = Vec::with_capacity(MAIN_SAMPLES);
        let mut web_hash = String::new();
        for index in 0..MAIN_SAMPLES {
            let time = web_times[index % web_times.len()];
            let start = Instant::now();
            let frame = web_engine.render_frame(&web_snapshot, time).unwrap();
            web_ms.push(elapsed_ms(start));
            web_hash = frame.hash();
        }
        json!({
            "status": "PASS",
            "admission": result["admission"].clone(),
            "admissionId": result["admissionId"],
            "frameCount": result["frameCount"],
            "frameHashes": result["frameHashes"],
            "key": result["key"],
            "locator": result["locator"],
            "sourceHash": result["sourceHash"],
            "sandboxRenderSeconds": web_render_seconds,
            "sandboxRenderFramesPerSecond": result["frameCount"].as_f64().unwrap_or(0.0) / web_render_seconds,
            "ingest": ingested["result"].clone(),
            "renderCacheHit": metric(
                "engine.render_frame(&web_scene_snapshot, t) on an MG-only project whose Web Scene admission cache was ingested through the v1.3 motion.webscene.render + media.cache.ingest lane; 3 baked frames cycled over 30 samples, no footage, no bake",
                json!({"canvas": [1920, 1080], "clipId": CLIP_WEB, "timePointsMicros": web_times,
                       "frameHashOfLastSample": web_hash, "scenePath": "scenes/perf.html",
                       "cachePolicy": "bound canonical Web Scene MG cache read per frame; MG_CACHE_STALE identity re-validated in snapshot"}),
                5,
                &web_ms,
            ),
        })
    };
    checkpoint("web-scene");

    // -----------------------------------------------------------------------------------
    // (h) export FFV1 — MG-only 1 s (30 frames) 1920x1080, 3 samples
    // -----------------------------------------------------------------------------------
    stage("export FFV1: 1 s (30 frames) 1920x1080 MG reference, 3 samples + decoded parity");
    let mut ffv1_ms = Vec::with_capacity(EXPORT_SAMPLES);
    let mut ffv1_receipts: Vec<Value> = Vec::new();
    for index in 0..EXPORT_SAMPLES {
        let locator = format!("perf-ffv1-{index}.mkv");
        let start = Instant::now();
        let receipt = engine_mg
            .export_lossless(&snapshot_mg, &locator, 0, MG_DURATION_MICROS)
            .expect("ffv1 export");
        ffv1_ms.push(elapsed_ms(start));
        let path = root_path.join(&locator);
        let bytes = file_bytes(&path);
        let export_hashes: Vec<String> = receipt["frameHashes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap().to_owned())
            .collect();
        let decoded = decode_rgba_hashes(&ffmpeg_path, &path, CANVAS_W, CANVAS_H);
        ffv1_receipts.push(json!({
            "locator": locator,
            "bytes": bytes,
            "frames": export_hashes.len(),
            "decodedFrames": decoded.len(),
            "frameHashParity": decoded == export_hashes,
            "codec": receipt["codec"],
            "encoder": receipt["encoder"],
            "profile": receipt["profile"],
            "alphaPolicy": receipt["alphaPolicy"],
            "pipeline": receipt["pipeline"],
            "firstFrameHash": export_hashes.first(),
            "lastFrameHash": export_hashes.last(),
        }));
    }
    let ffv1_total_ms = ffv1_ms.iter().sum::<f64>();
    let export_ffv1 = metric(
        "engine.export_lossless(&mg_only_snapshot, locator, 0, 1000000): 30 frames (1 s @30fps) 1920x1080 straight RGBA FFV1 + PCM, shared preview/export render path, distinct output locator per sample",
        json!({"frames": 30, "dimensions": [1920, 1080], "fps": fps, "samples": EXPORT_SAMPLES,
               "parity": ffv1_receipts,
               "framesPerSecondEachSample": ffv1_ms.iter().map(|ms| 30.0 / (ms / 1000.0)).collect::<Vec<f64>>(),
               "framesPerSecondMean": 30.0 * EXPORT_SAMPLES as f64 / (ffv1_total_ms / 1000.0)}),
        0,
        &ffv1_ms,
    );
    let ffv1_reference = root_path.join("perf-ffv1-0.mkv");
    checkpoint("export-ffv1");

    // -----------------------------------------------------------------------------------
    // (i) export H264 delivery (C05 profile) — 1 s 1920x1080 MP4, 3 samples
    // -----------------------------------------------------------------------------------
    stage("export H264 delivery: 1 s (30 frames) 1920x1080 MP4, 3 samples + ffprobe");
    let mut h264_ms = Vec::with_capacity(EXPORT_SAMPLES);
    let mut h264_receipts: Vec<Value> = Vec::new();
    for index in 0..EXPORT_SAMPLES {
        let locator = format!("perf-h264-{index}.mp4");
        let start = Instant::now();
        let receipt = engine_mg
            .export_profile(
                ExportRequest {
                    snapshot: &snapshot_mg,
                    locator: &locator,
                    start_us: 0,
                    end_us: MG_DURATION_MICROS,
                    voice: &[],
                    profile: ExportProfile::H264,
                },
                |_, _, _| {},
            )
            .expect("h264 export");
        h264_ms.push(elapsed_ms(start));
        let path = root_path.join(&locator);
        let probed = ffmpeg.probe(&root, &locator).unwrap_or(Value::Null);
        h264_receipts.push(json!({
            "locator": locator,
            "bytes": file_bytes(&path),
            "frames": receipt["frameHashes"].as_array().map(|a| a.len()).unwrap_or(0),
            "codec": receipt["codec"],
            "encoder": receipt["encoder"],
            "profile": receipt["profile"],
            "acceleration": receipt["acceleration"],
            "alphaPolicy": receipt["alphaPolicy"],
            "conversion": receipt["conversion"],
            "fallbacks": receipt["fallbacks"],
            "probeContainer": probed["container"],
            "probeStreams": probed["streams"],
        }));
    }
    let h264_total_ms = h264_ms.iter().sum::<f64>();
    let export_h264 = metric(
        "engine.export_profile(ExportProfile::H264, locator.mp4, 0, 1000000): 30 frames (1 s @30fps) 1920x1080 opaque-black libx264 -qp 1 with the frozen C05 BT.709 limited/left-chroma conversion, distinct output locator per sample",
        json!({"frames": 30, "dimensions": [1920, 1080], "fps": fps, "samples": EXPORT_SAMPLES,
               "receipts": h264_receipts,
               "framesPerSecondEachSample": h264_ms.iter().map(|ms| 30.0 / (ms / 1000.0)).collect::<Vec<f64>>(),
               "framesPerSecondMean": 30.0 * EXPORT_SAMPLES as f64 / (h264_total_ms / 1000.0),
               "note": "lossy 4:2:0 delivery; never comparable to lossless FFV1 throughput as a speedup"}),
        0,
        &h264_ms,
    );
    let h264_candidate = root_path.join("perf-h264-0.mp4");
    checkpoint("export-h264");

    // -----------------------------------------------------------------------------------
    // Hybrid FFV1 export (footage + behind_subject MG + Vision matte), 6 frames
    // -----------------------------------------------------------------------------------
    stage("export FFV1 hybrid: 0.2 s (6 frames) footage + behind_subject MG + Vision matte");
    let hybrid_export_start = Instant::now();
    let hybrid_export = engine
        .export_lossless(
            &snapshot_hybrid,
            "perf-hybrid-ffv1.mkv",
            1_000_000,
            1_200_000,
        )
        .expect("hybrid ffv1 export");
    let hybrid_export_ms = elapsed_ms(hybrid_export_start);
    let hybrid_export_path = root_path.join("perf-hybrid-ffv1.mkv");
    let hybrid_export_hashes: Vec<String> = hybrid_export["frameHashes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap().to_owned())
        .collect();
    let hybrid_decoded = decode_rgba_hashes(&ffmpeg_path, &hybrid_export_path, CANVAS_W, CANVAS_H);
    let export_hybrid = json!({
        "frames": hybrid_export_hashes.len(),
        "durationMicros": 200_000,
        "dimensions": [1920, 1080],
        "milliseconds": hybrid_export_ms,
        "framesPerSecond": hybrid_export_hashes.len() as f64 / (hybrid_export_ms / 1000.0),
        "bytes": file_bytes(&hybrid_export_path),
        "frameHashParity": hybrid_decoded == hybrid_export_hashes,
        "decodedFrames": hybrid_decoded.len(),
        "firstFrameHash": hybrid_export_hashes.first(),
        "lastFrameHash": hybrid_export_hashes.last(),
        "codec": hybrid_export["codec"],
        "pipeline": hybrid_export["pipeline"],
        "samples": 1,
        "definition": "single-sample FFV1 export of a real-footage + behind_subject MG window; every frame runs Apple Vision segmentation inside the shared render_frame path",
    });
    checkpoint("export-hybrid");

    // -----------------------------------------------------------------------------------
    // C05 comparator (historical/sampled; production C05 stays with the flagship receipt)
    // -----------------------------------------------------------------------------------
    stage("C05 comparator: sampled historical run on the 30-frame FFV1/H264 pair");
    let c05_result_path = evidence.join("c05-h264-sampled.json");
    let c05 = {
        let reference_hashes_path = evidence.join("c05-reference-hashes.json");
        // Independent reference frame hash list decoded from the FFV1 export.
        let ffv1_receipt_hashes =
            decode_rgba_hashes(&ffmpeg_path, &ffv1_reference, CANVAS_W, CANVAS_H);
        std::fs::write(
            &reference_hashes_path,
            serde_json::to_vec_pretty(&json!({"referenceFrameHashes": ffv1_receipt_hashes}))
                .unwrap(),
        )
        .unwrap();
        let python = shell("which", &["python3"]).unwrap_or_else(|| "/usr/bin/python3".into());
        let script = workspace.join("tests/benchmarks/c05/run_c05.py");
        let output = Command::new(&python)
            .arg(&script)
            .args([
                "fixture",
                "--kind",
                "historical",
                "--frames",
                "0,1,15,29",
                "--label",
                "m4-sprint2b-h264-30f",
            ])
            .arg("--golden")
            .arg(&ffv1_reference)
            .arg("--candidate")
            .arg(&h264_candidate)
            .arg("--result")
            .arg(&c05_result_path)
            .output();
        match output {
            Ok(out) => {
                let parsed: Value = std::fs::read(&c05_result_path)
                    .ok()
                    .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                    .unwrap_or(Value::Null);
                json!({
                    "status": if out.status.success() { "PASS" } else { "FAIL" },
                    "kind": "historical",
                    "frames": "0,1,15,29",
                    "exitCode": out.status.code(),
                    "resultPath": c05_result_path,
                    "summary": parsed["summary"].clone(),
                    "stdoutTail": String::from_utf8_lossy(&out.stdout).lines().rev().take(5).collect::<Vec<_>>(),
                    "stderrTail": String::from_utf8_lossy(&out.stderr).lines().rev().take(5).collect::<Vec<_>>(),
                    "productionC05": "UNVERIFIED",
                    "productionC05Reason": "production kind requires an independent full-frame reference hash sequence, a predeclared semantic ROI manifest and shared-clock audio inputs; those belong to the flagship 16:9+9:16 C05 receipt. This run is explicitly tagged historical/sampled and is not a production C05 acceptance.",
                })
            }
            Err(error) => json!({
                "status": "BLOCKED",
                "kind": "historical",
                "error": error.to_string(),
                "productionC05": "UNVERIFIED",
            }),
        }
    };
    checkpoint("c05-compare");

    // -----------------------------------------------------------------------------------
    // Receipt assembly
    // -----------------------------------------------------------------------------------
    stage("writing receipts");
    let git_head = shell("git", &["rev-parse", "HEAD"]);
    let git_branch = shell("git", &["rev-parse", "--abbrev-ref", "HEAD"]);
    let git_status = shell("git", &["status", "--porcelain"]);
    let generated_at = shell("date", &["-u", "+%Y-%m-%dT%H:%M:%SZ"]);
    let resource_stats = engine.resource_stats();
    let final_rss = rss_peak_bytes();
    checkpoint("final");

    let receipt = json!({
        "receipt": "m4-sprint2b-perf",
        "generatedAt": generated_at,
        "platform": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "profile": if cfg!(debug_assertions) { "debug" } else { "release" },
        "git": {"head": git_head, "branch": git_branch, "statusPorcelain": git_status,
                "note": "the benchmark test file and receipts of this run are uncommitted working-tree additions"},
        "environment": {
            "NLE_FFMPEG": std::env::var("NLE_FFMPEG").ok(),
            "NLE_FFPROBE": std::env::var("NLE_FFPROBE").ok(),
            "NLE_VISION_HELPER": std::env::var("NLE_VISION_HELPER").ok(),
            "NLE_WEB_SCENE_RENDERER": if web_scene_renderer_override { json!("was_set_removed_for_this_run") } else { json!("unset") },
            "webSceneRendererOverridePresentAtStart": web_scene_renderer_override,
            "mediaConfig": "MediaConfig::default() with ffmpeg/ffprobe from NLE_FFMPEG/NLE_FFPROBE (PATH also carries Homebrew FFmpeg)",
        },
        "methodology": {
            "quantile": "nearest-rank, identical to tests/benchmarks/bench_perf.rs",
            "warmup": "explicit warm-up calls per metric, excluded from samples; no outlier removal",
            "clock": "std::time::Instant, wall clock milliseconds",
            "rss": "parent process getrusage(RUSAGE_SELF).ru_maxrss (macOS: bytes), process lifetime high-water mark; checkpoints below show when it grew; NOT an aggregate child-process peak",
            "childProcesses": "FFmpeg, ffprobe, the Apple Vision helper and the Web Scene Node/Chrome helper run as child processes and are not included in parent RSS",
            "sampleCounts": {
                "probe": PROBE_SAMPLES,
                "proxyColdPrepare": PROXY_COLD_SAMPLES,
                "proxyCachedHit": MAIN_SAMPLES,
                "playbackWarmDecode": MAIN_SAMPLES,
                "playbackColdSeek": MAIN_SAMPLES,
                "commandBatch100": MAIN_SAMPLES,
                "renderMgCacheHit": MAIN_SAMPLES,
                "renderHybridBehindSubjectCold": 1,
                "renderHybridBehindSubjectWarm": hybrid_samples,
                "renderWebSceneCacheHit": MAIN_SAMPLES,
                "exportFfv1": EXPORT_SAMPLES,
                "exportH264": EXPORT_SAMPLES,
                "exportFfv1Hybrid": 1,
            },
            "projectRoot": root_path.to_str(),
            "webSceneRoot": web_root_path.to_str(),
            "artifactPolicy": "benchmark media/analysis artifacts live under the fresh temp project roots; receipts and capability matrix are written under target/m4-sprint2b/perf",
        },
        "fixtures": {
            "human16x9": {"source": "target/m4-sprint1/e2e/media/human-16x9.mp4", "sha256": human_hash,
                          "bytes": file_bytes(&root_path.join("media/human-16x9.mp4"))},
            "tone48k": {"source": "target/m4-sprint1/e2e/media/tone-48k.wav", "sha256": tone_hash,
                        "bytes": file_bytes(&root_path.join("media/tone-48k.wav"))},
            "visionHelper": {"path": helper.to_str(), "sha256": nle_media::hash_file(&helper).unwrap(),
                             "bytes": file_bytes(&helper)},
            "project": {"fileName": "project.json", "schemaVersion": "1.3.0", "id": project["id"],
                        "canvases": project["canvases"], "fps": fps},
        },
        "metrics": {
            "probe": probe_metric,
            "proxy": proxy_metric,
            "playback": playback,
            "commandBatch100": command_batch,
            "mgBake": mg_bake,
            "renderMgCacheHit": render_mg,
            "renderHybridBehindSubject": render_behind,
            "renderWebScene": web_scene,
            "exportFfv1": export_ffv1,
            "exportH264Delivery": export_h264,
            "exportFfv1Hybrid": export_hybrid,
        },
        "c05Comparator": c05,
        "resources": {
            "parentPeakRssBytes": final_rss,
            "parentPeakRssMiB": final_rss.map(|bytes| bytes as f64 / (1024.0 * 1024.0)),
            "scope": "parent process only (nle_bridge test binary); ru_maxrss is the lifetime high-water mark in bytes on macOS; child processes (FFmpeg/ffprobe/Vision helper/Node+Chrome) are excluded; no FD sampling and no soak",
            "rssDrivers": "the bounded 128 MiB engine FrameCache (~132 MiB resident after 16 cached 1080p frames) and, at the final checkpoints, a decoded RGBA buffer captured for full-sequence FFV1 hash parity (30 x 8.29 MiB); these are measurement artefacts of the benchmark, not steady-state render cost",
            "checkpoints": rss_checkpoints,
            "engineResourceStats": resource_stats,
        },
        "honestStatus": {
            "coreml": capabilities["coreml"]["status"],
            "rgbaEdgeSaliencyV1": capabilities["perceptionCapabilitiesRpc"]["capabilities"]
                .as_array()
                .and_then(|list| list.iter().find(|entry| entry["backend"] == "rgba-edge-saliency-v1"))
                .map(|entry| json!({"available": entry["available"], "reason": entry["reason"]}))
                .unwrap_or(Value::Null),
            "hevcAlphaPreferredBake": capabilities["hevcAlphaPreferredBake"]["status"],
            "hevcAlphaEncodedCodec": capabilities["hevcAlphaPreferredBake"]["encodedCodec"],
            "c05Production": "UNVERIFIED (needs flagship reference hashes + ROI manifest + audio; sampled historical comparator result recorded separately)",
            "c05SampledHistorical": c05["status"],
            "segmentationStatus": "unverified determinism status carried by the helper (see perception.capabilities.get); no new determinism claim is made here",
            "aggregateChildRss": "NOT MEASURED",
            "longHourSoak": "NOT RUN",
            "whisperOrSemanticModels": "NOT RUN",
        },
        "capabilities": capabilities,
    });
    let receipt_bytes = serde_json::to_vec_pretty(&receipt).unwrap();
    std::fs::write(evidence.join("m4-perf.json"), &receipt_bytes).unwrap();
    std::fs::write(
        evidence.join("m4-capabilities.json"),
        serde_json::to_vec_pretty(&capabilities).unwrap(),
    )
    .unwrap();
    let results_dir = workspace.join("tests/benchmarks/results");
    std::fs::write(results_dir.join("m4-macos-aarch64.json"), &receipt_bytes).unwrap();

    // Concise console summary of the core numbers.
    let line = |label: &str, value: &Value| {
        println!(
            "[m4-perf] {label}: samples={} p50={:.3} p95={:.3} p99={:.3} max={:.3} ms",
            value["samples"],
            value["p50"].as_f64().unwrap_or(0.0),
            value["p95"].as_f64().unwrap_or(0.0),
            value["p99"].as_f64().unwrap_or(0.0),
            value["max"].as_f64().unwrap_or(0.0),
        );
    };
    line("probe", &receipt["metrics"]["probe"]);
    line(
        "proxyColdPrepare",
        &receipt["metrics"]["proxy"]["coldPrepare"],
    );
    line(
        "playbackWarmDecode",
        &receipt["metrics"]["playback"]["warmDecode"],
    );
    line(
        "playbackColdSeek",
        &receipt["metrics"]["playback"]["coldSeek"],
    );
    line("commandBatch100", &receipt["metrics"]["commandBatch100"]);
    line("renderMgCacheHit", &receipt["metrics"]["renderMgCacheHit"]);
    line(
        "hybridBehindWarm",
        &receipt["metrics"]["renderHybridBehindSubject"]["warm"],
    );
    line("exportFfv1", &receipt["metrics"]["exportFfv1"]);
    line("exportH264", &receipt["metrics"]["exportH264Delivery"]);
    println!(
        "[m4-perf] parentPeakRssBytes={:?} webScene={} hevcAlpha={} c05={}",
        final_rss,
        receipt["metrics"]["renderWebScene"]["status"],
        capabilities["hevcAlphaPreferredBake"]["status"],
        c05["status"],
    );
}
