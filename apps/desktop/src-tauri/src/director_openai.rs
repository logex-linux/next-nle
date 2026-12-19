//! Channel 1 (`OpenAiCompatibleTransport`): OpenAI-compatible SSE turns for the AI Director.
//!
//! Security contract: `base_url`/`apiKey` are validated (`https://` or loopback `http://`, no
//! `\r`/`\n`/`\0`/`"`/`\`/control chars); the request body lands in a `0o600` temp file and the
//! curl config (`url`/`header`/`data-binary`) is piped through stdin so the API key never reaches
//! `argv`; curl owns its process group (`setpgid`) so Esc-stop can `killpg` and the turn always
//! reaps it with `wait()`; every surfaced error passes through `redact_secret()`.
//!
//! HTTP contract: curl carries `--fail-with-body` plus a trailing `__NLE_HTTP:%{http_code}`
//! status marker, so a 4xx/5xx response (401/403/429/500) returns `DIRECTOR_HTTP_ERROR` with a
//! bounded, redacted slice of the response body instead of looking like an empty assistant turn.

use crate::director_secrets::{redact_secret, validate_secret_or_url, SecretStore, TransportError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const CURL_BIN: &str = "/usr/bin/curl";
const MAX_TOOL_STEPS: usize = 6;
/// Status line curl appends to stdout via `-w` after the response body.
const HTTP_STATUS_MARKER: &str = "__NLE_HTTP:";
/// Upper bound for captured non-SSE response text (an error body must never grow unbounded).
const MAX_ERROR_BODY: usize = 2048;
/// Stage 1 allowlist advertised to the model: the only tools a turn may call.
const STAGE1_TOOLS: [&str; 4] = [
    "director.project.inspect",
    "director.audio.analyze_pauses",
    "director.plan.propose",
    "director.preview.render_keyframes",
];
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Stage 1 gate: executes/rejects one tool call and stages the final proposal.
pub trait Stage1ToolExecutor: Send + Sync {
    fn execute_stage1(
        &self,
        turn_id: &str,
        tool_name: &str,
        args: Value,
    ) -> Result<Value, TransportError>;
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DirectorChannel {
    OpenAi,
    Cli,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectorConfig {
    pub channel: DirectorChannel,
    pub base_url: String,
    pub model: String,
    pub cli_agent: String,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DirectorStreamEvent {
    TextDelta { delta: String },
    ToolCall { name: String, args: Value },
    ProposalReady { proposal: Value },
    Done,
    Error { code: String, message: String },
    Aborted,
}

pub struct OpenAiCompatibleTransport;

/// 一次 Director 回合的全部输入：通道配置、密钥存储、Stage 1 执行器、提示词，
/// 以及 Esc-stop 的两段控制（`cancelled` 标志和当前 `curl` 进程组槽位）。
pub struct TurnRequest<'a> {
    pub config: &'a DirectorConfig,
    pub secrets: &'a SecretStore,
    pub executor: &'a dyn Stage1ToolExecutor,
    pub turn_id: &'a str,
    pub system_prompt: &'a str,
    pub user_prompt: &'a str,
    pub cancelled: Arc<AtomicBool>,
    pub pgid_slot: Arc<Mutex<Option<i32>>>,
}

/// Caps the captured non-SSE response text so a hostile error page cannot grow unbounded.
fn push_bounded(buffer: &mut String, text: &str) {
    if buffer.len() >= MAX_ERROR_BODY {
        return;
    }
    if !buffer.is_empty() {
        buffer.push('\n');
    }
    let room = MAX_ERROR_BODY - buffer.len();
    let mut end = text.len().min(room);
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    buffer.push_str(&text[..end]);
}

/// One SSE step: assistant text, a staged tool call, or an Esc-stop.
enum Step {
    Aborted,
    Text,
    ToolCall {
        id: String,
        name: String,
        arguments: String,
    },
}

impl OpenAiCompatibleTransport {
    /// Streams one Director turn, running up to `MAX_TOOL_STEPS` Stage 1 tool steps.
    pub fn run_turn(
        request: TurnRequest<'_>,
        mut on_event: impl FnMut(DirectorStreamEvent),
    ) -> Result<(), TransportError> {
        let TurnRequest {
            config,
            secrets,
            executor,
            turn_id,
            system_prompt,
            user_prompt,
            cancelled,
            pgid_slot,
        } = request;
        validate_secret_or_url(&config.base_url, true)?;
        let api_key = secrets.get_api_key()?.ok_or_else(|| {
            TransportError::new(
                "DIRECTOR_SECRET_MISSING",
                "no API key stored for the Director",
            )
        })?;
        validate_secret_or_url(&api_key, false)?;
        let url = format!("{}/chat/completions", config.base_url.trim_end_matches('/'));
        let tools: Vec<Value> = STAGE1_TOOLS.iter()
            .map(|name| json!({ "type": "function", "function": { "name": name, "parameters": { "type": "object" } } }))
            .collect();
        let mut messages = vec![
            json!({ "role": "system", "content": system_prompt }),
            json!({ "role": "user", "content": user_prompt }),
        ];
        let outcome = (|| -> Result<(), TransportError> {
            for _ in 0..MAX_TOOL_STEPS {
                let body = json!({ "model": config.model, "stream": true, "messages": messages, "tools": tools });
                let step = step(
                    &url,
                    &api_key,
                    &body,
                    config.timeout_ms,
                    &cancelled,
                    &pgid_slot,
                    &mut on_event,
                )
                .map_err(|err| scrub(err, &api_key))?;
                match step {
                    Step::Aborted => {
                        on_event(DirectorStreamEvent::Aborted);
                        return Ok(());
                    }
                    Step::Text => {
                        on_event(DirectorStreamEvent::Done);
                        return Ok(());
                    }
                    Step::ToolCall {
                        id,
                        name,
                        arguments,
                    } => {
                        let args = serde_json::from_str(&arguments).unwrap_or(Value::Null);
                        on_event(DirectorStreamEvent::ToolCall {
                            name: name.clone(),
                            args: args.clone(),
                        });
                        let result = executor
                            .execute_stage1(turn_id, &name, args)
                            .map_err(|err| scrub(err, &api_key))?;
                        if result.get("proposalHash").is_some() {
                            on_event(DirectorStreamEvent::ProposalReady { proposal: result });
                            on_event(DirectorStreamEvent::Done);
                            return Ok(());
                        }
                        messages.push(json!({ "role": "assistant", "content": Value::Null, "tool_calls": [{
                            "id": id.clone(), "type": "function", "function": { "name": name, "arguments": arguments },
                        }] }));
                        messages.push(json!({ "role": "tool", "tool_call_id": id, "content": result.to_string() }));
                    }
                }
            }
            Err(TransportError::new("DIRECTOR_STAGE1_STEP_LIMIT", format!("turn {turn_id} exceeded {MAX_TOOL_STEPS} Stage 1 tool steps without a proposal")))
        })();
        if let Err(err) = &outcome {
            on_event(DirectorStreamEvent::Error {
                code: err.code.clone(),
                message: err.message.clone(),
            });
        }
        outcome
    }
}

fn scrub(err: TransportError, api_key: &str) -> TransportError {
    TransportError::new(
        redact_secret(&err.code, Some(api_key)),
        redact_secret(&err.message, Some(api_key)),
    )
}

/// Runs one `curl -sS -N -X POST -K -` step in its own process group, always reaping the child.
fn step(
    url: &str,
    api_key: &str,
    body: &Value,
    timeout_ms: u64,
    cancelled: &AtomicBool,
    pgid_slot: &Mutex<Option<i32>>,
    on_event: &mut impl FnMut(DirectorStreamEvent),
) -> Result<Step, TransportError> {
    let tmp = std::env::temp_dir().join(format!(
        "next-nle-director-{}-{}.json",
        std::process::id(),
        TMP_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let tmp_error = |err: &dyn std::fmt::Display| {
        TransportError::new("DIRECTOR_OPENAI_TMP", format!("{}: {err}", tmp.display()))
    };
    let bytes = serde_json::to_vec(body)
        .map_err(|err| TransportError::new("DIRECTOR_OPENAI_BODY", err.to_string()))?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut file| file.write_all(&bytes).and_then(|()| file.sync_all()))
        .map_err(|err| tmp_error(&err))?;
    let mut cmd = Command::new(CURL_BIN);
    cmd.args([
        "-sS",
        "-N",
        "-X",
        "POST",
        "--fail-with-body",
        "-w",
        "\n__NLE_HTTP:%{http_code}",
        "-K",
        "-",
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    unsafe {
        cmd.pre_exec(|| {
            libc::setpgid(0, 0);
            Ok(())
        })
    };
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) => {
            let _ = fs::remove_file(&tmp);
            return Err(TransportError::new(
                "DIRECTOR_OPENAI_SPAWN",
                format!("cannot start curl: {err}"),
            ));
        }
    };
    let pid = child.id() as i32;
    *pgid_slot.lock().unwrap_or_else(|err| err.into_inner()) = Some(pid);
    let outcome = pump(
        &mut child, &tmp, url, api_key, timeout_ms, cancelled, on_event,
    );
    if cancelled.load(Ordering::Relaxed) {
        unsafe { libc::killpg(pid, libc::SIGTERM) };
    }
    let status = child.wait();
    *pgid_slot.lock().unwrap_or_else(|err| err.into_inner()) = None;
    let _ = fs::remove_file(&tmp);
    let step = outcome?;
    if matches!(step, Step::Text) && !status.is_ok_and(|status| status.success()) {
        return Err(TransportError::new(
            "DIRECTOR_OPENAI_EXIT",
            "curl exited without a complete stream",
        ));
    }
    Ok(step)
}

/// Pipes the curl config through stdin and folds the `data: {...}` SSE stream into one step.
fn pump(
    child: &mut Child,
    tmp: &std::path::Path,
    url: &str,
    api_key: &str,
    timeout_ms: u64,
    cancelled: &AtomicBool,
    on_event: &mut impl FnMut(DirectorStreamEvent),
) -> Result<Step, TransportError> {
    let io_error = |what: &str, err: &dyn std::fmt::Display| {
        TransportError::new("DIRECTOR_OPENAI_IO", format!("{what}: {err}"))
    };
    let missing = || TransportError::new("DIRECTOR_OPENAI_IO", "piped stdio unavailable");
    let mut stdin = child.stdin.take().ok_or_else(missing)?;
    let config = format!(
        "url = \"{url}\"\nheader = \"Authorization: Bearer {api_key}\"\ndata-binary = \"@{}\"\nmax-time = {:.3}\n",
        tmp.display(),
        timeout_ms as f64 / 1000.0,
    );
    stdin
        .write_all(config.as_bytes())
        .and_then(|()| stdin.flush())
        .map_err(|err| io_error("curl config write failed", &err))?;
    drop(stdin);
    let stdout = child.stdout.take().ok_or_else(missing)?;
    let (mut id, mut name, mut arguments) = (String::new(), String::new(), String::new());
    let mut http_status: Option<u16> = None;
    let mut error_body = String::new();
    for line in BufReader::new(stdout).lines() {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(Step::Aborted);
        }
        let line = line.map_err(|err| io_error("curl stdout read failed", &err))?;
        if let Some(code) = line.strip_prefix(HTTP_STATUS_MARKER) {
            http_status = code.trim().parse::<u16>().ok();
            continue;
        }
        let Some(payload) = line.strip_prefix("data:") else {
            let text = line.trim();
            if !text.is_empty() {
                push_bounded(&mut error_body, text);
            }
            continue;
        };
        let payload = payload.trim();
        if payload == "[DONE]" {
            break;
        }
        let chunk: Value = serde_json::from_str(payload).map_err(|err| {
            TransportError::new(
                "DIRECTOR_OPENAI_PROTOCOL",
                format!("non-JSON SSE payload: {err}"),
            )
        })?;
        if let Some(message) = chunk.pointer("/error/message").and_then(Value::as_str) {
            return Err(TransportError::new(
                "DIRECTOR_OPENAI_ERROR",
                message.to_owned(),
            ));
        }
        let Some(delta) = chunk.pointer("/choices/0/delta") else {
            continue;
        };
        if let Some(text) = delta
            .get("content")
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
        {
            on_event(DirectorStreamEvent::TextDelta {
                delta: text.to_owned(),
            });
        }
        if let Some(call) = delta.pointer("/tool_calls/0") {
            if let Some(value) = call.get("id").and_then(Value::as_str) {
                id = value.to_owned();
            }
            if let Some(value) = call.pointer("/function/name").and_then(Value::as_str) {
                name.push_str(value);
            }
            if let Some(value) = call.pointer("/function/arguments").and_then(Value::as_str) {
                arguments.push_str(value);
            }
        }
    }
    if cancelled.load(Ordering::Relaxed) {
        return Ok(Step::Aborted);
    }
    if let Some(status) = http_status {
        if !(200..300).contains(&status) {
            return Err(TransportError::new(
                "DIRECTOR_HTTP_ERROR",
                redact_secret(
                    &format!("HTTP {status}: {}", error_body.trim()),
                    Some(api_key),
                ),
            ));
        }
    }
    if name.is_empty() {
        return Ok(Step::Text);
    }
    Ok(Step::ToolCall {
        id,
        name,
        arguments,
    })
}
