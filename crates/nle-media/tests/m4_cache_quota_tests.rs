//! M4 Sprint 2B Phase 1 — outer Web Scene render concurrency limit and the
//! cumulative `.mg-cache` / `.web-scene` disk quota (Sprint 2A review P1-10).
//!
//! Every test in this binary shares the process-wide environment overrides and
//! the in-process render slot counter, so all of them run under one mutex.
#![cfg(target_os = "macos")]

use nle_media::cache::{
    cache_usage_bytes, default_cache_quota, enforce_cache_quota, enforce_cache_quota_with,
    CACHE_QUOTA_ENV, DEFAULT_CACHE_QUOTA_BYTES,
};
use nle_media::mg::{bake_rgba, MgKey};
use nle_media::web_scene::{acquire_render_slot, render_web_scene, RENDER_CONCURRENCY_ENV};
use nle_media::{Ffmpeg, Frame, MediaConfig, ProjectRoot, RenderEngine};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static STATE_LOCK: Mutex<()> = Mutex::new(());

fn guard() -> MutexGuard<'static, ()> {
    let guard = STATE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    for key in [CACHE_QUOTA_ENV, RENDER_CONCURRENCY_ENV] {
        std::env::remove_var(key);
    }
    guard
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "nle-cache-quota-{}-{nonce}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn base_time() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_700_000_000)
}

/// A deterministic 64-hex cache key.
fn hex_key(seed: u8) -> String {
    format!("{:064x}", seed)
}

fn write_sized(path: &Path, bytes: usize, modified: SystemTime) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, vec![0x5a_u8; bytes]).unwrap();
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_times(fs::FileTimes::new().set_modified(modified))
        .unwrap();
}

/// One `.mg-cache/<key>` unit: manifest, raw RGBA and one encoded artifact.
fn mg_unit(root: &ProjectRoot, key: &str, sizes: [usize; 3], modified: SystemTime) {
    let directory = root.path().join(".mg-cache");
    write_sized(&directory.join(format!("{key}.json")), sizes[0], modified);
    write_sized(&directory.join(format!("{key}.rgba")), sizes[1], modified);
    write_sized(&directory.join(format!("{key}.mkv")), sizes[2], modified);
}

/// One `.web-scene/<key>/` unit: frames plus its admission record.
fn web_scene_unit(
    root: &ProjectRoot,
    key: &str,
    frames: usize,
    admission: usize,
    modified: SystemTime,
) {
    let directory = root.path().join(".web-scene").join(key);
    write_sized(&directory.join("frames.rgba"), frames, modified);
    write_sized(&directory.join("admission.json"), admission, modified);
}

fn mg_unit_present(root: &ProjectRoot, key: &str) -> bool {
    let directory = root.path().join(".mg-cache");
    ["json", "rgba", "mkv"]
        .iter()
        .any(|extension| directory.join(format!("{key}.{extension}")).exists())
}

fn web_scene_unit_present(root: &ProjectRoot, key: &str) -> bool {
    root.path().join(".web-scene").join(key).exists()
}

#[test]
fn quota_within_budget_keeps_every_managed_unit() {
    let _state = guard();
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let base = base_time();
    mg_unit(
        &root,
        &hex_key(1),
        [100, 400, 200],
        base + Duration::from_secs(1),
    );
    mg_unit(
        &root,
        &hex_key(2),
        [100, 400, 200],
        base + Duration::from_secs(2),
    );
    web_scene_unit(&root, &hex_key(3), 800, 200, base + Duration::from_secs(3));
    assert_eq!(cache_usage_bytes(&root).unwrap(), 700 + 700 + 1000);

    // Exactly at budget: nothing is evicted and nothing is rejected.
    enforce_cache_quota_with(&root, 1000, &[], 3400).unwrap();
    assert_eq!(cache_usage_bytes(&root).unwrap(), 2400);
    assert!(mg_unit_present(&root, &hex_key(1)));
    assert!(mg_unit_present(&root, &hex_key(2)));
    assert!(web_scene_unit_present(&root, &hex_key(3)));

    // Well under budget with a large incoming sequence.
    enforce_cache_quota_with(&root, 500_000, &[], 1_000_000).unwrap();
    assert_eq!(cache_usage_bytes(&root).unwrap(), 2400);
}

