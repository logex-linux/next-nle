//! Integration tests for the AI Director transports and secret store.
//!
//! The modules are included by path so the tests exercise the exact source files that ship in
//! the binary crate, with an in-process `MockOpenAiServer` standing in for the OpenAI-compatible
//! endpoint (no network, no real keychain).
#[path = "../src/director_cli.rs"]
mod director_cli;
#[path = "../src/director_openai.rs"]
mod director_openai;
#[path = "../src/director_secrets.rs"]
mod director_secrets;

use director_cli::{
    LocalCliTransport, Stage1ToolExecutor as CliToolExecutor, TurnOutcome, ALLOWED_CLI_AGENTS,
};
use director_openai::{
    DirectorChannel, DirectorConfig, DirectorStreamEvent, OpenAiCompatibleTransport,
    Stage1ToolExecutor, TurnRequest,
};
use director_secrets::{redact_secret, validate_secret_or_url, SecretStore, TransportError};
use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const TEST_KEY: &str = "sk-director-test-123";

/// One in-process OpenAI-compatible endpoint: `replies.len()` sequential connections, each
/// answered with the next scripted SSE body (status line + headers included).
struct MockOpenAiServer {
    port: u16,
    requests: Arc<Mutex<Vec<String>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl MockOpenAiServer {
    fn start(replies: Vec<String>) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind mock server");
        let port = listener.local_addr().expect("addr").port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&requests);
        let thread = thread::spawn(move || {
            for reply in replies {
                let (mut stream, _) = listener.accept().expect("accept");
                let request = read_request(&mut stream);
                sink.lock().expect("requests").push(request);
                stream.write_all(reply.as_bytes()).expect("write reply");
                stream.flush().expect("flush reply");
                stream.shutdown(Shutdown::Both).ok();
            }
        });
        Self {
            port,
            requests,
            thread: Some(thread),
        }
    }

    fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.port)
    }

    /// Joins the server thread (all scripted replies consumed) and returns the raw requests.
    fn finish(mut self) -> Vec<String> {
        if let Some(thread) = self.thread.take() {
            thread.join().expect("mock server thread");
        }
        self.requests.lock().expect("requests").clone()
    }
}

