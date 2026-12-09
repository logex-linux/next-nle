use nle_media::{Frame, ProjectRoot};
use std::sync::atomic::{AtomicU64, Ordering};
struct Scratch(std::path::PathBuf);
impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let p = std::env::temp_dir().join(format!(
            "nle-media-test-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}
#[test]
fn rgba_source_over_is_integer_exact() {
    let source = Frame::new(1, 1, vec![255, 0, 0, 128]).unwrap();
    let mut dst = vec![0, 0, 255, 255];
    nle_media::render::composite(&mut dst, 1, 1, &source, 0, 0);
    assert_eq!(dst, vec![128, 0, 127, 255]);
    let mut dst = vec![0; 4];
    nle_media::render::composite(&mut dst, 1, 1, &source, 0, 0);
    assert_eq!(dst, source.rgba.as_ref());
}
#[test]
fn cache_lru_is_byte_bounded_and_keeps_recent_frame() {
    let f = Frame::new(2, 2, vec![1; 16]).unwrap();
    let mut c = nle_media::cache::FrameCache::new(32);
    c.insert("one".into(), f.clone());
    c.insert("two".into(), f.clone());
    assert!(c.get("one").is_some());
    c.insert("three".into(), f);
    assert!(c.get("two").is_none());
    assert!(c.get("one").is_some());
    assert_eq!(c.stats().bytes, 32);
    assert_eq!(c.stats().evictions, 1);
}
#[test]
fn immutable_disk_cache_detects_conflicts_and_root_confines_unicode() {
    let s = Scratch::new();
    let root = ProjectRoot::new(&s.0).unwrap();
    let path = root.output(".analysis/中文.json").unwrap();
    nle_media::cache::atomic_write(&path, b"first").unwrap();
    nle_media::cache::atomic_write(&path, b"first").unwrap();
    assert!(nle_media::cache::atomic_write(&path, b"second").is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"first");
    for p in ["/outside", "../outside", "C:/outside", "a\\b"] {
        assert!(root.output(p).is_err());
    }
    #[cfg(unix)]
    {
        let outside = Scratch::new();
        std::os::unix::fs::symlink(&outside.0, s.0.join("escape")).unwrap();
        assert!(root.output("escape/stolen.json").is_err());
    }
}
#[test]
fn silence_beats_and_loudness_are_repeatable_and_not_claimed_as_voice() {
    let mut pcm = vec![0.0f32; 48_000 * 2 * 2];
    for at in [12_000, 36_000, 60_000, 84_000] {
        for i in at..at + 1000 {
            pcm[i * 2] = 0.8;
            pcm[i * 2 + 1] = 0.8;
        }
    }
    let config = nle_media::analysis::AudioAnalysisConfig::default();
    let result = nle_media::analysis::analyze_pcm(&pcm, &config).unwrap();
    assert_eq!(
        result,
        nle_media::analysis::analyze_pcm(&pcm, &config).unwrap()
    );
    assert!(result["silence"].as_array().unwrap().len() >= 4);
    assert!(result["beats"].as_array().unwrap().len() >= 3);
    assert_eq!(result["voiceDetection"], "not-performed");
}
#[test]
fn ducking_envelope_and_seeded_sfx_have_fixed_outputs() {
    let intervals = [(1_000_000, 1_100_000)];
    assert_eq!(
        nle_media::audio::duck_gain(980_000, &intervals, -12.0, 20_000, 150_000),
        1.0
    );
    assert!(
        (nle_media::audio::duck_gain(1_000_000, &intervals, -12.0, 20_000, 150_000) - 0.25118864)
            .abs()
            < 1e-6
    );
    assert_eq!(
        nle_media::audio::duck_gain(1_250_000, &intervals, -12.0, 20_000, 150_000),
        1.0
    );
    let a = nle_media::audio::synthesize(nle_media::audio::CueSound::Whoosh, 100_000, 42).unwrap();
    assert_eq!(
        a,
        nle_media::audio::synthesize(nle_media::audio::CueSound::Whoosh, 100_000, 42).unwrap()
    );
    assert_ne!(
        a,
        nle_media::audio::synthesize(nle_media::audio::CueSound::Whoosh, 100_000, 43).unwrap()
    );
}
#[test]
fn canonical_i64_seconds_hash_and_frame_limits() {
    for n in [i64::MIN, -1, 0, 1, i64::MAX] {
        assert_eq!(nle_media::parse_seconds(&nle_media::seconds(n)).unwrap(), n);
    }
    assert!(Frame::new(1, 1, vec![0; 3]).is_err());
    assert!(nle_media::render::frame_bytes(8192, 8192).is_err());
    assert_eq!(
        nle_media::digest(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}
