use crate::backend::{self, ManagedBackend, NativeError, Result, Session};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::ipc::{InvokeBody, Request};
use tauri::{AppHandle, Emitter, State};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateInput {
    project_root: String,
    project: Value,
}
#[derive(Debug, Deserialize)]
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
/// Exact v1.3 `motion.webscene.render` input. Unknown keys are rejected here
/// before any bridge work, and the optional keys keep the frozen absence
/// semantics instead of accepting an explicit `null`.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WebSceneRenderInput {
    clip_id: String,
    canvas_id: String,
    expected_revision: u64,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    variant_id: Option<String>,
}
/// Exact v1.3 `media.cache.ingest` input. The legacy `media_cache_ingest`
/// envelope stays frozen; only this additive lane may carry `admissionId`.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IngestV13Input {
    clip_id: String,
    key: Value,
    locator: String,
    expected_revision: u64,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    variant_id: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    video: Option<bool>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    admission_id: Option<String>,
}
/// Exact v1.3 `motion.composite.compile` input. The bridge compiles the recipe
/// into one atomic `EditorCommand`; this native lane never applies it.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompositeCompileInput {
    command_id: String,
    expected_revision: u64,
    recipe: Value,
}
/// Native-only session envelope for the additive v1.3 wrappers.
///
/// It carries exactly `{ input, expectedSessionId }`: no implicit version, no
/// snapshot selector and no extra keys. `deny_unknown_fields` keeps a typo or a
/// smuggled `contractVersion` from being silently ignored.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SessionEnvelope<T> {
    pub(crate) input: T,
    pub(crate) expected_session_id: String,
}
/// Parse one strict v1.3 native envelope and reject an empty session id.
pub(crate) fn session_envelope<T: serde::de::DeserializeOwned>(
    body: Value,
) -> Result<SessionEnvelope<T>> {
    let envelope: SessionEnvelope<T> = parse_input(body)?;
    if envelope.expected_session_id.is_empty() {
        return Err(NativeError::new(
            "VALIDATION_FAILED",
            "expectedSessionId is required",
            "/expectedSessionId",
        ));
    }
    Ok(envelope)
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
/// Attach the activation identity formed by this very activation transaction.
///
/// The identity comes from the session handle the activation installed, never
/// from a later lookup of the managed slot, so a concurrent re-activation
/// cannot re-label this receipt. Omitted or explicit `false` keeps the
/// historical response shape.
pub(crate) fn attach_session_id(result: &mut Value, session: &Session, include: Option<bool>) {
    if include == Some(true) {
        result["sessionId"] = session.session_id().into();
    }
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

/// Window-free core of `dispatch_v12`: exactly one versioned `core.command.apply`
/// on the explicit `1.2.0` surface.
pub(crate) fn dispatch_v12_response(
    session: &Session,
    input: Value,
    emit: impl FnOnce(&Session, &Value) -> bool,
) -> Result<Value> {
    let input: DispatchInput = serde_json::from_value(input)
        .map_err(|error| NativeError::new("VALIDATION_FAILED", error.to_string(), "/input"))?;
    let result = backend::rpc_versioned(
        &session.service,
        "core.command.apply",
        json!({"command": input.command}),
        backend::PERCEPTION_CONTRACT_VERSION,
    )?;
    let emitted = emit(session, &result);
    Ok(json!({"commandResult":result,"revisionEventEmitted":emitted}))
}

/// `dispatch_v12` — the session-confined mutation lane for v1.2 `EditorCommand`
/// bodies (`anchors.*`, `cue.accept_suggestion`, `variants.rebase`, nested
/// transactions and admitted-run records). The legacy `dispatch` stays frozen on
/// the omitted-version 1.1 surface and can never smuggle a v1.2 body.
#[tauri::command]
pub async fn dispatch_v12(
    request: Request<'_>,
    state: State<'_, ManagedBackend>,
    app: AppHandle,
) -> Result<Value> {
    let envelope = backend::perception_envelope(&invoke_body(&request)?)?;
    if envelope.contract_version != backend::PERCEPTION_CONTRACT_VERSION {
        return Err(NativeError::new(
            "VALIDATION_FAILED",
            "perception commands require contractVersion 1.2.0",
            "/contractVersion",
        ));
    }
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_active_session(&envelope.session_id, |session| {
            dispatch_v12_response(session, envelope.input, |session, result| {
                revision(&app, session, result, "dispatch")
            })
        })
    })
    .await
}

