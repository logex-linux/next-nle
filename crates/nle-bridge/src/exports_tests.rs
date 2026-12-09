use crate::exports::{ExportQueue, ExportSpec, JobObserver};
use nle_media::{Ffmpeg, MediaConfig, ProjectRoot, RenderEngine, RenderSnapshot};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc, Arc, Mutex, Weak,
};
use std::time::Duration;
fn blank() -> Value {
    let mut p: Value = serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project.valid.json"
    ))
    .unwrap();
    for key in [
        "assets",
        "tracks",
        "semanticAnchors",
        "cueToSfx",
        "variants",
    ] {
        p[key] = json!([]);
    }
    p["canvases"] = json!([p["canvases"][0].clone()]);
    p["canvases"][0]["width"] = 16.into();
    p["canvases"][0]["height"] = 16.into();
    p
}
struct Scratch(std::path::PathBuf);
impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nle-queue-{}-{}",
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
fn setup(s: &Scratch) -> (Arc<RenderEngine>, RenderSnapshot) {
    let root = ProjectRoot::new(&s.0).unwrap();
    // A real child process that rejects FFmpeg flags exercises the failure path without a media-tool dependency.
    let ffmpeg = Ffmpeg::discover(MediaConfig {
        ffmpeg: Some(std::env::current_exe().unwrap()),
        ..MediaConfig::default()
    })
    .unwrap();
    let engine = Arc::new(RenderEngine::new(root, ffmpeg, 1024));
    let editor = nle_core::Editor::new(blank()).unwrap();
    let snapshot = engine.snapshot(editor.snapshot(), None).unwrap();
    (engine, snapshot)
}
fn job(locator: &str, snapshot: &RenderSnapshot) -> (ExportSpec, RenderSnapshot) {
    (
        serde_json::from_value(json!({"locator":locator,"startMicros":"0","endMicros":"1000"}))
            .unwrap(),
        snapshot.clone(),
    )
}
#[test]
fn long_hd_jobs_use_shared_policy_before_queue_admission() {
    let scratch = Scratch::new();
    let ffmpeg = Ffmpeg::discover(MediaConfig {
        ffmpeg: Some(std::env::current_exe().unwrap()),
        export_limits: Some(nle_media::ExportLimits {
            max_duration_seconds: 900,
            max_frames: 36060,
            encoder_timeout_seconds: None,
        }),
        ..MediaConfig::default()
    })
    .unwrap();
    let engine = Arc::new(RenderEngine::new(
        ProjectRoot::new(&scratch.0).unwrap(),
        ffmpeg,
        1024,
    ));
    let mut p = blank();
    p["canvases"][0]["width"] = 1920.into();
    p["canvases"][0]["height"] = 1080.into();
    p["timebase"]["fps"] = json!({"numerator":60,"denominator":1});
    let editor = nle_core::Editor::new(p).unwrap();
    let snapshot = engine.snapshot(editor.snapshot(), None).unwrap();
    let (tx, rx) = mpsc::channel();
    let queue = ExportQueue::new(
        engine.clone(),
        Some(Arc::new(move |event| {
            tx.send(event).unwrap();
        })),
    )
    .unwrap();
    let spec = |locator: &str, end: &str| {
        serde_json::from_value(json!({"locator":locator,"startMicros":"0","endMicros":end}))
            .unwrap()
    };
    let ids = queue
        .submit(
            &engine,
            vec![(spec("long.mkv", "601000000"), snapshot.clone())],
        )
        .unwrap();
    assert_eq!(ids.len(), 1);
    loop {
        let event = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        if event["state"] == "FAILED" {
            assert_ne!(event["error"]["code"], "RESOURCE_LIMIT");
            assert_ne!(event["error"]["code"], "INVALID_EXPORT");
            break;
        }
    }
    assert_eq!(
        queue
            .submit(
                &engine,
                vec![(spec("rejected/duration.mkv", "901000000"), snapshot.clone())]
            )
            .unwrap_err()
            .code,
        "RESOURCE_LIMIT"
    );
    assert_eq!(
        queue
            .submit(
                &engine,
                vec![(spec("rejected/frames.mkv", "602000000"), snapshot)]
            )
            .unwrap_err()
            .code,
        "RESOURCE_LIMIT"
    );
    assert!(!scratch.0.join("rejected").exists());
}

