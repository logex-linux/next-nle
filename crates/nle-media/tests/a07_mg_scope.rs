//! A07 regression: scoped MG binding isolation and exact-case provider paths.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nle-a07-scope-{}-{}",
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

#[test]
fn variant_normalization_keeps_base_and_variants_distinct() {
    let base = nle_media::render::normalize_variant(None).unwrap();
    let variant =
        nle_media::render::normalize_variant(Some("88888888-8888-4888-8888-888888888888")).unwrap();
    assert_ne!(base, variant);
    assert_ne!(
        nle_media::render::normalize_variant(Some("v1")).unwrap(),
        nle_media::render::normalize_variant(Some("v2")).unwrap()
    );
    assert_eq!(
        nle_media::render::normalize_variant(Some("bad\u{1}id"))
            .unwrap_err()
            .code,
        "INVALID_ARGUMENTS"
    );
    assert_eq!(
        nle_media::render::normalize_variant(Some(""))
            .unwrap_err()
            .code,
        "INVALID_ARGUMENTS"
    );
}

#[test]
fn exact_case_provider_resolution_rejects_aliases_symlinks_and_directories() {
    let scratch = Scratch::new();
    std::fs::write(scratch.0.join("provider.rgba"), b"raw").unwrap();
    std::fs::create_dir(scratch.0.join("media")).unwrap();
    std::fs::write(scratch.0.join("media/frame.rgba"), b"raw").unwrap();
    let root = nle_media::ProjectRoot::new(&scratch.0).unwrap();
    assert_eq!(
        root.resolve_exact_file("media/frame.rgba").unwrap(),
        root.path().join("media/frame.rgba")
    );
    for locator in [
        "Provider.rgba",
        "provider.RGBA",
        "Media/frame.rgba",
        "media",
    ] {
        assert_eq!(
            root.resolve_exact_file(locator).unwrap_err().code,
            "INVALID_PATH",
            "{locator}"
        );
    }
    // Traversal and non-canonical locators are rejected by normalize_locator
    // before any disk access, so they surface as VALIDATION_FAILED (not INVALID_PATH).
    for locator in [
        "../provider.rgba",
        "/provider.rgba",
        "media\\frame.rgba",
        "media//frame.rgba",
    ] {
        assert_eq!(
            root.resolve_exact_file(locator).unwrap_err().code,
            "VALIDATION_FAILED",
            "{locator}"
        );
    }
    std::os::unix::fs::symlink(
        scratch.0.join("provider.rgba"),
        scratch.0.join("linked.rgba"),
    )
    .unwrap();
    assert_eq!(
        root.resolve_exact_file("linked.rgba").unwrap_err().code,
        "INVALID_PATH"
    );
}

#[cfg(feature = "external-tools")]
mod helpers {
    use serde_json::{json, Value};

    pub(super) fn project() -> Value {
        let mut p: Value = serde_json::from_str(include_str!(
            "../../../packages/contracts/fixtures/project.valid.json"
        ))
        .unwrap();
        p["revision"] = 0.into();
        p["timebase"]["fps"] = json!({"numerator":30,"denominator":1});
        p["variants"] = json!([{
            "id":"88888888-8888-4888-8888-888888888888",
            "name":"Equal-valued variant",
            "baseRevision":0,
            "enabled":true,
            "overrides":[]
        }]);
        p["tracks"] = json!([{"id":"44444444-4444-4444-8444-444444444445","kind":"mg","name":"MG","muted":false,"locked":false,"clips":[{
            "type":"mg","id":"55555555-5555-4555-8555-555555555556","name":"MG cache fixture",
            "startMicros":"0","durationMicros":"1000000","shotId":"scope-shot","seed":42,
            "props":{},"handoff":{}
        }]}]);
        p
    }

