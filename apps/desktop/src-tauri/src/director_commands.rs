//! Director 控制台 Tauri 命令：配置读写、连接校验、回合列表与驳回 / 通过 / 撤销 / 中断。
use std::collections::BTreeMap;
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use nle_bridge::director::{approve_proposal, turn_undo};
use nle_bridge::director_store::{list_turns, DirectorProposal};
use serde_json::{json, Value};
use tauri::Emitter;

use crate::backend::{ManagedBackend, NativeError};
use crate::commands::revision_event;
use crate::director_cli::LocalCliTransport;
use crate::director_openai::{
    DirectorChannel, DirectorConfig, DirectorStreamEvent, OpenAiCompatibleTransport,
};
use crate::director_secrets::{validate_secret_or_url, SecretStore, TransportError};

const CONFIG_FILE: &str = "director-config.json";
const TURN_EVENT: &str = "nle://director-turn";
const REVISION_EVENT: &str = "nle://revision";
/// OpenAI 通道的系统提示词：只暴露 Stage 1 工具，最终必须落到 `director.plan.propose`。
const DIRECTOR_SYSTEM_PROMPT: &str = concat!(
    "You are the AI Director of next-nle. Use only the provided Stage 1 tools ",
    "(project inspection, pause analysis, ephemeral keyframe preview) and finish by calling ",
    "director.plan.propose with the full command list. Every change is applied only after the user ",
    "approves the proposal, so never claim the project was already edited.\n",
    "Visual weapon library (Web Scene recipes, all support 16:9, 9:16 and 1:1 canvases, ",
    "`overrides`, subject/tracking, `depthLayer` (`behind_subject` or `above_subject`) and ",
    "deterministic `motionBlur`): ",
    "`kinetic-spring-depth` uses `behind_subject` kinetic typography driven by NLEMotion.spring ",
    "with motion blur for depth-aware reveals; ",
    "`precision-ruler-metric` uses `above_subject` Canvas 2D precision vernier and odometer ",
    "measurements for data and metric callouts; ",
    "`spotlight-parallax-stage` uses `behind_subject` with `graphics: \"webgl\"` and vendored ",
    "Three.js for a volumetric spotlight and parallax stage; ",
    "`terminal-code-callout` uses `above_subject` with `graphics: \"canvas2d\"` for typewriter code callouts with an anchor ",
    "leader. Prefer these recipes and their override targets over novelty scenes.\n",
    "Color grading: apply the built-in film presets with command type ",
    "`timeline.set_color_grade` (colorGrade: ColorGradeSpec or null to clear). The five built-in ",
    "presets are `clean_editorial`, `cine_warm`, `teal_orange`, `kodak_2383` and `noir_mono` ",
    "(plus `custom`). A preset may be tuned with optional overrides `temperature`, `tint`, ",
    "`exposure`, `contrast`, `saturation`, `highlights`, `shadows`, `fade`, `vignette` and ",
    "`grain`; omitted fields inherit preset defaults, so pass 0 to zero a slider explicitly.\n",
    "Motion craft: apply Disney's 12 animation principles (squash and stretch, anticipation, ",
    "staging, straight ahead and pose to pose, follow through and overlapping action, slow in ",
    "and slow out, arcs, secondary action, timing, exaggeration, solid drawing, appeal) and ",
    "fast-cut continuity pacing (match eyelines, screen direction, motion vectors and beat ",
    "rhythm across cuts) when planning beats, MG clips and transitions."
);

pub struct DirectorState {
    pub app_data_dir: PathBuf,
    pub config: Mutex<DirectorConfig>,
    pub turns: Mutex<BTreeMap<String, Value>>,
    pub stop_flag: Mutex<Option<Arc<AtomicBool>>>,
    pub pgid_slot: Arc<Mutex<Option<i32>>>,
    /// 当前 CLI 回合的传输句柄：每回合计时超时不同，Esc-stop 也从这里 `stop_active()`。
    pub cli: Mutex<Arc<LocalCliTransport>>,
}