/// Window-free core of `dispatch_v13`: exactly one versioned `core.command.apply`
/// on the explicit `1.3.0` surface. The command shape is the same `EditorCommand`
/// accepted by the v1.2 lane, so old bodies keep their semantics while v1.3-only
/// bodies become reachable only through this wrapper.
pub(crate) fn dispatch_v13_response(
    session: &Session,
    input: Value,
    emit: impl FnOnce(&Session, &Value) -> bool,
) -> Result<Value> {
    let input: DispatchInput = serde_json::from_value(input)
        .map_err(|error| NativeError::new("VALIDATION_FAILED", error.to_string(), "/input"))?;
    let result = backend::rpc_versioned(
        &session.service,
        "core.command.apply",
        json!({"command": input.command}),
        backend::V13_CONTRACT_VERSION,
    )?;
    let emitted = emit(session, &result);
    Ok(json!({"commandResult":result,"revisionEventEmitted":emitted}))
}

/// `dispatch_v13` — the session-confined mutation lane for `EditorCommand`
/// bodies on the v1.3 surface. It uses the same perception envelope as
/// `dispatch_v12` but only an explicit `contractVersion: "1.3.0"` reaches it;
/// the legacy `dispatch` and `dispatch_v12` stay frozen on their own surfaces.
#[tauri::command]
pub async fn dispatch_v13(
    request: Request<'_>,
    state: State<'_, ManagedBackend>,
    app: AppHandle,
) -> Result<Value> {
    let envelope = backend::perception_envelope(&invoke_body(&request)?)?;
    if envelope.contract_version != backend::V13_CONTRACT_VERSION {
        return Err(NativeError::new(
            "VALIDATION_FAILED",
            "dispatch_v13 requires contractVersion 1.3.0",
            "/contractVersion",
        ));
    }
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_active_session(&envelope.session_id, |session| {
            dispatch_v13_response(session, envelope.input, |session, result| {
                revision(&app, session, result, "dispatch")
            })
        })
    })
    .await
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
// Tauri's Option<T> argument treats JSON null as omitted. These opt-ins need
// to distinguish a missing key from an explicitly invalid value.
pub(crate) fn optional_envelope_arg<T: serde::de::DeserializeOwned>(
    body: &InvokeBody,
    name: &str,
) -> Result<Option<T>> {
    let InvokeBody::Json(Value::Object(body)) = body else {
        return Err(NativeError::new(
            "VALIDATION_FAILED",
            "expected a JSON object",
            "/",
        ));
    };
    body.get(name)
        .map(|value| {
            T::deserialize(value).map_err(|err| {
                NativeError::new("VALIDATION_FAILED", err.to_string(), &format!("/{name}"))
            })
        })
        .transpose()
}

#[tauri::command]
pub async fn project_create(
    input: Value,
    request: Request<'_>,
    state: State<'_, ManagedBackend>,
    app: AppHandle,
) -> Result<Value> {
    let input: CreateInput = parse_input(input)?;
    let include_session_id = optional_envelope_arg(request.body(), "includeSessionId")?;
    let backend = state.inner().clone();
    blocking(move || {
        // The receipt and the identity come from one activation transaction, so
        // a concurrent replacement can never re-label this receipt.
        let (mut result, session) = backend.activate_session(
            input.project_root,
            Some(input.project),
            None,
            Some(jobs(app.clone())),
        )?;
        result["revisionEventEmitted"] = revision(&app, &session, &result, "create").into();
        attach_session_id(&mut result, &session, include_session_id);
        Ok(result)
    })
    .await
}
#[tauri::command]
pub async fn project_open(
    input: Value,
    request: Request<'_>,
    state: State<'_, ManagedBackend>,
    app: AppHandle,
) -> Result<Value> {
    let input: OpenInput = parse_input(input)?;
    let include_session_id = optional_envelope_arg(request.body(), "includeSessionId")?;
    let backend = state.inner().clone();
    blocking(move || {
        // Same rule as create: echo the identity formed by this activation.
        let (mut result, session) = backend.activate_session(
            input.project_root,
            None,
            Some(input.locator),
            Some(jobs(app.clone())),
        )?;
        result["revisionEventEmitted"] = revision(&app, &session, &result, "open").into();
        attach_session_id(&mut result, &session, include_session_id);
        Ok(result)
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
    request: Request<'_>,
    state: State<'_, ManagedBackend>,
) -> Result<Value> {
    let input: SaveInput = parse_input(input)?;
    let expected_session_id = optional_envelope_arg(request.body(), "expectedSessionId")?;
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
        backend
            .with_session(|session| capture_motion_window_response(session, snapshot_token, input))
    })
    .await
}

