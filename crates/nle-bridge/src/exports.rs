use nle_media::{MediaError, RenderEngine, RenderSnapshot, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{mpsc, Arc, Mutex};

pub type JobObserver = Arc<dyn Fn(Value) + Send + Sync>;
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
    snapshot: RenderSnapshot,
}
struct QueueState {
    items: BTreeMap<String, Value>,
    pending: usize,
    next: u64,
}
pub struct ExportQueue {
    sender: mpsc::SyncSender<Job>,
    state: Arc<Mutex<QueueState>>,
    notifications: Option<mpsc::SyncSender<Value>>,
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
        })
    }
    pub fn submit(
        &self,
        engine: &RenderEngine,
        jobs: Vec<(ExportSpec, RenderSnapshot)>,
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
        while state.items.len() + count > 64 {
            let old = state
                .items
                .iter()
                .find(|(_, v)| matches!(v["state"].as_str(), Some("SUCCEEDED" | "FAILED")))
                .map(|(id, _)| id.clone());
            if let Some(id) = old {
                state.items.remove(&id);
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
            let id = format!("export-{:016x}", base + index as u64);
            let event = json!({"jobId":id,"projectId":snapshot.project["id"],"state":"QUEUED","phase":"queued","revision":snapshot.project["revision"],"locator":spec.locator,"completedFrames":0,"totalFrames":0,"renderProgress":0.0});
            state.items.insert(id.clone(), event.clone());
            events.push(event);
            pending.push(Job { id, spec, snapshot });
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
}
