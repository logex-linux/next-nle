use crate::admission::{Admission, Admissions};
use crate::catalog;
use crate::{ContractVersion, Surface, ToolTier, MAX_RPC_BYTES};
use next_nle_contracts::{
    PerceptionBackend, PerceptionEvidenceDomain, VariantMatrixResult, VariantSelection,
};
use nle_core::{
    schema::{contract, Contract, Validator},
    EditError, Editor,
};
use nle_media::{MediaConfig, ProjectRoot, RenderEngine, RenderSnapshot, INGEST_MAX_BYTES};
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

/// Directly decodable local video containers. Anything else (playlists,
/// subfile/protocol references, stills or unknown extensions) is refused.
const INGEST_VIDEO_EXTENSIONS: [&str; 5] = ["mp4", "mov", "m4v", "mkv", "webm"];

/// Validator key of the request envelope (never a method name).
const ENVELOPE: &str = "\u{0}rpc-request-envelope";

/// The fixed cue-to-SFX algorithm identity. Suggestions never invent another one.
pub const CUE_SUGGESTION_REASON: &str = "approved-anchor-audio-v1";

/// Anchor kinds an approved semantic observation may contribute a cue for.
const CUE_ANCHOR_KINDS: [&str; 3] = ["subject", "beat", "action"];

pub struct Service {
    pub root: ProjectRoot,
    pub toolset: ToolTier,
    editor: RwLock<Option<Editor>>,
    media: Mutex<Option<Arc<RenderEngine>>>,
    config: MediaConfig,
    observer: Mutex<Option<crate::exports::JobObserver>>,
    schemas: Mutex<BTreeMap<String, Validator>>,
    exports: OnceLock<std::result::Result<crate::exports::ExportQueue, nle_media::MediaError>>,
    /// Identity of this service instance; every admitted run is bound to it.
    instance: String,
    /// The native activation currently bound, if any.
    activation: Mutex<Option<String>>,
    /// Bounded process-local admitted-run receipts.
    admissions: Mutex<Admissions>,
    /// One-time Web Scene render admissions bound to this service instance, bounded to
    /// `WEB_SCENE_ADMISSION_LIMIT` entries in deterministic insertion order.
    web_scene_admissions: Mutex<WebSceneAdmissions>,
    /// Monotonic per-service sequence that keeps every admission token unique.
    web_scene_seq: AtomicU64,
}
/// The perception-truth members an inline `core.project.open` document may never carry.
///
/// Inline `project` is the creation lane for a new document: perception truth is only admitted
/// through `perception.runs.record` and the review commands, never by opening a document that
/// already claims it. A saved document that carries truth is loaded through a project-relative
/// confined locator instead, where core validates the whole document on load.
const INLINE_TRUTH_COLLECTIONS: [&str; 2] = ["perceptionRuns", "perceptionReviewEvents"];

/// The first inline perception-truth member of `project`, if it carries any.
fn inline_perception_truth(project: &Value) -> Option<&'static str> {
    for key in INLINE_TRUTH_COLLECTIONS {
        if project[key]
            .as_array()
            .is_some_and(|entries| !entries.is_empty())
        {
            return Some(key);
        }
    }
    let sourced = |key: &str| {
        project[key]
            .as_array()
            .is_some_and(|entries| entries.iter().any(|entry| entry.get("source").is_some()))
    };
    if sourced("semanticAnchors") {
        return Some("semanticAnchors");
    }
    if sourced("cueToSfx") {
        return Some("cueToSfx");
    }
    None
}

/// Bounded one-time Web Scene render admissions.
///
/// A Web Scene render admission is a server-side memory receipt consumed by exactly one
/// `media.cache.ingest`. The store keeps at most `WEB_SCENE_ADMISSION_LIMIT` pending
/// receipts: the oldest one is evicted first, so a long-lived session can never accumulate
/// unbounded render admissions and eviction order stays deterministic (no clock, no random
/// source).
const WEB_SCENE_ADMISSION_LIMIT: usize = 32;

struct WebSceneAdmissions {
    entries: VecDeque<(String, Value)>,
}

