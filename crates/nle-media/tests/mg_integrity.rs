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