/// Reads one HTTP/1.1 request: headers plus the full `Content-Length` body.
fn read_request(stream: &mut TcpStream) -> String {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let read = stream.read(&mut chunk).unwrap_or(0);
        if read == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..read]);
        let Some(head_end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&buf[..head_end]).to_ascii_lowercase();
        let content_length = head
            .lines()
            .find_map(|line| line.strip_prefix("content-length:"))
            .and_then(|value| value.trim().parse::<usize>().ok())
            .unwrap_or(0);
        if buf.len() >= head_end + 4 + content_length {
            break;
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

fn sse(chunks: &[Value]) -> String {
    let mut body = String::from(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
    );
    for chunk in chunks {
        body.push_str(&format!("data: {chunk}\n\n"));
    }
    body.push_str("data: [DONE]\n\n");
    body
}

struct Scratch(PathBuf);
impl Scratch {
    fn new(label: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "next-nle-director-{}-{label}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("scratch dir");
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn validate_secret_or_url_rejects_forbidden_input() {
    for bad in [
        "sk-abc\ndef",
        "sk-abc\r\n",
        "sk-\"quoted\"",
        "sk-back\\slash",
        "sk-control\u{1}char",
        "sk-del\u{7f}char",
    ] {
        let err = validate_secret_or_url(bad, false).expect_err(bad);
        assert_eq!(err.code, "DIRECTOR_SECRET_INVALID", "{bad:?}");
    }
    for bad in [
        "",
        "http://api.example.com/v1",
        "http://10.0.0.5:8080/v1",
        "ftp://example.com/v1",
        "https://",
        "http://127.0.0.1:0/v1",
        "http://127.0.0.1:99999/v1",
        "https://api.openai.com/v1\n",
        "https://api.openai.com/v1 path",
    ] {
        let err = validate_secret_or_url(bad, true).expect_err(bad);
        assert_eq!(err.code, "DIRECTOR_URL_INVALID", "{bad:?}");
    }
    for good in [
        "https://api.openai.com/v1",
        "http://127.0.0.1:8080/v1",
        "http://localhost:1234",
        "http://[::1]:9/v1/chat",
    ] {
        validate_secret_or_url(good, true).expect(good);
    }
    validate_secret_or_url(TEST_KEY, false).expect("plain api key");
}

#[test]
fn secret_store_fallback_only_roundtrip_and_redaction() {
    let scratch = Scratch::new("secrets");
    let mut store = SecretStore::new(scratch.0.clone());
    store.use_keychain = false;
    assert_eq!(store.get_api_key().expect("empty store"), None);

    store.set_api_key(TEST_KEY).expect("store api key");
    assert_eq!(
        store.get_api_key().expect("read key").as_deref(),
        Some(TEST_KEY)
    );
    let mode = fs::metadata(scratch.0.join("director-secrets.json"))
        .expect("fallback file")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "fallback secret file must stay owner-only");

    let rejected = store.set_api_key("sk-bad\nkey").expect_err("newline key");
    assert_eq!(rejected.code, "DIRECTOR_SECRET_INVALID");
    assert_eq!(
        store.get_api_key().expect("key unchanged").as_deref(),
        Some(TEST_KEY)
    );

    store.delete_api_key().expect("delete key");
    assert_eq!(store.get_api_key().expect("deleted store"), None);
    store.delete_api_key().expect("delete is idempotent");

    let leaked = format!("bearer {TEST_KEY} rejected");
    assert_eq!(
        redact_secret(&leaked, Some(TEST_KEY)),
        "bearer [REDACTED] rejected"
    );
    assert_eq!(redact_secret("untouched", Some("")), "untouched");
    assert_eq!(redact_secret("untouched", None), "untouched");
}

struct RecordingExecutor {
    calls: Mutex<Vec<(String, String, Value)>>,
}

impl Stage1ToolExecutor for RecordingExecutor {
    fn execute_stage1(
        &self,
        turn_id: &str,
        tool_name: &str,
        args: Value,
    ) -> Result<Value, TransportError> {
        self.calls
            .lock()
            .expect("calls")
            .push((turn_id.to_owned(), tool_name.to_owned(), args));
        Ok(json!({ "ok": true, "tool": tool_name }))
    }
}

#[test]
fn openai_transport_streams_sse_and_runs_stage1_tool_call() {
    let scratch = Scratch::new("openai");
    let mut store = SecretStore::new(scratch.0.clone());
    store.use_keychain = false;
    store.set_api_key(TEST_KEY).expect("store api key");
    let server = MockOpenAiServer::start(vec![
        sse(&[
            json!({ "choices": [{ "delta": { "content": "Inspecting the project." } }] }),
            json!({ "choices": [{ "delta": { "tool_calls": [{
                "index": 0,
                "id": "call_1",
                "function": {
                    "name": "director.project.inspect",
                    "arguments": "{\"scope\":\"timeline\"}",
                },
            }] } }] }),
        ]),
        sse(&[json!({ "choices": [{ "delta": { "content": "Proposal staged." } }] })]),
    ]);
    let config = DirectorConfig {
        channel: DirectorChannel::OpenAi,
        base_url: server.base_url(),
        model: "gpt-test".to_owned(),
        cli_agent: String::new(),
        timeout_ms: 5_000,
    };
    let executor = RecordingExecutor {
        calls: Mutex::new(Vec::new()),
    };
    let mut events = Vec::new();
    let request = TurnRequest {
        config: &config,
        secrets: &store,
        executor: &executor,
        turn_id: "turn-1",
        system_prompt: "system prompt",
        user_prompt: "user prompt",
        cancelled: Arc::new(AtomicBool::new(false)),
        pgid_slot: Arc::new(Mutex::new(None)),
    };
    OpenAiCompatibleTransport::run_turn(request, |event| events.push(event))
        .expect("turn completes");

    let deltas: Vec<&String> = events
        .iter()
        .filter_map(|event| match event {
            DirectorStreamEvent::TextDelta { delta } => Some(delta),
            _ => None,
        })
        .collect();
    assert_eq!(deltas, ["Inspecting the project.", "Proposal staged."]);
    assert!(
        events.iter().any(|event| matches!(
            event,
            DirectorStreamEvent::ToolCall { name, args }
                if name == "director.project.inspect" && *args == json!({ "scope": "timeline" })
        )),
        "the Stage 1 tool call must be surfaced: {events:?}"
    );
    assert!(
        matches!(events.last(), Some(DirectorStreamEvent::Done)),
        "{events:?}"
    );
    let calls = executor.calls.lock().expect("calls").clone();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        (calls[0].0.as_str(), calls[0].1.as_str()),
        ("turn-1", "director.project.inspect")
    );

    let requests = server.finish();
    assert_eq!(
        requests.len(),
        2,
        "a tool result must trigger a second step"
    );
    let first = requests[0].to_ascii_lowercase();
    assert!(
        first.contains(&format!(
            "authorization: bearer {}",
            TEST_KEY.to_ascii_lowercase()
        )),
        "the API key travels in the piped curl config header"
    );
    assert!(
        requests[1].contains("\"tool_call_id\":\"call_1\""),
        "the second step replays the tool result to the model"
    );
}

#[test]
fn openai_transport_surfaces_http_error_instead_of_empty_text() {
    let scratch = Scratch::new("openai-http-error");
    let mut store = SecretStore::new(scratch.0.clone());
    store.use_keychain = false;
    store.set_api_key(TEST_KEY).expect("store api key");
    let body = json!({
        "error": {
            "message": format!("Incorrect API key provided: {TEST_KEY}"),
            "type": "invalid_request_error",
        }
    })
    .to_string();
    let reply = format!(
        "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let server = MockOpenAiServer::start(vec![reply]);
    let config = DirectorConfig {
        channel: DirectorChannel::OpenAi,
        base_url: server.base_url(),
        model: "gpt-test".to_owned(),
        cli_agent: String::new(),
        timeout_ms: 5_000,
    };
    let executor = RecordingExecutor {
        calls: Mutex::new(Vec::new()),
    };
    let mut events = Vec::new();
    let request = TurnRequest {
        config: &config,
        secrets: &store,
        executor: &executor,
        turn_id: "turn-http-error",
        system_prompt: "system prompt",
        user_prompt: "user prompt",
        cancelled: Arc::new(AtomicBool::new(false)),
        pgid_slot: Arc::new(Mutex::new(None)),
    };
    let err = OpenAiCompatibleTransport::run_turn(request, |event| events.push(event))
        .expect_err("an HTTP 401 must not be reported as a completed turn");
    assert_eq!(err.code, "DIRECTOR_HTTP_ERROR");
    assert!(
        err.message.contains("HTTP 401"),
        "the status must be surfaced: {}",
        err.message
    );
    assert!(
        err.message.contains("Incorrect API key provided"),
        "the response body must be surfaced: {}",
        err.message
    );
    assert!(
        !err.message.contains(TEST_KEY),
        "the API key must be redacted: {}",
        err.message
    );
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, DirectorStreamEvent::Done)),
        "a failed HTTP response must not emit Done: {events:?}"
    );
    assert!(
        events.iter().any(|event| matches!(
            event,
            DirectorStreamEvent::Error { code, .. } if code == "DIRECTOR_HTTP_ERROR"
        )),
        "the failure must be surfaced as an Error event: {events:?}"
    );
    assert!(
        executor.calls.lock().expect("calls").is_empty(),
        "no Stage 1 tool may run after a failed HTTP response"
    );
    server.finish();
}