/// Capture a motion window. The pinned path stays identical to the M3 surface;
/// an unpinned waveform request is the only thing that selects the additive
/// v1.3 `motion.preview.window` surface. Default captures keep the legacy RPC
/// (and therefore the frozen 1.1 request shape).
pub(crate) fn capture_motion_window_response(
    session: &Session,
    snapshot_token: Option<String>,
    input: nle_media::capture::CaptureOptions,
) -> Result<Value> {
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
    let params = serde_json::to_value(input)?;
    if capture_uses_v13(&params) {
        backend::rpc_versioned(
            &session.service,
            "motion.preview.window",
            params,
            backend::V13_CONTRACT_VERSION,
        )
    } else {
        backend::rpc(&session.service, "motion.preview.window", params)
    }
}

/// The waveform opt-in is the only default-off capture feature added by v1.3.
/// `CaptureOptions` omits `waveform:false`, so the serialized request keeps the
/// legacy shape unless the caller explicitly asked for the strip.
pub(crate) fn capture_uses_v13(params: &Value) -> bool {
    params.get("waveform").and_then(Value::as_bool) == Some(true)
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
        let params = serde_json::to_value(input)?;
        if quality_uses_v13(&params) {
            return backend::rpc_versioned(
                &session.service,
                "motion.audit.run",
                params,
                backend::V13_CONTRACT_VERSION,
            );
        }
        return backend::rpc(&session.service, "motion.audit.run", params);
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

/// A waveform requested inside `QualityOptions.capture` selects the additive
/// v1.3 audit surface; the pinned path is unaffected because the engine already
/// accepts the option.
pub(crate) fn quality_uses_v13(params: &Value) -> bool {
    params
        .get("capture")
        .and_then(|capture| capture.get("waveform"))
        .and_then(Value::as_bool)
        == Some(true)
}

pub(crate) fn proxy_response(
    session: &Session,
    input: ProxyInput,
    expected_source_hash: Option<&str>,
) -> Result<Value> {
    Ok(session.service.prepare_proxy_confined(
        &input.locator,
        input.max_width,
        expected_source_hash,
    )?)
}

/// Confined proxy preparation with native-only session and source identity guards.
#[tauri::command]
pub async fn media_proxy_prepare(
    input: Value,
    expected_session_id: Option<String>,
    request: Request<'_>,
    state: State<'_, ManagedBackend>,
) -> Result<Value> {
    let expected_session_id = required_session_id(expected_session_id)?;
    let expected_source_hash: Option<String> =
        optional_envelope_arg(request.body(), "expectedSourceHash")?;
    let input: ProxyInput = parse_input(input)?;
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_active_session(&expected_session_id, |session| {
            proxy_response(session, input, expected_source_hash.as_deref())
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

/// The raw JSON body of an invoke. Perception wrappers read the whole envelope
/// themselves so missing/extra/wrong-typed keys are rejected explicitly instead
/// of being coerced by argument deserialization.
fn invoke_body(request: &Request<'_>) -> Result<Value> {
    match request.body() {
        InvokeBody::Json(value) => Ok(value.clone()),
        _ => Err(NativeError::new(
            "VALIDATION_FAILED",
            "expected a JSON envelope",
            "/",
        )),
    }
}

/// Window-free core of `motion_webscene_render`.
///
/// The revision is checked against the live editor before the bridge renders
/// any frame, and the bridge is the only authority that issues the admission
/// receipt. No revision event is emitted: rendering is read-only.
pub(crate) fn webscene_render_response(
    session: &Session,
    input: WebSceneRenderInput,
) -> Result<Value> {
    session.check_revision(input.expected_revision)?;
    backend::rpc_versioned(
        &session.service,
        "motion.webscene.render",
        serde_json::to_value(input)?,
        backend::V13_CONTRACT_VERSION,
    )
}

/// `motion_webscene_render` — render one Web Scene clip under the offline
/// sandbox and return the bridge's admission receipt. The native envelope is
/// strictly `{ input, expectedSessionId }`.
#[tauri::command]
pub async fn motion_webscene_render(
    request: Request<'_>,
    state: State<'_, ManagedBackend>,
) -> Result<Value> {
    let envelope = session_envelope::<WebSceneRenderInput>(invoke_body(&request)?)?;
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_active_session(&envelope.expected_session_id, |session| {
            webscene_render_response(session, envelope.input)
        })
    })
    .await
}

/// Window-free core of `media_cache_ingest_v13`.
///
/// The additive `admissionId` is forwarded verbatim; the bridge re-verifies it
/// against the service, project, revision, clip and frame hashes before it
/// consumes the one-time receipt. The legacy ingest lane stays frozen.
pub(crate) fn media_cache_ingest_v13_response(
    session: &Session,
    input: IngestV13Input,
) -> Result<Value> {
    session.check_revision(input.expected_revision)?;
    let params = serde_json::to_value(input)?;
    backend::rpc_versioned(
        &session.service,
        "media.cache.ingest",
        params,
        backend::V13_CONTRACT_VERSION,
    )
}

/// `media_cache_ingest_v13` — the additive v1.3 ingest lane for Web Scene
/// clips. Its strict envelope is `{ input, expectedSessionId }` and the old
/// `media_cache_ingest` command is untouched.
#[tauri::command]
pub async fn media_cache_ingest_v13(
    request: Request<'_>,
    state: State<'_, ManagedBackend>,
) -> Result<Value> {
    let envelope = session_envelope::<IngestV13Input>(invoke_body(&request)?)?;
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_active_session(&envelope.expected_session_id, |session| {
            media_cache_ingest_v13_response(session, envelope.input)
        })
    })
    .await
}

