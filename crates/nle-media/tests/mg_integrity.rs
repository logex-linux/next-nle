#![cfg(feature = "external-tools")]

use nle_media::mg::{bake_rgba, MgKey};
use nle_media::{Ffmpeg, Frame, MediaConfig, ProjectRoot};
use serde_json::json;
use std::io::{Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "nle-mg-integrity-{}-{nonce}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

fn key() -> MgKey {
    serde_json::from_value(json!({
        "shotId": "integrity-shot",
        "sourceHash": format!("sha256:{}", nle_media::digest(b"integrity-source")),
        "props": {},
        "viewport": {
            "id": "11111111-1111-4111-8111-111111111111",
            "width": 8, "height": 8, "aspectRatio": "1:1",
            "safeArea": {"top": 0.1, "right": 0.1, "bottom": 0.1, "left": 0.1}
        },
        "seed": 42,
        "handoffIn": {},
        "handoffOut": {},
        "codec": "ffv1",
        "fps": {"numerator": 2, "denominator": 1}
    }))
    .unwrap()
}

fn frames() -> Vec<Frame> {
    (0..2)
        .map(|n| {
            let mut rgba = vec![0; 8 * 8 * 4];
            for pixel in rgba.chunks_exact_mut(4) {
                pixel.copy_from_slice(&[40 + n * 80, 90, 160, 128 + n * 100]);
            }
            Frame::new(8, 8, rgba).unwrap()
        })
        .collect()
}

fn mtime(path: &std::path::Path) -> std::time::SystemTime {
    std::fs::metadata(path).unwrap().modified().unwrap()
}

#[test]
fn same_length_encoded_corruption_is_rejected_on_reuse_without_rewrites() {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = Ffmpeg::discover(MediaConfig::default()).unwrap();
    assert!(ffmpeg.encoders().unwrap().iter().any(|c| c == "ffv1"));
    let key = key();
    let frames = frames();
    let first = bake_rgba(&root, &ffmpeg, key.clone(), frames.clone()).unwrap();
    assert_eq!(first.encoded_codec, "ffv1");
    assert_eq!(first.frame(&root, 0).unwrap().rgba, frames[0].rgba);
    assert_eq!(first.frame(&root, 1).unwrap().rgba, frames[1].rgba);

    let raw = root.resolve(&first.relative_path).unwrap();
    let encoded = root.resolve(&first.encoded_relative_path).unwrap();
    let manifest = root
        .output(&format!(".mg-cache/{}.json", first.key))
        .unwrap();
    let before = [mtime(&raw), mtime(&encoded), mtime(&manifest)];

    // Reuse the original unbound key, then the bound same key. Neither path
    // may rewrite artifacts, manifests, or their mtimes.
    for reuse_key in [&key, &first.determinants] {
        let reused = bake_rgba(&root, &ffmpeg, reuse_key.clone(), frames.clone()).unwrap();
        assert_eq!(reused.key, first.key);
        assert_eq!(reused.frame_hashes, first.frame_hashes);
        assert_eq!(reused.encoded_bytes, first.encoded_bytes);
        assert_eq!(reused.codec_validation, first.codec_validation);
        assert_eq!([mtime(&raw), mtime(&encoded), mtime(&manifest)], before);
    }

    // Flip actual encoded content without changing its size, defeating the
    // old length-only reuse check.
    let original_len = std::fs::metadata(&encoded).unwrap().len();
    assert!(original_len > 2);
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&encoded)
        .unwrap();
    file.seek(SeekFrom::Start(original_len / 2)).unwrap();
    let mut byte = [0];
    use std::io::Read;
    file.read_exact(&mut byte).unwrap();
    file.seek(SeekFrom::Start(original_len / 2)).unwrap();
    file.write_all(&[byte[0] ^ 0x80]).unwrap();
    drop(file);
    assert_eq!(std::fs::metadata(&encoded).unwrap().len(), original_len);
    let after_corruption = [mtime(&raw), mtime(&encoded), mtime(&manifest)];

    let error = bake_rgba(&root, &ffmpeg, first.determinants.clone(), frames.clone()).unwrap_err();
    assert_eq!(error.code, "CACHE_CORRUPT");
    assert!(error.message.contains("digest"));
    assert_eq!(
        [mtime(&raw), mtime(&encoded), mtime(&manifest)],
        after_corruption
    );

    // Raw frame integrity remains independently enforced.
    let mut raw_file = std::fs::OpenOptions::new().write(true).open(&raw).unwrap();
    raw_file.write_all(&[0xff]).unwrap();
    drop(raw_file);
    assert_eq!(first.frame(&root, 0).unwrap_err().code, "CACHE_CORRUPT");
}