    pub(super) fn key_for(p: &Value, canvas_index: usize) -> nle_media::mg::MgKey {
        nle_media::mg::MgKey {
            shot_id: "scope-shot".into(),
            source_hash: format!("sha256:{}", nle_media::digest(b"scope-source")),
            props: json!({}),
            viewport: p["canvases"][canvas_index].clone(),
            seed: 42,
            handoff_in: json!({}),
            handoff_out: json!({}),
            codec: "ffv1".into(),
            fps: p["timebase"]["fps"].clone(),
            duration_micros: Some(next_nle_contracts::I64Micros::from_i64(1_000_000)),
            overrides: None,
            web_scene: None,
        }
    }

    pub(super) fn cache(key: &nle_media::mg::MgKey) -> nle_media::mg::MgCache {
        let hash = key.hash().unwrap();
        nle_media::mg::MgCache {
            key: hash.clone(),
            determinants: key.clone(),
            frame_count: 30,
            relative_path: format!(".mg-cache/{hash}.rgba"),
            encoded_relative_path: format!(".mg-cache/{hash}.mkv"),
            encoded_codec: "ffv1".into(),
            raw_bytes: 30 * 64 * 36 * 4,
            encoded_bytes: 1,
            frame_hashes: (0..30)
                .map(|n| format!("sha256:{}", nle_media::digest(&[n as u8])))
                .collect(),
            fallbacks: Vec::new(),
            codec_validation: json!({"encodedSha256":format!("sha256:{}", nle_media::digest(b"encoded"))}),
        }
    }

    /// A second complete cache record valid for the same determinants/scope but
    /// with different baked provenance, used to simulate a real rebind.
    pub(super) fn alternate_cache(key: &nle_media::mg::MgKey) -> nle_media::mg::MgCache {
        let mut cache = cache(key);
        let salt = nle_media::digest(b"alternate-mg-view");
        cache.frame_hashes = (0..cache.frame_count)
            .map(|n| {
                format!(
                    "sha256:{}",
                    nle_media::digest(format!("{salt}:{n}").as_bytes())
                )
            })
            .collect();
        cache.relative_path = format!(".mg-cache/{}.alt.rgba", cache.key);
        cache.encoded_relative_path = format!(".mg-cache/{}.alt.mkv", cache.key);
        cache.raw_bytes += 1;
        cache.encoded_bytes += 1;
        cache.codec_validation =
            json!({"encodedSha256":format!("sha256:{}", nle_media::digest(b"alternate-encoded"))});
        cache
    }
}