#[test]
fn quota_evicts_the_oldest_unprotected_unit_and_keeps_protected_and_incoming() {
    let _state = guard();
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let base = base_time();
    // A is the oldest unit and is protected; B is the middle one; C the newest.
    mg_unit(
        &root,
        &hex_key(0xa1),
        [100, 500, 400],
        base + Duration::from_secs(1),
    );
    mg_unit(
        &root,
        &hex_key(0xb2),
        [100, 500, 400],
        base + Duration::from_secs(2),
    );
    web_scene_unit(
        &root,
        &hex_key(0xc3),
        800,
        200,
        base + Duration::from_secs(3),
    );
    assert_eq!(cache_usage_bytes(&root).unwrap(), 3000);

    // current 3000 + incoming 1000 = 4000 over a 3000 byte quota: the oldest
    // unprotected unit (B) is evicted, which is enough; A stays because it is
    // protected and C stays because it is newer.
    let protected = vec![format!(".mg-cache/{}", hex_key(0xa1))];
    enforce_cache_quota_with(&root, 1000, &protected, 3000).unwrap();
    assert!(
        mg_unit_present(&root, &hex_key(0xa1)),
        "protected unit removed"
    );
    assert!(
        !mg_unit_present(&root, &hex_key(0xb2)),
        "oldest unprotected unit kept"
    );
    assert!(
        web_scene_unit_present(&root, &hex_key(0xc3)),
        "newest unit removed"
    );
    assert_eq!(cache_usage_bytes(&root).unwrap(), 2000);

    // A whole `.web-scene/<key>` directory is evicted as one unit once it is the
    // oldest unprotected unit.
    web_scene_unit(
        &root,
        &hex_key(0xd4),
        900,
        100,
        base + Duration::from_millis(10),
    );
    let protected = vec![format!(".mg-cache/{}", hex_key(0xa1))];
    enforce_cache_quota_with(&root, 1000, &protected, 3000).unwrap();
    assert!(
        !web_scene_unit_present(&root, &hex_key(0xd4)),
        "oldest unprotected web scene unit kept"
    );
    assert!(web_scene_unit_present(&root, &hex_key(0xc3)));
    assert_eq!(cache_usage_bytes(&root).unwrap(), 2000);

    // With every remaining unit protected the budget is unreachable and nothing
    // on disk changes.
    let protected = vec![
        format!(".mg-cache/{}", hex_key(0xa1)),
        format!(".web-scene/{}", hex_key(0xc3)),
    ];
    let error = enforce_cache_quota_with(&root, 5000, &protected, 3000).unwrap_err();
    assert_eq!(error.code, "RESOURCE_LIMIT");
    assert_eq!(error.message, "cache quota exceeded");
    assert!(mg_unit_present(&root, &hex_key(0xa1)));
    assert!(web_scene_unit_present(&root, &hex_key(0xc3)));
    assert_eq!(cache_usage_bytes(&root).unwrap(), 2000);
}

#[test]
fn quota_fails_closed_without_partial_eviction_when_budget_is_unreachable() {
    let _state = guard();
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let base = base_time();
    mg_unit(
        &root,
        &hex_key(0x11),
        [100, 100, 100],
        base + Duration::from_secs(1),
    );
    mg_unit(
        &root,
        &hex_key(0x22),
        [400, 400, 400],
        base + Duration::from_secs(2),
    );
    // The newest unit is protected; the oldest unprotected unit (300 bytes) is
    // not enough to fit a 5000 byte incoming sequence under a 2000 byte quota.
    let protected = vec![format!(".mg-cache/{}", hex_key(0x22))];
    let error = enforce_cache_quota_with(&root, 5000, &protected, 2000).unwrap_err();
    assert_eq!(error.code, "RESOURCE_LIMIT");
    assert_eq!(error.message, "cache quota exceeded");
    // Two-phase: the failed check left every unit untouched.
    assert!(mg_unit_present(&root, &hex_key(0x11)));
    assert!(mg_unit_present(&root, &hex_key(0x22)));
    assert_eq!(cache_usage_bytes(&root).unwrap(), 1500);

    // A single incoming sequence larger than the whole quota also fails closed.
    let error = enforce_cache_quota_with(&root, 20_000, &[], 2000).unwrap_err();
    assert_eq!(error.code, "RESOURCE_LIMIT");
    assert_eq!(cache_usage_bytes(&root).unwrap(), 1500);
}