/// 首次启动（或配置损坏）时的默认值；`apiKey` 不在此处，只存在 `SecretStore`。
fn default_config() -> DirectorConfig {
    DirectorConfig {
        channel: DirectorChannel::OpenAi,
        base_url: "https://api.openai.com/v1".into(),
        model: "gpt-4o-mini".into(),
        cli_agent: "pi".into(),
        timeout_ms: 120_000,
    }
}

impl DirectorState {
    pub fn new(app_data_dir: PathBuf) -> Self {
        let config = std::fs::read_to_string(app_data_dir.join(CONFIG_FILE))
            .ok()
            .and_then(|raw| serde_json::from_str::<DirectorConfig>(&raw).ok())
            .unwrap_or_else(default_config);
        Self {
            app_data_dir,
            config: Mutex::new(config),
            turns: Mutex::new(BTreeMap::new()),
            stop_flag: Mutex::new(None),
            pgid_slot: Arc::new(Mutex::new(None)),
            cli: Mutex::new(Arc::new(LocalCliTransport::default())),
        }
    }
    fn config_path(&self) -> PathBuf {
        self.app_data_dir.join(CONFIG_FILE)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> Result<MutexGuard<'_, T>, String> {
    mutex
        .lock()
        .map_err(|_| "director state lock poisoned".to_string())
}
fn err<E: Display>(e: E) -> String {
    e.to_string()
}
/// `NativeError` 没有 `Display`，这里统一成 `code: message`。
fn native_err(e: NativeError) -> String {
    format!("{}: {}", e.code, e.message)
}
fn merge_json(base: &mut Value, patch: &Value) {
    let (Some(dst), Some(src)) = (base.as_object_mut(), patch.as_object()) else {
        return;
    };
    for (key, value) in src {
        match dst.get_mut(key) {
            Some(cur) if cur.is_object() && value.is_object() => merge_json(cur, value),
            _ => {
                dst.insert(key.clone(), value.clone());
            }
        }
    }
}
/// 合并 `update` -> `DirectorConfig`，并校验 URL / 密钥类字段。
fn merged_config(base: &Value, update: Option<&Value>) -> Result<DirectorConfig, String> {
    let mut merged = serde_json::to_value(base).map_err(err)?;
    if let Some(patch) = update {
        merge_json(&mut merged, patch);
    }
    let config: DirectorConfig =
        serde_json::from_value(merged).map_err(|e| format!("invalid director config: {e}"))?;
    let raw = serde_json::to_value(&config).map_err(err)?;
    for (field, value) in raw.as_object().into_iter().flatten() {
        let is_url = ["url", "base"].iter().any(|k| field.contains(k));
        let sensitive = is_url || ["key", "token", "secret"].iter().any(|k| field.contains(k));
        if let Some(text) = value.as_str().map(str::trim).filter(|_| sensitive) {
            if !text.is_empty() {
                validate_secret_or_url(text, is_url).map_err(|e| format!("{field}: {e}"))?;
            }
        }
    }
    Ok(config)
}

/// 配置响应：附带 `hasApiKey`，密钥明文任何时候都不回传。
fn config_value(state: &DirectorState, config: &DirectorConfig) -> Result<Value, String> {
    let mut value = serde_json::to_value(config).map_err(err)?;
    let has_api_key = SecretStore::new(state.app_data_dir.clone())
        .get_api_key()
        .ok()
        .flatten()
        .is_some();
    if let Some(object) = value.as_object_mut() {
        object.insert("hasApiKey".to_string(), Value::Bool(has_api_key));
    }
    Ok(value)
}

/// 从 `update` 中摘出 `apiKey` 原始值：它只进 `SecretStore`，绝不写进 `director-config.json`。
fn take_api_key(update: &mut Value) -> Option<Value> {
    update.as_object_mut()?.remove("apiKey")
}

/// 规范 `DirectorTurn` 的字段集合：所有命令返回值与 `nle://director-turn` 事件都是这个形状。
const CANONICAL_TURN_KEYS: [&str; 12] = [
    "turnId",
    "userPrompt",
    "references",
    "assistantText",
    "status",
    "proposal",
    "turnStartRevision",
    "turnEndRevision",
    "changeSummary",
    "sessionExpired",
    "error",
    "events",
];

/// 回合持有者写入的键名可能是 camelCase 或 snake_case，按顺序取第一个非 null 的值。
fn turn_field<'a>(turn: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    keys.iter()
        .filter_map(|key| turn.get(*key))
        .find(|value| !value.is_null())
}