#[test]
fn direct_export_and_queue_reject_invalid_voice_before_creating_directories() {
    let scratch = Scratch::new();
    let (engine, snapshot) = setup(&scratch);
    let queue = ExportQueue::new(engine.clone(), None).unwrap();
    let voice = serde_json::from_value::<nle_media::audio::VoiceInterval>(json!({
        "clipId":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb", "startMicros":"0", "endMicros":"1000"
    }))
    .unwrap();
    for (voices, code) in [
        (vec![voice.clone()], "INVALID_EXPORT"),
        (vec![voice; 4097], "RESOURCE_LIMIT"),
    ] {
        let (mut spec, snapshot) = job("rejected/voice.mkv", &snapshot);
        spec.voice_intervals = voices;
        for error in [
            engine
                .export_with_progress(
                    &snapshot,
                    &spec.locator,
                    0,
                    1000,
                    &spec.voice_intervals,
                    |_, _, _| {},
                )
                .unwrap_err(),
            queue.submit(&engine, vec![(spec, snapshot)]).unwrap_err(),
        ] {
            assert_eq!(error.code, code);
        }
        assert!(!scratch.0.join("rejected").exists());
    }
}

#[test]
fn queued_notifications_are_reentrant_and_observer_panics_do_not_lose_failure_status() {
    let scratch = Scratch::new();
    let (engine, snapshot) = setup(&scratch);
    let slot: Arc<Mutex<Option<Weak<ExportQueue>>>> = Arc::new(Mutex::new(None));
    let weak = slot.clone();
    let (tx, rx) = mpsc::channel();
    let observer: JobObserver = Arc::new(move |event| {
        let queue = weak.lock().unwrap().as_ref().unwrap().upgrade().unwrap();
        let id = event["jobId"].as_str().unwrap();
        assert!(queue.status(id).is_ok());
        tx.send(event.clone()).unwrap();
        if event["state"] == "FAILED" {
            panic!("intentional observer failure");
        }
    });
    let queue = Arc::new(ExportQueue::new(engine.clone(), Some(observer)).unwrap());
    *slot.lock().unwrap() = Some(Arc::downgrade(&queue));
    let submitting = queue.clone();
    let child = std::thread::spawn(move || {
        submitting.submit(&engine, vec![job("exports/failed.mkv", &snapshot)])
    });
    let queued = rx
        .recv_timeout(Duration::from_secs(3))
        .expect("queued observer must not run under the queue-state lock");
    assert_eq!(queued["state"], "QUEUED");
    let ids = child.join().unwrap().unwrap();
    loop {
        let event = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        if event["state"] == "FAILED" {
            break;
        }
    }
    assert_eq!(queue.status(&ids[0]).unwrap()["state"], "FAILED");
    assert_eq!(
        std::fs::read_dir(scratch.0.join("exports"))
            .unwrap()
            .count(),
        0
    );
}
#[test]
fn queue_reserves_destinations_and_caps_pending_jobs_at_sixteen() {
    let scratch = Scratch::new();
    let (_, snapshot) = setup(&scratch);
    // Hold the actual process, not the observer: events no longer block workers.
    use std::os::unix::fs::PermissionsExt;
    let tool = scratch.0.join("gated-encoder");
    std::fs::write(&tool, b"#!/bin/sh\ni=0\nwhile [ ! -e \"${0%/*}/release\" ] && [ \"$i\" -lt 250 ]; do /bin/sleep 0.03; i=$((i+1)); done\nexit 1\n").unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o700)).unwrap();
    let ffmpeg = Ffmpeg::discover(MediaConfig {
        ffmpeg: Some(tool),
        ..MediaConfig::default()
    })
    .unwrap();
    let engine = Arc::new(RenderEngine::new(
        ProjectRoot::new(&scratch.0).unwrap(),
        ffmpeg,
        1024,
    ));
    let (tx, rx) = mpsc::channel();
    let observer: JobObserver = Arc::new(move |event| {
        if event["state"] == "RUNNING" && event["phase"] == "starting" {
            tx.send("running").unwrap();
        }
        if event["state"] == "FAILED" {
            tx.send("failed").unwrap();
        }
    });
    let queue = ExportQueue::new(engine.clone(), Some(observer)).unwrap();
    queue
        .submit(&engine, vec![job("one.mkv", &snapshot)])
        .unwrap();
    rx.recv_timeout(Duration::from_secs(3)).unwrap();
    assert_eq!(
        queue
            .submit(&engine, vec![job("ONE.mkv", &snapshot)])
            .unwrap_err()
            .code,
        "OUTPUT_EXISTS"
    );
    let jobs = (0..15)
        .map(|n| job(&format!("more-{n}.mkv"), &snapshot))
        .collect();
    queue.submit(&engine, jobs).unwrap();
    assert_eq!(
        queue
            .submit(&engine, vec![job("overflow.mkv", &snapshot)])
            .unwrap_err()
            .code,
        "RESOURCE_LIMIT"
    );
    std::fs::File::create(scratch.0.join("release")).unwrap();
    let mut failed = 0;
    while failed < 16 {
        if rx.recv_timeout(Duration::from_secs(10)).unwrap() == "failed" {
            failed += 1;
        }
    }
}
#[test]
fn blocked_observer_cannot_hold_export_worker_or_staging_after_timeout() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::Instant;
    let scratch = Scratch::new();
    let (_, snapshot) = setup(&scratch);
    let tool = scratch.0.join("stalled-encoder");
    std::fs::write(&tool, b"#!/bin/sh\nfor arg; do [ \"$arg\" != -encoders ] || { echo 'V ffv1'; exit 0; }; done\nprintf partial > \"$arg\"\nexec /bin/sleep 30\n").unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o700)).unwrap();
    let ffmpeg = Ffmpeg::discover(MediaConfig {
        ffmpeg: Some(tool),
        export_limits: Some(nle_media::ExportLimits {
            encoder_timeout_seconds: Some(1),
            ..nle_media::ExportLimits::default()
        }),
        ..MediaConfig::default()
    })
    .unwrap();
    let engine = Arc::new(RenderEngine::new(
        ProjectRoot::new(&scratch.0).unwrap(),
        ffmpeg,
        1024,
    ));
    let (entered, waiting) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let released = Mutex::new(released);
    let queue = ExportQueue::new(
        engine.clone(),
        Some(Arc::new(move |event| {
            if event["phase"] == "render" && event["completedFrames"] == 0 {
                entered.send(()).unwrap();
                released
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(8))
                    .unwrap();
            }
        })),
    )
    .unwrap();
    let ids = queue
        .submit(&engine, vec![job("timeout.mkv", &snapshot)])
        .unwrap();
    waiting.recv_timeout(Duration::from_secs(3)).unwrap();
    let end = Instant::now() + Duration::from_secs(4);
    let observed = loop {
        let status = queue.status(&ids[0]).unwrap();
        if status["state"] == "FAILED" || Instant::now() >= end {
            break status;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    release.send(()).unwrap();
    assert_eq!(
        observed["state"], "FAILED",
        "terminal status must precede observer release"
    );
    assert_eq!(observed["error"]["code"], "TIMEOUT");
    assert_eq!(std::fs::read_dir(&scratch.0).unwrap().count(), 1);
}

#[test]
fn terminal_status_retention_is_bounded_and_expiry_is_explicit() {
    let scratch = Scratch::new();
    let (engine, snapshot) = setup(&scratch);
    let (tx, rx) = mpsc::channel::<Value>();
    let observer: JobObserver = Arc::new(move |event| {
        if event["state"] == "FAILED" {
            tx.send(event).unwrap();
        }
    });
    let queue = ExportQueue::new(engine.clone(), Some(observer)).unwrap();
    let mut first = String::new();
    for n in 0..65 {
        let ids = queue
            .submit(&engine, vec![job(&format!("failed-{n}.mkv"), &snapshot)])
            .unwrap();
        if n == 0 {
            first = ids[0].clone();
        }
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(queue.status(&ids[0]).unwrap()["state"], "FAILED");
    }
    assert_eq!(queue.status(&first).unwrap_err().code, "NOT_FOUND");
}
