use nle_media::{MediaError, RenderEngine, RenderSnapshot, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};

pub type JobObserver = Arc<dyn Fn(Value) + Send + Sync>;

/// Terminal jobs whose frozen admitted identity stays resolvable for pinned
/// export-parity lookups. Only compact metadata is retained, never snapshot
/// `Arc`s or rebuilt plans.
pub const RETAINED_ADMITTED: usize = 16;
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExportSpec {
    pub locator: String,
    pub start_micros: next_nle_contracts::I64Micros,
    pub end_micros: next_nle_contracts::I64Micros,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas_id: Option<String>,
    #[serde(default)]
    pub voice_intervals: Vec<nle_media::audio::VoiceInterval>,
    #[serde(default)]
    pub profile: nle_media::export::ExportProfile,
}
struct Job {
    id: String,
    spec: ExportSpec,
    snapshot: Arc<RenderSnapshot>,
}
/// One admitted job's frozen identity, retained for `pinned_export_spec`.
///
/// The full snapshot `Arc` (and its PTS indexes) is owned only by the queued or
/// running `Job`; completed jobs keep just this compact metadata so parity
/// lookups can still compare against the live pin.
#[derive(Clone)]
struct Admitted {
    spec: ExportSpec,
    determinant: String,
    revision: Value,
    project_id: Value,
    variant: String,
    canvas_id: Value,
}

fn frozen_admitted(spec: ExportSpec, snapshot: &RenderSnapshot) -> Admitted {
    Admitted {
        spec,
        determinant: snapshot.determinant.clone(),
        revision: snapshot.project["revision"].clone(),
        project_id: snapshot.project["id"].clone(),
        variant: snapshot.variant.clone(),
        canvas_id: snapshot.canvas["id"].clone(),
    }
}
struct QueueState {
    items: BTreeMap<String, Value>,
    admitted: BTreeMap<String, Admitted>,
    pending: usize,
    next: u64,
}
pub struct ExportQueue {
    sender: mpsc::SyncSender<Job>,
    state: Arc<Mutex<QueueState>>,
    notifications: Option<mpsc::SyncSender<Value>>,
    /// Per-queue (equivalently per-service-activation) job id namespace.
    /// Reopening the same project at the same revision yields a different
    /// namespace, so a stale job id from an earlier session cannot alias a
    /// freshly admitted job.
    namespace: u32,
}