#[test]
fn quota_tie_breaks_equal_mtime_units_by_key() {
    let _state = guard();
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let same = base_time() + Duration::from_secs(5);
    mg_unit(&root, &hex_key(0x10), [1000, 0, 0], same);
    mg_unit(&root, &hex_key(0x20), [1000, 0, 0], same);
    // current 2000 + incoming 1000 = 3000 over a 2000 byte quota: one unit must
    // go; equal mtimes break the tie on the unit key (ascending).
    enforce_cache_quota_with(&root, 1000, &[], 2000).unwrap();
    assert!(!mg_unit_present(&root, &hex_key(0x10)));
    assert!(mg_unit_present(&root, &hex_key(0x20)));
    assert_eq!(cache_usage_bytes(&root).unwrap(), 1000);
}

#[test]
fn quota_ignores_staging_lock_and_foreign_content() {
    let _state = guard();
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let base = base_time();
    let key = hex_key(0x77);
    // Hidden staging (web scene and MG), lock files, temp files and foreign
    // content are not managed cache units.
    let staging = root
        .path()
        .join(".web-scene")
        .join(format!(".staging-{key}"));
    write_sized(&staging.join("frames.rgba"), 5000, base);
    write_sized(
        &root
            .path()
            .join(".web-scene")
            .join("not-a-key")
            .join("frames.rgba"),
        3000,
        base,
    );
    write_sized(
        &root
            .path()
            .join(".mg-cache")
            .join(format!(".{key}.json.lock")),
        10,
        base,
    );
    write_sized(
        &root
            .path()
            .join(".mg-cache")
            .join(format!(".tmp-1-1-{key}.rgba")),
        4000,
        base,
    );
    write_sized(&root.path().join(".mg-cache").join("notes.txt"), 50, base);
    write_sized(
        &root.path().join(".web-scene").join(format!("{key}.rgba")),
        60,
        base,
    );
    assert_eq!(cache_usage_bytes(&root).unwrap(), 0);

    // With no managed bytes a tiny quota is satisfied and nothing is deleted.
    enforce_cache_quota_with(&root, 0, &[], 16).unwrap();
    assert!(staging.join("frames.rgba").is_file());
    assert!(root
        .path()
        .join(".web-scene")
        .join("not-a-key")
        .join("frames.rgba")
        .is_file());
    assert!(root
        .path()
        .join(".mg-cache")
        .join(format!(".{key}.json.lock"))
        .is_file());
    assert!(root.path().join(".mg-cache").join("notes.txt").is_file());
    assert!(root
        .path()
        .join(".web-scene")
        .join(format!("{key}.rgba"))
        .is_file());

    // Staging and foreign content never count toward the budget: a real unit
    // that fits is admitted even though the ignored bytes exceed the quota.
    mg_unit(&root, &hex_key(0x78), [100, 100, 100], base);
    enforce_cache_quota_with(&root, 0, &[], 400).unwrap();
    assert!(mg_unit_present(&root, &hex_key(0x78)));
    assert_eq!(cache_usage_bytes(&root).unwrap(), 300);
}

#[test]
fn quota_default_and_environment_override() {
    let _state = guard();
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let base = base_time();
    assert_eq!(DEFAULT_CACHE_QUOTA_BYTES, 8 * 1024 * 1024 * 1024);
    assert_eq!(default_cache_quota(), DEFAULT_CACHE_QUOTA_BYTES);

    std::env::set_var(CACHE_QUOTA_ENV, " 12345 ");
    assert_eq!(default_cache_quota(), 12345);
    for invalid in ["", "abc", "-1", "0", "1.5"] {
        std::env::set_var(CACHE_QUOTA_ENV, invalid);
        assert_eq!(
            default_cache_quota(),
            DEFAULT_CACHE_QUOTA_BYTES,
            "invalid quota {invalid:?} must fall back to the default"
        );
    }

    // The environment limit drives `enforce_cache_quota` itself.
    mg_unit(&root, &hex_key(0x31), [300, 300, 400], base);
    let protected = vec![format!(".mg-cache/{}", hex_key(0x31))];
    std::env::set_var(CACHE_QUOTA_ENV, "500");
    let error = enforce_cache_quota(&root, 0, &protected).unwrap_err();
    assert_eq!(error.code, "RESOURCE_LIMIT");
    assert!(mg_unit_present(&root, &hex_key(0x31)));
    std::env::set_var(CACHE_QUOTA_ENV, "1000");
    enforce_cache_quota(&root, 0, &protected).unwrap();
    assert!(mg_unit_present(&root, &hex_key(0x31)));
    std::env::set_var(CACHE_QUOTA_ENV, "999");
    enforce_cache_quota(&root, 0, &[]).unwrap();
    assert_eq!(cache_usage_bytes(&root).unwrap(), 0);
    std::env::remove_var(CACHE_QUOTA_ENV);
    assert_eq!(default_cache_quota(), DEFAULT_CACHE_QUOTA_BYTES);
}

