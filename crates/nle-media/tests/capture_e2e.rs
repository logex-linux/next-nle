#![cfg(feature = "external-tools")]

#[path = "../../../tests/benchmarks/fixtures.rs"]
pub mod fixtures;

use next_nle_contracts::I64Micros;
use nle_media::capture::CaptureOptions;
use nle_media::consistency::ParityRequest;
use nle_media::export::ExportProfile;
use nle_media::quality::QualityOptions;
use nle_media::{Ffmpeg, Frame, ProjectRoot, RenderEngine};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs::{self, FileTimes};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nle-capture-e2e-{}-{}",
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

fn real_tools() -> Ffmpeg {
    let ffmpeg = fixtures::tools();
    let version = ffmpeg.run(&["-version".into()], None, 64 * 1024).unwrap();
    assert!(
        String::from_utf8(version)
            .unwrap()
            .starts_with("ffmpeg version"),
        "external-tools regression requires the real FFmpeg executable"
    );
    ffmpeg
}

fn evidence_dir(label: &str) -> PathBuf {
    let base = std::env::var_os("NLE_CAPTURE_EVIDENCE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp/next-nle-m2-contact-evidence"));
    fs::create_dir_all(&base).unwrap();
    let metadata = fs::symlink_metadata(&base).unwrap();
    assert!(
        metadata.is_dir() && !metadata.file_type().is_symlink(),
        "evidence parent must be a real directory"
    );
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    for attempt in 0..100 {
        let path = base.join(format!("{label}-{}-{nonce}-{attempt}", std::process::id()));
        match fs::create_dir(&path) {
            Ok(()) => return path,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("could not create evidence directory: {error}"),
        }
    }
    panic!("could not allocate a fresh evidence directory")
}

fn copy_contact_sheets(root: &ProjectRoot, destination: &Path, sheets: &[Value]) {
    for (index, sheet) in sheets.iter().enumerate() {
        let source = root.resolve(sheet["path"].as_str().unwrap()).unwrap();
        let sheet_id = sheet["sheetId"].as_str().unwrap();
        let target = destination.join(format!("{index:02}-{sheet_id}.png"));
        fs::copy(&source, &target).unwrap();
        assert_eq!(nle_media::hash_file(&target).unwrap(), sheet["sha256"]);
        println!("contact evidence: {}", target.display());
    }
}

fn time_micros(value: &Value) -> i64 {
    nle_core::timeline::micros(value).unwrap()
}

fn frame_times(frames: &[Value]) -> Vec<i64> {
    frames
        .iter()
        .map(|frame| time_micros(&frame["timeMicros"]))
        .collect()
}

fn set_old_mtime(path: &Path) -> SystemTime {
    let old = UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_times(FileTimes::new().set_modified(old))
        .unwrap();
    old
}