impl WebSceneAdmissions {
    fn new() -> Self {
        Self {
            entries: VecDeque::new(),
        }
    }
    fn insert(&mut self, admission_id: String, record: Value) {
        if let Some(index) = self.entries.iter().position(|(id, _)| *id == admission_id) {
            self.entries.remove(index);
        }
        while self.entries.len() >= WEB_SCENE_ADMISSION_LIMIT {
            self.entries.pop_front();
        }
        self.entries.push_back((admission_id, record));
    }
    /// Claim one admission atomically; an evicted or already consumed token is unknown.
    fn take(&mut self, admission_id: &str) -> Option<Value> {
        let index = self.entries.iter().position(|(id, _)| id == admission_id)?;
        self.entries.remove(index).map(|(_, record)| record)
    }
    fn clear(&mut self) {
        self.entries.clear();
    }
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

/// A deterministic, canonical UUID derived from a stable seed. No clock, no random source.
fn stable_uuid(seed: &Value) -> String {
    nle_core::digest::deterministic_uuid(seed)
}

fn conflict(message: &str, path: &str) -> EditError {
    EditError::new("TRANSACTION_CONFLICT", message, path)
}

/// The MG scope token of one tagged matrix selection.
///
/// The token is derived from the selection itself, so it can never collide with the `base:`
/// token or with a single variant id, and analysis and record re-derive the same value.
fn matrix_scope(selection: &Value) -> String {
    let digest = nle_core::digest::digest(selection);
    format!("matrix:{}", &digest["sha256:".len()..])
}

/// A JSON Pointer segment list, ignoring the leading and empty separators.
fn pointer_segments(path: &str) -> Vec<&str> {
    path.split('/')
        .filter(|segment| !segment.is_empty())
        .collect()
}

/// The first v1.3-only member of a project document, with its JSON pointer.
///
/// v1.3 is an additive surface: a document that declares `schemaVersion: "1.3.0"`, carries
/// a v1.3-only MgClip member (`webScene`/`overrides`) or a v1.3 `evidenceDomain` run must
/// never be opened or read through an older catalog (no silent downgrade).
fn v13_document_member(project: &Value) -> Option<(&'static str, &'static str)> {
    if project.get("schemaVersion").and_then(Value::as_str) == Some("1.3.0") {
        return Some(("schemaVersion", "/project/schemaVersion"));
    }
    if project.get("colorGrade").is_some() {
        return Some(("colorGrade", "/project/colorGrade"));
    }
    let clips = project["tracks"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|track| {
            track["clips"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|clip| clip["type"] == "mg")
        });
    for clip in clips {
        // Any `webScene` (including the v1.3 `graphics`/`motionBlur` members) is v1.3-only.
        if clip.get("webScene").is_some() {
            return Some(("webScene", "/project/tracks"));
        }
        if clip.get("overrides").is_some() {
            return Some(("overrides", "/project/tracks"));
        }
    }
    let domain_run = project["perceptionRuns"]
        .as_array()
        .is_some_and(|runs| runs.iter().any(|run| run.get("evidenceDomain").is_some()));
    if domain_run {
        return Some(("evidenceDomain", "/project/perceptionRuns"));
    }
    None
}

/// Whether a JSON Patch path addresses the legacy variant-override collection itself
/// (`/variants/<index>/overrides...`) rather than a clip's v1.3 `overrides` member.
fn is_variant_override_path(segments: &[&str]) -> bool {
    segments.first() == Some(&"variants") && segments.get(2) == Some(&"overrides")
}

/// The first v1.3-only field or clip member in a command body, if any.
fn first_v13_command(value: &Value) -> Option<&'static str> {
    match value {
        Value::Object(map) => {
            if map.get("type").and_then(Value::as_str) == Some("mg") {
                if map.contains_key("webScene") {
                    return Some("webScene");
                }
                if map.contains_key("overrides") {
                    return Some("overrides");
                }
            }
            if map
                .get("type")
                .and_then(Value::as_str)
                .is_some_and(catalog::body_requires_v13)
            {
                return Some("timeline.set_color_grade");
            }
            // There is no legacy field named `webScene`, so any nested `webScene` (including
            // the v1.3 `graphics`/`motionBlur` members) is a v1.3-only payload.
            if map.contains_key("webScene") {
                return Some("webScene");
            }
            if map.contains_key("op") {
                if let Some(path) = map.get("path").and_then(Value::as_str) {
                    let segments = pointer_segments(path);
                    // There is no legacy field named `webScene`, so any path writing it is
                    // a v1.3 clip member even when it is reached through a variant override.
                    if segments.contains(&"webScene") {
                        return Some("webScene");
                    }
                    // No legacy field is named `colorGrade`; any patch writing it (including
                    // a variant override) requires the v1.3 surface.
                    if segments.contains(&"colorGrade") {
                        return Some("colorGrade");
                    }
                    // `/variants/<index>/overrides...` is the legacy variant-override
                    // collection and stays available; every other `/overrides` path writes
                    // a v1.3 MgClip member.
                    if segments.contains(&"overrides") && !is_variant_override_path(&segments) {
                        return Some("overrides");
                    }
                }
                if let Some(from) = map.get("from").and_then(Value::as_str) {
                    let segments = pointer_segments(from);
                    if segments.contains(&"webScene") {
                        return Some("webScene");
                    }
                    if segments.contains(&"colorGrade") {
                        return Some("colorGrade");
                    }
                    if segments.contains(&"overrides") && !is_variant_override_path(&segments) {
                        return Some("overrides");
                    }
                }
            }
            for child in map.values() {
                if let Some(found) = first_v13_command(child) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(items) => {
            for item in items {
                if let Some(found) = first_v13_command(item) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

/// The first v1.3-only parameter key anywhere in a request's params.
fn v13_param_key(value: &Value) -> Option<&'static str> {
    match value {
        Value::Object(map) => {
            for key in ["evidenceDomain", "admissionId", "waveform"] {
                if map.contains_key(key) {
                    return Some(key);
                }
            }
            for child in map.values() {
                if let Some(found) = v13_param_key(child) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(items) => {
            for item in items {
                if let Some(found) = v13_param_key(item) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

/// The first v1.2 command body of `body`, including nested transaction bodies.
fn first_v12_body(body: &Value) -> Option<String> {
    let kind = body["type"].as_str()?;
    if catalog::body_requires_v12(kind) {
        return Some(kind.to_owned());
    }
    if kind == "transaction.apply" {
        for child in body["commands"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            if let Some(found) = first_v12_body(child) {
                return Some(found);
            }
        }
    }
    None
}

/// Every `perception.runs.record` body of a command, in transaction order.
fn run_records(body: &Value, out: &mut Vec<(String, Value)>) {
    match body["type"].as_str() {
        Some("perception.runs.record") => out.push((
            body["runHandle"].as_str().unwrap_or_default().to_owned(),
            body["run"].clone(),
        )),
        Some("transaction.apply") => {
            for child in body["commands"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default()
            {
                run_records(child, out);
            }
        }
        _ => {}
    }
}

/// Replace every record body's run with the server's admitted bytes.
fn materialize(body: &mut Value, admitted: &BTreeMap<String, Value>) {
    match body["type"].as_str() {
        Some("perception.runs.record") => {
            let handle = body["runHandle"].as_str().unwrap_or_default().to_owned();
            if let Some(run) = admitted.get(&handle) {
                body["run"] = run.clone();
            }
        }
        Some("transaction.apply") => {
            if let Some(commands) = body["commands"].as_array_mut() {
                for child in commands {
                    materialize(child, admitted);
                }
            }
        }
        _ => {}
    }
}

impl Service {
    pub fn new(root: ProjectRoot, toolset: ToolTier, config: MediaConfig) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let instance = nle_core::digest::digest(&json!({
            "service": "next-nle",
            "pid": std::process::id(),
            "sequence": SEQ.fetch_add(1, Ordering::Relaxed),
            "root": root.path().to_string_lossy(),
        }));
        Self {
            root,
            toolset,
            editor: RwLock::new(None),
            media: Mutex::new(None),
            config,
            observer: Mutex::new(None),
            schemas: Mutex::new(BTreeMap::new()),
            exports: OnceLock::new(),
            instance,
            activation: Mutex::new(None),
            admissions: Mutex::new(Admissions::new()),
            web_scene_admissions: Mutex::new(WebSceneAdmissions::new()),
            web_scene_seq: AtomicU64::new(0),
        }
    }
    /// Bind the process-local admission store to one native activation.
    ///
    /// Every pending receipt is dropped: an admitted run is bound to the activation that
    /// measured it, and a direct RPC caller can never select someone else's activation.
    pub fn activate_perception_scope(&self, activation: &str) -> nle_core::Result<()> {
        if activation.is_empty()
            || activation.len() > 128
            || activation.chars().any(char::is_control)
        {
            return Err(EditError::new(
                "VALIDATION_FAILED",
                "activation identity must be 1..128 non-control characters",
                "/activation",
            ));
        }
        *self.activation.lock().unwrap() = Some(activation.to_owned());
        self.admissions.lock().unwrap().clear();
        Ok(())
    }
    /// Drop the activation binding and every admitted run (close/reopen/reset).
    pub fn reset_perception_scope(&self) {
        *self.activation.lock().unwrap() = None;
        self.admissions.lock().unwrap().clear();
    }
    /// Drop every pending admitted run without changing the activation (reopen/reset).
    pub fn reset_admissions(&self) {
        self.admissions.lock().unwrap().clear();
        self.web_scene_admissions.lock().unwrap().clear();
    }
    /// Handles still admitted and not yet recorded.
    pub fn pending_run_handles(&self) -> Vec<String> {
        self.admissions.lock().unwrap().pending()
    }
    /// Validate one admitted run record against the current editor and activation.
    pub fn validate_admitted_run(&self, command: &Value) -> nle_core::Result<()> {
        if command["body"]["type"].as_str() != Some("perception.runs.record") {
            return Err(EditError::new(
                "UNSUPPORTED",
                "the admitted-run lane only accepts perception.runs.record",
                "/body/type",
            ));
        }
        self.validate_admissions(command).map(|_| ())
    }
    /// Materialize one admitted run through exactly one `EditorCommand`.
    ///
    /// The handle is resolved against the process-local receipt store, the server's own run
    /// bytes are applied, and the receipt is consumed only after a successful commit.
    pub fn record_admitted_run(&self, command: Value) -> nle_core::Result<Value> {
        if command["body"]["type"].as_str() != Some("perception.runs.record") {
            return Err(EditError::new(
                "UNSUPPORTED",
                "the admitted-run lane only accepts perception.runs.record",
                "/body/type",
            ));
        }
        self.apply_command(command, Surface::explicit(ContractVersion::V1_2_0))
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
    fn validate_envelope(&self, request: &Value) -> nle_core::Result<()> {
        let mut schemas = self.schemas.lock().unwrap();
        if !schemas.contains_key(ENVELOPE) {
            schemas.insert(
                ENVELOPE.into(),
                Validator::new(catalog::request_envelope_schema())?,
            );
        }
        schemas[ENVELOPE].validate(request)
    }
    /// Validate a v1.2 result against its frozen typed definition(s).
    fn validate_result(&self, method: &str, result: &Value) -> nle_core::Result<()> {
        if method == "perception.cues.suggest" {
            let suggestions = result["suggestions"].as_array().ok_or_else(|| {
                EditError::new("INTERNAL", "suggestions are missing", "/suggestions")
            })?;
            for suggestion in suggestions {
                contract(Contract::Rpc).definition("CueSfxSuggestion", suggestion)?;
            }
            return Ok(());
        }
        match catalog::result_definition(method) {
            Some(definition) => contract(Contract::Rpc).definition(definition, result),
            None => Ok(()),
        }
    }
    fn validate_params(
        &self,
        method: &str,
        params: &Value,
        version: ContractVersion,
    ) -> nle_core::Result<()> {
        // The key is surface-qualified: `motion.audit.run` accepts a different schema on
        // v1.2 than on the frozen older catalogs, and a cached validator may never leak
        // a newer field into an older surface.
        let key = format!("{method}@{}", version.as_str());
        let mut schemas = self.schemas.lock().unwrap();
        if !schemas.contains_key(&key) {
            schemas.insert(
                key.clone(),
                Validator::new(catalog::input_schema_for(method, version))?,
            );
        }
        schemas[&key].validate(params)
    }
    pub fn handle(&self, request: Value) -> Value {
        let id = request
            .get("id")
            .filter(|id| id.as_i64().is_some() || id.as_str().is_some_and(|s| !s.is_empty()))
            .cloned()
            .unwrap_or(json!(0));
        // The surface is resolved before anything else, so an unknown version can never be
        // coerced into the legacy or the newest catalog.
        let surface = match request.get("contractVersion") {
            None => Surface::LEGACY,
            Some(value) => match value.as_str().and_then(crate::version) {
                Some(version) => Surface::explicit(version),
                None => {
                    return crate::error(
                        id,
                        -32601,
                        "unsupported contract version",
                        json!({"supported":crate::SUPPORTED_CONTRACT_VERSIONS.iter().map(|v|v.as_str()).collect::<Vec<_>>()}),
                    )
                }
            },
        };
        if let Err(e) = self.validate_envelope(&request) {
            return crate::error(id, -32600, "invalid NLE RPC request", json!({"cause":e}));
        }
        let method = request["method"].as_str().unwrap();
        let params = &request["params"];
        if !catalog::allowed_for(self.toolset, surface.version, method) {
            return crate::error(
                id,
                -32601,
                "method is not in selected toolset",
                json!({"toolset":self.toolset,"contractVersion":surface.version.as_str()}),
            );
        }
        // A v1.2 command body is a surface capability of its own: on an older catalog it is
        // unavailable in the same class as an unavailable method, never a validation error.
        if !surface.v12() {
            if let Some(body) = first_v12_body(&params["command"]["body"]) {
                return crate::error(
                    id,
                    -32601,
                    "command body requires a newer contract surface",
                    json!({"body":body,"contractVersion":surface.version.as_str()}),
                );
            }
        }
        // Every v1.3-only parameter, recipe or clip member is rejected outright on an older
        // surface instead of being ignored or downgraded.
        if !surface.v13() {
            let found = if method == "core.command.apply" {
                first_v13_command(&params["command"])
            } else if method == "media.cache.ingest" {
                if params["key"].get("webScene").is_some() {
                    Some("webScene")
                } else if params["key"].get("overrides").is_some() {
                    Some("overrides")
                } else {
                    None
                }
            } else {
                None
            }
            .or_else(|| {
                if params["recipe"]["type"] == "hybrid_aroll_package" {
                    Some("hybrid_aroll_package")
                } else {
                    None
                }
            })
            .or_else(|| v13_param_key(params));
            if let Some(field) = found {
                return crate::error(
                    id,
                    -32601,
                    "field requires a newer contract surface",
                    json!({"field":field,"contractVersion":surface.version.as_str()}),
                );
            }
        }
        if let Err(e) = self.validate_params(method, params, surface.version) {
            return crate::error(id, -32602, "invalid method parameters", json!({"cause":e}));
        }
        match self.dispatch(method, params, surface) {
            Ok(result) => {
                // A v1.2 result is validated against its typed definition; a legacy result
                // keeps its frozen shape and is never re-shaped by a newer contract.
                let typed = catalog::requires_v12(method)
                    || catalog::requires_v13(method)
                    || (surface.explicit && method == "full.session.capabilities");
                if typed {
                    if let Err(e) = self.validate_result(method, &result) {
                        return crate::error(
                            id,
                            -32000,
                            "result violates the selected contract surface",
                            json!({"cause":e}),
                        );
                    }
                }
                json!({"jsonrpc":"2.0","id":id,"result":result})
            }
            Err(e) => crate::error(id, -32000, &e.message, json!({"commandError":e})),
        }
    }
    fn dispatch(&self, method: &str, params: &Value, surface: Surface) -> nle_core::Result<Value> {
        let media_error = |e: nle_media::MediaError| EditError::new(&e.code, e.message, "/media");
        let time = || nle_core::timeline::micros(&params["timeMicros"]);
        match method {
            "core.health" => {
                let mut h = crate::health(self.toolset);
                h["schemaVersion"] = json!(surface.version.as_str());
                if surface.explicit {
                    h["contractVersion"] = json!(surface.version.as_str());
                }
                h["mediaInitialized"] = self.media.lock().unwrap().is_some().into();
                Ok(h)
            }
            "full.session.capabilities" => {
                let mut result = json!({
                    "schemaVersion":surface.version.as_str(),
                    "supportedSchemaVersions":crate::supported_versions(surface.version).iter().map(|v|v.as_str()).collect::<Vec<_>>(),
                    "methods":catalog::methods_for(self.toolset, surface.version),
                    "transports":["resident-local-ipc","token-framed-tcp"],
                    "nonLoopbackPolicy":{"enabledByDefault":false,"explicitOptIn":"--allow-remote","tokenRequired":true,"wildcardBindAllowed":false,"encryption":"use SSH/TLS tunnel on untrusted networks"},
                    "maxRpcBytes":MAX_RPC_BYTES,
                    "timeWire":"canonical-i64-decimal-string",
                    "projectLocator":"relative-posix",
                    "nativeExport":"bounded-async-ffv1-reference",
                    "mediaInitialized":self.media.lock().unwrap().is_some(),
                });
                if surface.explicit {
                    result["contractVersion"] = json!(surface.version.as_str());
                }
                Ok(result)
            }
            "core.project.open" => {
                let p = if let Some(locator) = params["locator"].as_str() {
                    // Saved truth (runs, the review journal, sourced anchors and cues) is only
                    // loaded from a confined project-relative document; core validates the
                    // complete document on load.
                    read_json(&self.root, locator)?
                } else {
                    let inline = params["project"].clone();
                    if let Some(member) = inline_perception_truth(&inline) {
                        return Err(EditError::new(
                            "VALIDATION_FAILED",
                            "an inline project creates an empty document; open saved perception truth through a project-relative locator",
                            &format!("/project/{member}"),
                        ));
                    }
                    inline
                };
                if !surface.v13() {
                    if let Some((member, path)) = v13_document_member(&p) {
                        return Err(EditError::new(
                            "UNSUPPORTED",
                            format!("project carries the v1.3-only member {member}"),
                            path,
                        ));
                    }
                }
                let editor = Editor::new(p)?;
                let mut state = self.editor.write().unwrap();
                if state.is_some() {
                    return Err(EditError::new(
                        "TRANSACTION_CONFLICT",
                        "project-scoped session already open; use get or restart after save",
                        "/project",
                    ));
                }
                // A reopen starts a new session: turns persisted by an earlier session are
                // marked `sessionExpired` so `TurnUndo` refuses them explicitly instead of
                // misleading. Done before the session is installed, so a store failure cannot
                // leave a half-opened project behind.
                crate::director_store::invalidate_open_session_turns(self.root.path())
                    .map_err(|err| EditError::new(&err.code, err.message, "/project"))?;
                *state = Some(editor);
                // A reopen never inherits runs admitted for a previous document.
                self.admissions.lock().unwrap().clear();
                self.web_scene_admissions.lock().unwrap().clear();
                Ok(json!({"project":state.as_ref().unwrap().project()}))
            }
            "core.project.get" => {
                let project = self.project_snapshot(None)?;
                if !surface.v13() {
                    if let Some((member, path)) = v13_document_member(project.as_ref()) {
                        return Err(EditError::new(
                            "UNSUPPORTED",
                            format!("project carries the v1.3-only member {member}"),
                            path,
                        ));
                    }
                }
                Ok(json!({"project":project.as_ref()}))
            }
            "core.command.apply" => self.apply_command(params["command"].clone(), surface),
            "core.command.undo" | "core.command.redo" => {
                let command = json!({"commandId":params["commandId"],"expectedRevision":params["expectedRevision"],"body":{"type":if method.ends_with("undo"){ "history.undo" }else{"history.redo"}}});
                let mut state = self.editor.write().unwrap();
                let editor = state
                    .as_mut()
                    .ok_or_else(|| EditError::new("NOT_FOUND", "no project open", "/project"))?;
                let event = editor.apply(command)?;
                Ok(json!({"event":event,"revision":editor.revision()}))
            }
            "core.timeline.inspect" => Ok(nle_core::timeline::inspect(
                self.project_snapshot(None)?.as_ref(),
                time()?,
            )),
            "motion.composite.compile" => {
                let mut params = params.clone();
                if params["recipe"]["type"] == "hybrid_aroll_package"
                    && params["recipe"]["autoPauseAnalysis"] == true
                    && params["recipe"].get("pauseIntervals").is_none()
                {
                    if let Some(intervals) = self.auto_pause_intervals(&params) {
                        params["recipe"]["pauseIntervals"] = intervals;
                    }
                }
                let p =
                    self.revision_snapshot(params["expectedRevision"].as_u64().unwrap(), None)?;
                let command = crate::composite::compile(p.as_ref(), &params, surface.version)?;
                // The compiled plan is only released after every approved anchor's recorded
                // run is re-verified against the live plate; a stale run never yields a
                // command.
                if params["recipe"]["type"] == "hybrid_aroll_package" {
                    self.verify_hybrid_anchor_fingerprints(&p, &params["recipe"])?;
                }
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
            "media.cache.ingest" => {
                let expected = params["expectedRevision"].as_u64().unwrap();
                let variant = params["variantId"].as_str();
                let snapshot = self.revision_snapshot(expected, variant)?;
                let clip = snapshot["tracks"]
                    .as_array()
                    .and_then(|tracks| {
                        tracks.iter().find_map(|track| {
                            track["clips"].as_array().and_then(|clips| {
                                clips.iter().find(|clip| {
                                    clip["id"] == params["clipId"] && clip["type"] == "mg"
                                })
                            })
                        })
                    })
                    .cloned();
                match clip.filter(|clip| clip.get("webScene").is_some()) {
                    Some(clip) => {
                        if !surface.v13() {
                            return Err(EditError::new(
                                "WEB_SCENE_ADMISSION_REQUIRED",
                                "Web Scene clips require the v1.3 admission lane",
                                "/clipId",
                            ));
                        }
                        self.ingest_web_scene(params, snapshot.as_ref(), &clip)
                            .map_err(media_error)
                    }
                    None => self
                        .bake_motion(
                            params["clipId"].as_str().unwrap(),
                            serde_json::from_value(params["key"].clone()).map_err(|e| {
                                EditError::new("VALIDATION_FAILED", e.to_string(), "/key")
                            })?,
                            params["locator"].as_str().unwrap(),
                            variant,
                            params["video"] == true,
                            expected,
                        )
                        .map_err(media_error),
                }
            }
            "motion.webscene.render" => {
                let expected = params["expectedRevision"].as_u64().unwrap();
                let variant = params["variantId"].as_str();
                let canvas_id = params["canvasId"].as_str().unwrap();
                let clip_id = params["clipId"].as_str().unwrap();
                let engine = self.engine().map_err(media_error)?;
                let snapshot = engine
                    .snapshot_variant_for_clip_rerender(
                        self.revision_snapshot(expected, variant)?,
                        Some(canvas_id),
                        variant,
                        clip_id,
                    )
                    .map_err(media_error)?;
                let clip = snapshot.project["tracks"]
                    .as_array()
                    .and_then(|tracks| {
                        tracks.iter().find_map(|track| {
                            track["clips"].as_array().and_then(|clips| {
                                clips
                                    .iter()
                                    .find(|clip| clip["id"] == clip_id && clip["type"] == "mg")
                            })
                        })
                    })
                    .cloned()
                    .ok_or_else(|| EditError::new("NOT_FOUND", "MG clip missing", "/clipId"))?;
                let outcome = nle_media::web_scene::render_web_scene(
                    &engine,
                    &snapshot,
                    &clip,
                    &snapshot.canvas,
                )
                .map_err(media_error)?;
                let seed = nle_core::digest::digest(&json!({
                    "domain":"next-nle:webscene-admission",
                    "projectId":snapshot.project["id"],
                    "revision":expected,
                    "clipId":outcome.clip_id,
                    "canvasId":outcome.canvas_id,
                    "variantId":variant,
                    "sceneSha256":outcome.scene_sha256,
                    "contextHash":outcome.context_hash,
                    "sourceHash":outcome.source_hash,
                    "seq": self.web_scene_seq.fetch_add(1, Ordering::Relaxed),
                }));
                let admission_id = crate::composite::uuid(&seed);
                let mut result = outcome.result.clone();
                result["admissionId"] = json!(admission_id);
                self.web_scene_admissions.lock().unwrap().insert(
                    admission_id,
                    json!({
                        "projectId":snapshot.project["id"],
                        "revision":expected,
                        "clipId":outcome.clip_id,
                        "canvasId":outcome.canvas_id,
                        "variantId":variant,
                        "sceneSha256":outcome.scene_sha256,
                        "contextHash":outcome.context_hash,
                        "overridesHash":outcome.overrides_hash,
                        "locator":outcome.locator,
                        "sourceHash":outcome.source_hash,
                        "frameCount":outcome.frame_count,
                        "frameHashes":outcome.frame_hashes,
                        "key":outcome.key,
                    }),
                );
                Ok(result)
            }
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
                let project = self.project_snapshot(params["variantId"].as_str())?;
                if !surface.v13() {
                    if let Some((member, path)) = v13_document_member(project.as_ref()) {
                        return Err(EditError::new(
                            "UNSUPPORTED",
                            format!("project carries the v1.3-only member {member}"),
                            path,
                        ));
                    }
                }
                Ok(json!({"project":project.as_ref()}))
            }
            "perception.capabilities.get" => {
                let capabilities = nle_media::perception::perception_capabilities();
                serde_json::to_value(&capabilities)
                    .map_err(|e| EditError::new("INTERNAL", e.to_string(), "/capabilities"))
            }
            "perception.runs.analyze" => self.analyze_run(params),
            "perception.cues.suggest" => self.suggest_cues(params),
            "perception.variants.evaluate_matrix" => {
                let expected = params["expectedRevision"].as_u64().unwrap();
                let state = self.editor.read().unwrap();
                let editor = state
                    .as_ref()
                    .ok_or_else(|| EditError::new("NOT_FOUND", "no project open", "/project"))?;
                let result: VariantMatrixResult =
                    editor.evaluate_matrix(expected, &params["selection"])?;
                drop(state);
                serde_json::to_value(&result)
                    .map_err(|e| EditError::new("INTERNAL", e.to_string(), "/selection"))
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
                // The discriminated evidence is mutually exclusive with the legacy box; the
                // frozen tool-schema vocabulary cannot express that, so it is enforced here
                // and again by the strict option parse.
                if params.get("subjectEvidence").is_some() && params.get("subjectBox").is_some() {
                    return Err(EditError::new(
                        "INVALID_ARGUMENTS",
                        "subjectEvidence and the legacy subjectBox are mutually exclusive",
                        "/subjectEvidence",
                    ));
                }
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

    /// Apply one `EditorCommand`, honoring the surface version and the run admission store.
    fn apply_command(&self, command: Value, surface: Surface) -> nle_core::Result<Value> {
        if !surface.v12() {
            if let Some(body) = first_v12_body(&command["body"]) {
                return Err(EditError::new(
                    "UNSUPPORTED",
                    format!("{body} requires contractVersion 1.2.0"),
                    "/body/type",
                ));
            }
        }
        let admitted = self.validate_admissions(&command)?;
        let command = if admitted.is_empty() {
            command
        } else {
            let mut materialized = command;
            materialize(&mut materialized["body"], &admitted);
            materialized
        };
        let mut state = self.editor.write().unwrap();
        let editor = state
            .as_mut()
            .ok_or_else(|| EditError::new("NOT_FOUND", "no project open", "/project"))?;
        let event = editor.apply(command)?;
        let revision = editor.revision();
        drop(state);
        // Consumption happens only after a successful commit.
        if !admitted.is_empty() {
            let mut store = self.admissions.lock().unwrap();
            for handle in admitted.keys() {
                store.consume(handle);
            }
        }
        Ok(json!({"event":event,"revision":revision}))
    }

    /// Resolve every `perception.runs.record` body against its receipt, or fail closed.
    fn validate_admissions(&self, command: &Value) -> nle_core::Result<BTreeMap<String, Value>> {
        let mut records = Vec::new();
        run_records(&command["body"], &mut records);
        if records.is_empty() {
            return Ok(BTreeMap::new());
        }
        let expected = command["expectedRevision"].as_u64();
        let project = {
            let state = self.editor.read().unwrap();
            state
                .as_ref()
                .ok_or_else(|| EditError::new("NOT_FOUND", "no project open", "/project"))?
                .snapshot()
        };
        let mut admitted = BTreeMap::new();
        for (handle, run) in records {
            if handle.is_empty() {
                return Err(EditError::new(
                    "VALIDATION_FAILED",
                    "an admitted run record requires its runHandle",
                    "/runHandle",
                ));
            }
            if admitted.contains_key(&handle) {
                return Err(conflict(
                    "one command cannot record the same admitted run twice",
                    "/runHandle",
                ));
            }
            admitted.insert(
                handle.clone(),
                self.admit_receipt(&handle, &run, expected, &project)?,
            );
        }
        Ok(admitted)
    }

    /// Check one receipt against the live editor, activation and snapshot identity.
    fn admit_receipt(
        &self,
        handle: &str,
        run: &Value,
        expected: Option<u64>,
        project: &Value,
    ) -> nle_core::Result<Value> {
        let receipt = self
            .admissions
            .lock()
            .unwrap()
            .find(handle)
            .cloned()
            .ok_or_else(|| {
                EditError::new(
                    "RUN_HANDLE_UNKNOWN",
                    "no such admitted run handle",
                    "/runHandle",
                )
            })?;
        if receipt.consumed {
            return Err(EditError::new(
                "RUN_HANDLE_CONSUMED",
                "admitted run handle was already recorded",
                "/runHandle",
            ));
        }
        if receipt.activation != *self.activation.lock().unwrap() {
            return Err(EditError::new(
                "SESSION_CONFLICT",
                "admitted run belongs to another activation",
                "/runHandle",
            ));
        }
        if receipt.project_root != self.root.path().to_string_lossy()
            || receipt.project_id != project["id"].as_str().unwrap_or_default()
        {
            return Err(EditError::new(
                "SESSION_CONFLICT",
                "admitted run belongs to another project",
                "/runHandle",
            ));
        }
        let revision = project["revision"].as_u64().unwrap_or(0);
        if expected != Some(receipt.source_revision) || receipt.source_revision != revision {
            return Err(EditError::new(
                "RUN_STALE_SOURCE",
                "admitted run belongs to another source revision; rerun analysis",
                "/runHandle",
            ));
        }
        if !json_numbers_equal(run, &receipt.run) {
            return Err(EditError::new(
                "RUN_PAYLOAD_MISMATCH",
                "run bytes differ from the admitted payload",
                "/run",
            ));
        }
        // Re-derive the measured document and its MG scope from the tagged selection. A matrix
        // receipt is never re-checked against the base project: the matrix-evaluated document
        // and its own scope token are reproduced, so a receipt can never alias the base
        // snapshot identity.
        let selection: VariantSelection = serde_json::from_value(receipt.selection.clone())
            .map_err(|e| EditError::new("INTERNAL", e.to_string(), "/selection"))?;
        let (project, selector) =
            self.selection_snapshot(&selection, &receipt.selection, receipt.source_revision)?;
        if selector != receipt.variant_selector {
            return Err(EditError::new(
                "RUN_STALE_SOURCE",
                "admitted run selection identity changed; rerun analysis",
                "/runHandle",
            ));
        }
        let engine = self
            .engine()
            .map_err(|e| EditError::new(&e.code, e.message, "/media"))?;
        // A plate-domain run is admitted against the plate snapshot identity, so recording
        // it never depends on MG bindings either; every other run keeps the picture pin.
        let snapshot = if receipt.run["evidenceDomain"].as_str() == Some("plate") {
            engine.plate_snapshot_for(project, Some(&receipt.canvas_id), selector.as_deref())
        } else {
            engine.snapshot_variant(project, Some(&receipt.canvas_id), selector.as_deref())
        }
        .map_err(|e| EditError::new(&e.code, e.message, "/runHandle"))?;
        if snapshot.determinant != receipt.snapshot {
            return Err(EditError::new(
                "RUN_STALE_SOURCE",
                "admitted run snapshot identity changed; rerun analysis",
                "/runHandle",
            ));
        }
        Ok(receipt.run)
    }

    /// `perception.runs.analyze`: measure one immutable snapshot and admit the run.
    fn analyze_run(&self, params: &Value) -> nle_core::Result<Value> {
        let media_error = |e: nle_media::MediaError| EditError::new(&e.code, e.message, "/media");
        let expected = params["expectedRevision"].as_u64().unwrap();
        let analysis_micros = nle_core::timeline::micros(&params["analysisMicros"])?;
        if analysis_micros < 0 {
            return Err(EditError::new(
                "VALIDATION_FAILED",
                "analysis time must not be negative",
                "/analysisMicros",
            ));
        }
        let window_times: Option<Vec<i64>> = match params.get("windowTimesMicros") {
            None => None,
            Some(Value::Array(items)) => {
                if items.len() < 2 || items.len() > 64 {
                    return Err(EditError::new(
                        "VALIDATION_FAILED",
                        "windowTimesMicros must contain between 2 and 64 frame times",
                        "/windowTimesMicros",
                    ));
                }
                let mut times = Vec::with_capacity(items.len());
                for item in items {
                    let time = nle_core::timeline::micros(item).map_err(|_| {
                        EditError::new(
                            "VALIDATION_FAILED",
                            "windowTimesMicros entries must be canonical i64 microsecond strings",
                            "/windowTimesMicros",
                        )
                    })?;
                    if time < 0 {
                        return Err(EditError::new(
                            "VALIDATION_FAILED",
                            "windowTimesMicros entries must not be negative",
                            "/windowTimesMicros",
                        ));
                    }
                    times.push(time);
                }
                if times.first() != Some(&analysis_micros) {
                    return Err(EditError::new(
                        "VALIDATION_FAILED",
                        "windowTimesMicros must start at analysisMicros",
                        "/windowTimesMicros",
                    ));
                }
                Some(times)
            }
            Some(_) => {
                return Err(EditError::new(
                    "VALIDATION_FAILED",
                    "windowTimesMicros must be an array of frame times",
                    "/windowTimesMicros",
                ));
            }
        };
        let selection: VariantSelection = serde_json::from_value(params["selection"].clone())
            .map_err(|e| EditError::new("INVALID_ARGUMENTS", e.to_string(), "/selection"))?;
        let backend: Option<PerceptionBackend> = match params.get("backend") {
            Some(value) => Some(
                serde_json::from_value(value.clone())
                    .map_err(|e| EditError::new("INVALID_ARGUMENTS", e.to_string(), "/backend"))?,
            ),
            None => None,
        };
        let evidence_domain: Option<PerceptionEvidenceDomain> = match params.get("evidenceDomain") {
            Some(value) => Some(serde_json::from_value(value.clone()).map_err(|e| {
                EditError::new("INVALID_ARGUMENTS", e.to_string(), "/evidenceDomain")
            })?),
            None => None,
        };
        let canvas_id = params["canvasId"].as_str();
        let (project, selector) =
            self.selection_snapshot(&selection, &params["selection"], expected)?;
        let engine = self.engine().map_err(media_error)?;
        // Plate-domain evidence is measured, fingerprinted and admitted on the non-MG
        // live-action plate snapshot only, so stale or missing MG bindings can neither
        // block nor pollute it. Picture-domain analysis keeps the full picture snapshot.
        let snapshot = if evidence_domain == Some(PerceptionEvidenceDomain::Plate) {
            engine.plate_snapshot_for(project, canvas_id, selector.as_deref())
        } else {
            engine.snapshot_variant(project, canvas_id, selector.as_deref())
        }
        .map_err(media_error)?;
        let analysis = match &window_times {
            Some(times) => engine
                .analyze_perception_window_in_domain(
                    &snapshot,
                    times,
                    backend,
                    &selection,
                    evidence_domain,
                )
                .map_err(media_error)?,
            None => engine
                .analyze_perception_run_in_domain(
                    &snapshot,
                    analysis_micros,
                    backend,
                    &selection,
                    evidence_domain,
                )
                .map_err(media_error)?,
        };
        let run = serde_json::to_value(&analysis.run)
            .map_err(|e| EditError::new("INTERNAL", e.to_string(), "/run"))?;
        contract(Contract::Rpc).definition("PerceptionRun", &run)?;
        let handle = self.admit(&run, &snapshot, &selection, expected, selector)?;
        Ok(json!({"run":run,"runHandle":handle}))
    }

    /// The evaluated render document and MG scope selector of one tagged selection.
    ///
    /// A matrix selection is scoped by its own normalized token instead of the base token, so
    /// an MG cache bound to the base project (or to one single variant) is never offered to a
    /// matrix render: the binding table only holds scopes admitted for exactly this selection,
    /// and a matrix-evaluated MG clip without such a layer fails closed in `nle-media` rather
    /// than reusing a cache baked from different determinants. Re-deriving the pair from the
    /// tagged selection is deterministic, so the admitted receipt can be re-checked on record.
    fn selection_snapshot(
        &self,
        selection: &VariantSelection,
        selection_value: &Value,
        expected: u64,
    ) -> nle_core::Result<(nle_core::Snapshot, Option<String>)> {
        let state = self.editor.read().unwrap();
        let editor = state
            .as_ref()
            .ok_or_else(|| EditError::new("NOT_FOUND", "no project open", "/project"))?;
        if editor.revision() != expected {
            return Err(EditError {
                code: "REVISION_CONFLICT".into(),
                message: "stale project revision".into(),
                data: json!({"expectedRevision":expected,"actualRevision":editor.revision()}),
                retryable: false,
            });
        }
        match selection {
            VariantSelection::Base => Ok((editor.evaluate_variant(None)?, None)),
            VariantSelection::Single { variant_id } => Ok((
                editor.evaluate_variant(Some(variant_id))?,
                Some(variant_id.clone()),
            )),
            VariantSelection::Matrix { .. } => {
                match editor.evaluate_matrix(expected, selection_value)? {
                    VariantMatrixResult::Evaluated(evaluated) => Ok((
                        Arc::new(serde_json::to_value(evaluated.project.as_ref()).map_err(
                            |e| EditError::new("INTERNAL", e.to_string(), "/selection"),
                        )?),
                        Some(matrix_scope(selection_value)),
                    )),
                    VariantMatrixResult::Conflict(details) => {
                        let mut error = conflict(
                            "the selected variant matrix cannot be evaluated",
                            "/selection",
                        );
                        error.data["conflict"] = serde_json::to_value(&details)
                            .map_err(|e| EditError::new("INTERNAL", e.to_string(), "/selection"))?;
                        Err(error)
                    }
                }
            }
        }
    }

    /// Admit one measured run into the bounded process-local store.
    fn admit(
        &self,
        run: &Value,
        snapshot: &RenderSnapshot,
        selection: &VariantSelection,
        revision: u64,
        selector: Option<String>,
    ) -> nle_core::Result<String> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let activation = self.activation.lock().unwrap().clone();
        let canvas_id = snapshot.canvas["id"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let identity = json!({
            "instance": self.instance,
            "sequence": SEQ.fetch_add(1, Ordering::Relaxed),
            "projectId": snapshot.project["id"],
            "sourceRevision": revision,
            "snapshot": snapshot.determinant,
            "canvasId": canvas_id,
            "selection": selection,
            "activation": activation,
            "run": run,
        });
        let digest = nle_core::digest::digest(&identity);
        let handle = format!("run{}", &digest["sha256:".len()..][..32]);
        self.admissions.lock().unwrap().insert(Admission {
            handle: handle.clone(),
            activation,
            project_root: self.root.path().to_string_lossy().into_owned(),
            project_id: snapshot.project["id"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            source_revision: revision,
            snapshot: snapshot.determinant.clone(),
            canvas_id,
            selection: serde_json::to_value(selection)
                .map_err(|e| EditError::new("INTERNAL", e.to_string(), "/selection"))?,
            variant_selector: selector,
            backend: run["backend"].as_str().unwrap_or_default().to_owned(),
            input_fingerprint: run["inputFingerprint"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            run: run.clone(),
            consumed: false,
        });
        Ok(handle)
    }

    /// `perception.cues.suggest`: deterministic, read-only cue recommendations.
    fn suggest_cues(&self, params: &Value) -> nle_core::Result<Value> {
        let expected = params["expectedRevision"].as_u64().unwrap();
        let run_id = params["runId"].as_str().unwrap().to_owned();
        let canvas_id = params["canvasId"].as_str().unwrap().to_owned();
        let selection_value = params["selection"].clone();
        let selection: VariantSelection = serde_json::from_value(selection_value.clone())
            .map_err(|e| EditError::new("INVALID_ARGUMENTS", e.to_string(), "/selection"))?;
        let requested: Option<Vec<String>> =
            match params.get("sfxAssetIds") {
                Some(value) => Some(serde_json::from_value(value.clone()).map_err(|e| {
                    EditError::new("INVALID_ARGUMENTS", e.to_string(), "/sfxAssetIds")
                })?),
                None => None,
            };
        let project = {
            let state = self.editor.read().unwrap();
            let editor = state
                .as_ref()
                .ok_or_else(|| EditError::new("NOT_FOUND", "no project open", "/project"))?;
            if editor.revision() != expected {
                return Err(EditError {
                    code: "REVISION_CONFLICT".into(),
                    message: "stale project revision".into(),
                    data: json!({"expectedRevision":expected,"actualRevision":editor.revision()}),
                    retryable: false,
                });
            }
            editor.snapshot()
        };
        let run = project["perceptionRuns"]
            .as_array()
            .and_then(|runs| runs.iter().find(|run| run["id"] == json!(run_id)))
            .cloned()
            .ok_or_else(|| EditError::new("NOT_FOUND", "run is not recorded", "/runId"))?;
        if run["projectId"] != project["id"] {
            return Err(conflict(
                "the recorded run belongs to another project",
                "/runId",
            ));
        }
        if run["canvasId"] != json!(canvas_id) {
            return Err(conflict(
                "the recorded run was measured on another canvas",
                "/canvasId",
            ));
        }
        if run["selection"] != selection_value {
            return Err(conflict(
                "the recorded run was measured under another selection",
                "/selection",
            ));
        }
        let candidates = self.audio_candidates(project.as_ref(), requested.as_deref())?;
        let mut suggestions = Vec::new();
        if !candidates.is_empty() {
            let mut position = 0usize;
            for anchor in project["semanticAnchors"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default()
            {
                if !cue_candidate(anchor, &run_id, &run) {
                    continue;
                }
                let asset = &candidates[position % candidates.len()];
                position += 1;
                let mut suggestion = json!({
                    "suggestionId": stable_uuid(&json!({
                        "recipe": CUE_SUGGESTION_REASON,
                        "projectId": project["id"],
                        "sourceRevision": expected,
                        "runId": run_id,
                        "observationId": anchor["source"]["observationId"],
                        "anchorId": anchor["id"],
                        "atMicros": anchor["startMicros"],
                        "sfxAssetId": asset,
                        "canvasId": canvas_id,
                        "selection": selection,
                    })),
                    "projectId": project["id"],
                    "sourceRevision": expected,
                    "runId": run_id,
                    "observationId": anchor["source"]["observationId"],
                    "anchorId": anchor["id"],
                    "cueId": anchor["id"],
                    "atMicros": anchor["startMicros"],
                    "sfxAssetId": asset,
                    "gainDb": 0,
                    "reason": CUE_SUGGESTION_REASON,
                    "confidence": anchor["confidence"],
                    "canvasId": canvas_id,
                    "selection": selection_value,
                });
                suggestion["suggestionHash"] = json!(nle_core::cue_suggestion_hash(&suggestion)?);
                contract(Contract::Rpc).definition("CueSfxSuggestion", &suggestion)?;
                suggestions.push(suggestion);
            }
        }
        Ok(json!({"suggestions":suggestions}))
    }

    /// The ordered audio-asset candidates of one suggestion request.
    fn audio_candidates(
        &self,
        project: &Value,
        requested: Option<&[String]>,
    ) -> nle_core::Result<Vec<Value>> {
        let assets = project["assets"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let audio = |asset: &Value| asset["kind"] == "audio";
        let Some(ids) = requested else {
            return Ok(assets
                .iter()
                .filter(|asset| audio(asset))
                .map(|asset| asset["id"].clone())
                .collect());
        };
        let mut candidates = Vec::new();
        for id in ids {
            let asset = assets
                .iter()
                .find(|asset| asset["id"] == json!(id))
                .ok_or_else(|| {
                    EditError::new("NOT_FOUND", "audio asset missing", "/sfxAssetIds")
                })?;
            if !audio(asset) {
                return Err(EditError::new(
                    "VALIDATION_FAILED",
                    "sfxAssetIds must name audio assets",
                    "/sfxAssetIds",
                ));
            }
            candidates.push(asset["id"].clone());
        }
        Ok(candidates)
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
        self.validate_params("media.proxy.prepare", &params, catalog::LEGACY)?;
        let media_error = |e: nle_media::MediaError| EditError::new(&e.code, e.message, "/media");
        self.engine()
            .map_err(media_error)?
            .ffmpeg
            .prepare_confined(&self.root, locator, max_width, expected_source_hash)
            .map_err(media_error)
    }
    /// Deterministic pause intervals derived from the footage clip audio, if available.
    fn auto_pause_intervals(&self, params: &Value) -> Option<Value> {
        let recipe = &params["recipe"];
        let clip_id = recipe["footageClipId"].as_str()?;
        let project = self.project_snapshot(None).ok()?;
        let mut found = None;
        for track in project["tracks"].as_array()? {
            for clip in track["clips"].as_array()? {
                if clip["id"] == clip_id && clip["type"] == "footage" {
                    found = Some((track, clip));
                }
            }
        }
        let (track, clip) = found?;
        if track["kind"] != "video" || track["muted"] == true {
            return None;
        }
        let asset = project["assets"]
            .as_array()?
            .iter()
            .find(|asset| asset["id"] == clip["assetId"])?;
        let locator = asset["relativePath"].as_str()?;
        let hash = asset["contentHash"].as_str()?;
        let window_start = nle_core::timeline::micros(&recipe["startMicros"]).ok()?;
        let window_duration = nle_core::timeline::micros(&recipe["durationMicros"]).ok()?;
        let clip_start = nle_core::timeline::micros(&clip["startMicros"]).ok()?;
        let source_in = nle_core::timeline::micros(&clip["sourceInMicros"]).ok()?;
        let rate_n = clip["playbackRate"]["numerator"].as_i64().unwrap_or(1);
        let rate_d = clip["playbackRate"]["denominator"].as_i64().unwrap_or(1);
        if rate_n <= 0 || rate_d <= 0 {
            return None;
        }
        let scale = |delta: i64| -> Option<i64> {
            i64::try_from(i128::from(delta) * i128::from(rate_n) / i128::from(rate_d)).ok()
        };
        let source_start = source_in + scale(window_start - clip_start)?;
        let source_end = source_start + scale(window_duration)?;
        if source_end <= 0 {
            return None;
        }
        let engine = self.engine().ok()?;
        let analysis = engine
            .analyze_audio(
                locator,
                hash,
                source_end,
                &nle_media::analysis::AudioAnalysisConfig::default(),
            )
            .ok()?;
        let silences = analysis["silence"].as_array()?;
        let mut intervals = Vec::new();
        for silence in silences {
            let start = nle_core::timeline::micros(&silence["startMicros"]).ok()?;
            let end = nle_core::timeline::micros(&silence["endMicros"]).ok()?;
            let to_timeline = |source: i64| -> Option<i64> {
                i64::try_from(
                    i128::from(clip_start)
                        + (i128::from(source) - i128::from(source_in)) * i128::from(rate_d)
                            / i128::from(rate_n),
                )
                .ok()
            };
            let start = to_timeline(start)?.max(window_start);
            let end = to_timeline(end)?.min(window_start + window_duration);
            if end > start {
                intervals
                    .push(json!({"startMicros":start.to_string(),"endMicros":end.to_string()}));
            }
            if intervals.len() >= 32 {
                break;
            }
        }
        if intervals.is_empty() {
            None
        } else {
            Some(Value::Array(intervals))
        }
    }

    /// Re-verify every approved anchor of a `hybrid_aroll_package` against the live plate.
    ///
    /// `composite::compile` checks the anchor/run/domain structure, but an approved subject
    /// is only evidence while its recorded run still measures the plate it claims to have
    /// measured. Each anchor's plate-domain run fingerprint is recomputed here from the
    /// non-MG plate snapshot (never from MG layers or MG bindings), so a tampered run, a
    /// changed plate asset/transform/canvas/variant or an unrenderable plate fails closed
    /// (`ANCHOR_NOT_APPROVED`) and no command is returned.
    fn verify_hybrid_anchor_fingerprints(
        &self,
        project: &nle_core::Snapshot,
        recipe: &Value,
    ) -> nle_core::Result<()> {
        let entries = recipe["approvedAnchors"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        if entries.is_empty() {
            return Ok(());
        }
        let stale = |cause: Option<&str>| {
            let mut error = EditError::new(
                "ANCHOR_NOT_APPROVED",
                "approved anchor run fingerprint is stale against the current plate",
                "/recipe/approvedAnchors",
            );
            if let Some(cause) = cause {
                error.data["cause"] = json!(cause);
            }
            error
        };
        let engine = self
            .engine()
            .map_err(|e| EditError::new(&e.code, e.message, "/media"))?;
        // One plate snapshot per canvas: MG tracks, MG clips and every MG binding are
        // stripped before the snapshot is derived, so stale MG bindings cannot fail here.
        let mut plates: BTreeMap<String, RenderSnapshot> = BTreeMap::new();
        for entry in entries {
            let (Some(canvas_id), Some(anchor_id)) =
                (entry["canvasId"].as_str(), entry["anchorId"].as_str())
            else {
                // Missing members are reported by the composite compiler with its own code.
                continue;
            };
            let canvas_known = project["canvases"]
                .as_array()
                .is_some_and(|canvases| canvases.iter().any(|canvas| canvas["id"] == canvas_id));
            if !canvas_known {
                continue;
            }
            let Some(anchor) = project["semanticAnchors"]
                .as_array()
                .and_then(|anchors| anchors.iter().find(|anchor| anchor["id"] == anchor_id))
            else {
                continue;
            };
            let run_id = anchor["source"]["runId"].as_str().unwrap_or_default();
            let Some(run) = project["perceptionRuns"]
                .as_array()
                .and_then(|runs| runs.iter().find(|run| run["id"] == run_id))
            else {
                continue;
            };
            // Only plate-domain runs measured on this project and canvas under the base
            // selection carry a plate fingerprint; anything else is rejected by the
            // composite compiler (`ANCHOR_EVIDENCE_NOT_PLATE` / `ANCHOR_NOT_APPROVED`).
            if run["evidenceDomain"].as_str() != Some("plate")
                || run["projectId"] != project["id"]
                || run["canvasId"].as_str() != Some(canvas_id)
                || run["selection"]["kind"] != "base"
            {
                continue;
            }
            if !plates.contains_key(canvas_id) {
                let plate = engine
                    .plate_snapshot_for(project.clone(), Some(canvas_id), None)
                    .map_err(|e| stale(Some(&e.message)))?;
                plates.insert(canvas_id.to_owned(), plate);
            }
            let plate = plates
                .get(canvas_id)
                .ok_or_else(|| stale(Some("plate snapshot missing")))?;
            let expected = nle_media::perception::recorded_run_plate_input_fingerprint_with_engine(
                &engine, plate, run,
            )
            .map_err(|e| stale(Some(&e.message)))?;
            if run["inputFingerprint"].as_str() != Some(expected.as_str()) {
                return Err(stale(None));
            }
        }
        Ok(())
    }

    /// Validate and consume one Web Scene render admission, then bake and bind its cache.
    fn ingest_web_scene(
        &self,
        params: &Value,
        snapshot: &Value,
        clip: &Value,
    ) -> nle_media::Result<Value> {
        let stale =
            |message: &str| nle_media::MediaError::new("WEB_SCENE_ADMISSION_STALE", message);
        let admission_id = params["admissionId"].as_str().ok_or_else(|| {
            nle_media::MediaError::new(
                "WEB_SCENE_ADMISSION_REQUIRED",
                "Web Scene ingest requires a render admissionId",
            )
        })?;
        // Claim the one-time token atomically before any validation or side effect.
        let record = self
            .web_scene_admissions
            .lock()
            .unwrap()
            .take(admission_id)
            .ok_or_else(|| stale("Web Scene admission is unknown or already consumed"))?;
        let clip_id = params["clipId"].as_str().unwrap();
        let expected = params["expectedRevision"].as_u64().unwrap();
        let variant = params["variantId"].as_str();
        let locator = params["locator"].as_str().unwrap();
        let mut key: nle_media::mg::MgKey = serde_json::from_value(params["key"].clone())
            .map_err(|error| nle_media::MediaError::new("VALIDATION_FAILED", error.to_string()))?;
        key.hash()?;
        let canvas = snapshot["canvases"]
            .as_array()
            .and_then(|canvases| canvases.iter().find(|canvas| **canvas == key.viewport))
            .cloned()
            .ok_or_else(|| stale("viewport is not a project canvas"))?;
        let canvas_id = canvas["id"].as_str().unwrap_or_default();
        if record["projectId"] != snapshot["id"]
            || record["revision"].as_u64() != Some(expected)
            || record["clipId"].as_str() != Some(clip_id)
            || record["canvasId"].as_str() != Some(canvas_id)
            || record["variantId"].as_str() != variant
        {
            return Err(stale(
                "Web Scene admission is bound to another project/revision/clip/canvas/variant",
            ));
        }
        let clip_duration = nle_core::timeline::micros(&clip["durationMicros"])
            .map_err(|error| nle_media::MediaError::new(&error.code, error.message))?;
        if key
            .duration_micros
            .as_ref()
            .is_some_and(|duration| duration.as_i64() != clip_duration)
        {
            return Err(stale("ingest key duration differs from the live clip"));
        }
        key.duration_micros = Some(next_nle_contracts::I64Micros::from_i64(clip_duration));
        if serde_json::to_value(&key)? != record["key"] {
            return Err(stale("ingest key differs from the admitted Web Scene key"));
        }
        let handoff_in = clip.get("handoffIn").unwrap_or(&clip["handoff"]);
        if key.shot_id != clip["shotId"].as_str().unwrap_or_default()
            || key.props != clip["props"]
            || u64::from(key.seed) != clip["seed"].as_u64().unwrap_or_default()
            || &key.handoff_in != handoff_in
            || clip
                .get("handoffOut")
                .is_some_and(|h| h != &key.handoff_out)
            || key.viewport != canvas
            || key.fps != snapshot["timebase"]["fps"]
            || !key.matches_clip_features(clip)
        {
            return Err(stale("ingest key differs from the live clip"));
        }
        let web = key
            .web_scene
            .as_ref()
            .ok_or_else(|| stale("Web Scene key is missing its scene identity"))?;
        if web["sha256"] != record["sceneSha256"]
            || web["contextHash"] != record["contextHash"]
            || web["overridesHash"] != record["overridesHash"]
        {
            return Err(stale("Web Scene scene identity differs from the admission"));
        }
        if record["locator"].as_str() != Some(locator) {
            return Err(stale("locator differs from the admission"));
        }
        // Copy the provider bytes once through the confined reader and verify the
        // exact immutable copy (source hash + every frame hash) before baking/binding.
        let provider = self.root.confine_input(locator, INGEST_MAX_BYTES)?;
        if provider.digest() != record["sourceHash"].as_str().unwrap_or_default() {
            return Err(stale("Web Scene frames changed since admission"));
        }
        let path = provider.path().to_path_buf();
        let (width, height) = nle_media::render::dimensions(&canvas)?;
        let frame_bytes = nle_media::render::frame_bytes(width, height)?;
        let frame_count = record["frameCount"]
            .as_u64()
            .ok_or_else(|| stale("admission frame count is missing"))?;
        let expected_len = frame_count
            .checked_mul(frame_bytes as u64)
            .ok_or_else(|| stale("Web Scene frame budget overflow"))?;
        if std::fs::metadata(&path)?.len() != expected_len {
            return Err(stale(
                "Web Scene frame file size differs from the admission",
            ));
        }
        if record["frameHashes"].as_array().map(Vec::len) != Some(frame_count as usize) {
            return Err(stale("admitted frame hash count mismatch"));
        }
        {
            let mut file = std::fs::File::open(&path)?;
            let mut buffer = vec![0u8; frame_bytes];
            let admitted_hashes = record["frameHashes"].as_array().unwrap();
            for (index, admitted) in admitted_hashes.iter().enumerate() {
                file.read_exact(&mut buffer)?;
                let actual = format!("sha256:{}", nle_media::digest(&buffer));
                if admitted.as_str() != Some(actual.as_str()) {
                    return Err(stale(&format!(
                        "Web Scene frame {index} differs from the admission"
                    )));
                }
            }
        }
        let cache = self.bake_motion(clip_id, key, provider.locator(), variant, false, expected)?;
        if cache["frameHashes"] != record["frameHashes"]
            || cache["determinants"]["sourceHash"] != record["sourceHash"]
        {
            return Err(stale(
                "baked frames differ from the admitted Web Scene frames",
            ));
        }
        Ok(cache)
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
            || !key.matches_clip_features(clip)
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
            let raw_provider = std::path::Path::new(locator).extension()
                == Some(std::ffi::OsStr::new("rgba"))
                || (locator.starts_with(".ingest-") && locator.ends_with("/input.bin"));
            if !raw_provider {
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

/// Whether one anchor is eligible evidence for a cue suggestion of `run_id`.
fn cue_candidate(anchor: &Value, run_id: &str, run: &Value) -> bool {
    if anchor["source"]["runId"] != json!(run_id) {
        return false;
    }
    if anchor["review"]["status"] != "approved"
        || !anchor["review"]["actor"]
            .as_str()
            .is_some_and(|actor| !actor.trim().is_empty())
    {
        return false;
    }
    let kind = anchor["kind"].as_str().unwrap_or_default();
    if !CUE_ANCHOR_KINDS.contains(&kind) {
        return false;
    }
    let observation_id = anchor["source"]["observationId"]
        .as_str()
        .unwrap_or_default();
    let observation = run["observations"].as_array().and_then(|observations| {
        observations
            .iter()
            .find(|observation| observation["observationId"] == json!(observation_id))
    });
    let Some(observation) = observation else {
        return false;
    };
    if observation["classification"] != "semantic" {
        return false;
    }
    let start = nle_core::timeline::micros(&anchor["startMicros"]);
    let end = nle_core::timeline::micros(&anchor["endMicros"]);
    match (start, end) {
        (Ok(start), Ok(end)) => start < end,
        _ => false,
    }
}

/// Compare admitted run payloads across the JSON bridge.
///
/// JavaScript cannot distinguish `0` from `0.0` when it round-trips a response
/// through `JSON.parse`/`JSON.stringify`. The admitted receipt is materialized
/// back from the server bytes after this guard, so numeric representation
/// (`0` vs `0.0`, `1` vs `1.0`) is not a payload change; key order, array order,
/// strings, booleans, nulls and actual numeric values still must match.
fn json_numbers_equal(left: &Value, right: &Value) -> bool {
    fn equal(left: &Value, right: &Value) -> bool {
        match (left, right) {
            (Value::Number(a), Value::Number(b)) => {
                if let (Some(a), Some(b)) = (a.as_i64(), b.as_i64()) {
                    a == b
                } else if let (Some(a), Some(b)) = (a.as_u64(), b.as_u64()) {
                    a == b
                } else {
                    a.as_f64() == b.as_f64()
                }
            }
            (Value::Array(a), Value::Array(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(a, b)| equal(a, b))
            }
            (Value::Object(a), Value::Object(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .all(|(key, value)| b.get(key).is_some_and(|other| equal(value, other)))
            }
            _ => left == right,
        }
    }
    let left = nle_core::digest::canonical(left);
    let right = nle_core::digest::canonical(right);
    equal(&left, &right)
}

#[cfg(test)]
mod json_number_tests {
    use super::json_numbers_equal;
    use serde_json::json;

    #[test]
    fn admitted_run_comparison_accepts_a_javascript_number_roundtrip() {
        let receipt =
            json!({"observation": {"bbox": {"x": 0.0, "y": 1.0, "width": 2.5}}, "confidence": 0.5});
        let round_tripped =
            json!({"observation": {"bbox": {"x": 0, "y": 1, "width": 2.5}}, "confidence": 0.5});
        assert!(json_numbers_equal(&receipt, &round_tripped));
        assert!(!json_numbers_equal(
            &receipt,
            &json!({"observation": {"bbox": {"x": 0.01, "y": 1.0, "width": 2.5}}, "confidence": 0.5})
        ));
        assert!(!json_numbers_equal(
            &receipt,
            &json!({"observation": {"bbox": {"x": 0.0, "y": 1.0, "width": 2.5}}})
        ));
    }
}

#[cfg(test)]
mod old_surface_gate_tests {
    use super::{
        first_v13_command, v13_document_member, WebSceneAdmissions, WEB_SCENE_ADMISSION_LIMIT,
    };
    use serde_json::{json, Value};

    #[test]
    fn variant_override_patches_stay_available_on_the_old_surface() {
        // `/variants/<index>/overrides...` is the legacy variant-override collection.
        for path in [
            "/variants/0/overrides",
            "/variants/0/overrides/3/value",
            "/variants/-/overrides",
        ] {
            let patch = json!({"op":"replace","path":path,"value":[]});
            assert_eq!(first_v13_command(&patch), None, "{path}");
        }
        let upsert = json!({
            "type":"variants.upsert",
            "variant":{"id":"aaaaaaaa-0000-4000-8000-000000000001","name":"Variant",
                "baseRevision":1,"enabled":true,
                "overrides":[{"op":"replace","path":"/canvases/0/safeArea/bottom","value":0.2}]}
        });
        assert_eq!(first_v13_command(&upsert), None);
    }

    #[test]
    fn clip_members_and_nested_transactions_are_rejected_on_the_old_surface() {
        let clip_patch = json!({
            "type":"timeline.update_clip","clipId":"55555555-5555-4555-8555-555555555551",
            "patch":{"op":"add","path":"/overrides","value":[]}
        });
        assert_eq!(first_v13_command(&clip_patch), Some("overrides"));
        let scene_patch = json!({
            "type":"project.patch",
            "patch":{"operations":[{"op":"add","path":"/tracks/0/clips/0/webScene/path","value":"a.html"}]}
        });
        assert_eq!(first_v13_command(&scene_patch), Some("webScene"));
        let copy = json!({
            "type":"project.patch",
            "patch":{"operations":[{"op":"copy","from":"/tracks/0/clips/0/overrides","path":"/name"}]}
        });
        assert_eq!(first_v13_command(&copy), Some("overrides"));
        let nested = json!({
            "type":"transaction.apply","mode":"all_or_nothing",
            "commands":[{"type":"timeline.update_clip","clipId":"x",
                "patch":{"op":"replace","path":"/webScene","value":{"path":"a.html"}}}]
        });
        assert_eq!(first_v13_command(&nested), Some("webScene"));
        // A variant override may never write a clip member through the old surface.
        let variant_writes_clip = json!({
            "type":"variants.upsert",
            "variant":{"id":"aaaaaaaa-0000-4000-8000-000000000001","name":"Variant",
                "baseRevision":1,"enabled":true,
                "overrides":[{"op":"add","path":"/tracks/0/clips/0/overrides","value":[]}]}
        });
        assert_eq!(first_v13_command(&variant_writes_clip), Some("overrides"));
    }

    #[test]
    fn v13_document_members_are_named_with_their_pointer() {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../packages/contracts/fixtures/project.valid.json"
        ))
        .unwrap();
        assert_eq!(fixture["tracks"][1]["kind"], "mg");
        assert_eq!(v13_document_member(&fixture), None);

        let mut upgraded = fixture.clone();
        upgraded["schemaVersion"] = json!("1.3.0");
        assert_eq!(
            v13_document_member(&upgraded),
            Some(("schemaVersion", "/project/schemaVersion"))
        );

        let mut clip = fixture.clone();
        clip["tracks"][1]["clips"][0]["webScene"] = json!({"path":"scenes/a.html"});
        assert_eq!(
            v13_document_member(&clip),
            Some(("webScene", "/project/tracks"))
        );

        let mut overridden = fixture.clone();
        overridden["tracks"][1]["clips"][0]["overrides"] = json!([]);
        assert_eq!(
            v13_document_member(&overridden),
            Some(("overrides", "/project/tracks"))
        );

        let mut domain = fixture.clone();
        domain["perceptionRuns"] =
            json!([{"id":"44444444-4444-4444-8444-444444444444","evidenceDomain":"plate"}]);
        assert_eq!(
            v13_document_member(&domain),
            Some(("evidenceDomain", "/project/perceptionRuns"))
        );
    }

    #[test]
    fn web_scene_admission_store_is_bounded_and_evicts_oldest_first() {
        let mut store = WebSceneAdmissions::new();
        for index in 0..(WEB_SCENE_ADMISSION_LIMIT as u64 + 4) {
            store.insert(format!("id-{index}"), json!({"seq": index}));
            assert!(store.entries.len() <= WEB_SCENE_ADMISSION_LIMIT);
        }
        assert_eq!(store.entries.len(), WEB_SCENE_ADMISSION_LIMIT);
        // The four oldest tokens were evicted; the newest ones are still claimable once.
        for index in 0..4 {
            assert!(store.take(&format!("id-{index}")).is_none());
        }
        assert_eq!(store.take("id-4"), Some(json!({"seq": 4})));
        assert!(store.take("id-4").is_none());
        assert_eq!(
            store.take(&format!("id-{}", WEB_SCENE_ADMISSION_LIMIT + 3)),
            Some(json!({"seq": 35}))
        );
        store.clear();
        assert_eq!(store.entries.len(), 0);
    }
}