#[test]
fn reuse_requires_checksum_metadata_and_never_repairs_in_place() {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = Ffmpeg::discover(MediaConfig::default()).unwrap();
    let first = bake_rgba(&root, &ffmpeg, key(), frames()).unwrap();
    let manifest = root
        .output(&format!(".mg-cache/{}.json", first.key))
        .unwrap();
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
    assert!(value["codecValidation"]["cacheEpoch"].as_u64().unwrap() >= 3);
    assert!(value["codecValidation"]["encodedSha256"]
        .as_str()
        .is_some_and(|digest| digest.starts_with("sha256:")));
    // Simulate a pre-checksum manifest, including one still carrying old
    // codec-validation evidence. It must not authorize admission.
    value["codecValidation"]
        .as_object_mut()
        .unwrap()
        .remove("encodedSha256");
    std::fs::write(&manifest, serde_json::to_vec(&value).unwrap()).unwrap();
    let before = mtime(&manifest);
    assert_eq!(
        bake_rgba(&root, &ffmpeg, first.determinants, frames())
            .unwrap_err()
            .code,
        "CACHE_CORRUPT"
    );
    assert_eq!(mtime(&manifest), before);
}
fn temp_files(directory: &std::path::Path) -> Vec<String> {
    std::fs::read_dir(directory)
        .unwrap()
        .filter_map(|entry| {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            name.starts_with(".tmp-").then_some(name)
        })
        .collect()
}
#[test]
fn same_key_manifest_publication_failure_reports_error_without_temp_residue() {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = Ffmpeg::discover(MediaConfig::default()).unwrap();
    let first = bake_rgba(&root, &ffmpeg, key(), frames()).unwrap();
    let manifest = root
        .output(&format!(".mg-cache/{}.json", first.key))
        .unwrap();
    let raw = root.resolve(&first.relative_path).unwrap();
    let raw_before = std::fs::read(&raw).unwrap();
    std::fs::remove_file(&manifest).unwrap();
    std::fs::create_dir(&manifest).unwrap();

    let error = bake_rgba(&root, &ffmpeg, first.determinants.clone(), frames()).unwrap_err();
    assert_eq!(error.code, "IO", "{}", error.message);
    assert!(manifest.is_dir());
    assert_eq!(std::fs::read(&raw).unwrap(), raw_before);
    let cache_dir = root
        .output(".mg-cache/.sentinel")
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    assert!(temp_files(&cache_dir).is_empty());
}

#[test]
fn raw_path_publication_failure_reports_error_without_temp_residue() {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = Ffmpeg::discover(MediaConfig::default()).unwrap();
    let first = bake_rgba(&root, &ffmpeg, key(), frames()).unwrap();
    let raw = root.resolve(&first.relative_path).unwrap();
    let manifest = root
        .output(&format!(".mg-cache/{}.json", first.key))
        .unwrap();
    let encoded = root.resolve(&first.encoded_relative_path).unwrap();
    let encoded_before = std::fs::read(&encoded).unwrap();
    std::fs::remove_file(&manifest).unwrap();
    std::fs::remove_file(&raw).unwrap();
    std::fs::create_dir(&raw).unwrap();

    let error = bake_rgba(&root, &ffmpeg, first.determinants.clone(), frames()).unwrap_err();
    assert_eq!(error.code, "IO", "{}", error.message);
    assert!(raw.is_dir());
    assert!(!manifest.exists());
    assert_eq!(std::fs::read(&encoded).unwrap(), encoded_before);
    let cache_dir = root
        .output(".mg-cache/.sentinel")
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    assert!(temp_files(&cache_dir).is_empty());
}