#[cfg(feature = "external-tools")]
#[test]
fn scoped_mg_bindings_isolate_canvas_and_variant_and_keep_legacy_bind() {
    use nle_media::{Ffmpeg, MediaConfig, ProjectRoot, RenderEngine};

    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = Ffmpeg::discover(MediaConfig::default()).unwrap();
    let p = helpers::project();
    let editor = nle_core::Editor::new(p.clone()).unwrap();
    let variant = "88888888-8888-4888-8888-888888888888";
    let canvas_a = p["canvases"][0]["id"].as_str().unwrap().to_owned();
    let canvas_b = p["canvases"][1]["id"].as_str().unwrap().to_owned();
    let key_a = helpers::key_for(&p, 0);
    let key_b = helpers::key_for(&p, 1);
    let engine = RenderEngine::new(root.clone(), ffmpeg, 1024 * 1024);

    engine
        .bind_mg_scoped(
            "55555555-5555-4555-8555-555555555556",
            &canvas_a,
            Some(variant),
            helpers::cache(&key_a),
        )
        .unwrap();
    engine
        .bind_mg_scoped(
            "55555555-5555-4555-8555-555555555556",
            &canvas_b,
            Some(variant),
            helpers::cache(&key_b),
        )
        .unwrap();
    assert_eq!(engine.mg_binding_count(), 2);

    let scoped_a = engine
        .snapshot_variant(editor.snapshot(), Some(&canvas_a), Some(variant))
        .unwrap();
    let scoped_b = engine
        .snapshot_variant(editor.snapshot(), Some(&canvas_b), Some(variant))
        .unwrap();
    assert_eq!(scoped_a.mg.len(), 1);
    assert_eq!(scoped_b.mg.len(), 1);
    assert_eq!(
        scoped_a.mg.values().next().unwrap().determinants.viewport,
        key_a.viewport
    );
    assert_eq!(
        scoped_b.mg.values().next().unwrap().determinants.viewport,
        key_b.viewport
    );
    assert_ne!(scoped_a.determinant, scoped_b.determinant);
    assert_eq!(scoped_a.variant, format!("variant:{variant}"));

    // No canvas fallback and no base-variant fallback.
    assert!(engine
        .snapshot_variant(editor.snapshot(), Some(&canvas_a), None)
        .unwrap()
        .mg
        .is_empty());
    assert!(engine
        .snapshot_variant(editor.snapshot(), Some(&canvas_b), Some(variant))
        .unwrap()
        .mg
        .contains_key("55555555-5555-4555-8555-555555555556"));

    // Legacy binder stays usable for base snapshots.
    engine.bind_mg(
        "55555555-5555-4555-8555-555555555556".into(),
        helpers::cache(&key_a),
    );
    let legacy = engine.snapshot(editor.snapshot(), Some(&canvas_a)).unwrap();
    assert_eq!(legacy.mg.len(), 1);
    assert_eq!(legacy.variant, "base:");

    // Only selected MG bindings perturb the identity.
    let before = legacy.determinant;
    engine
        .bind_mg_scoped(
            "66666666-6666-4666-8666-666666666667",
            &canvas_a,
            None,
            helpers::cache(&key_a),
        )
        .unwrap();
    let after = engine.snapshot(editor.snapshot(), Some(&canvas_a)).unwrap();
    assert_eq!(before, after.determinant);

    // A changed selected MG provenance changes the identity.
    let mut tampered = helpers::cache(&key_a);
    tampered.frame_hashes[0] = format!("sha256:{}", nle_media::digest(b"tampered"));
    engine.bind_mg("55555555-5555-4555-8555-555555555556".into(), tampered);
    let next = engine.snapshot(editor.snapshot(), Some(&canvas_a)).unwrap();
    assert_ne!(before, next.determinant);
}

