use crate::backend::{self, ManagedBackend, NativeError, Result, Session};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateInput {
    project_root: String,
    project: Value,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenInput {
    project_root: String,
    locator: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveInput {
    locator: String,
    expected_revision: u64,
    #[serde(default)]
    expected_content_hash: Option<String>,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SnapshotInput {
    #[serde(default)]
    variant_id: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DispatchInput {
    command: Value,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BatchInput {
    command_id: String,
    expected_revision: u64,
    commands: Vec<Value>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoryInput {
    command_id: String,
    expected_revision: u64,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImportInput {
    locator: String,
    asset_id: String,
    kind: String,
    command_id: String,
    expected_revision: u64,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FrameInput {
    time_micros: next_nle_contracts::I64Micros,
    #[serde(default)]
    variant_id: Option<String>,
    #[serde(default)]
    canvas_id: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExportInput {
    expected_revision: u64,
    exports: Vec<nle_bridge::exports::ExportSpec>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct JobInput {
    job_id: String,
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|_| NativeError::new("INTERNAL", "native worker failed", "/job"))?
}
pub(crate) fn jobs(app: AppHandle) -> nle_bridge::exports::JobObserver {
    Arc::new(move |event| {
        if let Err(error) = app.emit("nle://job-progress", event) {
            eprintln!("job event delivery failed: {error}");
        }
    })
}
pub(crate) fn revision_event(project_id: &str, result: &Value, reason: &str) -> Value {
    let project_id = result["projectId"].as_str().unwrap_or(project_id);
    json!({"projectId":project_id,"revision":result["revision"],"commandId":result.get("event").and_then(|e|e.get("commandId")),"reason":reason,"event":result.get("event")})
}
fn revision(app: &AppHandle, session: &Session, result: &Value, reason: &str) -> bool {
    let event = revision_event(&session.project_id, result, reason);
    match app.emit("nle://revision", event) {
        Ok(()) => true,
        Err(error) => {
            eprintln!("revision event delivery failed: {error}");
            false
        }
    }
}
fn dispatch_result(
    session: &Session,
    app: &AppHandle,
    method: &str,
    params: Value,
) -> Result<Value> {
    let result = backend::rpc(&session.service, method, params)?;
    let emitted = revision(app, session, &result, "dispatch");
    Ok(json!({"commandResult":result,"revisionEventEmitted":emitted}))
}

pub(crate) fn parse_input<T: serde::de::DeserializeOwned>(value: Value) -> Result<T> {
    if serde_json::to_vec(&value)?.len() > nle_bridge::MAX_RPC_BYTES {
        return Err(NativeError::new(
            "RESOURCE_LIMIT",
            "native input exceeds 16 MiB",
            "/input",
        ));
    }
    Ok(serde_json::from_value(value)?)
}
#[tauri::command]
pub async fn project_create(
    input: Value,
    state: State<'_, ManagedBackend>,
    app: AppHandle,
) -> Result<Value> {
    let input: CreateInput = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move || {
        let mut result = backend.activate(
            input.project_root,
            Some(input.project),
            None,
            Some(jobs(app.clone())),
        )?;
        backend.with_session(|session| {
            result["revisionEventEmitted"] = revision(&app, session, &result, "create").into();
            Ok(result)
        })
    })
    .await
}
#[tauri::command]
pub async fn project_open(
    input: Value,
    state: State<'_, ManagedBackend>,
    app: AppHandle,
) -> Result<Value> {
    let input: OpenInput = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move || {
        let mut result = backend.activate(
            input.project_root,
            None,
            Some(input.locator),
            Some(jobs(app.clone())),
        )?;
        backend.with_session(|session| {
            result["revisionEventEmitted"] = revision(&app, session, &result, "open").into();
            Ok(result)
        })
    })
    .await
}
#[tauri::command]
pub async fn project_save(input: Value, state: State<'_, ManagedBackend>) -> Result<Value> {
    let input: SaveInput = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_session(|session| {
            session.save(
                &input.locator,
                input.expected_revision,
                input.expected_content_hash.as_deref(),
            )
        })
    })
    .await
}
#[tauri::command]
pub async fn get_snapshot(input: Value, state: State<'_, ManagedBackend>) -> Result<Value> {
    let input: SnapshotInput = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move||backend.with_session(|session|{let project=session.service.project_snapshot(input.variant_id.as_deref())?;Ok(json!({"project":project.as_ref(),"revision":project["revision"],"projectId":session.project_id,"projectRoot":session.root}))})).await
}
#[tauri::command]
pub async fn dispatch(
    input: Value,
    state: State<'_, ManagedBackend>,
    app: AppHandle,
) -> Result<Value> {
    let input: DispatchInput = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_session(|session| {
            dispatch_result(
                session,
                &app,
                "core.command.apply",
                json!({"command":input.command}),
            )
        })
    })
    .await
}
#[tauri::command]
pub async fn dispatch_batch(
    input: Value,
    state: State<'_, ManagedBackend>,
    app: AppHandle,
) -> Result<Value> {
    let input: BatchInput = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move||backend.with_session(|session|{let command=json!({"commandId":input.command_id,"expectedRevision":input.expected_revision,"body":{"type":"transaction.apply","mode":"all_or_nothing","commands":input.commands}});dispatch_result(session,&app,"core.command.apply",json!({"command":command}))})).await
}
#[tauri::command]
pub async fn undo(input: Value, state: State<'_, ManagedBackend>, app: AppHandle) -> Result<Value> {
    let input: HistoryInput = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_session(|session| {
            dispatch_result(
                session,
                &app,
                "core.command.undo",
                json!({"commandId":input.command_id,"expectedRevision":input.expected_revision}),
            )
        })
    })
    .await
}
#[tauri::command]
pub async fn redo(input: Value, state: State<'_, ManagedBackend>, app: AppHandle) -> Result<Value> {
    let input: HistoryInput = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_session(|session| {
            dispatch_result(
                session,
                &app,
                "core.command.redo",
                json!({"commandId":input.command_id,"expectedRevision":input.expected_revision}),
            )
        })
    })
    .await
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProbeInput {
    locator: String,
}
#[tauri::command]
pub async fn media_probe(input: Value, state: State<'_, ManagedBackend>) -> Result<Value> {
    let input: ProbeInput = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_session(|session| {
            backend::rpc(
                &session.service,
                "media.probe",
                json!({"locator":input.locator}),
            )
        })
    })
    .await
}
#[tauri::command]
pub async fn media_import_probe(
    input: Value,
    state: State<'_, ManagedBackend>,
    app: AppHandle,
) -> Result<Value> {
    let input: ImportInput = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_session(|session| {
            let mut result = session.import_probe(
                &input.locator,
                &input.asset_id,
                &input.kind,
                &input.command_id,
                input.expected_revision,
            )?;
            result["revisionEventEmitted"] =
                revision(&app, session, &result["commandResult"], "import").into();
            Ok(result)
        })
    })
    .await
}
#[tauri::command]
pub async fn render_frame(input: Value, state: State<'_, ManagedBackend>) -> Result<Value> {
    let input: FrameInput = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_session(|session| {
            let project = session
                .service
                .project_snapshot(input.variant_id.as_deref())?;
            let engine = session.service.engine()?;
            let snapshot = engine.snapshot(project, input.canvas_id.as_deref())?;
            session
                .service
                .frame_artifact(&engine, &snapshot, input.time_micros.as_i64(), true)
                .map_err(Into::into)
        })
    })
    .await
}
#[tauri::command]
pub async fn start_exports(input: Value, state: State<'_, ManagedBackend>) -> Result<Value> {
    let input: ExportInput = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move||backend.with_session(|session|backend::rpc(&session.service,"media.export.start",json!({"expectedRevision":input.expected_revision,"exports":serde_json::to_value(input.exports)?})))).await
}
#[tauri::command]
pub async fn job_status(input: Value, state: State<'_, ManagedBackend>) -> Result<Value> {
    let input: JobInput = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_session(|session| {
            backend::rpc(
                &session.service,
                "media.export.status",
                json!({"jobId":input.job_id}),
            )
        })
    })
    .await
}

#[tauri::command]
pub async fn capture_motion_window(
    input: Value,
    state: State<'_, ManagedBackend>,
) -> Result<Value> {
    let input: nle_media::capture::CaptureOptions = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_session(|session| {
            backend::rpc(
                &session.service,
                "motion.preview.window",
                serde_json::to_value(input)?,
            )
        })
    })
    .await
}
#[tauri::command]
pub async fn quality_audit(input: Value, state: State<'_, ManagedBackend>) -> Result<Value> {
    let input: nle_media::quality::QualityOptions = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_session(|session| {
            backend::rpc(
                &session.service,
                "motion.audit.run",
                serde_json::to_value(input)?,
            )
        })
    })
    .await
}