/// Opaque per-queue namespace, unique for every queue in this process.
fn session_namespace() -> u32 {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seed = format!(
        "{}:{}:{}",
        std::process::id(),
        nanos,
        SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let digest = nle_media::digest(seed.as_bytes());
    // Keep the legacy `^export-[a-f0-9]{16}$` job id shape: 8 hex namespace.
    u32::from_str_radix(&digest[..8], 16).unwrap_or(1)
}

/// Build one `Job` input per spec, all sharing the exact pinned `Arc`. Every
/// spec is bound before any job is enqueued.
fn pinned_jobs(
    snapshot: &Arc<RenderSnapshot>,
    specs: Vec<ExportSpec>,
) -> Result<Vec<(ExportSpec, Arc<RenderSnapshot>)>> {
    let mut jobs = Vec::with_capacity(specs.len());
    for spec in specs {
        jobs.push((bind_pinned_selectors(snapshot, spec)?, snapshot.clone()));
    }
    Ok(jobs)
}

/// Present selectors must match the pinned snapshot exactly; omitted ones
/// inherit it. Nothing here rebuilds or rebinds the pinned plan.
fn bind_pinned_selectors(snapshot: &RenderSnapshot, mut spec: ExportSpec) -> Result<ExportSpec> {
    let canvas = snapshot.canvas["id"]
        .as_str()
        .ok_or_else(|| MediaError::new("INVALID_CANVAS", "pinned snapshot canvas has no id"))?;
    match spec.canvas_id.as_deref() {
        Some(requested) if requested != canvas => {
            return Err(MediaError::new(
                "SNAPSHOT_MISMATCH",
                "export canvas selector differs from the pinned snapshot",
            ))
        }
        Some(_) => {}
        None => spec.canvas_id = Some(canvas.to_owned()),
    }
    let pinned_variant = snapshot.variant.strip_prefix("variant:");
    match spec.variant_id.as_deref() {
        Some(requested) => {
            if nle_media::render::normalize_variant(Some(requested))? != snapshot.variant {
                return Err(MediaError::new(
                    "SNAPSHOT_MISMATCH",
                    "export variant selector differs from the pinned snapshot",
                ));
            }
        }
        None => spec.variant_id = pinned_variant.map(str::to_owned),
    }
    Ok(spec)
}

fn notify(sender: &Option<mpsc::SyncSender<Value>>, event: Value) {
    if let Some(sender) = sender {
        if let Err(mpsc::TrySendError::Full(event)) = sender.try_send(event) {
            if matches!(event["state"].as_str(), Some("SUCCEEDED" | "FAILED")) {
                eprintln!("export notification queue full; terminal status remains queryable");
            }
        }
    }
}
impl ExportQueue {
    pub fn new(engine: Arc<RenderEngine>, observer: Option<JobObserver>) -> Result<Self> {
        // A slow or blocked client cannot hold an encoder or a queue worker.
        // Notifications are best effort when saturated; job_status is authoritative.
        let notifications = if let Some(observer) = observer {
            let (send, receive) = mpsc::sync_channel::<Value>(64);
            std::thread::Builder::new()
                .name("nle-export-notify".into())
                .spawn(move || {
                    for event in receive {
                        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            observer(event)
                        }))
                        .is_err()
                        {
                            eprintln!(
                                "export notification observer panicked; status remains queryable"
                            );
                        }
                    }
                })?;
            Some(send)
        } else {
            None
        };
        let (sender, receiver) = mpsc::sync_channel::<Job>(16);
        let receiver = Arc::new(Mutex::new(receiver));
        let state = Arc::new(Mutex::new(QueueState {
            items: BTreeMap::new(),
            admitted: BTreeMap::new(),
            pending: 0,
            next: 1,
        }));
        for i in 0..2 {
            let engine = engine.clone();
            let receiver = receiver.clone();
            let state = state.clone();
            let notifications = notifications.clone();
            std::thread::Builder::new()
                .name(format!("nle-export-{i}"))
                .spawn(move || loop {
                    let job = match receiver.lock().unwrap().recv() {
                        Ok(job) => job,
                        Err(_) => break,
                    };
                    let running = {
                        let mut state = state.lock().unwrap();
                        let item = state.items.get_mut(&job.id).unwrap();
                        item["state"] = "RUNNING".into();
                        item["phase"] = "starting".into();
                        item.clone()
                    };
                    notify(&notifications, running);
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        engine.export_profile(
                            nle_media::export::ExportRequest {
                                snapshot: &job.snapshot,
                                locator: &job.spec.locator,
                                start_us: job.spec.start_micros.as_i64(),
                                end_us: job.spec.end_micros.as_i64(),
                                voice: &job.spec.voice_intervals,
                                profile: job.spec.profile,
                            },
                            |phase, done, total| {
                                let event = {
                                    let mut state = state.lock().unwrap();
                                    let item = state.items.get_mut(&job.id).unwrap();
                                    item["phase"] = phase.into();
                                    item["completedFrames"] = done.into();
                                    item["totalFrames"] = total.into();
                                    item["renderProgress"] = json!(if total == 0 {
                                        0.0
                                    } else {
                                        done as f64 / total as f64
                                    });
                                    item.clone()
                                };
                                notify(&notifications, event);
                            },
                        )
                    }))
                    .unwrap_or_else(|_| {
                        Err(MediaError::new(
                            "INTERNAL",
                            "export worker panicked; temporary artifacts may require cleanup",
                        ))
                    });
                    let event = {
                        let mut state = state.lock().unwrap();
                        state.pending -= 1;
                        let item = state.items.get_mut(&job.id).unwrap();
                        match result {
                            Ok(result) => {
                                item["state"] = "SUCCEEDED".into();
                                item["phase"] = "complete".into();
                                item["result"] = result;
                            }
                            Err(error) => {
                                item["state"] = "FAILED".into();
                                item["phase"] = "failed".into();
                                item["error"] = serde_json::to_value(error).unwrap();
                            }
                        }
                        item.clone()
                    };
                    notify(&notifications, event);
                })?;
        }
        Ok(Self {
            sender,
            state,
            notifications,
            namespace: session_namespace(),
        })
    }
    /// Namespace prefix shared by every job id this queue admits.
    pub fn namespace(&self) -> u32 {
        self.namespace
    }
    pub fn submit(
        &self,
        engine: &RenderEngine,
        jobs: Vec<(ExportSpec, RenderSnapshot)>,
    ) -> Result<Vec<String>> {
        // Backward-compatible adapter: legacy callers keep passing owned
        // snapshots; the queue immediately pins one shared `Arc` per batch.
        self.admit(
            engine,
            jobs.into_iter()
                .map(|(spec, snapshot)| (spec, Arc::new(snapshot)))
                .collect(),
        )
    }
    /// Admit a batch against one already-pinned immutable snapshot. Every spec
    /// is validated against the pin before any job is enqueued, and every job
    /// shares the exact same `Arc` (no snapshot is cloned or rebuilt).
    pub fn submit_pinned(
        &self,
        engine: &RenderEngine,
        snapshot: Arc<RenderSnapshot>,
        specs: Vec<ExportSpec>,
    ) -> Result<Vec<String>> {
        self.admit(engine, pinned_jobs(&snapshot, specs)?)
    }
    fn admit(
        &self,
        engine: &RenderEngine,
        jobs: Vec<(ExportSpec, Arc<RenderSnapshot>)>,
    ) -> Result<Vec<String>> {
        if jobs.is_empty() || jobs.len() > 16 {
            return Err(MediaError::new(
                "RESOURCE_LIMIT",
                "export matrix supports 1..16 jobs",
            ));
        }
        let mut outputs = BTreeSet::new();
        for (spec, snapshot) in &jobs {
            let start = spec.start_micros.as_i64();
            let end = spec.end_micros.as_i64();
            engine.ffmpeg.export_limits().frame_count(
                start,
                end,
                &snapshot.project["timebase"]["fps"],
            )?;
            nle_media::render::dimensions(&snapshot.canvas)?;
            nle_media::audio::validate_export_voice(snapshot, &spec.voice_intervals)?;
            let extension = std::path::Path::new(&spec.locator)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("");
            if !(if spec.profile == nle_media::export::ExportProfile::Ffv1 {
                extension == "mkv"
            } else {
                ["mkv", "mp4", "mov"].contains(&extension)
            }) || engine.root.output(&spec.locator)?.exists()
                || !outputs.insert(spec.locator.to_lowercase())
            {
                return Err(MediaError::new(
                    "INVALID_EXPORT",
                    "invalid, existing or colliding matrix output/range",
                ));
            }
        }
        let mut state = self.state.lock().unwrap();
        let count = jobs.len();
        if state.pending + count > 16 {
            return Err(MediaError::new("RESOURCE_LIMIT", "export queue is full"));
        }
        if state.items.values().any(|item| {
            matches!(item["state"].as_str(), Some("QUEUED" | "RUNNING"))
                && item["locator"]
                    .as_str()
                    .is_some_and(|p| outputs.contains(&p.to_lowercase()))
        }) {
            return Err(MediaError::new(
                "OUTPUT_EXISTS",
                "destination already reserved by an active export",
            ));
        }
        let next = state
            .next
            .checked_add(count as u64)
            .ok_or_else(|| MediaError::new("RESOURCE_LIMIT", "export job identifier exhausted"))?;
        if next > u64::from(u32::MAX) + 1 {
            return Err(MediaError::new(
                "RESOURCE_LIMIT",
                "export job identifier exhausted",
            ));
        }
        while state.items.len() + count > 64 {
            let old = state
                .items
                .iter()
                .find(|(_, v)| matches!(v["state"].as_str(), Some("SUCCEEDED" | "FAILED")))
                .map(|(id, _)| id.clone());
            if let Some(id) = old {
                state.items.remove(&id);
                state.admitted.remove(&id);
            } else {
                return Err(MediaError::new(
                    "RESOURCE_LIMIT",
                    "job status capacity exhausted",
                ));
            }
        }
        let base = state.next;
        state.next = next;
        state.pending += count;
        let mut pending = Vec::new();
        let mut events = Vec::new();
        for (index, (spec, snapshot)) in jobs.into_iter().enumerate() {
            let id = format!(
                "export-{:08x}{:08x}",
                self.namespace,
                (base + index as u64) as u32
            );
            let event = json!({"jobId":id,"projectId":snapshot.project["id"],"state":"QUEUED","phase":"queued","revision":snapshot.project["revision"],"locator":spec.locator,"completedFrames":0,"totalFrames":0,"renderProgress":0.0});
            state.items.insert(id.clone(), event.clone());
            state
                .admitted
                .insert(id.clone(), frozen_admitted(spec.clone(), &snapshot));
            events.push(event);
            pending.push(Job { id, spec, snapshot });
        }
        // Keep only a bounded number of frozen admitted inputs; live jobs are
        // never evicted ahead of terminal ones.
        while state.admitted.len() > RETAINED_ADMITTED {
            let evictable = state
                .admitted
                .keys()
                .find(|id| {
                    matches!(
                        state.items.get(*id).map(|item| item["state"].as_str()),
                        Some(Some("SUCCEEDED" | "FAILED"))
                    )
                })
                .cloned();
            match evictable {
                Some(id) => {
                    state.admitted.remove(&id);
                }
                None => break,
            }
        }
        drop(state);
        for event in &events {
            notify(&self.notifications, event.clone());
        }
        let mut ids = Vec::new();
        for (index, job) in pending.into_iter().enumerate() {
            let id = job.id.clone();
            if let Err(error) = self.sender.try_send(job) {
                let error = MediaError::new(
                    "INTERNAL",
                    format!(
                        "export enqueue failed; earlier jobs {:?} remain queued: {}",
                        ids, error
                    ),
                );
                let failed = {
                    let mut state = self.state.lock().unwrap();
                    state.pending -= count - index;
                    events[index..]
                        .iter()
                        .map(|event| {
                            let item = state
                                .items
                                .get_mut(event["jobId"].as_str().unwrap())
                                .unwrap();
                            item["state"] = "FAILED".into();
                            item["phase"] = "enqueue".into();
                            item["error"] = serde_json::to_value(&error).unwrap();
                            item.clone()
                        })
                        .collect::<Vec<_>>()
                };
                for event in failed {
                    notify(&self.notifications, event);
                }
                return Err(error);
            }
            ids.push(id);
        }
        Ok(ids)
    }
    pub fn status(&self, id: &str) -> Result<Value> {
        self.state
            .lock()
            .unwrap()
            .items
            .get(id)
            .cloned()
            .ok_or_else(|| MediaError::new("NOT_FOUND", "export status expired or unknown job"))
    }
    /// Resolve one admitted job of this queue for pinned export parity.
    ///
    /// Returns the frozen `ExportSpec` exactly as admitted (with inherited
    /// canvas/variant selectors filled in) plus the stored terminal result, so
    /// callers get the authoritative locator and content hash without
    /// re-deriving anything from the live project. Only `SUCCEEDED` jobs are
    /// returned; the supplied snapshot must be the exact pinned plan the job
    /// was admitted with (determinant, variant, canvas, project id, revision).
    pub fn pinned_export_spec(
        &self,
        expected_revision: u64,
        id: &str,
        snapshot: &RenderSnapshot,
    ) -> Result<(ExportSpec, Value)> {
        let pinned_revision = snapshot.project["revision"].as_u64().ok_or_else(|| {
            MediaError::new("INVALID_ARGUMENTS", "pinned snapshot has no revision")
        })?;
        if pinned_revision != expected_revision {
            return Err(MediaError::new(
                "REVISION_CONFLICT",
                "pinned export snapshot revision does not match the expected revision",
            ));
        }
        let state = self.state.lock().unwrap();
        let admitted = state.admitted.get(id).ok_or_else(|| {
            MediaError::new(
                "NOT_FOUND",
                "pinned export job is unknown, expired or from another session",
            )
        })?;
        if admitted.determinant != snapshot.determinant
            || admitted.variant != snapshot.variant
            || admitted.canvas_id != snapshot.canvas["id"]
            || admitted.project_id != snapshot.project["id"]
            || admitted.revision != snapshot.project["revision"]
        {
            return Err(MediaError::new(
                "SNAPSHOT_MISMATCH",
                "pinned export job was not admitted against this snapshot",
            ));
        }
        let item = state
            .items
            .get(id)
            .ok_or_else(|| MediaError::new("NOT_FOUND", "export status expired or unknown job"))?;
        if item["state"] != "SUCCEEDED" {
            return Err(MediaError::new(
                "NOT_READY",
                "pinned export job has not succeeded",
            ));
        }
        let result = item["result"].clone();
        // The stored result must belong to this job's locator, snapshot and
        // revision; parity consumers rely on these fields for the file hash.
        if result["relativePath"] != admitted.spec.locator
            || result["snapshotHash"] != snapshot.determinant
            || result["revision"] != expected_revision
            || result["contentHash"].as_str().map_or(true, str::is_empty)
        {
            return Err(MediaError::new(
                "INTERNAL",
                "pinned export result is not bound to its admitted job",
            ));
        }
        Ok((admitted.spec.clone(), result))
    }
}

