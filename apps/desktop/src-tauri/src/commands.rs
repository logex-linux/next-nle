use crate::backend::{self, ManagedBackend, NativeError, Result, Session};
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::Read;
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
    #[serde(default, deserialize_with = "present")]
    expected_content_hash: Option<String>,
}
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SnapshotInput {
    #[serde(default, deserialize_with = "present")]
    pub(crate) variant_id: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub(crate) include_session_id: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    pub(crate) pin_render: Option<PinRenderInput>,
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PinRenderInput {
    expected_session_id: String,
    pub(crate) expected_revision: u64,
    #[serde(default, deserialize_with = "present")]
    canvas_id: Option<String>,
}
/// Exact `media_proxy_prepare` envelope. `input` maps 1:1 to the existing
/// Full-tier `media.proxy.prepare` RPC and is never extended here.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProxyInput {
    pub(crate) locator: String,
    #[serde(default, deserialize_with = "present")]
    pub(crate) max_width: Option<u32>,
}
/// Exact `media_cache_ingest` envelope. `input` maps 1:1 to the existing
/// Full-tier `media.cache.ingest` RPC and is never extended here.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IngestInput {
    clip_id: String,
    locator: String,
    pub(crate) expected_revision: u64,
    #[serde(default, deserialize_with = "present")]
    variant_id: Option<String>,
    #[serde(default, deserialize_with = "present")]
    video: Option<bool>,
    key: Value,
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
    #[serde(default, deserialize_with = "present")]
    variant_id: Option<String>,
    #[serde(default, deserialize_with = "present")]
    canvas_id: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExportInput {
    expected_revision: u64,
    exports: Vec<nle_bridge::exports::ExportSpec>,
}
/// Which optional audit parity selectors were actually present on the wire.
/// `QualityOptions` supplies defaults, so raw input is inspected before parsing.
#[derive(Clone, Copy, Default)]
pub(crate) struct AuditExplicit {
    pub(crate) locator: bool,
    pub(crate) profile: bool,
    pub(crate) start: bool,
    pub(crate) audio_end: bool,
}
impl AuditExplicit {
    pub(crate) fn from_input(input: &Value) -> Self {
        Self {
            locator: input.get("exportLocator").is_some(),
            profile: input.get("exportProfile").is_some(),
            start: input.get("exportStartMicros").is_some(),
            audio_end: input.get("exportAudioEndMicros").is_some(),
        }
    }
}
fn normalized_sha256(value: &str) -> String {
    if value.starts_with("sha256:") {
        value.into()
    } else {
        format!("sha256:{value}")
    }
}
/// Optional envelopes are fail-closed: an explicit `null` is malformed, not an
/// instruction to silently drop the opt-in.
fn present<'de, D, T>(deserializer: D) -> std::result::Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    match Option::<T>::deserialize(deserializer)? {
        Some(value) => Ok(Some(value)),
        None => Err(serde::de::Error::custom(
            "optional envelope must be omitted or well formed, not null",
        )),
    }
}
fn binding_conflict(path: &str, expected: Value, actual: Value) -> NativeError {
    NativeError {
        code: "SNAPSHOT_MISMATCH".into(),
        message: format!("explicit {path} conflicts with the admitted export job"),
        data: json!({"path":path,"expected":expected,"actual":actual}),
        retryable: false,
    }
}
/// Required native activation envelope. It is checked before any provider
/// work and never forwarded to RPC.
pub(crate) fn required_session_id(expected: Option<String>) -> Result<String> {
    expected.ok_or_else(|| {
        NativeError::new(
            "VALIDATION_FAILED",
            "expectedSessionId is required",
            "/expectedSessionId",
        )
    })
}
fn source_changed(locator: &str, expected: &str, actual: &str) -> NativeError {
    NativeError {
        code: "SOURCE_CHANGED".into(),
        message: "audit export bytes do not match the admitted job result".into(),
        data: json!({"locator":locator,"expectedContentHash":expected,"actualContentHash":actual}),
        retryable: false,
    }
}
/// Every explicit selector in a pinned export batch must name the pin before
/// any job is admitted. Omitted selectors inherit the pinned snapshot.
pub(crate) fn check_pinned_export_specs(
    meta: &crate::backend::PinMeta,
    expected_revision: u64,
    specs: &[nle_bridge::exports::ExportSpec],
) -> Result<()> {
    if expected_revision != meta.revision {
        return Err(NativeError {
            code: "REVISION_CONFLICT".into(),
            message: "export batch revision differs from the pinned snapshot".into(),
            data: json!({"expectedRevision":expected_revision,"actualRevision":meta.revision,"snapshotToken":meta.token,"snapshotHash":meta.snapshot_hash}),
            retryable: false,
        });
    }
    for (index, spec) in specs.iter().enumerate() {
        if let Some((code, message)) = backend::selector_conflict(
            meta,
            None,
            spec.canvas_id.as_deref(),
            spec.variant_id.as_deref(),
        ) {
            return Err(NativeError {
                code: code.into(),
                message: message.into(),
                data: json!({"exportIndex":index,"snapshotToken":meta.token,"snapshotHash":meta.snapshot_hash,"revision":meta.revision,"canvasId":meta.canvas_id,"variantId":meta.variant_id,"specCanvasId":spec.canvas_id,"specVariantId":spec.variant_id}),
                retryable: false,
            });
        }
    }
    Ok(())
}
/// Bind an audit to a successful admitted export job. Explicit profile,
/// locator, interval and audio selectors must agree with that job; omitted ones
/// are derived from it. Samples must stay inside the admitted interval. This
/// runs before any decoder work.
pub(crate) fn derive_pinned_parity(
    options: &mut nle_media::quality::QualityOptions,
    explicit: AuditExplicit,
    spec: &nle_bridge::exports::ExportSpec,
    job: &Value,
) -> Result<(String, String, String)> {
    let actual = job
        .get("result")
        .filter(|value| value.is_object())
        .unwrap_or(job);
    if let Some(state) = job.get("state").and_then(Value::as_str) {
        if state != "SUCCEEDED" {
            return Err(NativeError {
                code: "TRANSACTION_CONFLICT".into(),
                message: "pinned export parity requires a successful export job".into(),
                data: json!({"state":state}),
                retryable: false,
            });
        }
    }
    let content_hash = actual
        .get("contentHash")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            NativeError::new(
                "SNAPSHOT_MISMATCH",
                "admitted export result has no content hash",
                "/exportJobId",
            )
        })?;
    let snapshot_hash = actual
        .get("snapshotHash")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            NativeError::new(
                "SNAPSHOT_MISMATCH",
                "admitted export result has no snapshot hash",
                "/exportJobId",
            )
        })?;
    let start = spec.start_micros.as_i64();
    let end = spec.end_micros.as_i64();
    if start < 0 || end <= start {
        return Err(NativeError::new(
            "INVALID_EXPORT",
            "admitted export interval is invalid",
            "/exportJobId",
        ));
    }
    if explicit.locator {
        if options.export_locator.as_deref() != Some(spec.locator.as_str()) {
            return Err(binding_conflict(
                "/exportLocator",
                json!(spec.locator),
                json!(options.export_locator),
            ));
        }
    } else {
        options.export_locator = Some(spec.locator.clone());
    }
    if explicit.profile {
        if options.export_profile != spec.profile {
            return Err(binding_conflict(
                "/exportProfile",
                json!(spec.profile),
                json!(options.export_profile),
            ));
        }
    } else {
        options.export_profile = spec.profile;
    }
    if explicit.start {
        let actual = options
            .export_start_micros
            .as_ref()
            .map(|value| value.as_i64());
        if actual != Some(start) {
            return Err(binding_conflict(
                "/exportStartMicros",
                json!(spec.start_micros),
                json!(actual.map(|value| value.to_string())),
            ));
        }
    } else {
        options.export_start_micros = Some(spec.start_micros.clone());
    }
    if explicit.audio_end {
        let actual = options
            .export_audio_end_micros
            .as_ref()
            .map(|value| value.as_i64());
        if actual != Some(end) {
            return Err(binding_conflict(
                "/exportAudioEndMicros",
                json!(spec.end_micros),
                json!(actual.map(|value| value.to_string())),
            ));
        }
    } else {
        options.export_audio_end_micros = Some(spec.end_micros.clone());
    }
    if let Some(times) = options.export_times_micros.as_ref() {
        if times.iter().any(|time| {
            let time = time.as_i64();
            time < start || time >= end
        }) {
            return Err(NativeError {
                code: "VALIDATION_FAILED".into(),
                message: "export parity samples must fall inside the admitted job interval".into(),
                data: json!({"path":"/exportTimesMicros","startMicros":spec.start_micros,"endMicros":spec.end_micros}),
                retryable: false,
            });
        }
    }
    Ok((
        spec.locator.clone(),
        // Content hashes live in the `sha256:` namespace and are normalized so
        // the byte checks below compare one canonical form.
        normalized_sha256(content_hash),
        // The snapshot hash is the bare render determinant, byte-identical to
        // what the export/capture/audit artifacts and `PinMeta` carry.
        snapshot_hash.to_owned(),
    ))
}
/// The bytes read by the audit must be the exact bytes the admitted job
/// produced, both before and after decode.
pub(crate) fn verify_job_bytes(
    expected: &str,
    before: &str,
    after: &str,
    locator: &str,
) -> Result<()> {
    if before != expected {
        return Err(source_changed(locator, expected, before));
    }
    if after != expected || after != before {
        return Err(source_changed(locator, expected, after));
    }
    Ok(())
}
/// The parity receipt written by the audit must name the admitted job's bytes
/// and pinned snapshot. This anchors the bytes actually decoded, not only the
/// file observed before and after the call.
pub(crate) fn verify_audit_parity_digest(
    result: &Value,
    expected_content: &str,
    expected_snapshot: &str,
) -> Result<()> {
    let parity = &result["exportParity"];
    let locator = parity["exportLocator"].as_str().unwrap_or_default();
    let actual = parity["exportHash"].as_str().ok_or_else(|| {
        NativeError::new(
            "SNAPSHOT_MISMATCH",
            "audit result has no export parity digest",
            "/exportParity",
        )
    })?;
    if actual != expected_content {
        return Err(source_changed(locator, expected_content, actual));
    }
    let actual_snapshot = parity["snapshotHash"].as_str().ok_or_else(|| {
        NativeError::new(
            "SNAPSHOT_MISMATCH",
            "audit result has no parity snapshot hash",
            "/exportParity",
        )
    })?;
    if actual_snapshot != expected_snapshot {
        return Err(NativeError {
            code: "SNAPSHOT_MISMATCH".into(),
            message: "audit parity was measured against another snapshot".into(),
            data: json!({"expectedSnapshotHash":expected_snapshot,"actualSnapshotHash":actual_snapshot}),
            retryable: false,
        });
    }
    Ok(())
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
/// Apply a save against the active session.
///
/// `expectedSessionId` is an optional native-only envelope. When present it
/// must name the active activation and is checked under the same guard before
/// the save runs; when omitted the historical unguarded save is kept.
fn save_session(session: &Session, input: &SaveInput) -> Result<Value> {
    session.save(
        &input.locator,
        input.expected_revision,
        input.expected_content_hash.as_deref(),
    )
}
pub(crate) fn save_response(
    backend: &ManagedBackend,
    input: SaveInput,
    expected_session_id: Option<String>,
) -> Result<Value> {
    match expected_session_id {
        Some(expected) => {
            backend.with_active_session(&expected, |session| save_session(session, &input))
        }
        None => backend.with_session(|session| save_session(session, &input)),
    }
}
#[tauri::command]
pub async fn project_save(
    input: Value,
    expected_session_id: Option<String>,
    state: State<'_, ManagedBackend>,
) -> Result<Value> {
    let input: SaveInput = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move || save_response(&backend, input, expected_session_id)).await
}
#[tauri::command]
pub async fn get_snapshot(input: Value, state: State<'_, ManagedBackend>) -> Result<Value> {
    let input: SnapshotInput = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move || backend.with_session(|session| snapshot_response(session, input))).await
}

