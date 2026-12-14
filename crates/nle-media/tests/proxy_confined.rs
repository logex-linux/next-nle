#![cfg(feature = "external-tools")]

#[path = "../../../tests/benchmarks/fixtures.rs"]
pub mod fixtures;

use nle_media::{Ffmpeg, ProjectRoot};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nle-proxy-confined-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Benign fixture: a one second synthetic A/V clip inside the project root.
fn fixture(scratch: &Scratch) -> (ProjectRoot, Ffmpeg, String) {
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = fixtures::tools();
    fixtures::generate_av(&ffmpeg, &root, "media/source.mp4");
    let hash = nle_media::hash_file(&root.resolve("media/source.mp4").unwrap()).unwrap();
    (root, ffmpeg, hash)
}

fn entries(root: &ProjectRoot, namespace: &str) -> Vec<String> {
    let path = root.output(&format!("{namespace}/.sentinel")).unwrap();
    let directory = path.parent().unwrap();
    match std::fs::read_dir(directory) {
        Ok(items) => {
            let mut names: Vec<String> = items
                .map(|item| item.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|name| !name.starts_with('.'))
                .collect();
            names.sort();
            names
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => panic!("{error}"),
    }
}

fn expected_key(ffmpeg: &Ffmpeg, hash: &str, width: Option<u32>) -> String {
    nle_media::proxy_cache_key(hash, width, &ffmpeg.encoders().unwrap()).unwrap()
}

/// The native route decodes one held descriptor, publishes a receipt that names
/// the artifact it actually encoded, and reuses that verified pair.
#[test]
fn confined_proxy_publishes_and_reuses_a_verified_receipt() {
    let scratch = Scratch::new();
    let (root, ffmpeg, hash) = fixture(&scratch);

    let receipt = ffmpeg
        .prepare_confined(&root, "media/source.mp4", Some(32), Some(&hash))
        .unwrap();
    let key = expected_key(&ffmpeg, &hash, Some(32));
    assert_eq!(receipt["relativePath"], format!(".proxies/{key}.mp4"));

    let proxy = root
        .resolve(receipt["relativePath"].as_str().unwrap())
        .unwrap();
    let proxy_hash = nle_media::hash_file(&proxy).unwrap();
    assert_eq!(receipt["contentHash"], proxy_hash);
    assert!(receipt["encoder"].as_str().is_some_and(|e| !e.is_empty()));

    // The receipt on disk is exactly the encoded result.
    let manifest = root.resolve(&format!(".proxies/{key}.json")).unwrap();
    let on_disk: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
    assert_eq!(on_disk, receipt);

    // The generated proxy is a decodable MP4 inside the project root.
    let probe = ffmpeg
        .probe(&root, receipt["relativePath"].as_str().unwrap())
        .unwrap();
    assert!(probe["streams"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["kind"] == "video"));

    // Reuse: same key, same receipt, no re-encode.
    let reused = ffmpeg
        .prepare_confined(&root, "media/source.mp4", Some(32), Some(&hash))
        .unwrap();
    assert_eq!(reused, receipt);
}

/// An imported checksum that does not match the admitted bytes is refused before
/// any cache slot or artifact is created.
#[test]
fn confined_proxy_rejects_a_checksum_mismatch_before_encoding() {
    let scratch = Scratch::new();
    let (root, ffmpeg, _) = fixture(&scratch);
    let other = format!("sha256:{}", nle_media::digest(b"some other imported asset"));

    let error = ffmpeg
        .prepare_confined(&root, "media/source.mp4", Some(32), Some(&other))
        .unwrap_err();
    assert_eq!(error.code, "SOURCE_CHANGED");
    assert!(entries(&root, ".proxies").is_empty());

    // A malformed checksum is a caller error, not a silent fallback.
    let malformed = ffmpeg
        .prepare_confined(&root, "media/source.mp4", Some(32), Some("deadbeef"))
        .unwrap_err();
    assert_eq!(malformed.code, "INVALID_HASH");
}

/// A half-written cache slot is reported as unavailable and its existing content
/// is preserved, never deleted or silently re-encoded over.
#[test]
fn confined_proxy_rejects_partial_cache_slots_without_deleting_content() {
    let scratch = Scratch::new();
    let (root, ffmpeg, hash) = fixture(&scratch);
    let receipt = ffmpeg
        .prepare_confined(&root, "media/source.mp4", Some(32), Some(&hash))
        .unwrap();
    let key = expected_key(&ffmpeg, &hash, Some(32));
    let proxy = root
        .resolve(receipt["relativePath"].as_str().unwrap())
        .unwrap();
    let manifest = root.resolve(&format!(".proxies/{key}.json")).unwrap();

    // Receipt without its artifact.
    let artifact_bytes = std::fs::read(&proxy).unwrap();
    std::fs::remove_file(&proxy).unwrap();
    let missing_artifact = ffmpeg
        .prepare_confined(&root, "media/source.mp4", Some(32), Some(&hash))
        .unwrap_err();
    assert_eq!(missing_artifact.code, "INVALID_CACHE");
    assert!(manifest.is_file(), "the keyed receipt must be preserved");

    // Artifact without its receipt.
    std::fs::write(&proxy, &artifact_bytes).unwrap();
    let receipt_bytes = std::fs::read(&manifest).unwrap();
    std::fs::remove_file(&manifest).unwrap();
    let missing_receipt = ffmpeg
        .prepare_confined(&root, "media/source.mp4", Some(32), Some(&hash))
        .unwrap_err();
    assert_eq!(missing_receipt.code, "INVALID_CACHE");
    assert!(proxy.is_file(), "the keyed artifact must be preserved");

    // A receipt that no longer matches its artifact is refused as well.
    std::fs::write(&manifest, &receipt_bytes).unwrap();
    std::fs::write(&proxy, b"tampered-proxy-bytes").unwrap();
    let tampered = ffmpeg
        .prepare_confined(&root, "media/source.mp4", Some(32), Some(&hash))
        .unwrap_err();
    assert_eq!(tampered.code, "INVALID_CACHE");
    assert_eq!(std::fs::read(&proxy).unwrap(), b"tampered-proxy-bytes");
}

/// The admitted bytes, not the mutable locator, decide the cache identity.
#[test]
fn confined_proxy_hash_tracks_the_admitted_bytes() {
    let scratch = Scratch::new();
    let (root, ffmpeg, hash) = fixture(&scratch);
    let receipt = ffmpeg
        .prepare_confined(&root, "media/source.mp4", Some(32), Some(&hash))
        .unwrap();

    // Replacing the source with different bytes cannot reuse the old slot: the
    // imported checksum no longer matches and the request is refused.
    std::fs::write(root.resolve("media/source.mp4").unwrap(), b"not a video").unwrap();
    let error = ffmpeg
        .prepare_confined(&root, "media/source.mp4", Some(32), Some(&hash))
        .unwrap_err();
    assert_eq!(error.code, "SOURCE_CHANGED");
    assert_eq!(
        receipt["relativePath"],
        format!(".proxies/{}.mp4", expected_key(&ffmpeg, &hash, Some(32)))
    );

    // Symlinks and escapes are still refused on this route.
    let outside = scratch.0.parent().unwrap().join("nle-proxy-outside.mp4");
    std::fs::write(&outside, b"outside").unwrap();
    std::os::unix::fs::symlink(&outside, root.path().join("media/link.mp4")).unwrap();
    let escaped = ffmpeg
        .prepare_confined(&root, "media/link.mp4", Some(32), None)
        .unwrap_err();
    assert!(matches!(
        escaped.code.as_str(),
        "INVALID_PATH" | "PATH_ESCAPE"
    ));
    let _ = std::fs::remove_file(&outside);
}

/// Concurrent callers for one key either reuse the published artifact or publish
/// one artifact plus one receipt; no caller sees a partial slot.
#[test]
fn confined_proxy_publishes_once_under_concurrent_same_key_callers() {
    let scratch = Scratch::new();
    let (root, ffmpeg, hash) = fixture(&scratch);
    let receipts = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let root = root.clone();
                let ffmpeg = ffmpeg.clone();
                let hash = hash.clone();
                scope.spawn(move || {
                    ffmpeg
                        .prepare_confined(&root, "media/source.mp4", Some(32), Some(&hash))
                        .unwrap()
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect::<Vec<_>>()
    });
    let first = receipts[0].clone();
    for receipt in &receipts {
        assert_eq!(*receipt, first);
    }
    let key = expected_key(&ffmpeg, &hash, Some(32));
    let names = entries(&root, ".proxies");
    assert_eq!(
        names,
        vec![format!("{key}.json"), format!("{key}.mp4")],
        "one artifact and one receipt, no staging leftovers"
    );
    let proxy = root
        .resolve(first["relativePath"].as_str().unwrap())
        .unwrap();
    assert_eq!(first["contentHash"], nle_media::hash_file(&proxy).unwrap());
}
