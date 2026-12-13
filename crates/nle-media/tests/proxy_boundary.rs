use nle_media::{Ffmpeg, MediaConfig, ProjectRoot};
use serde_json::json;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nle-proxy-boundary-{}-{}",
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

fn mock_tools(scratch: &Scratch, swap: Option<&Path>) -> Ffmpeg {
    let script = scratch.0.join("ffmpeg-mock");
    let swap = swap
        .map(|path| format!("printf 'changed-source-bytes' > '{}'\n", path.display()))
        .unwrap_or_default();
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\n\
             for arg in \"$@\"; do\n\
               if [ \"$arg\" = \"-encoders\" ]; then echo ' V..... libx264 fake'; exit 0; fi\n\
             done\n\
             previous=\n\
             input=\n\
             for arg in \"$@\"; do\n\
               if [ \"$previous\" = \"-i\" ]; then input=\"$arg\"; fi\n\
               previous=\"$arg\"\n\
             done\n\
             output=\n\
             for arg in \"$@\"; do output=\"$arg\"; done\n\
             {swap}\
             cp \"$input\" \"$output\"\n"
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
    Ffmpeg::discover(MediaConfig {
        ffmpeg: Some(script),
        ffprobe: None,
        ..MediaConfig::default()
    })
    .unwrap()
}

fn proxy_path(root: &ProjectRoot, relative: &str) -> PathBuf {
    root.resolve(relative).unwrap()
}

/// The native `media_proxy_prepare` orchestration stages an immutable copy and
/// passes the staged locator to the unchanged Full `prepare`. The mock swaps the
/// mutable original before FFmpeg reads its input, so the derived proxy can only
/// carry the admitted staging bytes, and the on-disk manifest records them.
#[test]
fn native_staging_holds_an_immutable_copy_into_the_unchanged_full_prepare() {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let source = root.output("media/source.mkv").unwrap();
    let original = b"original-source-bytes";
    std::fs::write(&source, original).unwrap();
    let source_hash = nle_media::hash_file(&source).unwrap();
    let ffmpeg = mock_tools(&scratch, Some(&source));

    // Mirror the native path: admit the exact source length, copy it into
    // immutable project-private staging, then run the unchanged Full prepare on
    // the staged locator (never the mutable original path).
    let admitted_len = root.open_confined_exact("media/source.mkv").unwrap().1;
    let staged = root
        .confine_input("media/source.mkv", admitted_len)
        .unwrap();
    assert_eq!(staged.digest(), source_hash);
    let receipt = ffmpeg.prepare(&root, staged.locator(), Some(32)).unwrap();

    // FFmpeg read the staged copy: the proxy still holds the admitted bytes
    // even though the original path was replaced while FFmpeg ran.
    assert_eq!(std::fs::read(&source).unwrap(), b"changed-source-bytes");
    let proxy = proxy_path(&root, receipt["relativePath"].as_str().unwrap());
    assert_eq!(std::fs::read(&proxy).unwrap(), original);
    assert_eq!(
        receipt["contentHash"],
        nle_media::hash_file(&proxy).unwrap()
    );

    // The cache key is the shared source/width/encoder calculation, unchanged.
    let key = nle_media::proxy_cache_key(&source_hash, Some(32), &["libx264".to_string()]).unwrap();
    assert_eq!(receipt["relativePath"], format!(".proxies/{key}.mp4"));

    // Evidence stays on disk: the manifest names exactly the derived artifact.
    let manifest = proxy_path(&root, &format!(".proxies/{key}.json"));
    let on_disk: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
    assert_eq!(on_disk, receipt);
}

#[test]
fn proxy_cache_key_keeps_the_historical_bytes_width_encoder_serialization() {
    let hash = format!("sha256:{}", nle_media::digest(b"source"));
    let encoders = vec!["libx264".to_string(), "mpeg4".to_string()];
    let expected = nle_media::digest(
        &serde_json::to_vec(&json!({
            "version": 1,
            "sourceHash": hash,
            "width": 640,
            "encoders": encoders,
        }))
        .unwrap(),
    );
    assert_eq!(
        nle_media::proxy_cache_key(&hash, Some(640), &encoders).unwrap(),
        expected
    );
}