/// Build the `get_snapshot` response from one immutable view of the session.
///
/// Pinned requests answer from the pinned plan itself: the pin's
/// `snapshot.project` and its revision are the exact project the caller was
/// pinned to, so no second live read can race a concurrent edit, and no
/// failure path exists after store admission (an existing pin is therefore
/// never evicted by a request that then fails). Unpinned requests keep the
/// historical live read.
pub(crate) fn snapshot_response(session: &Session, input: SnapshotInput) -> Result<Value> {
    // Opt-in only: pinning checks activation and revision before any work.
    if let Some(pin) = input.pin_render.as_ref() {
        session.check_session(&pin.expected_session_id)?;
        let pinned = session.pin_render(
            pin.expected_revision,
            pin.canvas_id.as_deref(),
            input.variant_id.as_deref(),
        )?;
        let mut response = json!({
            "project": pinned.snapshot.project.as_ref(),
            "revision": pinned.meta.revision,
            "projectId": pinned.meta.project_id,
            "projectRoot": session.root,
        });
        if input.include_session_id == Some(true) {
            response["sessionId"] = session.session_id().into();
        }
        response["renderPin"] = backend::snapshot_receipt(&pinned);
        return Ok(response);
    }
    let project = session
        .service
        .project_snapshot(input.variant_id.as_deref())?;
    let mut response = json!({"project":project.as_ref(),"revision":project["revision"],"projectId":session.project_id,"projectRoot":session.root});
    if input.include_session_id == Some(true) {
        response["sessionId"] = session.session_id().into();
    }
    Ok(response)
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
pub async fn render_frame(
    input: Value,
    snapshot_token: Option<String>,
    state: State<'_, ManagedBackend>,
) -> Result<Value> {
    let input: FrameInput = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_session(|session| {
            if let Some(token) = snapshot_token {
                // Pinned path: consume the admitted immutable plan, never rebuild.
                let pinned = session.resolve_pin(&token)?;
                Session::check_selectors(
                    &pinned,
                    None,
                    input.canvas_id.as_deref(),
                    input.variant_id.as_deref(),
                )?;
                let engine = session.service.engine()?;
                let mut result = session.service.frame_artifact(
                    &engine,
                    &pinned.snapshot,
                    input.time_micros.as_i64(),
                    true,
                )?;
                result["snapshotHash"] = pinned.meta.snapshot_hash.clone().into();
                result["snapshotToken"] = token.into();
                return Ok(result);
            }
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
pub async fn start_exports(
    input: Value,
    snapshot_token: Option<String>,
    state: State<'_, ManagedBackend>,
) -> Result<Value> {
    let input: ExportInput = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_session(|session| exports_response(session, snapshot_token, input))
    })
    .await
}

/// Admit an export batch, pinned when a token is supplied.
pub(crate) fn exports_response(
    session: &Session,
    snapshot_token: Option<String>,
    input: ExportInput,
) -> Result<Value> {
    if let Some(token) = snapshot_token {
        // Pinned path: enqueue against the admitted immutable snapshot
        // without rebuilding or rebinding any plan.
        let pinned = session.resolve_pin(&token)?;
        check_pinned_export_specs(&pinned.meta, input.expected_revision, &input.exports)?;
        let job_ids = session.service.submit_pinned_exports(
            input.expected_revision,
            input.exports,
            pinned.snapshot.clone(),
        )?;
        return Ok(
            json!({"jobIds":job_ids,"revision":pinned.meta.revision,"snapshotHash":pinned.meta.snapshot_hash,"snapshotToken":token}),
        );
    }
    backend::rpc(
        &session.service,
        "media.export.start",
        json!({"expectedRevision":input.expected_revision,"exports":serde_json::to_value(input.exports)?}),
    )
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
    snapshot_token: Option<String>,
    state: State<'_, ManagedBackend>,
) -> Result<Value> {
    let input: nle_media::capture::CaptureOptions = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_session(|session| {
            if let Some(token) = snapshot_token {
                // Pinned path: autoMg windows come from the pinned layers only.
                let pinned = session.resolve_pin(&token)?;
                Session::check_selectors(
                    &pinned,
                    input.expected_revision,
                    input.canvas_id.as_deref(),
                    input.variant_id.as_deref(),
                )?;
                let engine = session.service.engine()?;
                let mut result = engine.capture_window(&pinned.snapshot, &input)?;
                result["snapshotHash"] = pinned.meta.snapshot_hash.clone().into();
                result["snapshotToken"] = token.into();
                return Ok(result);
            }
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
pub async fn quality_audit(
    input: Value,
    snapshot_token: Option<String>,
    export_job_id: Option<String>,
    state: State<'_, ManagedBackend>,
) -> Result<Value> {
    let explicit = AuditExplicit::from_input(&input);
    if export_job_id.is_some() && snapshot_token.is_none() {
        return Err(NativeError::new(
            "VALIDATION_FAILED",
            "exportJobId requires snapshotToken",
            "/exportJobId",
        ));
    }
    let input: nle_media::quality::QualityOptions = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_session(|session| {
            audit_response(session, snapshot_token, export_job_id, explicit, input)
        })
    })
    .await
}

/// Run an audit, pinned when a token is supplied. Export parity is bound to a
/// successful job from this same active session.
pub(crate) fn audit_response(
    session: &Session,
    snapshot_token: Option<String>,
    export_job_id: Option<String>,
    explicit: AuditExplicit,
    input: nle_media::quality::QualityOptions,
) -> Result<Value> {
    let Some(token) = snapshot_token else {
        return backend::rpc(
            &session.service,
            "motion.audit.run",
            serde_json::to_value(input)?,
        );
    };
    // Pinned path: audit the admitted snapshot.
    let pinned = session.resolve_pin(&token)?;
    Session::check_selectors(
        &pinned,
        input.capture.expected_revision,
        input.capture.canvas_id.as_deref(),
        input.capture.variant_id.as_deref(),
    )?;
    let mut options = input;
    let mut job_receipt = None;
    let mut audit_bytes = None;
    if let Some(job_id) = export_job_id {
        let (spec, job) =
            session
                .service
                .pinned_export_spec(pinned.meta.revision, &job_id, &pinned.snapshot)?;
        let (locator, content_hash, job_snapshot_hash) =
            derive_pinned_parity(&mut options, explicit, &spec, &job)?;
        if job_snapshot_hash != pinned.meta.snapshot_hash {
            return Err(NativeError {
                code: "SNAPSHOT_MISMATCH".into(),
                message: "admitted export job belongs to a different pinned snapshot".into(),
                data: json!({"exportJobId":job_id,"expectedSnapshotHash":pinned.meta.snapshot_hash,"actualSnapshotHash":job_snapshot_hash}),
                retryable: false,
            });
        }
        let path = session.service.root.resolve(&locator)?;
        let before = nle_media::hash_file(&path)?;
        if before != content_hash {
            return Err(source_changed(&locator, &content_hash, &before));
        }
        audit_bytes = Some((path, content_hash.clone(), before));
        job_receipt = Some(
            json!({"exportJobId":job_id,"exportLocator":locator,"exportContentHash":content_hash,"exportSnapshotHash":job_snapshot_hash}),
        );
    } else if options.export_locator.is_some() {
        return Err(NativeError::new(
            "VALIDATION_FAILED",
            "pinned export parity requires exportJobId",
            "/exportJobId",
        ));
    }
    let engine = session.service.engine()?;
    let mut result = engine.quality_audit(&pinned.snapshot, &options)?;
    if let Some((path, expected, before)) = audit_bytes {
        verify_audit_parity_digest(&result, &expected, &pinned.meta.snapshot_hash)?;
        let after = nle_media::hash_file(&path)?;
        let locator = options.export_locator.as_deref().unwrap_or_default();
        verify_job_bytes(&expected, &before, &after, locator)?;
    }
    result["snapshotHash"] = pinned.meta.snapshot_hash.clone().into();
    result["snapshotToken"] = token.into();
    if let Some(receipt) = job_receipt {
        for (key, value) in receipt.as_object().unwrap() {
            result[key] = value.clone();
        }
    }
    Ok(result)
}

/// One exact-case, symlink-free source identity observed inside the active
/// project. The identity is sampled before and after the public RPC so a path
/// swap or in-place rewrite is reported instead of silently deriving a proxy
/// from other bytes. The RPC itself stages a held-descriptor copy, so FFmpeg
/// never reopens this mutable path.
struct ProxySource {
    hash: String,
    len: u64,
    dev: u64,
    ino: u64,
}
fn admit_proxy_source(root: &nle_media::ProjectRoot, locator: &str) -> Result<ProxySource> {
    use std::os::unix::fs::MetadataExt;
    let path = root.resolve_exact_file(locator)?;
    let metadata = std::fs::symlink_metadata(&path)?;
    Ok(ProxySource {
        hash: nle_media::hash_file(&path)?,
        len: metadata.len(),
        dev: metadata.dev(),
        ino: metadata.ino(),
    })
}
fn proxy_source_changed(locator: &str, expected: &str, actual: Option<&str>) -> NativeError {
    NativeError {
        code: "SOURCE_CHANGED".into(),
        message: "proxy source changed while preparing the derived artifact".into(),
        data: json!({"locator":locator,"expectedContentHash":expected,"actualContentHash":actual}),
        retryable: false,
    }
}
fn verify_proxy_source(
    root: &nle_media::ProjectRoot,
    locator: &str,
    expected: &ProxySource,
) -> Result<()> {
    match admit_proxy_source(root, locator) {
        Ok(actual)
            if actual.hash == expected.hash
                && actual.dev == expected.dev
                && actual.ino == expected.ino =>
        {
            Ok(())
        }
        Ok(actual) => Err(proxy_source_changed(
            locator,
            &expected.hash,
            Some(&actual.hash),
        )),
        Err(_) => Err(proxy_source_changed(locator, &expected.hash, None)),
    }
}
/// Admit only the tool's own generated artifact back to the caller.
///
/// Cached manifests are read from disk by the existing RPC, so the returned
/// four-field receipt must name the exact content/width-derived cache slot and
/// its bytes must match the receipt hash. The keyed manifest itself is then
/// re-opened exact-case and symlink-free and must parse to the same receipt, so
/// a malformed, redirected or symlinked cache entry cannot point elsewhere.
pub(crate) fn admit_proxy_receipt(
    root: &nle_media::ProjectRoot,
    max_width: Option<u32>,
    key: &str,
    receipt: &Value,
) -> Result<()> {
    let fields = receipt
        .as_object()
        .filter(|object| object.len() == 4)
        .ok_or_else(|| {
            NativeError::new(
                "INVALID_RESPONSE",
                "proxy receipt must have exactly four fields",
                "/result",
            )
        })?;
    for field in ["relativePath", "contentHash", "encoder", "fallbacks"] {
        if fields.get(field).is_none() {
            return Err(NativeError::new(
                "INVALID_RESPONSE",
                format!("proxy receipt is missing {field}"),
                "/result",
            ));
        }
    }
    if !fields.get("encoder").is_some_and(Value::is_string)
        || !fields.get("fallbacks").is_some_and(Value::is_array)
    {
        return Err(NativeError::new(
            "INVALID_RESPONSE",
            "proxy receipt has malformed encoder evidence",
            "/result",
        ));
    }
    let relative = fields
        .get("relativePath")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            NativeError::new(
                "INVALID_RESPONSE",
                "proxy receipt has no relative path",
                "/relativePath",
            )
        })?;
    let namespace = if max_width.is_some() {
        ".proxies/"
    } else {
        ".transcoded/"
    };
    let expected_relative = format!("{namespace}{key}.mp4");
    if relative != expected_relative {
        return Err(NativeError::new(
            "INVALID_PATH",
            "proxy output is not the exact generated project artifact",
            "/relativePath",
        ));
    }
    let (mut file, _) = root.open_confined_exact(relative)?;
    let expected = fields
        .get("contentHash")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            NativeError::new(
                "INVALID_RESPONSE",
                "proxy receipt has no content hash",
                "/contentHash",
            )
        })?;
    let actual = nle_media::hash_reader(&mut file)?;
    if actual != expected {
        return Err(NativeError {
            code: "CACHE_CORRUPT".into(),
            message: "generated proxy does not match its receipt".into(),
            data: json!({"relativePath":relative,"expectedContentHash":expected,"actualContentHash":actual}),
            retryable: false,
        });
    }
    // The keyed manifest must itself be a regular, symlink-free file whose
    // content equals the receipt the RPC returned. This rejects a malformed,
    // redirected or symlinked cache slot even when the RPC read it through a
    // mutable path.
    let manifest_locator = format!("{namespace}{key}.json");
    let corrupt = || NativeError {
        code: "CACHE_CORRUPT".into(),
        message: "proxy manifest does not match its receipt".into(),
        data: json!({"relativePath":manifest_locator}),
        retryable: false,
    };
    let (manifest_file, manifest_len) = root.open_confined_exact(&manifest_locator)?;
    let mut manifest_bytes = Vec::new();
    manifest_file
        .take(4 * 1024 * 1024 + 1)
        .read_to_end(&mut manifest_bytes)?;
    if manifest_bytes.len() as u64 != manifest_len {
        return Err(corrupt());
    }
    let on_disk: Value = serde_json::from_slice(&manifest_bytes).map_err(|_| corrupt())?;
    if &on_disk != receipt {
        return Err(corrupt());
    }
    Ok(())
}
/// Native-only `media_proxy_prepare` body.
///
/// The caller has already applied the active-session guard. The source is
/// admitted exact-case, symlink-free and project-confined, then copied from a
/// held descriptor into immutable project-private staging bounded by the
/// admitted source length (never a new product cap). The staged locator is
/// passed to the unchanged Full-tier RPC, so FFmpeg never reopens the mutable
/// source. The same source identity is re-checked afterwards so path drift
/// never yields a receipt for bytes other than the admitted source.
pub(crate) fn proxy_response(session: &Session, input: ProxyInput) -> Result<Value> {
    let root = &session.service.root;
    // 1. Admit the exact source and record its identity and admitted length.
    let source = admit_proxy_source(root, &input.locator)?;
    // 2. Stage an immutable copy bounded by that admitted length.
    let staged = root.confine_input(&input.locator, source.len)?;
    if staged.digest() != source.hash {
        return Err(proxy_source_changed(
            &input.locator,
            &source.hash,
            Some(staged.digest()),
        ));
    }
    // 3. Run the unchanged Full-tier RPC against the staged locator.
    let mut params = json!({"locator": staged.locator()});
    if let Some(max_width) = input.max_width {
        params["maxWidth"] = max_width.into();
    }
    let receipt = backend::rpc(&session.service, "media.proxy.prepare", params)?;
    // 4. The original path must not have drifted while we worked.
    verify_proxy_source(root, &input.locator, &source)?;
    // 5. The receipt must name this source's exact key, artifact and manifest.
    let encoders = session.service.engine()?.ffmpeg.encoders()?;
    let key = nle_media::proxy_cache_key(&source.hash, input.max_width, &encoders)?;
    admit_proxy_receipt(root, input.max_width, &key, &receipt)?;
    Ok(receipt)
}
/// Active-session guarded `media.proxy.prepare`.
///
/// `expectedSessionId` is a required native envelope string taken from the
/// opt-in `get_snapshot` response. It is checked here and never forwarded to
/// RPC. `input` maps 1:1 onto the existing Full-tier `media.proxy.prepare`
/// RPC; the unmodified four-field receipt is returned and no revision event is
/// emitted by the invoke itself.
#[tauri::command]
pub async fn media_proxy_prepare(
    input: Value,
    expected_session_id: Option<String>,
    state: State<'_, ManagedBackend>,
) -> Result<Value> {
    let expected_session_id = required_session_id(expected_session_id)?;
    let input: ProxyInput = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_active_session(&expected_session_id, |session| {
            proxy_response(session, input)
        })
    })
    .await
}

