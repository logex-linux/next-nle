//! Channel 2 (`LocalCliTransport`): local CLI agent turns for the AI Director.
//!
//! Security contract: allowlisted binaries only (`pi` / `codex` / `claude`), zero
//! shell, `env_clear()` + minimal env so secrets are never inherited, own process
//! group (`setpgid`) with `killpg` + `wait()` reaping on timeout or Esc-stop.

use crate::director_secrets::TransportError;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The only CLI agents a Director turn may spawn.
pub const ALLOWED_CLI_AGENTS: [&str; 3] = ["pi", "codex", "claude"];
const SANDBOX_PATH: &str = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(180);

/// Kill switch for an in-flight turn: signals the child's whole process group
/// and reaps the child so no zombie is left behind.
pub struct ActiveTurnHandle {
    pid: i32,
    child: Mutex<Child>,
}

impl ActiveTurnHandle {
    /// `SIGTERM` the process group, escalate to `SIGKILL` after a short grace, then `wait()`.
    pub fn stop(&self) -> Option<ExitStatus> {
        let mut child = self.child.lock().unwrap_or_else(|err| err.into_inner());
        if let Ok(Some(status)) = child.try_wait() {
            return Some(status);
        }
        unsafe { libc::killpg(self.pid, libc::SIGTERM) };
        for _ in 0..20 {
            if let Ok(Some(status)) = child.try_wait() {
                return Some(status);
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        unsafe { libc::killpg(self.pid, libc::SIGKILL) };
        child.wait().ok()
    }
}

/// Stage 1 gate: executes/rejects tool calls and stages the final proposal.
pub trait Stage1ToolExecutor {
    fn execute_tool(&mut self, tool: &str, args: &Value) -> Result<Value, TransportError>;
    fn accept_proposal(&mut self, proposal: Value) -> Result<(), TransportError>;
}

/// One finished CLI turn: the proposal JSON already validated by `Stage1ToolExecutor`.
#[derive(Debug, Clone)]
pub struct TurnOutcome {
    pub proposal: Value,
}

#[derive(Default)]
pub struct LocalCliTransport {
    timeout: Option<Duration>,
    active: Mutex<Option<Arc<ActiveTurnHandle>>>,
}

impl LocalCliTransport {
    pub fn with_timeout(timeout: Duration) -> Self {
        Self {
            timeout: Some(timeout),
            active: Mutex::new(None),
        }
    }

    /// Esc-stop hook: kills and reaps the running turn. `false` when nothing is active.
    pub fn stop_active(&self) -> bool {
        let slot = self
            .active
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .take();
        match slot {
            Some(handle) => {
                handle.stop();
                true
            }
            None => false,
        }
    }

    /// Runs one CLI turn: one prompt line in, JSON lines out (`tool_call` / `proposal`).
    pub fn run_turn(
        &self,
        agent: &str,
        prompt: &str,
        executor: &mut dyn Stage1ToolExecutor,
    ) -> Result<TurnOutcome, TransportError> {
        let program = resolve_program(agent)?;
        let timeout = self.timeout.unwrap_or(DEFAULT_TIMEOUT);
        let mut cmd = Command::new(&program);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .env_clear()
            .env("PATH", SANDBOX_PATH)
            .env(
                "HOME",
                std::env::var_os("HOME").unwrap_or_else(|| "/".into()),
            )
            .env("LANG", "en_US.UTF-8")
            .env("TERM", "dumb");
        let group_leader = || -> std::io::Result<()> {
            unsafe { libc::setpgid(0, 0) };
            Ok(())
        };
        unsafe { cmd.pre_exec(group_leader) };
        let mut child = cmd.spawn().map_err(|err| {
            TransportError::new(
                "DIRECTOR_CLI_SPAWN",
                format!("{}: {err}", program.display()),
            )
        })?;
        let missing = || TransportError::new("DIRECTOR_CLI_IO", "piped stdio unavailable");
        let mut stdin = child.stdin.take().ok_or_else(missing)?;
        let stdout = child.stdout.take().ok_or_else(missing)?;
        let handle = Arc::new(ActiveTurnHandle {
            pid: child.id() as i32,
            child: Mutex::new(child),
        });
        *self.active.lock().unwrap_or_else(|err| err.into_inner()) = Some(Arc::clone(&handle));
        let deadline = Instant::now() + timeout;
        let result = (|| -> Result<Value, TransportError> {
            write_line(&mut stdin, &json!({ "type": "prompt", "text": prompt }))?;
            let (tx, rx) = mpsc::channel::<std::io::Result<String>>();
            std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            });
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                match rx.recv_timeout(left) {
                    Ok(Ok(line)) if line.trim().is_empty() => {}
                    Ok(Ok(line)) => {
                        let msg: Value = serde_json::from_str(line.trim()).map_err(|err| {
                            TransportError::new(
                                "DIRECTOR_CLI_PROTOCOL",
                                format!("non-JSON output line: {err}"),
                            )
                        })?;
                        match msg.get("type").and_then(Value::as_str) {
                            Some("tool_call") => {
                                let tool =
                                    msg.get("tool").and_then(Value::as_str).unwrap_or_default();
                                let args = msg.get("args").cloned().unwrap_or(Value::Null);
                                let reply = match executor.execute_tool(tool, &args) {
                                    Ok(value) => {
                                        json!({ "type": "tool_result", "id": msg.get("id"), "ok": true, "result": value })
                                    }
                                    Err(err) => {
                                        json!({ "type": "tool_result", "id": msg.get("id"), "ok": false, "error": err })
                                    }
                                };
                                write_line(&mut stdin, &reply)?;
                            }
                            Some("proposal") => {
                                let proposal = msg.get("proposal").cloned().unwrap_or(Value::Null);
                                executor.accept_proposal(proposal.clone())?;
                                return Ok(proposal);
                            }
                            _ => {}
                        }
                    }
                    Ok(Err(err)) => {
                        return Err(TransportError::new(
                            "DIRECTOR_CLI_IO",
                            format!("stdout read failed: {err}"),
                        ))
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        return Err(TransportError::new(
                            "DIRECTOR_CLI_TIMEOUT",
                            format!("{agent} turn exceeded {}s", timeout.as_secs()),
                        ))
                    }
                    Err(RecvTimeoutError::Disconnected) => {
                        return Err(TransportError::new(
                            "DIRECTOR_CLI_NO_PROPOSAL",
                            format!("{agent} exited without a proposal"),
                        ))
                    }
                }
            }
        })();
        handle.stop();
        *self.active.lock().unwrap_or_else(|err| err.into_inner()) = None;
        result.map(|proposal| TurnOutcome { proposal })
    }
}