/// 归一成规范 `DirectorTurn`（12 个键齐全，缺省值固定）；`keep_extras` 保留临时字段（如 `lastToolCall`）。
fn canonical_turn(turn: &Value, keep_extras: bool) -> Value {
    let text = |keys: &[&str]| -> String {
        turn_field(turn, keys)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let status = turn_field(turn, &["status"])
        .and_then(Value::as_str)
        .unwrap_or("streaming")
        .to_string();
    let mut out = json!({
        "turnId": text(&["turnId", "turn_id"]),
        "userPrompt": text(&["userPrompt", "user_prompt"]),
        "references": turn_field(turn, &["references"]).cloned().unwrap_or_else(|| json!([])),
        "assistantText": text(&["assistantText", "assistant_text"]),
        "status": status,
        "proposal": turn.get("proposal").cloned().unwrap_or(Value::Null),
        "turnStartRevision": turn_field(turn, &["turnStartRevision", "turn_start_revision"])
            .cloned()
            .unwrap_or(Value::Null),
        "turnEndRevision": turn_field(turn, &["turnEndRevision", "turn_end_revision"])
            .cloned()
            .unwrap_or(Value::Null),
        "changeSummary": turn_field(turn, &["changeSummary", "change_summary"])
            .cloned()
            .unwrap_or(Value::Null),
        "sessionExpired": turn_field(turn, &["sessionExpired", "session_expired"])
            .and_then(Value::as_bool)
            .unwrap_or(false),
        "error": turn.get("error").cloned().unwrap_or(Value::Null),
        "events": turn_field(turn, &["events"])
            .filter(|value| value.is_array())
            .cloned()
            .unwrap_or_else(|| json!([])),
    });
    if keep_extras {
        if let (Some(dst), Some(src)) = (out.as_object_mut(), turn.as_object()) {
            for (key, value) in src {
                if !CANONICAL_TURN_KEYS.contains(&key.as_str()) {
                    dst.insert(key.clone(), value.clone());
                }
            }
        }
    }
    out
}

/// 把 `patch` 合并进内存回合计录，写回并返回规范 `DirectorTurn`；`create` 为假时缺失即报错。
fn merge_turn(
    turns: &mut BTreeMap<String, Value>,
    turn_id: &str,
    patch: Value,
    create: bool,
) -> Result<Value, String> {
    if !turns.contains_key(turn_id) {
        if !create {
            return Err(format!("unknown director turn: {turn_id}"));
        }
        turns.insert(turn_id.to_string(), json!({ "turnId": turn_id }));
    }
    let entry = turns
        .get_mut(turn_id)
        .ok_or_else(|| format!("unknown director turn: {turn_id}"))?;
    if !entry.is_object() {
        *entry = json!({ "turnId": turn_id });
    }
    merge_json(entry, &patch);
    let canonical = canonical_turn(entry, true);
    *entry = canonical.clone();
    Ok(canonical)
}

fn turn_expected_rev(turn: &Value) -> Option<u64> {
    let keys = [
        "expectedRev",
        "expected_rev",
        "expectedRevision",
        "expected_revision",
        "turnEndRevision",
        "turnStartRevision",
        "revision",
    ];
    turn_field(turn, &keys).and_then(Value::as_u64)
}

fn turn_proposal(turn: &Value) -> Result<DirectorProposal, String> {
    let raw = turn
        .get("proposal")
        .filter(|value| !value.is_null())
        .ok_or_else(|| "director turn has no proposal".to_string())?;
    serde_json::from_value(raw.clone()).map_err(|e| format!("invalid director proposal: {e}"))
}

/// 用户输入与引用合成单条提示词：传输层只接受一段文本，引用信息不能丢。
fn format_user_prompt(prompt: &str, references: &Value) -> String {
    let empty = match references {
        Value::Array(items) => items.is_empty(),
        Value::Null => true,
        _ => false,
    };
    if empty {
        return prompt.to_string();
    }
    let raw = serde_json::to_string(references).unwrap_or_else(|_| references.to_string());
    if prompt.trim().is_empty() {
        format!("References:\n{raw}")
    } else {
        format!("{prompt}\n\nReferences:\n{raw}")
    }
}

fn turn_proposal_hash(turn: &Value, proposal: &DirectorProposal) -> String {
    let keys = ["proposalHash", "proposal_hash"];
    turn_field(turn, &keys)
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            turn.get("proposal")
                .and_then(|nested| turn_field(nested, &keys))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| proposal.proposal_hash.clone())
}