/// Active-session guarded `media.cache.ingest`.
///
/// `expectedSessionId` is a required native envelope string taken from the
/// opt-in `get_snapshot` response. It is checked here and never forwarded to
/// RPC. `input` maps 1:1 onto the existing Full-tier `media.cache.ingest` RPC;
/// the unmodified `MgCache` receipt is returned and no revision event is
/// emitted by the invoke itself.
#[tauri::command]
pub async fn media_cache_ingest(
    input: Value,
    expected_session_id: Option<String>,
    state: State<'_, ManagedBackend>,
) -> Result<Value> {
    let expected_session_id = expected_session_id.ok_or_else(|| {
        NativeError::new(
            "VALIDATION_FAILED",
            "expectedSessionId is required",
            "/expectedSessionId",
        )
    })?;
    let input: IngestInput = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_active_session(&expected_session_id, |session| {
            // Authoritative revision check before any provider work.
            session.check_revision(input.expected_revision)?;
            let mut params = json!({
                "clipId": input.clip_id,
                "locator": input.locator,
                "expectedRevision": input.expected_revision,
                "key": input.key,
            });
            if let Some(variant_id) = input.variant_id {
                params["variantId"] = variant_id.into();
            }
            if let Some(video) = input.video {
                params["video"] = video.into();
            }
            backend::rpc(&session.service, "media.cache.ingest", params)
        })
    })
    .await
}