/// Window-free core of `motion_composite_compile`. Compiling only returns the
/// atomic `EditorCommand`; it never applies it or emits a revision event.
pub(crate) fn composite_compile_response(
    session: &Session,
    input: CompositeCompileInput,
) -> Result<Value> {
    backend::rpc_versioned(
        &session.service,
        "motion.composite.compile",
        serde_json::to_value(input)?,
        backend::V13_CONTRACT_VERSION,
    )
}

/// `motion_composite_compile` — compile a v1.3 composite recipe (including
/// `hybrid_aroll_package`) into one atomic `EditorCommand`. The strict native
/// envelope is `{ input, expectedSessionId }` and no revision event is emitted.
#[tauri::command]
pub async fn motion_composite_compile(
    request: Request<'_>,
    state: State<'_, ManagedBackend>,
) -> Result<Value> {
    let envelope = session_envelope::<CompositeCompileInput>(invoke_body(&request)?)?;
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_active_session(&envelope.expected_session_id, |session| {
            composite_compile_response(session, envelope.input)
        })
    })
    .await
}

/// Exact native input for `motion_template_bake` (Sprint 2B P1-05). The front
/// end passes the template SVG frames; the native command rasterizes them
/// offline into a transparent RGBA provider and binds it through the existing
/// `Service::bake_motion` lane. Unknown keys are rejected here before any
/// rasterization work and the optional key keeps the frozen absence semantics
/// instead of accepting an explicit `null`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TemplateBakeInput {
    clip_id: String,
    canvas_id: String,
    expected_revision: u64,
    #[serde(default, deserialize_with = "present")]
    variant_id: Option<String>,
    svg_frames: Vec<String>,
}

