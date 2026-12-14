use nle_bridge::{Service, ToolTier};
use nle_media::{MediaConfig, ProjectRoot, RenderSnapshot};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

/// Live pinned lookup entries retained per session (SYNC C05 Decision 3).
pub(crate) const PIN_LIMIT: usize = 4;
/// Existing per-snapshot PTS index ceiling (32 MiB) reused for accounting.
pub(crate) const PIN_PTS_BYTES: usize = 32 * 1024 * 1024;
/// Four existing 32 MiB per-snapshot ceilings.
pub(crate) const PIN_TOTAL_BYTES: usize = 4 * PIN_PTS_BYTES;
const TOKEN_PREFIX: &str = "snap";
const ACTIVATION_LEN: usize = 32;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeError {
    pub code: String,
    pub message: String,
    pub data: Value,
    pub retryable: bool,
}
pub type Result<T> = std::result::Result<T, NativeError>;
impl NativeError {
    pub fn new(code: &str, message: impl Into<String>, path: &str) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            data: json!({"path":path}),
            retryable: false,
        }
    }
}
impl From<nle_core::EditError> for NativeError {
    fn from(e: nle_core::EditError) -> Self {
        Self {
            code: e.code,
            message: e.message,
            data: e.data,
            retryable: e.retryable,
        }
    }
}
impl From<nle_media::MediaError> for NativeError {
    fn from(e: nle_media::MediaError) -> Self {
        Self::new(&e.code, e.message, "/media")
    }
}
impl From<std::io::Error> for NativeError {
    fn from(e: std::io::Error) -> Self {
        Self::new("IO_ERROR", e.to_string(), "/file")
    }
}
impl From<serde_json::Error> for NativeError {
    fn from(e: serde_json::Error) -> Self {
        Self::new("VALIDATION_FAILED", e.to_string(), "/input")
    }
}

#[derive(Clone, Default)]
pub struct ManagedBackend {
    shared: Arc<RwLock<Option<Arc<Session>>>>,
}
#[derive(Clone)]
struct Saved {
    revision: u64,
    locator: String,
    content_hash: String,
}
pub struct Session {
    pub service: Arc<Service>,
    pub project_id: String,
    pub root: String,
    /// Opaque activation identity; unique for every activation of a project.
    activation: String,
    saved: Mutex<Option<Saved>>,
    pins: Mutex<PinStore>,
}

/// Metadata for one pinned render snapshot lookup entry.
///
/// `snapshot_hash` is the bare `RenderSnapshot::determinant` (64 lowercase hex
/// characters, no `sha256:` prefix). That is the exact value the export,
/// capture and audit artifacts write under `snapshotHash`, so every native
/// receipt and every parity check compares the same bytes. Content hashes are
/// a different namespace and keep their `sha256:` prefix.
#[derive(Clone, Debug)]
pub(crate) struct PinMeta {
    pub token: String,
    pub activation: String,
    pub snapshot_hash: String,
    pub project_id: String,
    pub revision: u64,
    pub canvas_id: String,
    pub variant_id: Option<String>,
    pub pts_bytes: usize,
}

/// A resolved pin: immutable snapshot plan plus its lookup metadata.
#[derive(Clone)]
pub(crate) struct Pinned {
    pub meta: PinMeta,
    pub snapshot: Arc<RenderSnapshot>,
}