#[tauri::command]
pub fn director_get_config(state: tauri::State<'_, DirectorState>) -> Result<Value, String> {
    let config = lock(&state.config)?.clone();
    config_value(&state, &config)
}

#[tauri::command]
pub fn director_set_config(
    state: tauri::State<'_, DirectorState>,
    update: Value,
) -> Result<Value, String> {
    let mut guard = lock(&state.config)?;
    let mut patch = update;
    let api_key = take_api_key(&mut patch);
    let next = merged_config(&serde_json::to_value(&*guard).map_err(err)?, Some(&patch))?;
    // 显式空字符串表示清空密钥（连钥匙串条目一起删）；非空则写入。
    let secrets = SecretStore::new(state.app_data_dir.clone());
    match api_key.as_ref().and_then(Value::as_str).map(str::trim) {
        Some("") => secrets.delete_api_key().map_err(err)?,
        Some(key) => secrets.set_api_key(key).map_err(err)?,
        None => {}
    }
    let path = state.config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(err)?;
    }
    std::fs::write(&path, serde_json::to_vec_pretty(&next).map_err(err)?).map_err(err)?;
    *guard = next;
    let stored = (*guard).clone();
    drop(guard);
    config_value(&state, &stored)
}

#[tauri::command]
pub fn director_test_connection(
    state: tauri::State<'_, DirectorState>,
    update: Option<Value>,
) -> Result<Value, String> {
    let current = serde_json::to_value(&*lock(&state.config)?).map_err(err)?;
    let candidate = merged_config(&current, update.as_ref())?;
    Ok(match candidate.channel {
        DirectorChannel::OpenAi => probe_openai_models(&candidate.base_url),
        DirectorChannel::Cli => probe_cli_agent(&candidate.cli_agent),
    })
}

/// OpenAI 通道：`curl` 探测 `<baseUrl>/models`，只回报是否连通与说明文字。
fn probe_openai_models(base_url: &str) -> Value {
    let url = format!("{}/models", base_url.trim_end_matches('/'));
    let output = std::process::Command::new("/usr/bin/curl")
        .args([
            "-sS",
            "-m",
            "5",
            "-o",
            "/dev/null",
            "-w",
            "%{http_code}",
            &url,
        ])
        .output();
    match output {
        Ok(out) => {
            let code = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let ok = code == "200";
            let message = if ok {
                format!("GET {url} -> 200 OK")
            } else if code.is_empty() || code == "000" {
                let detail = String::from_utf8_lossy(&out.stderr).trim().to_string();
                if detail.is_empty() {
                    format!("GET {url} unreachable")
                } else {
                    format!("GET {url} unreachable: {detail}")
                }
            } else {
                format!("GET {url} -> HTTP {code}")
            };
            json!({ "ok": ok, "message": message })
        }
        Err(e) => json!({ "ok": false, "message": format!("failed to run curl: {e}") }),
    }
}

/// CLI 通道：只要 agent 可执行文件在 `PATH` 里就算连通。
fn probe_cli_agent(agent: &str) -> Value {
    let found = std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths).any(|dir| !agent.is_empty() && dir.join(agent).is_file())
        })
        .unwrap_or(false);
    let message = if found {
        format!("{agent} found in PATH")
    } else {
        format!("{agent} not found in PATH")
    };
    json!({ "ok": found, "message": message })
}