/// Staging directory that only survives a successful publish.
struct TemplateStaging {
    dir: std::path::PathBuf,
    keep: bool,
}
impl Drop for TemplateStaging {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

fn template_uuid(value: &str, path: &str) -> Result<()> {
    nle_core::schema::contract(nle_core::schema::Contract::Project)
        .definition("Uuid", &json!(value))
        .map_err(|error| NativeError {
            code: error.code,
            message: error.message,
            data: json!({"path": path}),
            retryable: false,
        })
}

/// Window-free core of `motion_template_bake`.
///
/// The front end supplies the template SVG frames. This lane rasterizes them
/// offline into a transparent RGBA provider under `.analysis/providers/` and
/// binds it through `Service::bake_motion`, which re-snapshots the requested
/// variant, re-checks the revision and re-verifies every `MgKey` determinant
/// before publishing the `MgCache` receipt. Binding a cache artifact is not a
/// project mutation, so no revision event is emitted.
pub(crate) fn template_bake_response(session: &Session, input: TemplateBakeInput) -> Result<Value> {
    template_uuid(&input.clip_id, "/clipId")?;
    template_uuid(&input.canvas_id, "/canvasId")?;
    session.check_revision(input.expected_revision)?;
    let project = session
        .service
        .project_snapshot(input.variant_id.as_deref())?;
    if project["revision"].as_u64() != Some(input.expected_revision) {
        return Err(NativeError {
            code: "REVISION_CONFLICT".into(),
            message: "project revision changed before template bake".into(),
            data: json!({
                "expectedRevision": input.expected_revision,
                "actualRevision": project["revision"],
            }),
            retryable: false,
        });
    }
    let clip = project["tracks"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|track| track["clips"].as_array().into_iter().flatten())
        .find(|clip| clip["id"] == input.clip_id.as_str() && clip["type"] == "mg")
        .ok_or_else(|| {
            NativeError::new(
                "NOT_FOUND",
                "MG clip is missing from the project",
                "/clipId",
            )
        })?;
    if clip["shotId"] == "web-scene" || clip.get("webScene").is_some() {
        return Err(NativeError::new(
            "WEB_SCENE_REQUIRES_RENDER",
            "Web Scene clips render through motion.webscene.render, not template bake",
            "/clipId",
        ));
    }
    let canvas = project["canvases"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|canvas| canvas["id"] == input.canvas_id.as_str())
        .ok_or_else(|| {
            NativeError::new(
                "NOT_FOUND",
                "canvas is missing from the project",
                "/canvasId",
            )
        })?;
    let fps = &project["timebase"]["fps"];
    let numerator = fps["numerator"]
        .as_i64()
        .filter(|value| *value > 0)
        .ok_or_else(|| {
            NativeError::new(
                "VALIDATION_FAILED",
                "project fps numerator must be a positive i64",
                "/timebase/fps/numerator",
            )
        })?;
    let denominator = fps["denominator"]
        .as_i64()
        .filter(|value| *value > 0)
        .ok_or_else(|| {
            NativeError::new(
                "VALIDATION_FAILED",
                "project fps denominator must be a positive i64",
                "/timebase/fps/denominator",
            )
        })?;
    let duration = nle_core::timeline::micros(&clip["durationMicros"])?;
    if duration <= 0 {
        return Err(NativeError::new(
            "VALIDATION_FAILED",
            "template MG clip duration must be positive",
            "/clipId",
        ));
    }
    // Same rational ceiling the bridge re-checks: ceil(duration * fps / 1e6).
    let denominator_micros = i128::from(denominator) * 1_000_000;
    let required = (i128::from(duration) * i128::from(numerator) + denominator_micros - 1)
        / denominator_micros;
    let frame_count = u64::try_from(required).map_err(|_| {
        NativeError::new(
            "RESOURCE_LIMIT",
            "template frame count overflow",
            "/svgFrames",
        )
    })?;
    if frame_count == 0 || frame_count > 600 {
        return Err(NativeError::new(
            "VALIDATION_FAILED",
            format!("template clip requires {frame_count} frames; the bake budget is 1..=600"),
            "/svgFrames",
        ));
    }
    if input.svg_frames.len() as u64 != frame_count {
        return Err(NativeError::new(
            "VALIDATION_FAILED",
            format!(
                "svgFrames has {} frames but the clip duration requires {frame_count}",
                input.svg_frames.len()
            ),
            "/svgFrames",
        ));
    }
    let (width, height) = nle_media::render::dimensions(canvas)?;
    let engine = session.service.engine()?;
    // Staging stays inside the confined `.analysis/providers/` namespace and
    // carries a unique suffix so no two bakes share one staging directory.
    let staging_key = nle_media::digest(
        format!(
            "{}-{}-{}-{}",
            input.clip_id,
            input.canvas_id,
            input.expected_revision,
            input.svg_frames.len()
        )
        .as_bytes(),
    );
    static TEMPLATE_STAGING_SEQ: std::sync::atomic::AtomicU64 =
        std::sync::atomic::AtomicU64::new(0);
    let staging_file = engine.root.output(&format!(
        ".analysis/providers/.staging-{}-{}-{}-{}/frames.rgba",
        input.clip_id,
        &staging_key[..16],
        std::process::id(),
        TEMPLATE_STAGING_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ))?;
    let staging_dir = staging_file
        .parent()
        .ok_or_else(|| {
            NativeError::new(
                "TEMPLATE_RASTER_FAILED",
                "staging path has no parent directory",
                "/media",
            )
        })?
        .to_path_buf();
    let mut staging = TemplateStaging {
        dir: staging_dir,
        keep: false,
    };
    nle_media::template_bake::rasterize_svg_frames_for_depth_layer(
        width,
        height,
        &input.svg_frames,
        &staging_file,
        clip["depthLayer"].as_str().unwrap_or("above_subject"),
    )?;

    // Content-addressed provider locator: identical raster bytes reuse one
    // published file, and an existing file must hash to the same bytes.
    let staged_hash = nle_media::hash_file(&staging_file)?;
    let provider_hex = staged_hash
        .strip_prefix("sha256:")
        .unwrap_or(&staged_hash)
        .to_owned();
    let provider_locator = format!(".analysis/providers/{provider_hex}.rgba");
    let provider_path = engine.root.output(&provider_locator)?;
    let published_hash = match std::fs::hard_link(&staging_file, &provider_path) {
        Ok(()) => staged_hash.clone(),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            nle_media::hash_file(&provider_path)?
        }
        Err(error) => {
            return Err(NativeError::new(
                "TEMPLATE_RASTER_FAILED",
                format!("publish template provider failed: {error}"),
                "/media",
            ))
        }
    };
    if published_hash != staged_hash {
        return Err(NativeError::new(
            "TEMPLATE_RASTER_FAILED",
            "published template provider differs for identical raster bytes",
            "/media",
        ));
    }
    let _ = std::fs::remove_file(&staging_file);
    let _ = std::fs::remove_dir_all(&staging.dir);
    staging.keep = true;