fn decode_video(ffmpeg: &Ffmpeg, path: &Path, frame_count: usize, frame_bytes: usize) -> Vec<u8> {
    let decoded = ffmpeg
        .run(
            &[
                "-i".into(),
                path.as_os_str().to_owned(),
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
            frame_count * frame_bytes,
        )
        .unwrap();
    assert_eq!(decoded.len(), frame_count * frame_bytes);
    decoded
}

struct SheetState {
    file_hash: String,
    decoded_hash: String,
    decoded_len: usize,
    modified: SystemTime,
}

fn inspect_contact_sheet(
    ffmpeg: &Ffmpeg,
    root: &ProjectRoot,
    sheet: &Value,
    expected_width: u32,
    expected_height: u32,
) -> SheetState {
    let path = root.resolve(sheet["path"].as_str().unwrap()).unwrap();
    let file_hash = nle_media::hash_file(&path).unwrap();
    assert_eq!(file_hash, sheet["sha256"].as_str().unwrap());

    let probe = ffmpeg.probe(root, sheet["path"].as_str().unwrap()).unwrap();
    let video = probe["streams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|stream| stream["kind"] == "video")
        .unwrap();
    assert_eq!(video["codec"], "png");
    assert_eq!(video["width"].as_u64(), Some(u64::from(expected_width)));
    assert_eq!(video["height"].as_u64(), Some(u64::from(expected_height)));

    let decoded = ffmpeg
        .run(
            &[
                "-i".into(),
                path.as_os_str().to_owned(),
                "-map".into(),
                "0:v:0".into(),
                "-frames:v".into(),
                "1".into(),
                "-pix_fmt".into(),
                "rgba".into(),
                "-f".into(),
                "rawvideo".into(),
                "pipe:1".into(),
            ],
            None,
            (expected_width * expected_height * 4) as usize,
        )
        .unwrap();
    assert_eq!(
        decoded.len(),
        (expected_width * expected_height * 4) as usize
    );
    SheetState {
        file_hash,
        decoded_hash: format!("sha256:{}", nle_media::digest(&decoded)),
        decoded_len: decoded.len(),
        modified: fs::metadata(&path).unwrap().modified().unwrap(),
    }
}

fn mg_track(
    track_id: &str,
    clip_id: &str,
    start_micros: i64,
    key: &nle_media::mg::MgKey,
    ordinal: usize,
) -> Value {
    json!({
        "id": track_id,
        "kind": "mg",
        "name": format!("MG capture fixture {ordinal}"),
        "muted": false,
        "locked": false,
        "clips": [{
            "type": "mg",
            "id": clip_id,
            "name": format!("MG clip {ordinal}"),
            "startMicros": start_micros.to_string(),
            "durationMicros": "10000",
            "shotId": key.shot_id,
            "seed": key.seed,
            "props": key.props,
            "handoff": key.handoff_in
        }]
    })
}

#[test]
fn auto_mg_ffv1_capture_orders_exact_times_and_keeps_all_candidates_in_sheets() {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = real_tools();
    let engine = RenderEngine::new(root.clone(), ffmpeg.clone(), 1024 * 1024);

    let mut project = fixtures::project(64, 64);
    project["timebase"]["fps"] = json!({"numerator": 1, "denominator": 1});
    let specifications = [
        (
            "aaaaaaaa-0000-4000-8000-000000000001",
            "bbbbbbbb-0000-4000-8000-000000000001",
            0_i64,
        ),
        (
            "aaaaaaaa-0000-4000-8000-000000000002",
            "bbbbbbbb-0000-4000-8000-000000000002",
            10_000_i64,
        ),
        (
            "aaaaaaaa-0000-4000-8000-000000000003",
            "bbbbbbbb-0000-4000-8000-000000000003",
            20_000_i64,
        ),
    ];
    let mut tracks = Vec::new();
    for (ordinal, (track_id, clip_id, start)) in specifications.into_iter().enumerate() {
        let mut key = fixtures::mg_key(&project);
        key.shot_id = format!("capture-e2e-mg-{ordinal}");
        key.props = json!({"ordinal": ordinal});
        key.codec = "ffv1".into();
        key.duration_micros = Some(I64Micros::from_i64(10_000));
        let frame = fixtures::rgba_at(64, 64, ordinal as u32);
        let cache = nle_media::mg::bake_rgba(&root, &ffmpeg, key.clone(), [frame.clone()]).unwrap();
        assert_eq!(cache.encoded_codec, "ffv1");
        assert_eq!(cache.frame_count, 1);
        assert_eq!(cache.frame(&root, 0).unwrap().rgba, frame.rgba);
        let encoded = root.resolve(&cache.encoded_relative_path).unwrap();
        let probe = ffmpeg.probe(&root, &cache.encoded_relative_path).unwrap();
        assert_eq!(probe["streams"][0]["codec"], "ffv1");
        let decoded = decode_video(&ffmpeg, &encoded, 1, 64 * 64 * 4);
        assert_eq!(decoded.as_slice(), frame.rgba.as_ref());

        tracks.push(mg_track(
            track_id,
            clip_id,
            start,
            &cache.determinants,
            ordinal,
        ));
        engine.bind_mg(clip_id.to_owned(), cache);
    }
    tracks.reverse();
    project["tracks"] = Value::Array(tracks);
    let track_starts: Vec<_> = project["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|track| time_micros(&track["clips"][0]["startMicros"]))
        .collect();
    assert_eq!(track_starts, vec![20_000, 10_000, 0]);

    let snapshot = engine
        .snapshot(nle_core::Editor::new(project).unwrap().snapshot(), None)
        .unwrap();
    let options: CaptureOptions = serde_json::from_value(json!({
        "autoMg": true,
        "sampleCount": 4,
        "columns": 2,
        "thumbnailWidth": 128
    }))
    .unwrap();
    let first = engine.capture_window(&snapshot, &options).unwrap();
    assert_eq!(first["cacheHit"], false);

    let windows = first["motionWindows"].as_array().unwrap();
    let sheets = first["contactSheets"].as_array().unwrap();
    let representatives = first["representativeFrames"].as_array().unwrap();
    assert_eq!(windows.len(), 3);
    assert_eq!(sheets.len(), 3);
    assert_eq!(representatives.len(), 9);
    assert_eq!(first["candidateFrameCount"], 12);

    let expected_candidates = [
        vec![0_i64, 3_333, 6_666, 9_999],
        vec![10_000_i64, 13_333, 16_666, 19_999],
        vec![20_000_i64, 23_333, 26_666, 29_999],
    ];
    let mut expected_representatives = Vec::new();
    for (index, window) in windows.iter().enumerate() {
        assert_eq!(
            time_micros(&window["startTimeMicros"]),
            index as i64 * 10_000
        );
        assert_eq!(window["candidateCount"], 4);
        let frames = window["frames"].as_array().unwrap();
        assert_eq!(frames.len(), 4);
        assert_eq!(frame_times(frames), expected_candidates[index]);
        assert_eq!(sheets[index]["windowId"], window["windowId"]);
        assert_eq!(sheets[index]["frameCount"], 4);

        let frame_paths: BTreeSet<_> = frames
            .iter()
            .map(|frame| frame["path"].as_str().unwrap())
            .collect();
        let selected: Vec<_> = representatives
            .iter()
            .filter(|frame| frame_paths.contains(frame["path"].as_str().unwrap()))
            .collect();
        assert_eq!(selected.len(), 3);
        let purposes: BTreeSet<_> = selected
            .iter()
            .map(|frame| frame["purpose"].as_str().unwrap())
            .collect();
        assert_eq!(purposes, BTreeSet::from(["opening", "action", "result"]));
        let action = time_micros(&window["sampledActionPeakTimeMicros"]);
        let mut representative_times = vec![
            expected_candidates[index][0],
            action,
            expected_candidates[index][3],
        ];
        representative_times.sort_unstable();
        expected_representatives.extend(representative_times);
    }
    expected_representatives.sort_unstable();
    let representative_times = frame_times(representatives);
    assert_eq!(representative_times, expected_representatives);
    assert!(representative_times
        .windows(2)
        .all(|pair| pair[0] < pair[1]));
    assert!(representatives.iter().all(|frame| frame["frame"] == 0));

    let latest = representatives.last().unwrap();
    let mut expected_freeze = latest.clone();
    expected_freeze.as_object_mut().unwrap().remove("frameId");
    expected_freeze.as_object_mut().unwrap().remove("purpose");
    assert_eq!(first["finalFreezeFrame"], expected_freeze);
    assert_eq!(first["finalFreezeFrame"]["timeMicros"], "29999");
    assert_eq!(first["finalFreezeFrame"]["frame"], 0);

    // 128px thumbnails of 64px frames, two columns, two rows, plus 20px labels.
    let sheet_width = 256_u32;
    let sheet_height = 296_u32;
    let mut sheet_states = Vec::new();
    for sheet in sheets {
        sheet_states.push(inspect_contact_sheet(
            &ffmpeg,
            &root,
            sheet,
            sheet_width,
            sheet_height,
        ));
    }

    let artifacts = first["artifacts"].as_array().unwrap();
    let old_mtime = UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    for artifact in artifacts {
        let path = root.resolve(artifact["path"].as_str().unwrap()).unwrap();
        assert_eq!(set_old_mtime(&path), old_mtime);
    }
    let receipt = root
        .resolve(first["relativePath"].as_str().unwrap())
        .unwrap();
    assert_eq!(set_old_mtime(&receipt), old_mtime);
    for state in &mut sheet_states {
        state.modified = old_mtime;
    }

    let second = engine.capture_window(&snapshot, &options).unwrap();
    assert_eq!(second["cacheHit"], true);
    let mut expected_second = first.clone();
    expected_second["cacheHit"] = true.into();
    assert_eq!(second, expected_second);
    for artifact in artifacts {
        let path = root.resolve(artifact["path"].as_str().unwrap()).unwrap();
        assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), old_mtime);
    }
    assert_eq!(
        fs::metadata(receipt).unwrap().modified().unwrap(),
        old_mtime
    );
    for (sheet, before) in sheets.iter().zip(&sheet_states) {
        let after = inspect_contact_sheet(&ffmpeg, &root, sheet, sheet_width, sheet_height);
        assert_eq!(after.file_hash, before.file_hash);
        assert_eq!(after.decoded_hash, before.decoded_hash);
        assert_eq!(after.decoded_len, before.decoded_len);
        assert_eq!(after.modified, before.modified);
    }

    let evidence = evidence_dir("auto-mg");
    copy_contact_sheets(&root, &evidence, sheets);
}

#[test]
fn real_ffv1_alpha_loss_fails_export_parity_and_schema_valid_audit() {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = real_tools();
    let engine = RenderEngine::new(root.clone(), ffmpeg.clone(), 1024 * 1024);

    let mut project = fixtures::project(64, 64);
    let mut key = fixtures::mg_key(&project);
    key.codec = "ffv1".into();
    key.duration_micros = Some(I64Micros::from_i64(100_000));
    let frames = fixtures::rgba_frames(64, 64, 3);
    let cache = nle_media::mg::bake_rgba(&root, &ffmpeg, key, frames).unwrap();
    fixtures::add_mg(&mut project, &cache.determinants);
    project["tracks"][0]["clips"][0]["durationMicros"] = "100000".into();
    engine.bind_mg("55555555-5555-4555-8555-555555555556".into(), cache);
    let snapshot = engine
        .snapshot(nle_core::Editor::new(project).unwrap().snapshot(), None)
        .unwrap();

    let reference = engine
        .export_lossless(&snapshot, "exports/reference.mkv", 0, 100_000)
        .unwrap();
    assert_eq!(reference["codec"], "ffv1");
    assert_eq!(reference["frameCount"], 3);

    let reference_path = root.resolve("exports/reference.mkv").unwrap();
    let destroyed_path = root.output("exports/alpha-destroyed.mkv").unwrap();
    ffmpeg
        .run(
            &[
                "-n".into(),
                "-i".into(),
                reference_path.as_os_str().to_owned(),
                "-map".into(),
                "0".into(),
                "-vf".into(),
                "colorchannelmixer=aa=0".into(),
                "-c:v".into(),
                "ffv1".into(),
                "-pix_fmt".into(),
                "bgra".into(),
                "-c:a".into(),
                "copy".into(),
                destroyed_path.as_os_str().to_owned(),
            ],
            None,
            1024,
        )
        .unwrap();
    let destroyed_probe = ffmpeg.probe(&root, "exports/alpha-destroyed.mkv").unwrap();
    assert_eq!(destroyed_probe["streams"][0]["codec"], "ffv1");
    assert_eq!(destroyed_probe["streams"][0]["width"], 64);
    assert_eq!(destroyed_probe["streams"][0]["height"], 64);

    let destroyed = decode_video(&ffmpeg, &destroyed_path, 3, 64 * 64 * 4);
    for (index, decoded) in destroyed.chunks_exact(64 * 64 * 4).enumerate() {
        assert!(
            decoded.chunks_exact(4).all(|pixel| pixel[3] == 0),
            "destroyed export frame {index} still has alpha"
        );
        let actual = Frame::new(64, 64, decoded.to_vec()).unwrap();
        let preview = engine
            .render_frame(
                &snapshot,
                nle_media::export::frame_time(
                    0,
                    index as u64,
                    &snapshot.project["timebase"]["fps"],
                )
                .unwrap(),
            )
            .unwrap();
        let metrics = nle_media::consistency::compare(&preview, &actual, 8).unwrap();
        assert_eq!(metrics.rgb_mae, 0.0);
        assert!(metrics.alpha_mae > 0.0);
    }

    let times = [0_i64, 33_334, 99_999];
    let parity = engine
        .export_parity(ParityRequest {
            snapshot: &snapshot,
            locator: "exports/alpha-destroyed.mkv",
            start_us: 0,
            times_us: &times,
            profile: ExportProfile::Ffv1,
            audio_end_us: None,
        })
        .unwrap();
    let parity_frames = parity["frames"].as_array().unwrap();
    assert_eq!(parity_frames.len(), times.len());
    for frame in parity_frames {
        assert_eq!(frame["ptsWithinContainerTick"], true);
        assert_eq!(frame["pixels"]["rgbMae"], 0.0);
        assert!(frame["pixels"]["alphaMae"].as_f64().unwrap() > 0.0);
        assert_ne!(frame["referenceHash"], frame["decodedHash"]);
    }

    let capture: CaptureOptions = serde_json::from_value(json!({
        "sampleCount": 3,
        "columns": 2,
        "thumbnailWidth": 96
    }))
    .unwrap();
    let mut quality = QualityOptions::defaults();
    quality.capture = capture;
    quality.export_locator = Some("exports/alpha-destroyed.mkv".into());
    quality.export_profile = ExportProfile::Ffv1;
    quality.export_times_micros = Some(times.into_iter().map(I64Micros::from_i64).collect());
    let audited = engine.quality_audit(&snapshot, &quality).unwrap();
    let audit = &audited["audit"];
    nle_core::schema::contract(nle_core::schema::Contract::Audit)
        .validate(audit)
        .unwrap();
    assert_eq!(audit["status"], "fail");
    assert!(audit["summary"]["failed"].as_u64().unwrap() >= 1);
    let export_check = audit["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["category"] == "export_parity")
        .unwrap();
    assert_eq!(export_check["severity"], "error");
    assert_eq!(export_check["status"], "fail");
    for frame in audited["exportParity"]["frames"].as_array().unwrap() {
        assert_eq!(frame["pixels"]["rgbMae"], 0.0);
        assert!(frame["pixels"]["alphaMae"].as_f64().unwrap() > 0.0);
    }

    let evidence = evidence_dir("alpha-loss-audit");
    copy_contact_sheets(&root, &evidence, audit["contactSheets"].as_array().unwrap());
}

fn foreground_frame(size: u32, outside_safe_area: bool) -> Frame {
    let mut rgba = vec![0; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let inside = (5..=size - 6).contains(&x) && (5..=size - 6).contains(&y);
            let alpha = if outside_safe_area || inside { 255 } else { 0 };
            let i = ((y * size + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&[32, 64, 96, alpha]);
        }
    }
    Frame::new(size, size, rgba).unwrap()
}

fn quality_safe_area_fixture(
    with_footage: bool,
    outside_safe_area: bool,
) -> (Scratch, RenderEngine, nle_media::RenderSnapshot) {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = real_tools();
    let engine = RenderEngine::new(root.clone(), ffmpeg.clone(), 1024 * 1024);
    let mut project = fixtures::project(96, 96);
    project["timebase"]["fps"] = json!({"numerator": 1, "denominator": 1});
    let mut tracks = Vec::new();
    if with_footage {
        fixtures::generate_av(&ffmpeg, &root, "media/plate.mp4");
        let content_hash = nle_media::hash_file(&root.resolve("media/plate.mp4").unwrap()).unwrap();
        project["assets"] = json!([{
            "id": "33333333-3333-4333-8333-333333333340",
            "kind": "footage",
            "relativePath": "media/plate.mp4",
            "contentHash": content_hash
        }]);
        tracks.push(json!({
            "id": "44444444-4444-4444-8444-444444444440",
            "kind": "video",
            "name": "Opaque plate",
            "muted": false,
            "locked": false,
            "clips": [{
                "type": "footage",
                "id": "55555555-5555-4555-8555-555555555540",
                "name": "Opaque plate",
                "startMicros": "0",
                "durationMicros": "100000",
                "sourceInMicros": "0",
                "assetId": "33333333-3333-4333-8333-333333333340",
                "playbackRate": {"numerator": 1, "denominator": 1}
            }]
        }));
    }
    let mut key = fixtures::mg_key(&project);
    key.shot_id = if outside_safe_area {
        "foreground-outside-safe-area"
    } else {
        "foreground-inside-safe-area"
    }
    .into();
    key.codec = "ffv1".into();
    key.duration_micros = Some(I64Micros::from_i64(100_000));
    let cache = nle_media::mg::bake_rgba(
        &root,
        &ffmpeg,
        key.clone(),
        [foreground_frame(96, outside_safe_area)],
    )
    .unwrap();
    tracks.push(json!({
        "id": "44444444-4444-4444-8444-444444444445",
        "kind": "mg",
        "name": "MG foreground",
        "muted": false,
        "locked": false,
        "clips": [{
            "type": "mg",
            "id": "55555555-5555-4555-8555-555555555556",
            "name": "MG foreground",
            "startMicros": "0",
            "durationMicros": "100000",
            "shotId": key.shot_id,
            "seed": key.seed,
            "props": key.props,
            "handoff": key.handoff_in
        }]
    }));
    project["tracks"] = Value::Array(tracks);
    engine.bind_mg("55555555-5555-4555-8555-555555555556".into(), cache);
    let snapshot = engine
        .snapshot(nle_core::Editor::new(project).unwrap().snapshot(), None)
        .unwrap();
    (scratch, engine, snapshot)
}

fn quality_options() -> QualityOptions {
    serde_json::from_value(json!({
        "capture": {
            "startMicros": "0",
            "endMicros": "100000",
            "sampleCount": 2,
            "columns": 2,
            "thumbnailWidth": 96
        }
    }))
    .unwrap()
}

fn safe_area_status(audited: &Value) -> &str {
    audited["audit"]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["category"] == "safe_area")
        .unwrap()["status"]
        .as_str()
        .unwrap()
}

#[test]
fn quality_layout_jump_requires_two_distinct_sample_times() {
    let (_scratch, engine, snapshot) = quality_safe_area_fixture(false, false);
    let status = |capture: Value| {
        let mut options = quality_options();
        options.capture = serde_json::from_value(capture).unwrap();
        let audited = engine.quality_audit(&snapshot, &options).unwrap();
        nle_core::schema::contract(nle_core::schema::Contract::Audit)
            .validate(&audited["audit"])
            .unwrap();
        assert_eq!(engine.quality_audit(&snapshot, &options).unwrap(), audited);
        audited["audit"]["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|check| check["category"] == "layout_jump")
            .unwrap()["status"]
            .clone()
    };
    assert_eq!(
        status(json!({"startMicros":"0","endMicros":"100000","sampleCount":1})),
        "blocked"
    );
    assert_eq!(status(json!({"timesMicros":["0","0"]})), "blocked");
    assert_eq!(status(json!({"timesMicros":["0","99999"]})), "pass");
}

/// Genuine media fixture: a real FFmpeg-encoded H.264 plate that holds one dark
/// shade for the first second and a bright shade for the second, so adjacent
/// samples either match (stable pair) or change combined RGB deliberately.
fn generate_two_tone_plate(ffmpeg: &Ffmpeg, root: &ProjectRoot, locator: &str) {
    let path = root.output(locator).unwrap();
    ffmpeg
        .run(
            &[
                "-n".into(),
                "-f".into(),
                "lavfi".into(),
                "-i".into(),
                "color=c=0x202020:size=64x36:rate=2:duration=1".into(),
                "-f".into(),
                "lavfi".into(),
                "-i".into(),
                "color=c=0xf0f0f0:size=64x36:rate=2:duration=1".into(),
                "-f".into(),
                "lavfi".into(),
                "-i".into(),
                "sine=frequency=997:sample_rate=48000:duration=2".into(),
                "-filter_complex".into(),
                "[0:v][1:v]concat=n=2:v=1:a=0[v]".into(),
                "-map".into(),
                "[v]".into(),
                "-map".into(),
                "2:a".into(),
                "-c:v".into(),
                "libx264".into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
                "-c:a".into(),
                "aac".into(),
                "-t".into(),
                "2".into(),
                "-threads".into(),
                "2".into(),
                path.into(),
            ],
            None,
            1024,
        )
        .unwrap();
}

fn quality_layout_jump_fixture() -> (Scratch, RenderEngine, nle_media::RenderSnapshot) {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = real_tools();
    let engine = RenderEngine::new(root.clone(), ffmpeg.clone(), 1024 * 1024);
    let mut project = fixtures::project(96, 96);
    project["timebase"]["fps"] = json!({"numerator": 2, "denominator": 1});
    generate_two_tone_plate(&ffmpeg, &root, "media/plate.mp4");
    let content_hash = nle_media::hash_file(&root.resolve("media/plate.mp4").unwrap()).unwrap();
    project["assets"] = json!([{
        "id": "33333333-3333-4333-8333-333333333341",
        "kind": "footage",
        "relativePath": "media/plate.mp4",
        "contentHash": content_hash
    }]);
    project["tracks"] = json!([{
        "id": "44444444-4444-4444-8444-444444444441",
        "kind": "video",
        "name": "Two-tone plate",
        "muted": false,
        "locked": false,
        "clips": [{
            "type": "footage",
            "id": "55555555-5555-4555-8555-555555555541",
            "name": "Two-tone plate",
            "startMicros": "0",
            "durationMicros": "2000000",
            "sourceInMicros": "0",
            "assetId": "33333333-3333-4333-8333-333333333341",
            "playbackRate": {"numerator": 1, "denominator": 1}
        }]
    }]);
    let snapshot = engine
        .snapshot(nle_core::Editor::new(project).unwrap().snapshot(), None)
        .unwrap();
    (scratch, engine, snapshot)
}

#[test]
fn quality_layout_jump_fails_when_adjacent_genuine_samples_change_combined_rgb() {
    let (_scratch, engine, snapshot) = quality_layout_jump_fixture();
    let audit = |capture: Value| {
        let options: QualityOptions = serde_json::from_value(json!({"capture": capture})).unwrap();
        assert_eq!(options.max_layout_jump, 0.12);
        let audited = engine.quality_audit(&snapshot, &options).unwrap();
        nle_core::schema::contract(nle_core::schema::Contract::Audit)
            .validate(&audited["audit"])
            .unwrap();
        assert_eq!(engine.quality_audit(&snapshot, &options).unwrap(), audited);
        audited
    };
    let layout = |audited: &Value| {
        let checks = audited["audit"]["checks"].as_array().unwrap();
        let check = checks
            .iter()
            .find(|check| check["category"] == "layout_jump")
            .unwrap();
        let window = &audited["audit"]["motionWindows"][0];
        (
            check["status"].as_str().unwrap().to_string(),
            check["message"].as_str().unwrap().to_string(),
            window["metrics"]["layoutJumpScore"].as_f64().unwrap(),
        )
    };

    let sampled = |audited: &Value| {
        audited["capture"]["motionWindows"][0]["frames"]
            .as_array()
            .unwrap()
            .iter()
            .map(|frame| {
                (
                    frame["frame"].as_u64().unwrap(),
                    time_micros(&frame["timeMicros"]),
                )
            })
            .collect::<Vec<_>>()
    };

    // Stable adjacent global samples inside the first constant-color second.
    let stable = audit(json!({
        "timesMicros": ["0", "500000"],
        "columns": 2,
        "thumbnailWidth": 96
    }));
    let (status, message, score) = layout(&stable);
    assert_eq!(status, "pass");
    assert_eq!(
        score, 0.0,
        "adjacent identical plate samples keep a zero delta"
    );
    assert!(message.contains("delta=0.000000"));
    assert!(message.contains("limit=0.120000"));
    assert_eq!(
        sampled(&stable),
        vec![(0, 0_i64), (1, 500_000_i64)],
        "stable capture must sample distinct global frames 0 and 1"
    );

    // Adjacent global samples straddling the genuine source cut: combined RGB
    // changes enough to exceed the unchanged 0.12 layout_jump threshold.
    let jumping = audit(json!({
        "timesMicros": ["500000", "1000000"],
        "columns": 2,
        "thumbnailWidth": 96
    }));
    let (status, _message, score) = layout(&jumping);
    assert_eq!(status, "fail");
    assert!(
        score > 0.12,
        "real sampled RGB delta {score} must exceed the 0.12 threshold"
    );
    assert!(score < 1.0);
    assert_eq!(jumping["audit"]["status"], "fail");
    assert_eq!(
        sampled(&jumping),
        vec![(1, 500_000_i64), (2, 1_000_000_i64)],
        "jumping capture must sample distinct global frames 1 and 2"
    );

    let evidence = evidence_dir("layout-jump-fail");
    copy_contact_sheets(
        &engine.root,
        &evidence,
        jumping["audit"]["contactSheets"].as_array().unwrap(),
    );
}

#[test]
fn quality_safe_area_uses_foreground_alpha_not_opaque_footage() {
    let (_scratch, engine, snapshot) = quality_safe_area_fixture(true, false);
    let audited = engine.quality_audit(&snapshot, &quality_options()).unwrap();
    nle_core::schema::contract(nle_core::schema::Contract::Audit)
        .validate(&audited["audit"])
        .unwrap();
    assert_eq!(safe_area_status(&audited), "pass");
    assert_eq!(
        audited["audit"]["motionWindows"][0]["metrics"]["safeAreaViolations"],
        0
    );
}

#[test]
fn quality_safe_area_keeps_actual_outside_mg_failure() {
    let (_scratch, engine, snapshot) = quality_safe_area_fixture(false, true);
    let audited = engine.quality_audit(&snapshot, &quality_options()).unwrap();
    assert_eq!(safe_area_status(&audited), "fail");
    assert!(
        audited["audit"]["motionWindows"][0]["metrics"]["safeAreaViolations"]
            .as_u64()
            .unwrap()
            > 0
    );
}
