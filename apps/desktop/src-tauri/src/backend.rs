use nle_bridge::{Service, ToolTier};
use nle_media::{MediaConfig, ProjectRoot};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex, RwLock};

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
    saved: Mutex<Option<Saved>>,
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
        *active = Some(Arc::new(Session {
            service,
            project_id,
            root,
            saved: Mutex::new(saved),
        }));
        Ok(receipt)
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