    // `MgKey` mirrors the exact determinants `Service::bake_motion` re-checks:
    // raw clip props (not an effective merge), the base/canvas viewport, seed,
    // handoff in/out and the clip's own overrides (omitted when empty).
    let mut key_value = json!({
        "shotId": clip["shotId"],
        "sourceHash": staged_hash,
        "props": clip["props"],
        "viewport": canvas,
        "seed": clip["seed"],
        "handoffIn": clip.get("handoffIn").unwrap_or(&clip["handoff"]),
        "handoffOut": clip.get("handoffOut").cloned().unwrap_or_else(|| json!({})),
        "codec": "ffv1",
        "fps": fps,
        "durationMicros": clip["durationMicros"],
    });
    if let Some(overrides) = clip
        .get("overrides")
        .and_then(Value::as_array)
        .filter(|items| !items.is_empty())
    {
        key_value["overrides"] = Value::Array(overrides.clone());
    }
    let key: nle_media::mg::MgKey = serde_json::from_value(key_value)?;
    let receipt = session.service.bake_motion(
        &input.clip_id,
        key,
        &provider_locator,
        input.variant_id.as_deref(),
        false,
        input.expected_revision,
    )?;
    Ok(receipt)
}

/// `motion_template_bake` — rasterize template SVG frames offline, publish a
/// transparent RGBA provider under `.analysis/providers/` and bind it through
/// the existing `Service::bake_motion` lane. The strict native envelope is
/// `{ input, expectedSessionId }`; binding a cache receipt is not a project
/// mutation, so no revision event is emitted.
#[tauri::command]
pub async fn motion_template_bake(
    request: Request<'_>,
    state: State<'_, ManagedBackend>,
) -> Result<Value> {
    let envelope = session_envelope::<TemplateBakeInput>(invoke_body(&request)?)?;
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_active_session(&envelope.expected_session_id, |session| {
            template_bake_response(session, envelope.input)
        })
    })
    .await
}