#[test]
fn competing_bakes_do_not_replace_the_first_admitted_frames() {
    use nle_media::mg::bake_frames;
    use std::sync::Barrier;

    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = Ffmpeg::discover(MediaConfig::default()).unwrap();
    let ready = Barrier::new(2);
    let run = |offset: u8| {
        let input = frames().into_iter().map(|frame| {
            let mut rgba = frame.rgba.to_vec();
            rgba[0] += offset;
            Frame::new(frame.width, frame.height, rgba)
        });
        bake_frames(
            &root,
            &ffmpeg,
            key(),
            input.chain(std::iter::from_fn(|| {
                ready.wait();
                None
            })),
        )
    };
    let (a, b) = std::thread::scope(|scope| {
        let a = scope.spawn(|| run(0));
        let b = run(1);
        (a.join().unwrap(), b)
    });
    let (winner, loser) = match (a, b) {
        (Ok(winner), Err(loser)) | (Err(loser), Ok(winner)) => (winner, loser),
        other => panic!("expected one admitted bake and one conflict: {other:?}"),
    };
    assert_eq!(loser.code, "NONDETERMINISTIC_MG");
    let bytes = std::fs::read(root.resolve(&winner.relative_path).unwrap()).unwrap();
    assert_eq!(
        winner.frame(&root, 0).unwrap().rgba.as_ref(),
        &bytes[..8 * 8 * 4]
    );
    assert!(temp_files(&root.path().join(".mg-cache")).is_empty());
}

#[test]
fn interrupted_manifest_publication_can_recover_the_same_key() {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = Ffmpeg::discover(MediaConfig::default()).unwrap();
    let first = bake_rgba(&root, &ffmpeg, key(), frames()).unwrap();
    let manifest = root
        .output(&format!(".mg-cache/{}.json", first.key))
        .unwrap();
    let raw = root.resolve(&first.relative_path).unwrap();
    let encoded = root.resolve(&first.encoded_relative_path).unwrap();
    std::fs::remove_file(&manifest).unwrap();
    std::fs::write(&encoded, b"interrupted uncommitted encode").unwrap();
    let before = mtime(&raw);
    let recovered = bake_rgba(&root, &ffmpeg, first.determinants, frames()).unwrap();
    assert_eq!(recovered.key, first.key);
    assert_eq!(recovered.frame_hashes, first.frame_hashes);
    assert_eq!(mtime(&raw), before);
    assert!(manifest.is_file());
    assert_ne!(
        std::fs::read(encoded).unwrap(),
        b"interrupted uncommitted encode"
    );
    assert!(temp_files(&root.path().join(".mg-cache")).is_empty());
}

#[test]
fn encoded_publication_error_rolls_back_new_raw_and_permits_retry() {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = Ffmpeg::discover(MediaConfig::default()).unwrap();
    let mut key = key();
    key.duration_micros = Some(next_nle_contracts::I64Micros::from_i64(1_000_000));
    let hash = key.hash().unwrap();
    let raw = root.output(&format!(".mg-cache/{hash}.rgba")).unwrap();
    let manifest = root.output(&format!(".mg-cache/{hash}.json")).unwrap();
    let encoded = root.output(&format!(".mg-cache/{hash}.mkv")).unwrap();
    std::fs::create_dir(&encoded).unwrap();
    let error = bake_rgba(&root, &ffmpeg, key.clone(), frames()).unwrap_err();
    assert_eq!(error.code, "IO");
    assert!(encoded.is_dir());
    assert!(!raw.exists());
    assert!(!manifest.exists());
    assert!(temp_files(&root.path().join(".mg-cache")).is_empty());
    std::fs::remove_dir(&encoded).unwrap();
    assert_eq!(bake_rgba(&root, &ffmpeg, key, frames()).unwrap().key, hash);
}

#[test]
fn failed_encoder_does_not_leave_partial_or_admitted_files() {
    use std::os::unix::fs::PermissionsExt;

    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let encoder = root.path().join("fake-encoder");
    std::fs::write(
        &encoder,
        b"#!/bin/sh\nfor arg; do [ \"$arg\" != -encoders ] || { echo 'V ffv1'; exit 0; }; done\nprintf partial > \"$arg\"\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&encoder, std::fs::Permissions::from_mode(0o700)).unwrap();
    let ffmpeg = Ffmpeg::discover(MediaConfig {
        ffmpeg: Some(encoder),
        ..MediaConfig::default()
    })
    .unwrap();
    let error = bake_rgba(&root, &ffmpeg, key(), frames()).unwrap_err();
    assert_eq!(error.code, "NO_ALPHA_ENCODER");
    let cache = root.path().join(".mg-cache");
    assert!(temp_files(&cache).is_empty());
    let files: Vec<_> = std::fs::read_dir(cache)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(files.len(), 1, "{files:?}");
    assert!(files[0].ends_with(".lock"), "{files:?}");
}
