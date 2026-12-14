use crate::{catalog, ToolTier, MAX_RPC_BYTES};
use nle_core::{
    schema::{contract, Contract, Validator},
    EditError, Editor,
};
use nle_media::{MediaConfig, ProjectRoot, RenderEngine, INGEST_MAX_BYTES};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Read;
use std::sync::{Arc, Mutex, OnceLock, RwLock};

/// Directly decodable local video containers. Anything else (playlists,
/// subfile/protocol references, stills or unknown extensions) is refused.
const INGEST_VIDEO_EXTENSIONS: [&str; 5] = ["mp4", "mov", "m4v", "mkv", "webm"];

pub struct Service {
    pub root: ProjectRoot,
    pub toolset: ToolTier,
    editor: RwLock<Option<Editor>>,
    media: Mutex<Option<Arc<RenderEngine>>>,
    config: MediaConfig,
    observer: Mutex<Option<crate::exports::JobObserver>>,
    schemas: Mutex<BTreeMap<String, Validator>>,
    exports: OnceLock<std::result::Result<crate::exports::ExportQueue, nle_media::MediaError>>,
}
pub fn read_json(root: &ProjectRoot, locator: &str) -> nle_core::Result<Value> {
    let path = root
        .resolve(locator)
        .map_err(|e| EditError::new(&e.code, e.message, "/locator"))?;
    let file = std::fs::File::open(path)
        .map_err(|e| EditError::new("VALIDATION_FAILED", e.to_string(), "/locator"))?;
    let mut bytes = Vec::new();
    file.take(MAX_RPC_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| EditError::new("VALIDATION_FAILED", e.to_string(), "/locator"))?;
    if bytes.len() > MAX_RPC_BYTES {
        return Err(EditError::new(
            "VALIDATION_FAILED",
            "project exceeds RPC budget",
            "/locator",
        ));
    }
    serde_json::from_slice(&bytes)
        .map_err(|e| EditError::new("VALIDATION_FAILED", e.to_string(), "/locator"))
}
pub fn library() -> &'static Value {
    static L: OnceLock<Value> = OnceLock::new();
    L.get_or_init(|| {
        serde_json::from_str(include_str!(
            "../../../packages/shot-library/shot-library.json"
        ))
        .unwrap()
    })
}
impl Service {
    pub fn new(root: ProjectRoot, toolset: ToolTier, config: MediaConfig) -> Self {
        Self {
            root,
            toolset,
            editor: RwLock::new(None),
            media: Mutex::new(None),
            config,
            observer: Mutex::new(None),
            schemas: Mutex::new(BTreeMap::new()),
            exports: OnceLock::new(),
        }
    }
    pub fn set_job_observer(&self, observer: crate::exports::JobObserver) -> nle_core::Result<()> {
        let mut configured = self.observer.lock().unwrap();
        if self.exports.get().is_some() {
            return Err(EditError::new(
                "TRANSACTION_CONFLICT",
                "configure job events before starting exports",
                "/events",
            ));
        }
        *configured = Some(observer);
        Ok(())
    }
    pub fn engine(&self) -> nle_media::Result<Arc<RenderEngine>> {
        let mut media = self.media.lock().unwrap();
        if let Some(engine) = media.as_ref() {
            return Ok(engine.clone());
        }
        let engine = Arc::new(RenderEngine::new(
            self.root.clone(),
            nle_media::Ffmpeg::discover(self.config.clone())?,
            128 * 1024 * 1024,
        ));
        *media = Some(engine.clone());
        Ok(engine)
    }
    pub fn project_snapshot(&self, variant: Option<&str>) -> nle_core::Result<nle_core::Snapshot> {
        self.editor
            .read()
            .unwrap()
            .as_ref()
            .ok_or_else(|| EditError::new("NOT_FOUND", "no project open", "/project"))?
            .evaluate_variant(variant)
    }
    fn revision_snapshot(
        &self,
        expected: u64,
        variant: Option<&str>,
    ) -> nle_core::Result<nle_core::Snapshot> {
        let state = self.editor.read().unwrap();
        let editor = state
            .as_ref()
            .ok_or_else(|| EditError::new("NOT_FOUND", "no project open", "/project"))?;
        if editor.revision() != expected {
            return Err(EditError {
                code: "REVISION_CONFLICT".into(),
                message: "snapshot revision changed".into(),
                data: json!({"expectedRevision":expected,"actualRevision":editor.revision()}),
                retryable: false,
            });
        }
        editor.evaluate_variant(variant)
    }
    fn validate_params(&self, method: &str, params: &Value) -> nle_core::Result<()> {
        let mut schemas = self.schemas.lock().unwrap();
        if !schemas.contains_key(method) {
            schemas.insert(
                method.into(),
                Validator::new(catalog::input_schema(method))?,
            );
        }
        schemas[method].validate(params)
    }
    pub fn handle(&self, request: Value) -> Value {
        let id = request
            .get("id")
            .filter(|id| id.as_i64().is_some() || id.as_str().is_some_and(|s| !s.is_empty()))
            .cloned()
            .unwrap_or(json!(0));
        if let Err(e) = contract(Contract::Rpc).definition("RpcRequest", &request) {
            return crate::error(id, -32600, "invalid NLE RPC request", json!({"cause":e}));
        }
        let method = request["method"].as_str().unwrap();
        let params = &request["params"];
        if !catalog::allowed(self.toolset, method) {
            return crate::error(
                id,
                -32601,
                "method is not in selected toolset",
                json!({"toolset":self.toolset}),
            );
        }
        if let Err(e) = self.validate_params(method, params) {
            return crate::error(id, -32602, "invalid method parameters", json!({"cause":e}));
        }
        match self.dispatch(method, params) {
            Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
            Err(e) => crate::error(id, -32000, &e.message, json!({"commandError":e})),
        }
    }
    fn dispatch(&self, method: &str, params: &Value) -> nle_core::Result<Value> {
        let media_error = |e: nle_media::MediaError| EditError::new(&e.code, e.message, "/media");
        let time = || nle_core::timeline::micros(&params["timeMicros"]);
        match method {
            "core.health" => {
                let mut h = crate::health(self.toolset);
                h["mediaInitialized"] = self.media.lock().unwrap().is_some().into();
                Ok(h)
            }
            "full.session.capabilities" => Ok(
                json!({"schemaVersion":"1.1.0","supportedSchemaVersions":["1.0.0","1.1.0"],"methods":catalog::methods(self.toolset),"transports":["resident-local-ipc","token-framed-tcp"],"nonLoopbackPolicy":{"enabledByDefault":false,"explicitOptIn":"--allow-remote","tokenRequired":true,"wildcardBindAllowed":false,"encryption":"use SSH/TLS tunnel on untrusted networks"},"maxRpcBytes":MAX_RPC_BYTES,"timeWire":"canonical-i64-decimal-string","projectLocator":"relative-posix","nativeExport":"bounded-async-ffv1-reference","mediaInitialized":self.media.lock().unwrap().is_some()}),
            ),
            "core.project.open" => {
                let p = if let Some(locator) = params["locator"].as_str() {
                    read_json(&self.root, locator)?
                } else {
                    params["project"].clone()
                };
                let editor = Editor::new(p)?;
                let mut state = self.editor.write().unwrap();
                if state.is_some() {
                    return Err(EditError::new(
                        "TRANSACTION_CONFLICT",
                        "project-scoped session already open; use get or restart after save",
                        "/project",
                    ));
                }
                *state = Some(editor);
                Ok(json!({"project":state.as_ref().unwrap().project()}))
            }
            "core.project.get" => Ok(json!({"project":self.project_snapshot(None)?.as_ref()})),
            "core.command.apply" | "core.command.undo" | "core.command.redo" => {
                let mut state = self.editor.write().unwrap();
                let editor = state
                    .as_mut()
                    .ok_or_else(|| EditError::new("NOT_FOUND", "no project open", "/project"))?;
                let command = if method == "core.command.apply" {
                    params["command"].clone()
                } else {
                    json!({"commandId":params["commandId"],"expectedRevision":params["expectedRevision"],"body":{"type":if method.ends_with("undo"){ "history.undo" }else{"history.redo"}}})
                };
                let event = editor.apply(command)?;
                Ok(json!({"event":event,"revision":editor.revision()}))
            }
            "core.timeline.inspect" => Ok(nle_core::timeline::inspect(
                self.project_snapshot(None)?.as_ref(),
                time()?,
            )),
            "motion.composite.compile" => {
                let p =
                    self.revision_snapshot(params["expectedRevision"].as_u64().unwrap(), None)?;
                let command = crate::composite::compile(p.as_ref(), params)?;
                Ok(json!({"command":command,"revision":p["revision"],"executed":false}))
            }
            "media.probe" => {
                let locator = params["locator"].as_str().unwrap();
                let path = self.root.resolve(locator).map_err(media_error)?;
                let hash = nle_media::hash_file(&path).map_err(media_error)?;
                let engine = self.engine().map_err(media_error)?;
                let probe = engine
                    .ffmpeg
                    .probe(&self.root, locator)
                    .map_err(media_error)?;
                if nle_media::hash_file(&path).map_err(media_error)? != hash {
                    return Err(EditError::new(
                        "SOURCE_CHANGED",
                        "source changed during probe",
                        "/locator",
                    ));
                }
                contract(Contract::Project).definition("MediaProbe", &probe)?;
                Ok(
                    json!({"relativePath":locator,"contentHash":hash,"probe":probe,"probeBackend":if engine.ffmpeg.ffprobe.is_some(){"ffprobe"}else{"ffmpeg-diagnostic-degraded"}}),
                )
            }
            "media.proxy.prepare" => self
                .engine()
                .map_err(media_error)?
                .ffmpeg
                .prepare(
                    &self.root,
                    params["locator"].as_str().unwrap(),
                    params["maxWidth"]
                        .as_u64()
                        .map(u32::try_from)
                        .transpose()
                        .map_err(|e| {
                            EditError::new("VALIDATION_FAILED", e.to_string(), "/maxWidth")
                        })?,
                )
                .map_err(media_error),
            "media.cache.ingest" => self
                .bake_motion(
                    params["clipId"].as_str().unwrap(),
                    serde_json::from_value(params["key"].clone())
                        .map_err(|e| EditError::new("VALIDATION_FAILED", e.to_string(), "/key"))?,
                    params["locator"].as_str().unwrap(),
                    params["variantId"].as_str(),
                    params["video"] == true,
                    params["expectedRevision"].as_u64().unwrap(),
                )
                .map_err(media_error),
            "media.export.start" => {
                let expected = params["expectedRevision"].as_u64().unwrap();
                self.revision_snapshot(expected, None)?;
                let specs = serde_json::from_value(params["exports"].clone())
                    .map_err(|e| EditError::new("VALIDATION_FAILED", e.to_string(), "/exports"))?;
                Ok(
                    json!({"jobIds":self.start_exports(expected,specs).map_err(media_error)?,"revision":expected}),
                )
            }
            "media.export.status" => self
                .export_status(params["jobId"].as_str().unwrap())
                .map_err(media_error),
            "motion.shots.list" => Ok(json!({"shots":library()["shots"]})),
            "motion.shots.get" => {
                let shot = library()["shots"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|s| s["shotId"] == params["shotId"])
                    .ok_or_else(|| EditError::new("NOT_FOUND", "shot missing", "/shotId"))?;
                Ok(json!({"shot":shot}))
            }
            "perception.anchors.list" => {
                Ok(json!({"anchors":self.project_snapshot(None)?["semanticAnchors"]}))
            }
            "perception.variants.evaluate" => {
                Ok(json!({"project":self.project_snapshot(params["variantId"].as_str())?.as_ref()}))
            }
            "motion.preview.frame" | "perception.analyze.frame" => {
                let engine = self.engine().map_err(media_error)?;
                let variant = params["variantId"].as_str();
                let snapshot = engine
                    .snapshot_variant(
                        self.project_snapshot(variant)?,
                        params["canvasId"].as_str(),
                        variant,
                    )
                    .map_err(media_error)?;
                if method == "perception.analyze.frame" {
                    return engine
                        .analyze_composite(&snapshot, time()?)
                        .map_err(media_error);
                }
                self.frame_artifact(&engine, &snapshot, time()?, params["inline"] == true)
                    .map_err(media_error)
            }
            "motion.preview.window" => {
                let engine = self.engine().map_err(media_error)?;
                let variant = params["variantId"].as_str();
                let snapshot = engine
                    .snapshot_variant(
                        self.project_snapshot(variant)?,
                        params["canvasId"].as_str(),
                        variant,
                    )
                    .map_err(media_error)?;
                let legacy = params.get("timesMicros").is_some()
                    && ![
                        "autoMg",
                        "sampleCount",
                        "columns",
                        "thumbnailWidth",
                        "clipId",
                        "startMicros",
                        "endMicros",
                        "expectedRevision",
                    ]
                    .iter()
                    .any(|k| params.get(*k).is_some());
                if legacy {
                    let mut frames = Vec::new();
                    for time in params["timesMicros"].as_array().unwrap() {
                        frames.push(
                            self.frame_artifact(
                                &engine,
                                &snapshot,
                                nle_core::timeline::micros(time)?,
                                false,
                            )
                            .map_err(media_error)?,
                        );
                    }
                    return Ok(json!({"frames":frames,"revision":snapshot.project["revision"]}));
                }
                let options =
                    serde_json::from_value::<nle_media::capture::CaptureOptions>(params.clone())
                        .map_err(|e| {
                            EditError::new("INVALID_ARGUMENTS", e.to_string(), "/params")
                        })?;
                engine
                    .capture_window(&snapshot, &options)
                    .map_err(media_error)
            }
            "motion.audit.run" => {
                let options =
                    serde_json::from_value::<nle_media::quality::QualityOptions>(params.clone())
                        .map_err(|e| {
                            EditError::new("INVALID_ARGUMENTS", e.to_string(), "/params")
                        })?;
                let engine = self.engine().map_err(media_error)?;
                let snapshot = engine
                    .snapshot_variant(
                        self.project_snapshot(options.capture.variant_id.as_deref())?,
                        options.capture.canvas_id.as_deref(),
                        options.capture.variant_id.as_deref(),
                    )
                    .map_err(media_error)?;
                engine
                    .quality_audit(&snapshot, &options)
                    .map_err(media_error)
            }
            _ => Err(EditError::new(
                "UNSUPPORTED",
                "method unavailable",
                "/method",
            )),
        }
    }
    pub fn start_exports(
        &self,
        expected_revision: u64,
        specs: Vec<crate::exports::ExportSpec>,
    ) -> nle_media::Result<Vec<String>> {
        let engine = self.engine()?;
        let state = self.editor.read().unwrap();
        let editor = state
            .as_ref()
            .ok_or_else(|| nle_media::MediaError::new("NOT_FOUND", "no project open"))?;
        if editor.revision() != expected_revision {
            return Err(nle_media::MediaError::new(
                "REVISION_CONFLICT",
                "export snapshot revision changed",
            ));
        }
        let mut jobs = Vec::new();
        for spec in specs {
            let snapshot = engine.snapshot_variant(
                editor.evaluate_variant(spec.variant_id.as_deref())?,
                spec.canvas_id.as_deref(),
                spec.variant_id.as_deref(),
            )?;
            jobs.push((spec, snapshot));
        }
        self.export_queue(&engine)?.submit(&engine, jobs)
    }
    /// Admit an export batch against one already-pinned immutable snapshot.
    ///
    /// The editor read lock is held across the revision check and the actual
    /// queue admission, so a concurrent writer cannot commit between them.
    /// Every spec must either name the pinned canvas/variant or omit it (then
    /// it inherits the pin); every job shares the exact same `Arc` snapshot.
    pub fn submit_pinned_exports(
        &self,
        expected_revision: u64,
        specs: Vec<crate::exports::ExportSpec>,
        snapshot: Arc<nle_media::RenderSnapshot>,
    ) -> nle_media::Result<Vec<String>> {
        let engine = self.engine()?;
        let queue = self.export_queue(&engine)?;
        let pinned_revision = snapshot.project["revision"].as_u64().ok_or_else(|| {
            nle_media::MediaError::new("INVALID_ARGUMENTS", "pinned snapshot has no revision")
        })?;
        if pinned_revision != expected_revision {
            return Err(nle_media::MediaError::new(
                "REVISION_CONFLICT",
                "pinned export snapshot revision does not match the expected revision",
            ));
        }
        let state = self.editor.read().unwrap();
        let editor = state
            .as_ref()
            .ok_or_else(|| nle_media::MediaError::new("NOT_FOUND", "no project open"))?;
        if editor.revision() != expected_revision {
            return Err(nle_media::MediaError::new(
                "REVISION_CONFLICT",
                "export snapshot revision changed",
            ));
        }
        if editor.project()["id"] != snapshot.project["id"] {
            return Err(nle_media::MediaError::new(
                "SNAPSHOT_MISMATCH",
                "pinned snapshot belongs to another project",
            ));
        }
        queue.submit_pinned(&engine, snapshot, specs)
    }
    /// Resolve one admitted pinned export job of the active service for parity.
    ///
    /// Only `SUCCEEDED` jobs are returned, and only when the supplied snapshot
    /// is the exact plan the job was admitted with. The live editor revision is
    /// deliberately not re-checked: admitted jobs keep their frozen snapshot and
    /// may finish after a later edit. The job id namespace is per service (per
    /// activation), so a job id from a reopened session never aliases here.
    pub fn pinned_export_spec(
        &self,
        expected_revision: u64,
        id: &str,
        snapshot: &nle_media::RenderSnapshot,
    ) -> nle_media::Result<(crate::exports::ExportSpec, Value)> {
        let project_id = self
            .editor
            .read()
            .unwrap()
            .as_ref()
            .ok_or_else(|| nle_media::MediaError::new("NOT_FOUND", "no project open"))?
            .project()["id"]
            .clone();
        if snapshot.project["id"] != project_id {
            return Err(nle_media::MediaError::new(
                "SNAPSHOT_MISMATCH",
                "pinned snapshot belongs to another project",
            ));
        }
        self.existing_export_queue()?
            .pinned_export_spec(expected_revision, id, snapshot)
    }
    /// Lazily create the per-service export queue, keeping the legacy
    /// `submit` signature available for the unpinned path.
    fn export_queue(
        &self,
        engine: &Arc<RenderEngine>,
    ) -> nle_media::Result<&crate::exports::ExportQueue> {
        if self.exports.get().is_none() {
            let observer = self.observer.lock().unwrap();
            let _ = self
                .exports
                .get_or_init(|| crate::exports::ExportQueue::new(engine.clone(), observer.clone()));
        }
        self.existing_export_queue()
    }
    fn existing_export_queue(&self) -> nle_media::Result<&crate::exports::ExportQueue> {
        self.exports
            .get()
            .ok_or_else(|| nle_media::MediaError::new("NOT_FOUND", "no exports started"))?
            .as_ref()
            .map_err(Clone::clone)
    }
    pub fn export_status(&self, id: &str) -> nle_media::Result<Value> {
        self.existing_export_queue()?.status(id)
    }
    pub fn save_project(
        &self,
        locator: &str,
        expected_revision: u64,
        expected_hash: Option<&str>,
    ) -> nle_media::Result<Value> {
        if !locator.ends_with(".json") {
            return Err(nle_media::MediaError::new(
                "INVALID_PATH",
                "project persistence requires .json",
            ));
        }
        let project = self.project_snapshot(None)?;
        if project["revision"] != expected_revision {
            return Err(nle_media::MediaError::new(
                "REVISION_CONFLICT",
                "save snapshot revision changed",
            ));
        }
        let path = self.root.output(locator)?;
        if path.exists() && expected_hash != Some(nle_media::hash_file(&path)?.as_str()) {
            return Err(nle_media::MediaError::new(
                "SOURCE_CHANGED",
                "existing project requires matching content hash before replacement",
            ));
        }
        let temporary = nle_media::temporary_sibling(&path)?;
        let bytes = serde_json::to_vec_pretty(project.as_ref())?;
        let write = (|| -> nle_media::Result<()> {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            std::fs::rename(&temporary, &path)?;
            Ok(())
        })();
        if write.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        write?;
        Ok(
            json!({"relativePath":locator,"contentHash":nle_media::hash_file(&path)?,"revision":project["revision"]}),
        )
    }
    pub fn frame_bytes(&self, locator: &str) -> nle_media::Result<Vec<u8>> {
        if !locator.starts_with(".analysis/") || !locator.ends_with(".rgba") {
            return Err(nle_media::MediaError::new(
                "INVALID_PATH",
                "only hashed render artifacts may be fetched",
            ));
        }
        let path = self.root.resolve(locator)?;
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if stem.len() != 64 || !stem.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(nle_media::MediaError::new(
                "INVALID_PATH",
                "render artifact hash required",
            ));
        }
        let mut bytes = Vec::new();
        std::fs::File::open(&path)?
            .take(MAX_RPC_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MAX_RPC_BYTES {
            return Err(nle_media::MediaError::new(
                "RESOURCE_LIMIT",
                "binary artifact exceeds fetch budget",
            ));
        }
        if nle_media::digest(&bytes) != stem {
            return Err(nle_media::MediaError::new(
                "CACHE_CORRUPT",
                "render artifact hash mismatch",
            ));
        }
        Ok(bytes)
    }
    /// Native-only confined proxy preparation used by the desktop lane.
    ///
    /// Reuses the Full `media.proxy.prepare` schema, cache key, receipt and
    /// encoder pathways, but admits the source as one held immutable descriptor,
    /// verifies the imported checksum over those same bytes and publishes a
    /// receipt only for a decoded, confined artifact.
    pub fn prepare_proxy_confined(
        &self,
        locator: &str,
        max_width: Option<u32>,
        expected_source_hash: Option<&str>,
    ) -> nle_core::Result<Value> {
        let mut params = json!({"locator": locator});
        if let Some(width) = max_width {
            params["maxWidth"] = width.into();
        }
        self.validate_params("media.proxy.prepare", &params)?;
        let media_error = |e: nle_media::MediaError| EditError::new(&e.code, e.message, "/media");
        self.engine()
            .map_err(media_error)?
            .ffmpeg
            .prepare_confined(&self.root, locator, max_width, expected_source_hash)
            .map_err(media_error)
    }
    pub fn bake_motion(
        &self,
        clip_id: &str,
        mut key: nle_media::mg::MgKey,
        locator: &str,
        variant: Option<&str>,
        video: bool,
        expected_revision: u64,
    ) -> nle_media::Result<Value> {
        let p = self.revision_snapshot(expected_revision, variant)?;
        let engine = self.engine()?;
        key.hash()?;
        let clip = p["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|t| t["clips"].as_array().unwrap())
            .find(|c| c["id"] == clip_id && c["type"] == "mg")
            .ok_or_else(|| nle_media::MediaError::new("NOT_FOUND", "MG clip missing"))?;
        let canvas = p["canvases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| **c == key.viewport)
            .ok_or_else(|| {
                nle_media::MediaError::new(
                    "MG_CACHE_STALE",
                    "viewport is not the selected project/variant canvas",
                )
            })?;
        let handoff_in = clip.get("handoffIn").unwrap_or(&clip["handoff"]);
        if key.shot_id != clip["shotId"].as_str().unwrap()
            || key.props != clip["props"]
            || u64::from(key.seed) != clip["seed"].as_u64().unwrap()
            || &key.handoff_in != handoff_in
            || clip
                .get("handoffOut")
                .is_some_and(|h| h != &key.handoff_out)
            || key.fps != p["timebase"]["fps"]
            || key.duration_micros.as_ref().is_some_and(|d| {
                d.as_i64() != nle_core::timeline::micros(&clip["durationMicros"]).unwrap()
            })
        {
            return Err(nle_media::MediaError::new(
                "MG_CACHE_STALE",
                "provider determinants do not match project clip",
            ));
        }
        key.duration_micros = Some(next_nle_contracts::I64Micros::from_i64(
            nle_core::timeline::micros(&clip["durationMicros"])?,
        ));
        let (width, height) = nle_media::render::dimensions(canvas)?;
        let viewport = key.viewport.clone();
        // Provider input is a single, exact-case, project-relative regular file.
        // Case aliases, symlinks, directories, control characters and
        // remote/subfile protocol prefixes are rejected before any probe or
        // decode. The bytes are copied from a held descriptor into project
        // private staging and both providers decode that immutable copy, so a
        // concurrent writer cannot swap the source between hashing and decode.
        let provider = self.root.confine_input(locator, INGEST_MAX_BYTES)?;
        let cache = if video {
            let extension = std::path::Path::new(locator)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("");
            if !INGEST_VIDEO_EXTENSIONS.contains(&extension) {
                return Err(nle_media::MediaError::new(
                    "INVALID_PATH",
                    "video provider requires a directly supported local container",
                ));
            }
            nle_media::mg::bake_video(&self.root, &engine.ffmpeg, key, provider.locator())?
        } else {
            if std::path::Path::new(locator).extension() != Some(std::ffi::OsStr::new("rgba")) {
                return Err(nle_media::MediaError::new(
                    "INVALID_PATH",
                    "raw provider output requires a .rgba file",
                ));
            }
            let bytes = nle_media::render::frame_bytes(width, height)?;
            let len = provider.len();
            if len % bytes as u64 != 0 {
                return Err(nle_media::MediaError::new(
                    "RESOURCE_LIMIT",
                    "invalid RGBA sequence size",
                ));
            }
            let mut file = std::fs::File::open(provider.path())?;
            let count = len / bytes as u64;
            nle_media::mg::bake_frames(
                &self.root,
                &engine.ffmpeg,
                key,
                (0..count).map(|_| {
                    let mut data = vec![0; bytes];
                    file.read_exact(&mut data)?;
                    nle_media::Frame::new(width, height, data)
                }),
            )?
        };
        let duration = i128::from(nle_core::timeline::micros(&clip["durationMicros"])?);
        let fps = &p["timebase"]["fps"];
        let denominator = i128::from(fps["denominator"].as_i64().unwrap()) * 1_000_000;
        let required = (duration * i128::from(fps["numerator"].as_i64().unwrap()) + denominator
            - 1)
            / denominator;
        if i128::from(cache.frame_count) < required {
            return Err(nle_media::MediaError::new(
                "INVALID_FRAME",
                "provider cache does not cover clip duration",
            ));
        }
        // Bind only at the locked revision: re-evaluate the requested variant and
        // re-check the clip/canvas determinants after the bake, before publishing.
        let state = self.editor.read().unwrap();
        let current = state
            .as_ref()
            .ok_or_else(|| nle_media::MediaError::new("NOT_FOUND", "project closed during bake"))?;
        if current.revision() != expected_revision {
            return Err(nle_media::MediaError::new(
                "REVISION_CONFLICT",
                "project changed during MG bake; cache artifact retained but not bound",
            ));
        }
        let locked = current.evaluate_variant(variant)?;
        let locked_clip = locked["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|t| t["clips"].as_array().unwrap())
            .find(|c| c["id"] == clip_id && c["type"] == "mg")
            .ok_or_else(|| {
                nle_media::MediaError::new(
                    "MG_CACHE_STALE",
                    "MG clip disappeared during bake; cache not bound",
                )
            })?;
        let locked_canvas = locked["canvases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| **c == viewport)
            .ok_or_else(|| {
                nle_media::MediaError::new(
                    "MG_CACHE_STALE",
                    "selected viewport changed during bake; cache not bound",
                )
            })?;
        if serde_json::to_value(clip)? != serde_json::to_value(locked_clip)?
            || locked_canvas != canvas
        {
            return Err(nle_media::MediaError::new(
                "MG_CACHE_STALE",
                "clip or canvas changed during bake; cache artifact retained but not bound",
            ));
        }
        let canvas_id = locked_canvas["id"].as_str().unwrap_or_default();
        let result = serde_json::to_value(&cache)?;
        engine.bind_mg_scoped(clip_id, canvas_id, variant, cache)?;
        Ok(result)
    }
    /// Pin one immutable render snapshot at an exact revision/variant/canvas.
    /// Holds the editor read lock across revision check, variant evaluation and
    /// binding-table selection so a concurrent writer cannot interleave.
    pub fn pin_render_snapshot(
        &self,
        expected_revision: u64,
        variant: Option<&str>,
        canvas: Option<&str>,
    ) -> nle_media::Result<nle_media::RenderSnapshot> {
        let engine = self.engine()?;
        let state = self.editor.read().unwrap();
        let editor = state
            .as_ref()
            .ok_or_else(|| nle_media::MediaError::new("NOT_FOUND", "no project open"))?;
        if editor.revision() != expected_revision {
            return Err(nle_media::MediaError::new(
                "REVISION_CONFLICT",
                "pinned render snapshot revision changed",
            ));
        }
        let project = editor.evaluate_variant(variant)?;
        engine.snapshot_variant(project, canvas, variant)
    }
    /// Confirm the active editor is still at the expected revision.
    pub fn check_render_revision(&self, expected_revision: u64) -> nle_media::Result<()> {
        let state = self.editor.read().unwrap();
        let editor = state
            .as_ref()
            .ok_or_else(|| nle_media::MediaError::new("NOT_FOUND", "no project open"))?;
        if editor.revision() != expected_revision {
            return Err(nle_media::MediaError::new(
                "REVISION_CONFLICT",
                "render snapshot revision changed",
            ));
        }
        Ok(())
    }
    pub fn frame_artifact(
        &self,
        engine: &RenderEngine,
        snapshot: &nle_media::RenderSnapshot,
        time: i64,
        inline: bool,
    ) -> nle_media::Result<Value> {
        let frame = engine.render_frame(snapshot, time)?;
        let hash = frame.hash();
        let locator = format!(".analysis/{}.rgba", &hash[7..]);
        nle_media::cache::atomic_write(&self.root.output(&locator)?, &frame.rgba)?;
        let mut result = json!({"revision":snapshot.project["revision"],"timeMicros":time.to_string(),"width":frame.width,"height":frame.height,"rgbaHash":hash,"rgbaLocator":locator,"colorSpace":"sRGB","alphaMode":"straight","pipeline":"preview-frame-export-shared"});
        if inline {
            if frame.rgba.len().div_ceil(3) * 4 > MAX_RPC_BYTES - 4096 {
                return Err(nle_media::MediaError::new(
                    "RESOURCE_LIMIT",
                    "inline RGBA exceeds RPC budget",
                ));
            }
            result["rgbaBase64"] = crate::base64(&frame.rgba).into();
        }
        Ok(result)
    }
}