/// Apply one admitted-run record through the bridge's admitted-run lane, then
/// answer from the real native snapshot.
///
/// The command is the only mutation; the bridge validates the opaque run handle
/// against this activation and rebinds the exact admitted run. The response
/// carries the authoritative project snapshot (never a self-echo of the
/// command) so the renderer's view, revision event and undo history all stay
/// consistent.
pub(crate) fn runs_record_response(
    session: &Session,
    app: &AppHandle,
    input: Value,
) -> Result<Value> {
    record_admitted_run_response(session, input, |session, result| {
        revision(app, session, result, "perception.runs.record")
    })
}

/// Versioned sibling of [`runs_record_response`]. The envelope's parsed version
/// selects the RPC surface; the admitted-run receipt is still resolved by the
/// bridge against this activation, never by this layer.
pub(crate) fn runs_record_response_versioned(
    session: &Session,
    app: &AppHandle,
    input: Value,
    contract_version: &str,
) -> Result<Value> {
    record_admitted_run_response_versioned(session, input, contract_version, |session, result| {
        revision(app, session, result, "perception.runs.record")
    })
}

/// The window-free core of `perception_runs_record`.
///
/// `emit` only publishes the revision event; command admission, the single
/// `EditorCommand` and the authoritative snapshot read are shared with the
/// Tauri command, so the native tests exercise the exact production path.
pub(crate) fn record_admitted_run_response(
    session: &Session,
    input: Value,
    emit: impl FnOnce(&Session, &Value) -> bool,
) -> Result<Value> {
    record_admitted_run_response_versioned(
        session,
        input,
        backend::PERCEPTION_CONTRACT_VERSION,
        emit,
    )
}

pub(crate) fn record_admitted_run_response_versioned(
    session: &Session,
    input: Value,
    contract_version: &str,
    emit: impl FnOnce(&Session, &Value) -> bool,
) -> Result<Value> {
    let command = backend::runs_record_command(&input)?;
    // The bounded admitted-run lane is the only writer: it resolves the handle
    // against this activation and materializes the server's own run bytes
    // through exactly one `EditorCommand`. The legacy `core.command.apply`
    // surface never accepts a versioned run body. The frozen v1.2 path keeps
    // the service helper; an explicit v1.3 envelope uses the same guarded
    // command through the v1.3 RPC surface.
    let result = if contract_version == backend::PERCEPTION_CONTRACT_VERSION {
        session.service.record_admitted_run(command)?
    } else {
        backend::rpc_versioned(
            &session.service,
            "core.command.apply",
            json!({"command": command}),
            contract_version,
        )?
    };
    let emitted = emit(session, &result);
    let snapshot = session.service.project_snapshot(None)?;
    Ok(json!({
        "commandResult": result,
        "revisionEventEmitted": emitted,
        "project": snapshot.as_ref(),
        "revision": snapshot["revision"],
        "projectId": session.project_id,
        "projectRoot": session.root,
    }))
}

/// Shared session-confined read-only perception dispatch.
///
/// The four-argument helper keeps the frozen `1.2.0` surface for existing
/// callers; `perception_read_response_versioned` passes the version parsed from
/// the invoke envelope through to the RPC layer.
pub(crate) fn perception_read_response(
    backend: &ManagedBackend,
    session_id: String,
    method: &'static str,
    input: Value,
) -> Result<Value> {
    backend.with_active_session(&session_id, |session| {
        backend::perception_read(session, method, input)
    })
}

pub(crate) fn perception_read_response_versioned(
    backend: &ManagedBackend,
    session_id: String,
    method: &'static str,
    input: Value,
    contract_version: &str,
) -> Result<Value> {
    backend.with_active_session(&session_id, |session| {
        backend::perception_read_versioned(session, method, input, contract_version)
    })
}