#[tauri::command]
pub fn director_list_turns(
    backend: tauri::State<'_, ManagedBackend>,
    _state: tauri::State<'_, DirectorState>,
) -> Result<Vec<Value>, String> {
    let records = backend
        .with_session(|session| {
            list_turns(Path::new(&session.root))
                .map_err(|e| NativeError::new(&e.code, e.message, "/director/turns"))
        })
        .map_err(native_err)?;
    records
        .into_iter()
        .map(|record| {
            let value = serde_json::to_value(record).map_err(err)?;
            let undone = value
                .get("undone")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let mut turn = canonical_turn(&value, false);
            // 磁盘记录不含用户输入与引用，统一成空值；状态由 `undone` 决定。
            turn["userPrompt"] = Value::String(String::new());
            turn["references"] = json!([]);
            turn["status"] = Value::String(if undone { "undone" } else { "applied" }.to_string());
            Ok(turn)
        })
        .collect()
}

#[tauri::command]
pub fn director_reject_turn(
    app: tauri::AppHandle,
    state: tauri::State<'_, DirectorState>,
    turn_id: String,
    reason: Option<String>,
) -> Result<Value, String> {
    let turn = {
        let mut turns = lock(&state.turns)?;
        let mut patch = json!({ "status": "rejected" });
        if let Some(reason) = reason.filter(|text| !text.trim().is_empty()) {
            patch["error"] = json!({ "code": "TURN_REJECTED", "message": reason });
        }
        merge_turn(&mut turns, &turn_id, patch, false)?
    };
    app.emit(TURN_EVENT, turn.clone()).map_err(err)?;
    Ok(turn)
}

/// Esc-stop：置停止标志 + `killpg` 掉当前进程组 + 停掉本地 CLI 回合。
#[tauri::command]
pub fn director_stop_turn(
    app: tauri::AppHandle,
    state: tauri::State<'_, DirectorState>,
    turn_id: String,
) -> Result<Value, String> {
    if let Some(flag) = lock(&state.stop_flag)?.as_ref() {
        flag.store(true, Ordering::SeqCst);
    }
    if let Some(pgid) = lock(&state.pgid_slot)?.take() {
        unsafe { libc::killpg(pgid, libc::SIGTERM) };
    }
    // 停止结果只作用于运行中的 CLI 子进程，事件载荷保持规范 `DirectorTurn`。
    let _cli_stopped = lock(&state.cli)?.stop_active();
    let turn = {
        let mut turns = lock(&state.turns)?;
        merge_turn(&mut turns, &turn_id, json!({ "status": "aborted" }), true)?
    };
    app.emit(TURN_EVENT, turn.clone()).map_err(err)?;
    Ok(turn)
}

/// Stage 2：通过已展示的提案，作为单个原子事务落盘。
#[tauri::command]
pub fn director_approve_turn(
    app: tauri::AppHandle,
    backend: tauri::State<'_, ManagedBackend>,
    state: tauri::State<'_, DirectorState>,
    turn_id: String,
) -> Result<Value, String> {
    let (proposal_hash, expected_rev, proposal) = {
        let turns = lock(&state.turns)?;
        let turn = turns
            .get(&turn_id)
            .ok_or_else(|| format!("unknown director turn: {turn_id}"))?;
        let proposal = turn_proposal(turn)?;
        let proposal_hash = turn_proposal_hash(turn, &proposal);
        let expected_rev = turn_expected_rev(turn)
            .ok_or_else(|| format!("director turn {turn_id} has no expected revision"))?;
        (proposal_hash, expected_rev, proposal)
    };
    let (result, project_id) = backend
        .with_session(|session| {
            approve_proposal(
                &session.service,
                &turn_id,
                &proposal_hash,
                expected_rev,
                &proposal,
            )
            .map(|result| (result, session.project_id.clone()))
            .map_err(|e| NativeError::new(&e.code, e.message, "/director/turn"))
        })
        .map_err(native_err)?;
    let mut patch = json!({ "status": "applied" });
    if let Some(revision) = result["revision"].as_u64() {
        patch["turnEndRevision"] = Value::from(revision);
    }
    let turn = {
        let mut turns = lock(&state.turns)?;
        merge_turn(&mut turns, &turn_id, patch, false)?
    };
    app.emit(TURN_EVENT, turn.clone()).map_err(err)?;
    app.emit(
        REVISION_EVENT,
        revision_event(&project_id, &result, "director-approve"),
    )
    .map_err(err)?;
    Ok(turn)
}