struct RejectingCliExecutor;
impl CliToolExecutor for RejectingCliExecutor {
    fn execute_tool(&mut self, tool: &str, _args: &Value) -> Result<Value, TransportError> {
        Err(TransportError::new(
            "TEST_UNEXPECTED_TOOL",
            format!("unexpected {tool}"),
        ))
    }
    fn accept_proposal(&mut self, _proposal: Value) -> Result<(), TransportError> {
        Err(TransportError::new(
            "TEST_UNEXPECTED_PROPOSAL",
            "no proposal expected",
        ))
    }
}

#[test]
fn local_cli_transport_rejects_non_allowlisted_agents() {
    let transport = LocalCliTransport::default();
    assert!(
        !transport.stop_active(),
        "no turn is active before spawning"
    );
    let timed = LocalCliTransport::with_timeout(Duration::from_secs(5));
    assert!(
        !timed.stop_active(),
        "a timed transport has no active turn before spawning"
    );
    let mut executor = RejectingCliExecutor;
    for agent in ["sh", "bash", "rm", "/bin/sh", "pi; rm -rf /", "", "PI"] {
        let err = transport
            .run_turn(agent, "prompt", &mut executor)
            .expect_err("non-allowlisted agent must not spawn");
        assert_eq!(err.code, "DIRECTOR_CLI_AGENT_NOT_ALLOWED", "{agent:?}");
    }
    assert_eq!(ALLOWED_CLI_AGENTS, ["pi", "codex", "claude"]);
}

#[test]
fn turn_outcome_carries_the_accepted_proposal() {
    let outcome = TurnOutcome {
        proposal: json!({ "proposalHash": "hash-1" }),
    };
    assert_eq!(outcome.proposal["proposalHash"], json!("hash-1"));
}