/// Bounded per-session pin store. Eviction only removes future token lookup;
/// already accepted work keeps its own `Arc` clone.
#[derive(Default)]
pub(crate) struct PinStore {
    metas: Vec<PinMeta>,
    frames: BTreeMap<String, Arc<RenderSnapshot>>,
    next: u64,
}
impl PinStore {
    /// Admit one lookup entry and evict oldest entries past the bounds.
    pub(crate) fn admit(&mut self, mut meta: PinMeta) -> String {
        self.next += 1;
        meta.token = format!("{TOKEN_PREFIX}{}{:016x}", meta.activation, self.next);
        let token = meta.token.clone();
        self.metas.push(meta);
        while self.metas.len() > PIN_LIMIT
            || self.metas.iter().map(|m| m.pts_bytes).sum::<usize>() > PIN_TOTAL_BYTES
        {
            if self.metas.len() <= 1 {
                break;
            }
            let evicted = self.metas.remove(0);
            self.frames.remove(&evicted.token);
        }
        token
    }
    pub(crate) fn bind(&mut self, token: &str, snapshot: Arc<RenderSnapshot>) {
        self.frames.insert(token.into(), snapshot);
    }
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.metas.len()
    }
    #[cfg(test)]
    pub(crate) fn retained_bytes(&self) -> usize {
        self.metas.iter().map(|m| m.pts_bytes).sum()
    }
    #[cfg(test)]
    pub(crate) fn tokens(&self) -> Vec<String> {
        self.metas.iter().map(|m| m.token.clone()).collect()
    }
    pub(crate) fn resolve(&self, token: &str) -> Option<Pinned> {
        let meta = self.metas.iter().find(|m| m.token == token)?.clone();
        let snapshot = self.frames.get(token)?.clone();
        Some(Pinned { meta, snapshot })
    }
}

/// Opaque, activation-scoped token namespace. The token never grants
/// filesystem authority and is only meaningful inside its activation.
pub(crate) fn token_activation(token: &str) -> Option<&str> {
    token
        .strip_prefix(TOKEN_PREFIX)
        .and_then(|rest| rest.get(..ACTIVATION_LEN))
}

fn opaque_activation_id() -> String {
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
    nle_media::digest(seed.as_bytes())[..ACTIVATION_LEN].to_string()
}

/// Present selectors must match the pin exactly; omitted selectors inherit.
/// Returns the native error code and message on conflict.
pub(crate) fn selector_conflict(
    meta: &PinMeta,
    revision: Option<u64>,
    canvas: Option<&str>,
    variant: Option<&str>,
) -> Option<(&'static str, &'static str)> {
    if revision.is_some_and(|revision| revision != meta.revision) {
        return Some((
            "REVISION_CONFLICT",
            "selector revision differs from the pin",
        ));
    }
    if canvas.is_some_and(|canvas| canvas != meta.canvas_id) {
        return Some(("SNAPSHOT_MISMATCH", "selector canvas differs from the pin"));
    }
    if variant.is_some_and(|variant| Some(variant) != meta.variant_id.as_deref()) {
        return Some(("SNAPSHOT_MISMATCH", "selector variant differs from the pin"));
    }
    None
}