/// Select the frozen v1.2 helper for a v1.2 envelope and the versioned helper
/// for a v1.3 envelope. The old path is kept byte-for-byte identical.
pub(crate) fn perception_read_response_on(
    backend: &ManagedBackend,
    session_id: String,
    method: &'static str,
    input: Value,
    contract_version: &str,
) -> Result<Value> {
    if contract_version == backend::PERCEPTION_CONTRACT_VERSION {
        perception_read_response(backend, session_id, method, input)
    } else {
        perception_read_response_versioned(backend, session_id, method, input, contract_version)
    }
}

/// `perception.capabilities.get` — read-only capability matrix on the `1.2.0`
/// surface. Takes no arguments; the session and version envelope are explicit.
#[tauri::command]
pub async fn perception_capabilities_get(
    request: Request<'_>,
    state: State<'_, ManagedBackend>,
) -> Result<Value> {
    let envelope = backend::perception_envelope(&invoke_body(&request)?)?;
    let backend = state.inner().clone();
    blocking(move || {
        perception_read_response_on(
            &backend,
            envelope.session_id,
            "perception.capabilities.get",
            envelope.input,
            &envelope.contract_version,
        )
    })
    .await
}

/// `perception.runs.analyze` — read-only analysis that returns `{run, runHandle}`.
/// The handle is an opaque server receipt; this layer never mints one itself.
#[tauri::command]
pub async fn perception_runs_analyze(
    request: Request<'_>,
    state: State<'_, ManagedBackend>,
) -> Result<Value> {
    let envelope = backend::perception_envelope(&invoke_body(&request)?)?;
    let backend = state.inner().clone();
    blocking(move || {
        perception_read_response_on(
            &backend,
            envelope.session_id,
            "perception.runs.analyze",
            envelope.input,
            &envelope.contract_version,
        )
    })
    .await
}

/// `perception.cues.suggest` — read-only approved-anchor cue recommendations.
#[tauri::command]
pub async fn perception_cues_suggest(
    request: Request<'_>,
    state: State<'_, ManagedBackend>,
) -> Result<Value> {
    let envelope = backend::perception_envelope(&invoke_body(&request)?)?;
    let backend = state.inner().clone();
    blocking(move || {
        perception_read_response_on(
            &backend,
            envelope.session_id,
            "perception.cues.suggest",
            envelope.input,
            &envelope.contract_version,
        )
    })
    .await
}

/// `perception.variants.evaluate_matrix` — read-only ordered matrix comparison.
///
/// It never mints a single-variant `snapshotToken` and never collapses a matrix
/// into its first variant; the tagged selection is forwarded verbatim and the
/// structured evaluated/conflict result is returned unchanged.
#[tauri::command]
pub async fn perception_variants_evaluate_matrix(
    request: Request<'_>,
    state: State<'_, ManagedBackend>,
) -> Result<Value> {
    let envelope = backend::perception_envelope(&invoke_body(&request)?)?;
    let backend = state.inner().clone();
    blocking(move || {
        perception_read_response_on(
            &backend,
            envelope.session_id,
            "perception.variants.evaluate_matrix",
            envelope.input,
            &envelope.contract_version,
        )
    })
    .await
}

/// `perception_runs_record` — materialize one admitted run through exactly one
/// `EditorCommand` and answer with the authoritative native snapshot.
#[tauri::command]
pub async fn perception_runs_record(
    request: Request<'_>,
    state: State<'_, ManagedBackend>,
    app: AppHandle,
) -> Result<Value> {
    let envelope = backend::perception_envelope(&invoke_body(&request)?)?;
    let backend = state.inner().clone();
    blocking(move || {
        backend.with_active_session(&envelope.session_id, |session| {
            if envelope.contract_version == backend::PERCEPTION_CONTRACT_VERSION {
                runs_record_response(session, &app, envelope.input)
            } else {
                runs_record_response_versioned(
                    session,
                    &app,
                    envelope.input,
                    &envelope.contract_version,
                )
            }
        })
    })
    .await
}