/// `TurnUndo`：还原已通过回合之前的精确状态（仅当前活跃会话）。
#[tauri::command]
pub fn director_undo_turn(
    app: tauri::AppHandle,
    backend: tauri::State<'_, ManagedBackend>,
    state: tauri::State<'_, DirectorState>,
    turn_id: String,
) -> Result<Value, String> {
    let (result, project_id) = backend
        .with_session(|session| {
            turn_undo(&session.service, Path::new(&session.root), &turn_id)
                .map(|result| (result, session.project_id.clone()))
                .map_err(|e| NativeError::new(&e.code, e.message, "/director/turn"))
        })
        .map_err(native_err)?;
    let turn = {
        let mut turns = lock(&state.turns)?;
        merge_turn(&mut turns, &turn_id, json!({ "status": "undone" }), true)?
    };
    app.emit(TURN_EVENT, turn.clone()).map_err(err)?;
    app.emit(
        REVISION_EVENT,
        revision_event(&project_id, &result, "director-undo"),
    )
    .map_err(err)?;
    Ok(turn)
}

/// Stage 1 工具执行器的薄桥接：OpenAi / CLI 两个 trait 都收敛到 `DirectorToolRouter`。
struct Stage1Exec {
    service: Arc<nle_bridge::Service>,
    turn_id: String,
}

impl crate::director_openai::Stage1ToolExecutor for Stage1Exec {
    fn execute_stage1(
        &self,
        turn_id: &str,
        tool_name: &str,
        args: Value,
    ) -> Result<Value, crate::director_secrets::TransportError> {
        nle_bridge::director::DirectorToolRouter::execute_stage1(
            &self.service,
            turn_id,
            tool_name,
            args,
        )
        .map_err(|e| crate::director_secrets::TransportError::new(e.code, e.message))
    }
}

impl crate::director_cli::Stage1ToolExecutor for Stage1Exec {
    fn execute_tool(
        &mut self,
        tool: &str,
        args: &Value,
    ) -> Result<Value, crate::director_secrets::TransportError> {
        let turn_id = self.turn_id.clone();
        crate::director_openai::Stage1ToolExecutor::execute_stage1(
            self,
            &turn_id,
            tool,
            args.clone(),
        )
    }
    fn accept_proposal(
        &mut self,
        _proposal: Value,
    ) -> Result<(), crate::director_secrets::TransportError> {
        Ok(())
    }
}