#[test]
fn render_slots_limit_concurrency_and_release_on_drop() {
    let _state = guard();
    let first = acquire_render_slot().unwrap();
    let second = acquire_render_slot().unwrap();
    let error = acquire_render_slot().unwrap_err();
    assert_eq!(error.code, "RESOURCE_LIMIT");
    assert_eq!(error.message, "Web Scene render concurrency limit reached");
    // Dropping one slot releases exactly one, so a second concurrent holder
    // still keeps the next attempt out.
    drop(first);
    let third = acquire_render_slot().unwrap();
    assert_eq!(acquire_render_slot().unwrap_err().code, "RESOURCE_LIMIT");
    drop(second);
    drop(third);
    let a = acquire_render_slot().unwrap();
    let b = acquire_render_slot().unwrap();
    assert_eq!(acquire_render_slot().unwrap_err().code, "RESOURCE_LIMIT");
    drop(a);
    drop(b);
}

#[test]
fn render_slot_limit_reads_environment_override_and_falls_back() {
    let _state = guard();
    std::env::set_var(RENDER_CONCURRENCY_ENV, "1");
    let only = acquire_render_slot().unwrap();
    assert_eq!(acquire_render_slot().unwrap_err().code, "RESOURCE_LIMIT");
    drop(only);
    let only = acquire_render_slot().unwrap();
    drop(only);

    std::env::set_var(RENDER_CONCURRENCY_ENV, "3");
    let a = acquire_render_slot().unwrap();
    let b = acquire_render_slot().unwrap();
    let c = acquire_render_slot().unwrap();
    assert_eq!(acquire_render_slot().unwrap_err().code, "RESOURCE_LIMIT");
    drop(a);
    drop(b);
    drop(c);

    // Out-of-range and unparseable limits fall back to the default of two.
    for invalid in ["0", "9", "abc", "", "-2"] {
        std::env::set_var(RENDER_CONCURRENCY_ENV, invalid);
        let a = acquire_render_slot().unwrap();
        let b = acquire_render_slot().unwrap();
        let error = acquire_render_slot().unwrap_err();
        assert_eq!(
            error.code, "RESOURCE_LIMIT",
            "invalid limit {invalid:?} must fall back to the default"
        );
        drop(a);
        drop(b);
    }
    std::env::remove_var(RENDER_CONCURRENCY_ENV);
    let a = acquire_render_slot().unwrap();
    let b = acquire_render_slot().unwrap();
    assert_eq!(acquire_render_slot().unwrap_err().code, "RESOURCE_LIMIT");
    drop(a);
    drop(b);
}

fn tools() -> Ffmpeg {
    let config = MediaConfig {
        ffmpeg: std::env::var_os("NLE_FFMPEG").map(Into::into),
        ffprobe: std::env::var_os("NLE_FFPROBE").map(Into::into),
        ..MediaConfig::default()
    };
    Ffmpeg::discover(config).expect("quota tests require configured FFmpeg")
}

fn scene_project(clip: Value) -> Value {
    let mut project: Value = serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project.valid.json"
    ))
    .unwrap();
    let canvas = project["canvases"][0].clone();
    for value in project.as_object_mut().unwrap().values_mut() {
        if value.is_array() {
            *value = json!([]);
        }
    }
    let mut canvas = canvas;
    canvas["width"] = json!(160);
    canvas["height"] = json!(90);
    project["schemaVersion"] = json!("1.3.0");
    project["revision"] = json!(1);
    project["canvases"] = json!([canvas]);
    project["timebase"]["fps"] = json!({"numerator": 30, "denominator": 1});
    project["tracks"] = json!([{
        "id": "44444444-4444-4444-8444-444444444445",
        "kind": "mg",
        "name": "MG",
        "muted": false,
        "locked": false,
        "clips": [clip]
    }]);
    project
}

