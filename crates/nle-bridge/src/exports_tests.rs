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
    let (engine, snapshot) = setup(&scratch);
    let gate = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    let waiting = gate.clone();
    let (tx, rx) = mpsc::channel();
    let observer: JobObserver = Arc::new(move |event| {
        if event["state"] == "RUNNING" && event["phase"] == "starting" {
            tx.send("running").unwrap();
            let (lock, cv) = waiting.as_ref();
            let mut released = lock.lock().unwrap();
            while !*released {
                released = cv.wait(released).unwrap();
            }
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
    let (lock, cv) = gate.as_ref();
    *lock.lock().unwrap() = true;
    cv.notify_all();
    let mut failed = 0;
    while failed < 16 {
        if rx.recv_timeout(Duration::from_secs(10)).unwrap() == "failed" {
            failed += 1;
        }
    }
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