#[cfg(feature = "external-tools")]
#[test]
fn concurrent_scoped_rebinds_expose_exactly_one_complete_precomputed_view() {
    use nle_media::{Ffmpeg, MediaConfig, ProjectRoot, RenderEngine};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Barrier;

    const CLIP: &str = "55555555-5555-4555-8555-555555555556";
    const ROUNDS: usize = 256;

    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = Ffmpeg::discover(MediaConfig::default()).unwrap();
    let p = helpers::project();
    let project = nle_core::Editor::new(p.clone()).unwrap().snapshot();
    let variant = "88888888-8888-4888-8888-888888888888";
    let canvas_a = p["canvases"][0]["id"].as_str().unwrap().to_owned();
    let canvas_b = p["canvases"][1]["id"].as_str().unwrap().to_owned();
    let key_a = helpers::key_for(&p, 0);
    let key_b = helpers::key_for(&p, 1);
    let cache_a = helpers::cache(&key_a);
    let cache_alt = helpers::alternate_cache(&key_a);
    let engine = RenderEngine::new(root, ffmpeg, 1024 * 1024);

    // Same scoped key, plus independent canvas and base-variant scopes.
    engine
        .bind_mg_scoped(CLIP, &canvas_a, Some(variant), cache_a.clone())
        .unwrap();
    engine
        .bind_mg_scoped(CLIP, &canvas_b, Some(variant), helpers::cache(&key_b))
        .unwrap();
    engine
        .bind_mg_scoped(CLIP, &canvas_a, None, cache_a.clone())
        .unwrap();

    let view = |canvas: &str, variant: Option<&str>| {
        engine
            .snapshot_variant(project.clone(), Some(canvas), variant)
            .unwrap()
    };
    let expected_a = view(&canvas_a, Some(variant));
    engine
        .bind_mg_scoped(CLIP, &canvas_a, Some(variant), cache_alt.clone())
        .unwrap();
    let expected_alt = view(&canvas_a, Some(variant));
    engine
        .bind_mg_scoped(CLIP, &canvas_a, Some(variant), cache_a.clone())
        .unwrap();
    let expected_canvas_b = view(&canvas_b, Some(variant));
    let expected_base = view(&canvas_a, None);

    assert_ne!(expected_a.determinant, expected_alt.determinant);
    assert_ne!(expected_a.determinant, expected_canvas_b.determinant);
    assert_ne!(expected_a.determinant, expected_base.determinant);
    assert_ne!(expected_canvas_b.determinant, expected_base.determinant);

    let cache_json = |cache: &nle_media::mg::MgCache| serde_json::to_value(cache).unwrap();
    let cache_a_json = cache_json(&cache_a);
    let cache_alt_json = cache_json(&cache_alt);
    let check_complete =
        |snapshot: &nle_media::RenderSnapshot, seen_a: &mut usize, seen_alt: &mut usize| {
            assert_eq!(snapshot.mg.len(), 1);
            let selected = snapshot.mg.get(CLIP).expect("selected MG binding");
            let selected_json = cache_json(selected);
            if selected_json == cache_a_json {
                assert_eq!(snapshot.determinant, expected_a.determinant);
                *seen_a += 1;
            } else if selected_json == cache_alt_json {
                assert_eq!(snapshot.determinant, expected_alt.determinant);
                *seen_alt += 1;
            } else {
                panic!("snapshot selected a partial/foreign MG cache: {selected:?}");
            }
        };

    let start = Barrier::new(2);
    let consumer_started = AtomicBool::new(false);
    let (seen_a, seen_alt) = std::thread::scope(|scope| {
        let producer = scope.spawn(|| {
            start.wait();
            // Let the consumer reach its snapshot loop before rebinding starts.
            while !consumer_started.load(Ordering::Acquire) {
                std::thread::yield_now();
            }
            for i in 0..ROUNDS {
                let next = if i % 2 == 0 { &cache_alt } else { &cache_a };
                engine
                    .bind_mg_scoped(CLIP, &canvas_a, Some(variant), next.clone())
                    .unwrap();
                std::thread::yield_now();
            }
        });
        let consumer = scope.spawn(|| {
            start.wait();
            consumer_started.store(true, Ordering::Release);
            let mut seen_a = 0usize;
            let mut seen_alt = 0usize;
            for _ in 0..ROUNDS {
                let snapshot = view(&canvas_a, Some(variant));
                check_complete(&snapshot, &mut seen_a, &mut seen_alt);
                assert_eq!(snapshot.variant, format!("variant:{variant}"));

                let other = view(&canvas_b, Some(variant));
                assert_eq!(other.determinant, expected_canvas_b.determinant);
                assert_eq!(other.mg.len(), 1);
                let base = view(&canvas_a, None);
                assert_eq!(base.determinant, expected_base.determinant);
                assert_eq!(base.mg.len(), 1);

                assert_ne!(snapshot.determinant, other.determinant);
                assert_ne!(snapshot.determinant, base.determinant);
                assert_ne!(other.determinant, base.determinant);
                std::thread::yield_now();
            }
            (seen_a, seen_alt)
        });
        producer.join().unwrap();
        consumer.join().unwrap()
    });

    assert_eq!(seen_a + seen_alt, ROUNDS);
    // Producer's last iteration binds cache_a; after both threads join the
    // scoped view must settle on that complete precomputed cache.
    let settled = view(&canvas_a, Some(variant));
    let mut settled_a = 0;
    let mut settled_alt = 0;
    check_complete(&settled, &mut settled_a, &mut settled_alt);
    assert_eq!((settled_a, settled_alt), (1, 0));
    assert_eq!(settled.determinant, expected_a.determinant);
}