pub(crate) fn snapshot_receipt(pinned: &Pinned) -> Value {
    json!({"snapshotToken":pinned.meta.token,"snapshotHash":pinned.meta.snapshot_hash,"projectId":pinned.meta.project_id,"revision":pinned.meta.revision,"canvasId":pinned.meta.canvas_id,"variantId":pinned.meta.variant_id})
}
impl ManagedBackend {
    pub fn with_session<T>(&self, work: impl FnOnce(&Session) -> Result<T>) -> Result<T> {
        let active = self
            .shared
            .read()
            .map_err(|_| NativeError::new("INTERNAL", "managed state lock poisoned", "/state"))?;
        work(
            active
                .as_deref()
                .ok_or_else(|| NativeError::new("NOT_FOUND", "no project open", "/project"))?,
        )
    }
    /// Active-session guard: the required native envelope session id must name
    /// the currently active activation, and is never forwarded to RPC.
    pub fn with_active_session<T>(
        &self,
        expected_session_id: &str,
        work: impl FnOnce(&Session) -> Result<T>,
    ) -> Result<T> {
        self.with_session(|session| {
            session.check_session(expected_session_id)?;
            work(session)
        })
    }
    #[cfg(test)]
    pub fn session(&self) -> Result<Arc<Session>> {
        self.shared
            .read()
            .map_err(|_| NativeError::new("INTERNAL", "managed state lock poisoned", "/state"))?
            .clone()
            .ok_or_else(|| NativeError::new("NOT_FOUND", "no project open", "/project"))
    }
    pub fn activate(
        &self,
        root: String,
        project: Option<Value>,
        locator: Option<String>,
        observer: Option<nle_bridge::exports::JobObserver>,
    ) -> Result<Value> {
        self.activate_session(root, project, locator, observer)
            .map(|(receipt, _)| receipt)
    }
    /// Activate and hand back the exact session this activation installed.
    ///
    /// Callers that must echo the activation identity attach it from this
    /// handle, so a concurrent re-activation can never make an activation
    /// receipt name a later session.
    pub fn activate_session(
        &self,
        root: String,
        project: Option<Value>,
        locator: Option<String>,
        observer: Option<nle_bridge::exports::JobObserver>,
    ) -> Result<(Value, Arc<Session>)> {
        let root = ProjectRoot::new(root)?;
        let mut active = self
            .shared
            .write()
            .map_err(|_| NativeError::new("INTERNAL", "managed state lock poisoned", "/state"))?;
        if let Some(current) = active.as_ref() {
            let revision = current.service.project_snapshot(None)?["revision"]
                .as_u64()
                .unwrap();
            let saved = current
                .saved
                .lock()
                .map_err(|_| NativeError::new("INTERNAL", "save state lock poisoned", "/state"))?;
            if saved.as_ref().map(|s| s.revision) != Some(revision) {
                return Err(NativeError::new(
                    "TRANSACTION_CONFLICT",
                    "save current project before replacing the active session",
                    "/project",
                ));
            }
        }
        let service = Arc::new(Service::new(
            root.clone(),
            ToolTier::Full,
            MediaConfig {
                ffmpeg: std::env::var_os("NLE_FFMPEG").map(Into::into),
                ffprobe: std::env::var_os("NLE_FFPROBE").map(Into::into),
                ..MediaConfig::default()
            },
        ));
        if let Some(observer) = observer {
            service.set_job_observer(observer)?;
        }
        let params = match (project, locator.as_ref()) {
            (Some(project), None) => json!({"project":project}),
            (None, Some(locator)) => json!({"locator":locator}),
            _ => {
                return Err(NativeError::new(
                    "VALIDATION_FAILED",
                    "provide project for create or locator for open",
                    "/input",
                ))
            }
        };
        let result = rpc(&service, "core.project.open", params)?;
        let project = service.project_snapshot(None)?;
        let revision = project["revision"].as_u64().unwrap();
        let project_id = project["id"].as_str().unwrap().to_owned();
        let saved = locator
            .map(|locator| -> Result<Saved> {
                let content_hash = nle_media::hash_file(&root.resolve(&locator)?)?;
                Ok(Saved {
                    revision,
                    locator,
                    content_hash,
                })
            })
            .transpose()?;
        let root = root.path().to_string_lossy().into_owned();
        let receipt = json!({"projectId":project_id,"projectRoot":root,"project":result["project"],"revision":revision,"saved":saved.as_ref().map(|s|json!({"locator":s.locator,"contentHash":s.content_hash}))});
        let session = Arc::new(Session {
            service,
            project_id,
            root,
            activation: opaque_activation_id(),
            saved: Mutex::new(saved),
            pins: Mutex::new(PinStore::default()),
        });
        *active = Some(session.clone());
        Ok((receipt, session))
    }
}
impl Session {
    pub fn save(
        &self,
        locator: &str,
        expected_revision: u64,
        expected_hash: Option<&str>,
    ) -> Result<Value> {
        let mut saved = self
            .saved
            .lock()
            .map_err(|_| NativeError::new("INTERNAL", "save state lock poisoned", "/state"))?;
        let known = expected_hash.or_else(|| {
            saved
                .as_ref()
                .filter(|s| s.locator == locator)
                .map(|s| s.content_hash.as_str())
        });
        let receipt = self
            .service
            .save_project(locator, expected_revision, known)?;
        *saved = Some(Saved {
            revision: expected_revision,
            locator: locator.into(),
            content_hash: receipt["contentHash"]
                .as_str()
                .ok_or_else(|| NativeError::new("INTERNAL", "save receipt missing hash", "/file"))?
                .into(),
        });
        Ok(receipt)
    }
    pub fn import_probe(
        &self,
        locator: &str,
        asset_id: &str,
        kind: &str,
        command_id: &str,
        expected_revision: u64,
    ) -> Result<Value> {
        let project = self.service.project_snapshot(None)?;
        if project["revision"] != expected_revision {
            return Err(NativeError {
                code: "REVISION_CONFLICT".into(),
                message: "import base revision changed".into(),
                data: json!({"expectedRevision":expected_revision,"actualRevision":project["revision"]}),
                retryable: false,
            });
        }
        if !matches!(kind, "footage" | "audio" | "image") {
            return Err(NativeError::new(
                "VALIDATION_FAILED",
                "import kind must be footage, audio or image",
                "/kind",
            ));
        }
        nle_core::schema::contract(nle_core::schema::Contract::Project)
            .definition("Uuid", &json!(asset_id))?;
        if project["assets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["id"] == asset_id)
        {
            return Err(NativeError::new(
                "TRANSACTION_CONFLICT",
                "asset id already exists",
                "/assetId",
            ));
        }
        let probed = rpc(&self.service, "media.probe", json!({"locator":locator}))?;
        let asset = json!({"id":asset_id,"kind":kind,"relativePath":probed["relativePath"],"contentHash":probed["contentHash"],"probe":probed["probe"]});
        let command = json!({"commandId":command_id,"expectedRevision":expected_revision,"body":{"type":"project.patch","patch":{"operations":[{"op":"add","path":"/assets/-","value":asset}]}}});
        let command_result = rpc(
            &self.service,
            "core.command.apply",
            json!({"command":command}),
        )?;
        Ok(
            json!({"asset":asset,"probeBackend":probed["probeBackend"],"commandResult":command_result}),
        )
    }
    /// Opaque identity used by native activation receipts and session guards.
    pub fn session_id(&self) -> &str {
        &self.activation
    }
    /// Reject a native envelope that does not name the active activation.
    pub fn check_session(&self, expected: &str) -> Result<()> {
        if expected != self.activation {
            return Err(NativeError {
                code: "SESSION_CONFLICT".into(),
                message: "expected session id is not the active session".into(),
                data: json!({"expectedSessionId":expected}),
                retryable: false,
            });
        }
        Ok(())
    }
    /// Authoritative revision check against the live editor.
    pub fn check_revision(&self, expected: u64) -> Result<()> {
        self.service.check_render_revision(expected)?;
        Ok(())
    }
    /// Evaluate and pin the exact requested revision/canvas/variant once.
    ///
    /// Every fallible check runs before store admission, so a rejected pin
    /// request never mutates (and never evicts) the live pin store.
    pub fn pin_render(
        &self,
        expected_revision: u64,
        canvas: Option<&str>,
        variant: Option<&str>,
    ) -> Result<Pinned> {
        let snapshot = match self
            .service
            .pin_render_snapshot(expected_revision, variant, canvas)
        {
            Ok(snapshot) => snapshot,
            // Keep the exact revision coordinates instead of the bare media
            // error, so callers can retry against the reported revision.
            Err(error) if error.code == "REVISION_CONFLICT" => {
                let actual = self.service.project_snapshot(None)?["revision"].clone();
                return Err(NativeError {
                    code: "REVISION_CONFLICT".into(),
                    message: "project revision changed before pinning".into(),
                    data: json!({"expectedRevision":expected_revision,"actualRevision":actual}),
                    retryable: false,
                });
            }
            Err(error) => return Err(error.into()),
        };
        let revision = snapshot.project["revision"].as_u64().ok_or_else(|| {
            NativeError::new("INTERNAL", "pinned snapshot has no revision", "/pin")
        })?;
        if revision != expected_revision {
            return Err(NativeError {
                code: "REVISION_CONFLICT".into(),
                message: "project revision changed while pinning".into(),
                data: json!({"expectedRevision":expected_revision,"actualRevision":revision}),
                retryable: false,
            });
        }
        let canvas_id = snapshot.canvas["id"]
            .as_str()
            .ok_or_else(|| NativeError::new("INTERNAL", "pinned canvas has no id", "/pin"))?
            .to_owned();
        let meta = PinMeta {
            token: String::new(),
            activation: self.activation.clone(),
            snapshot_hash: snapshot.determinant.clone(),
            project_id: self.project_id.clone(),
            revision,
            canvas_id,
            variant_id: variant.map(Into::into),
            pts_bytes: PIN_PTS_BYTES,
        };
        let mut pins = self
            .pins
            .lock()
            .map_err(|_| NativeError::new("INTERNAL", "pin store lock poisoned", "/pin"))?;
        let token = pins.admit(meta);
        pins.bind(&token, Arc::new(snapshot));
        pins.resolve(&token)
            .ok_or_else(|| NativeError::new("INTERNAL", "pin admission lost the entry", "/pin"))
    }
    /// Test-only view of the live pin store, so regressions can prove that a
    /// failed request neither admits nor evicts an entry.
    #[cfg(test)]
    pub fn pin_store_state(&self) -> Result<(usize, Vec<String>)> {
        let pins = self
            .pins
            .lock()
            .map_err(|_| NativeError::new("INTERNAL", "pin store lock poisoned", "/pin"))?;
        Ok((pins.len(), pins.tokens()))
    }
    /// Resolve an opaque token inside its activation and re-check the revision.
    /// Missing/evicted tokens and foreign activations stay distinguishable.
    pub fn resolve_pin(&self, token: &str) -> Result<Pinned> {
        if token_activation(token) != Some(self.activation.as_str()) {
            let code = if token_activation(token).is_some() {
                "SESSION_CONFLICT"
            } else {
                "SNAPSHOT_EXPIRED"
            };
            let message = if code == "SESSION_CONFLICT" {
                "snapshot token belongs to another activation"
            } else {
                "snapshot token is not recognised in this activation"
            };
            return Err(NativeError {
                code: code.into(),
                message: message.into(),
                data: json!({"snapshotToken":token}),
                retryable: false,
            });
        }
        let pinned = self
            .pins
            .lock()
            .map_err(|_| NativeError::new("INTERNAL", "pin store lock poisoned", "/pin"))?
            .resolve(token)
            .ok_or_else(|| NativeError {
                code: "SNAPSHOT_EXPIRED".into(),
                message: "snapshot token was evicted or expired".into(),
                data: json!({"snapshotToken":token}),
                retryable: false,
            })?;
        self.check_revision(pinned.meta.revision)?;
        Ok(pinned)
    }
    /// Present selectors must match the pin exactly; omitted ones inherit it.
    pub fn check_selectors(
        pinned: &Pinned,
        revision: Option<u64>,
        canvas: Option<&str>,
        variant: Option<&str>,
    ) -> Result<()> {
        match selector_conflict(&pinned.meta, revision, canvas, variant) {
            None => Ok(()),
            Some((code, message)) => Err(NativeError {
                code: code.into(),
                message: message.into(),
                data: json!({"snapshotToken":pinned.meta.token,"snapshotHash":pinned.meta.snapshot_hash,"canvasId":pinned.meta.canvas_id,"variantId":pinned.meta.variant_id,"revision":pinned.meta.revision}),
                retryable: false,
            }),
        }
    }
}

pub fn rpc(service: &Service, method: &str, params: Value) -> Result<Value> {
    let response = service.handle(nle_bridge::request(json!(1), method, params));
    if let Some(result) = response.get("result") {
        return Ok(result.clone());
    }
    let error = &response["error"];
    if let Some(error) = error["data"].get("commandError") {
        return Err(serde_json::from_value(error.clone())?);
    }
    let code = match error["code"].as_i64() {
        Some(-32602 | -32600) => "VALIDATION_FAILED",
        Some(-32601) => "UNSUPPORTED",
        _ => "INTERNAL",
    };
    Err(NativeError {
        code: code.into(),
        message: error["message"].as_str().unwrap_or("RPC failed").into(),
        data: error["data"].clone(),
        retryable: false,
    })
}