#[cfg(test)]
mod pinned_tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn scratch() -> std::path::PathBuf {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nle-pinned-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        path
    }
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
    fn setup(dir: &std::path::Path) -> (Arc<RenderEngine>, Arc<RenderSnapshot>) {
        let ffmpeg = nle_media::Ffmpeg::discover(nle_media::MediaConfig {
            ffmpeg: Some(std::env::current_exe().unwrap()),
            ..nle_media::MediaConfig::default()
        })
        .unwrap();
        let engine = Arc::new(RenderEngine::new(
            nle_media::ProjectRoot::new(dir).unwrap(),
            ffmpeg,
            1024,
        ));
        let editor = nle_core::Editor::new(blank()).unwrap();
        let snapshot = engine.snapshot(editor.snapshot(), None).unwrap();
        (engine, Arc::new(snapshot))
    }
    fn spec(locator: &str) -> ExportSpec {
        serde_json::from_value(json!({"locator":locator,"startMicros":"0","endMicros":"1000"}))
            .unwrap()
    }
    fn seeded(
        queue: &ExportQueue,
        snapshot: &Arc<RenderSnapshot>,
        state: &str,
    ) -> (String, ExportSpec) {
        let id = format!("export-{:08x}{:08x}", queue.namespace(), 1);
        let mut spec = spec("seeded.mkv");
        spec.canvas_id = Some(snapshot.canvas["id"].as_str().unwrap().into());
        let mut item = json!({"jobId":id,"state":state,"projectId":snapshot.project["id"],"revision":snapshot.project["revision"],"locator":spec.locator});
        if state == "SUCCEEDED" {
            item["result"] = json!({
                "relativePath":spec.locator,
                "contentHash":"sha256:".to_owned() + &"a".repeat(64),
                "snapshotHash":snapshot.determinant,
                "revision":snapshot.project["revision"],
                "frameCount":1,
            });
        }
        let mut guard = queue.state.lock().unwrap();
        guard.items.insert(id.clone(), item);
        guard
            .admitted
            .insert(id.clone(), frozen_admitted(spec.clone(), snapshot));
        (id, spec)
    }

    #[test]
    fn pinned_batch_binds_selectors_and_shares_the_exact_arc() {
        let dir = scratch();
        let (engine, snapshot) = setup(&dir);
        let queue = ExportQueue::new(engine.clone(), None).unwrap();
        let canvas = snapshot.canvas["id"].as_str().unwrap().to_owned();
        // Omitted selectors inherit the pin; explicit matches are accepted.
        let mut matched = spec("exports/a.mkv");
        matched.canvas_id = Some(canvas.clone());
        let specs = vec![spec("exports/b.mkv"), matched];
        // Every enqueued job shares the exact pinned `Arc`, never a rebuild.
        let jobs = pinned_jobs(&snapshot, specs.clone()).unwrap();
        for (_, job_snapshot) in &jobs {
            assert!(Arc::ptr_eq(job_snapshot, &snapshot));
        }
        let ids = queue
            .submit_pinned(&engine, snapshot.clone(), specs)
            .unwrap();
        assert_eq!(ids.len(), 2);
        let guard = queue.state.lock().unwrap();
        for id in &ids {
            let admitted = guard.admitted.get(id).unwrap();
            // Only compact frozen identity is retained after admission.
            assert_eq!(admitted.determinant, snapshot.determinant);
            assert_eq!(admitted.revision, snapshot.project["revision"]);
            assert_eq!(admitted.project_id, snapshot.project["id"]);
            assert_eq!(admitted.variant, snapshot.variant);
            assert_eq!(admitted.canvas_id, snapshot.canvas["id"]);
            assert_eq!(admitted.spec.canvas_id.as_deref(), Some(canvas.as_str()));
            assert_eq!(admitted.spec.variant_id, None);
            assert!(id.len() == "export-".len() + 16);
            assert!(id["export-".len()..]
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
        }
        drop(guard);
        // Mismatched selectors are rejected before any enqueue.
        let mut wrong_canvas = spec("exports/c.mkv");
        wrong_canvas.canvas_id = Some("22222222-2222-4222-8222-222222222224".into());
        let mut wrong_variant = spec("exports/d.mkv");
        wrong_variant.variant_id = Some("v1".into());
        for rejected in [wrong_canvas, wrong_variant] {
            assert_eq!(
                queue
                    .submit_pinned(&engine, snapshot.clone(), vec![rejected])
                    .unwrap_err()
                    .code,
                "SNAPSHOT_MISMATCH"
            );
        }
        // One bad spec rejects the whole batch: nothing new was admitted.
        assert_eq!(queue.state.lock().unwrap().admitted.len(), 2);
        // Workers may still be finishing; cleanup is best effort.
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pinned_export_spec_returns_only_succeeded_exact_snapshot_jobs() {
        let dir = scratch();
        let (engine, snapshot) = setup(&dir);
        let queue = ExportQueue::new(engine.clone(), None).unwrap();
        let revision = snapshot.project["revision"].as_u64().unwrap();
        let (id, expected) = seeded(&queue, &snapshot, "SUCCEEDED");
        let (spec_out, result) = queue.pinned_export_spec(revision, &id, &snapshot).unwrap();
        assert_eq!(
            serde_json::to_value(&spec_out).unwrap(),
            serde_json::to_value(&expected).unwrap()
        );
        assert_eq!(result["relativePath"], expected.locator);
        assert_eq!(result["contentHash"].as_str().unwrap().len(), 71);
        assert_eq!(result["snapshotHash"], snapshot.determinant);
        // Unknown ids, other revisions and other snapshots never resolve.
        assert_eq!(
            queue
                .pinned_export_spec(revision, "export-0000000000000001", &snapshot)
                .unwrap_err()
                .code,
            "NOT_FOUND"
        );
        assert_eq!(
            queue
                .pinned_export_spec(revision + 1, &id, &snapshot)
                .unwrap_err()
                .code,
            "REVISION_CONFLICT"
        );
        let mut other = RenderSnapshot::clone(&snapshot);
        other.canvas["width"] = 32.into();
        other.determinant = "f".repeat(64);
        assert_eq!(
            queue
                .pinned_export_spec(revision, &id, &other)
                .unwrap_err()
                .code,
            "SNAPSHOT_MISMATCH"
        );
        // A job that is not terminal, or failed, is never returned.
        let (pending, _) = seeded(&queue, &snapshot, "RUNNING");
        assert_eq!(
            queue
                .pinned_export_spec(revision, &pending, &snapshot)
                .unwrap_err()
                .code,
            "NOT_READY"
        );
        // Workers may still be finishing; cleanup is best effort.
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn service_pinned_admission_rejects_stale_revision_and_unbound_jobs() {
        let dir = scratch();
        let service = crate::Service::new(
            nle_media::ProjectRoot::new(&dir).unwrap(),
            crate::ToolTier::Full,
            nle_media::MediaConfig {
                ffmpeg: Some(std::env::current_exe().unwrap()),
                ..nle_media::MediaConfig::default()
            },
        );
        service.handle(crate::request(
            json!(1),
            "core.project.open",
            json!({"project": blank()}),
        ));
        let revision = service.project_snapshot(None).unwrap()["revision"]
            .as_u64()
            .unwrap();
        let snapshot = Arc::new(service.pin_render_snapshot(revision, None, None).unwrap());
        // No queue exists yet, so no admitted job can resolve.
        assert_eq!(
            service
                .pinned_export_spec(revision, "export-0000000000000001", &snapshot)
                .unwrap_err()
                .code,
            "NOT_FOUND"
        );
        // The pinned snapshot must match the expected revision before admission.
        assert_eq!(
            service
                .submit_pinned_exports(
                    revision + 1,
                    vec![spec("exports/stale.mkv")],
                    snapshot.clone()
                )
                .unwrap_err()
                .code,
            "REVISION_CONFLICT"
        );
        // Explicit selectors that differ from the pin are rejected per batch.
        let mut wrong = spec("exports/wrong.mkv");
        wrong.canvas_id = Some("22222222-2222-4222-8222-222222222224".into());
        assert_eq!(
            service
                .submit_pinned_exports(revision, vec![wrong], snapshot.clone())
                .unwrap_err()
                .code,
            "SNAPSHOT_MISMATCH"
        );
        // A matching batch is admitted and its ids stay in the service namespace.
        let ids = service
            .submit_pinned_exports(revision, vec![spec("exports/ok.mkv")], snapshot.clone())
            .unwrap();
        assert_eq!(ids.len(), 1);
        assert!(service.export_status(&ids[0]).is_ok());
        // Another service (a reopened session at the same revision) cannot
        // resolve this session's job id.
        let reopened = crate::Service::new(
            nle_media::ProjectRoot::new(&dir).unwrap(),
            crate::ToolTier::Full,
            nle_media::MediaConfig {
                ffmpeg: Some(std::env::current_exe().unwrap()),
                ..nle_media::MediaConfig::default()
            },
        );
        reopened.handle(crate::request(
            json!(1),
            "core.project.open",
            json!({"project": blank()}),
        ));
        let reopened_snapshot = reopened.pin_render_snapshot(revision, None, None).unwrap();
        assert_eq!(
            reopened
                .pinned_export_spec(revision, &ids[0], &reopened_snapshot)
                .unwrap_err()
                .code,
            "NOT_FOUND"
        );
        // Workers may still be finishing; cleanup is best effort.
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn job_id_namespaces_are_per_queue_so_reopened_sessions_cannot_alias() {
        let dir = scratch();
        let (engine, snapshot) = setup(&dir);
        let first = ExportQueue::new(engine.clone(), None).unwrap();
        let second = ExportQueue::new(engine.clone(), None).unwrap();
        assert_ne!(first.namespace(), second.namespace());
        let a = first
            .submit_pinned(&engine, snapshot.clone(), vec![spec("exports/one.mkv")])
            .unwrap();
        let b = second
            .submit_pinned(&engine, snapshot.clone(), vec![spec("exports/two.mkv")])
            .unwrap();
        assert_ne!(a[0], b[0]);
        // The old id is not resolvable in the new session even at the same revision.
        assert_eq!(
            second
                .pinned_export_spec(
                    snapshot.project["revision"].as_u64().unwrap(),
                    &a[0],
                    &snapshot
                )
                .unwrap_err()
                .code,
            "NOT_FOUND"
        );
        // Workers may still be finishing; cleanup is best effort.
        let _ = std::fs::remove_dir_all(&dir);
    }
}