/// 回合序号：保证 `turn_id` 唯一（`pid` 区分进程，`seq` 区分进程内回合）。
static TURN_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[tauri::command]
pub fn director_start_turn(
    app: tauri::AppHandle,
    backend: tauri::State<'_, ManagedBackend>,
    state: tauri::State<'_, DirectorState>,
    input: Value,
) -> Result<Value, String> {
    let seq = TURN_SEQ.fetch_add(1, Ordering::Relaxed);
    let turn_id = format!("turn-{}-{seq}", std::process::id());
    let prompt = input
        .get("prompt")
        .or_else(|| input.get("userPrompt"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let references = input
        .get("references")
        .cloned()
        .unwrap_or_else(|| json!([]));
    // 传输层只吃一段文本，所以把引用格式化后并进提示词；回合计录仍保留原始输入。
    let user_prompt = format_user_prompt(&prompt, &references);
    let (service, turn_start_revision) = backend
        .with_session(|session| {
            let revision = session
                .service
                .project_snapshot(None)
                .ok()
                .and_then(|project| project["revision"].as_u64())
                .unwrap_or(0);
            Ok((Arc::clone(&session.service), revision))
        })
        .map_err(native_err)?;
    let turn = json!({
        "turnId": turn_id,
        "userPrompt": prompt,
        "references": references,
        "assistantText": "",
        "status": "streaming",
        "proposal": Value::Null,
        "turnStartRevision": turn_start_revision,
        "turnEndRevision": Value::Null,
        "changeSummary": Value::Null,
        "sessionExpired": false,
        "error": Value::Null,
        "events": [],
    });
    lock(&state.turns)?.insert(turn_id.clone(), turn.clone());
    let config = lock(&state.config)?.clone();
    // 每个回合一条独立停止标志，Esc-stop 只作用于当前回合。
    let cancelled = Arc::new(AtomicBool::new(false));
    *lock(&state.stop_flag)? = Some(Arc::clone(&cancelled));
    let app_handle = app.clone();
    let thread_turn_id = turn_id.clone();
    std::thread::spawn(move || {
        let state = tauri::Manager::state::<DirectorState>(&app_handle);
        // 传输层每产生一段增量就合并进回合记录并广播给前端。
        let emit = |patch: Value| {
            let updated = lock(&state.turns).ok().map(|mut turns| {
                let current = turns
                    .entry(thread_turn_id.clone())
                    .or_insert_with(|| json!({}));
                merge_json(current, &patch);
                let canonical = canonical_turn(current, true);
                *current = canonical.clone();
                canonical
            });
            if let Some(current) = updated {
                let _ = app_handle.emit(TURN_EVENT, &current);
            }
        };
        let mut exec = Stage1Exec {
            service,
            turn_id: thread_turn_id.clone(),
        };
        let outcome: Result<Value, TransportError> = match config.channel {
            DirectorChannel::OpenAi => {
                let secrets = SecretStore::new(state.app_data_dir.clone());
                let mut assistant_text = String::new();
                let mut proposed = false;
                let mut on_event = |event: DirectorStreamEvent| match event {
                    DirectorStreamEvent::TextDelta { delta } => {
                        assistant_text.push_str(&delta);
                        emit(json!({ "assistantText": assistant_text }));
                    }
                    DirectorStreamEvent::ToolCall { name, args } => {
                        emit(json!({ "lastToolCall": { "name": name, "args": args } }));
                    }
                    DirectorStreamEvent::ProposalReady { proposal } => {
                        proposed = true;
                        let mut patch = json!({ "proposal": proposal, "status": "proposal_ready" });
                        if let Some(summary) = proposal
                            .get("changeSummary")
                            .filter(|v| v.is_object())
                            .cloned()
                        {
                            patch["changeSummary"] = summary;
                        }
                        emit(patch);
                    }
                    DirectorStreamEvent::Error { code, message } => {
                        emit(
                            json!({ "status": "error", "error": { "code": code, "message": message } }),
                        );
                    }
                    DirectorStreamEvent::Aborted => emit(json!({ "status": "aborted" })),
                    DirectorStreamEvent::Done => {}
                };
                let request = crate::director_openai::TurnRequest {
                    config: &config,
                    secrets: &secrets,
                    executor: &exec as &dyn crate::director_openai::Stage1ToolExecutor,
                    turn_id: &thread_turn_id,
                    system_prompt: DIRECTOR_SYSTEM_PROMPT,
                    user_prompt: &user_prompt,
                    cancelled: Arc::clone(&cancelled),
                    pgid_slot: state.pgid_slot.clone(),
                };
                OpenAiCompatibleTransport::run_turn(request, &mut on_event).map(|()| {
                    if proposed {
                        json!({})
                    } else if cancelled.load(Ordering::Relaxed) {
                        json!({ "status": "aborted" })
                    } else {
                        json!({
                            "status": "error",
                            "error": {
                                "code": "DIRECTOR_TURN_NO_PROPOSAL",
                                "message": "director turn ended without a proposal",
                            },
                        })
                    }
                })
            }
            DirectorChannel::Cli => {
                // 超时取当前配置的 `timeout_ms`，并把这条传输发布到 `state.cli`，
                // 这样 `director_stop_turn` 的 `stop_active()` 仍能 killpg 到本回合。
                let cli = Arc::new(LocalCliTransport::with_timeout(Duration::from_millis(
                    config.timeout_ms,
                )));
                if let Ok(mut slot) = lock(&state.cli) {
                    *slot = Arc::clone(&cli);
                }
                cli.run_turn(&config.cli_agent, &user_prompt, &mut exec)
                    .map(|outcome| json!({ "proposal": outcome.proposal, "status": "proposal_ready" }))
            }
        };
        match outcome {
            Ok(patch) => emit(patch),
            Err(e) => emit(json!({
                "status": "error",
                "error": { "code": e.code, "message": e.message },
            })),
        }
    });
    Ok(turn)
}