#[test]
fn render_web_scene_fails_closed_when_render_slots_are_full() {
    let _state = guard();
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let engine = RenderEngine::new(root.clone(), tools(), 8 * 1024 * 1024);
    let scene = root.output("scenes/quota.html").unwrap();
    fs::write(
        &scene,
        "<!doctype html><html><body><div id=\"track\"></div></body></html>",
    )
    .unwrap();
    let clip = json!({
        "type": "mg",
        "id": "55555555-5555-4555-8555-555555555551",
        "name": "Quota Web Scene",
        "startMicros": "0",
        "durationMicros": "100000",
        "shotId": "web-scene",
        "seed": 7,
        "props": {"headline": "Quota"},
        "handoff": {"focusX": 0.5, "focusY": 0.5, "momentum": 0.5},
        "webScene": {"path": "scenes/quota.html"},
        "depthLayer": "above_subject"
    });
    let snapshot = engine
        .snapshot(
            nle_core::Editor::new(scene_project(clip.clone()))
                .unwrap()
                .snapshot(),
            None,
        )
        .unwrap();
    let canvas = snapshot.canvas.clone();

    // Saturate the in-process slots; the render must fail before any staging
    // directory or helper process exists.
    let first = acquire_render_slot().unwrap();
    let second = acquire_render_slot().unwrap();
    let error = render_web_scene(&engine, &snapshot, &clip, &canvas).unwrap_err();
    assert_eq!(error.code, "RESOURCE_LIMIT", "{}", error.message);
    assert_eq!(error.message, "Web Scene render concurrency limit reached");
    let staging = fs::read_dir(root.path().join(".web-scene"))
        .map(|entries| {
            entries.filter_map(|entry| entry.ok()).any(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                name.starts_with(".staging-") || !name.starts_with('.')
            })
        })
        .unwrap_or(false);
    assert!(
        !staging,
        "a rejected render must not write staging or a unit"
    );
    drop(first);
    drop(second);
    // The slot is available again after the rejections and drops.
    let slot = acquire_render_slot().unwrap();
    drop(slot);
}

fn mg_key() -> MgKey {
    serde_json::from_value(json!({
        "shotId": "quota-shot",
        "sourceHash": format!("sha256:{}", nle_media::digest(b"quota-source")),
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

/// Two 8x8 RGBA frames: 512 raw bytes total.
fn mg_frames() -> Vec<Frame> {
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

fn published_mg_entries(root: &ProjectRoot) -> Vec<String> {
    let Ok(entries) = fs::read_dir(root.path().join(".mg-cache")) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort();
    names
}

#[test]
fn mg_bake_fails_closed_when_cache_quota_is_unreachable() {
    let _state = guard();
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = tools();
    std::env::set_var(CACHE_QUOTA_ENV, "64");
    let error = bake_rgba(&root, &ffmpeg, mg_key(), mg_frames()).unwrap_err();
    assert_eq!(error.code, "RESOURCE_LIMIT", "{}", error.message);
    assert_eq!(error.message, "cache quota exceeded");
    // The bake failed closed: no manifest, raw or encoded artifact was published
    // and the hidden staging directory was cleaned up.
    assert!(
        published_mg_entries(&root).is_empty(),
        "{:?}",
        published_mg_entries(&root)
    );
    let staging = fs::read_dir(root.path().join(".mg-cache"))
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .any(|entry| entry.file_name().to_string_lossy().starts_with(".tmp-"))
        })
        .unwrap_or(false);
    assert!(!staging, "MG staging directory must be cleaned up");
    assert_eq!(cache_usage_bytes(&root).unwrap(), 0);
}

#[test]
fn mg_bake_evicts_oldest_unprotected_cache_unit_to_fit_quota() {
    let _state = guard();
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = tools();
    let stale = hex_key(0x99);
    mg_unit(&root, &stale, [200, 200, 300], base_time());
    assert_eq!(cache_usage_bytes(&root).unwrap(), 700);
    // 700 bytes cached + 512 incoming raw bytes over a 1000 byte budget: the old
    // unit is evicted and the new bake publishes under its own (protected) key.
    std::env::set_var(CACHE_QUOTA_ENV, "1000");
    let cache = bake_rgba(&root, &ffmpeg, mg_key(), mg_frames()).unwrap();
    assert!(
        !mg_unit_present(&root, &stale),
        "stale unit was not evicted"
    );
    assert_ne!(cache.key, stale);
    let manifest = root
        .path()
        .join(".mg-cache")
        .join(format!("{}.json", cache.key));
    assert!(manifest.is_file(), "new MG manifest was not published");
    assert_eq!(cache.raw_bytes, 512);
    assert_eq!(cache.frame_count, 2);
    std::env::remove_var(CACHE_QUOTA_ENV);
    assert_eq!(default_cache_quota(), DEFAULT_CACHE_QUOTA_BYTES);
}