fn write_line(stdin: &mut impl Write, value: &Value) -> Result<(), TransportError> {
    let mut line = value.to_string();
    line.push('\n');
    stdin
        .write_all(line.as_bytes())
        .and_then(|()| stdin.flush())
        .map_err(|err| TransportError::new("DIRECTOR_CLI_IO", format!("stdin write failed: {err}")))
}

/// Allowlist check plus absolute-path resolution; never touches a shell.
fn resolve_program(agent: &str) -> Result<PathBuf, TransportError> {
    if !ALLOWED_CLI_AGENTS.contains(&agent) {
        return Err(TransportError::new(
            "DIRECTOR_CLI_AGENT_NOT_ALLOWED",
            format!("CLI agent {agent:?} is not one of pi/codex/claude"),
        ));
    }
    #[cfg(test)]
    if let Some(mock) = std::env::var_os("NEXT_NLE_DIRECTOR_CLI_MOCK") {
        return Ok(PathBuf::from(mock));
    }
    SANDBOX_PATH
        .split(':')
        .map(|dir| Path::new(dir).join(agent))
        .find(|candidate| candidate.is_file())
        .ok_or_else(|| {
            TransportError::new(
                "DIRECTOR_CLI_NOT_FOUND",
                format!("{agent} not found in PATH"),
            )
        })
}
