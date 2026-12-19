//! Director BYOK secret storage and transport input validation.
//!
//! Adapted from OpenFilm (MIT License, Copyright (c) 2026 OpenFilm contributors);
//! see THIRD_PARTY_NOTICES.md. The system-keychain-with-atomic-0600-fallback
//! secret isolation concept follows OpenFilm's `apps/desktop/src/studio-secrets.mjs`.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

const KEYCHAIN_SERVICE: &str = "com.nextnle.director";
const KEYCHAIN_ACCOUNT: &str = "openai-byok";
const SECRETS_FILE: &str = "director-secrets.json";
const SECURITY_BIN: &str = "/usr/bin/security";
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransportError {
    pub code: String,
    pub message: String,
}

impl TransportError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for TransportError {}

pub fn validate_secret_or_url(value: &str, is_url: bool) -> Result<(), TransportError> {
    let code = if is_url {
        "DIRECTOR_URL_INVALID"
    } else {
        "DIRECTOR_SECRET_INVALID"
    };
    let label = if is_url { "URL" } else { "API key" };
    if is_url && value.is_empty() {
        return Err(TransportError::new(
            code,
            format!("{label} must not be empty"),
        ));
    }
    if let Some(ch) = value.chars().find(|&c| {
        matches!(c, '\r' | '\n' | '\0' | '"' | '\\') || (c as u32) < 0x20 || c as u32 == 0x7F
    }) {
        return Err(TransportError::new(
            code,
            format!("{label} contains forbidden character U+{:04X}", ch as u32),
        ));
    }
    if !is_url {
        return Ok(());
    }
    if value.chars().any(char::is_whitespace) {
        return Err(TransportError::new(code, "URL must not contain whitespace"));
    }
    let (scheme, rest) = value.split_once("://").ok_or_else(|| {
        TransportError::new(code, "URL must start with https:// or a loopback http://")
    })?;
    if scheme.eq_ignore_ascii_case("https") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        if authority.is_empty() {
            return Err(TransportError::new(code, "https:// URL requires a host"));
        }
        return Ok(());
    }
    if scheme.eq_ignore_ascii_case("http") {
        return validate_loopback_http(rest, code);
    }
    Err(TransportError::new(
        code,
        "URL must start with https:// or a loopback http://",
    ))
}

fn validate_loopback_http(rest: &str, code: &str) -> Result<(), TransportError> {
    let host_len = if rest.starts_with("[::1]") {
        5
    } else if rest.starts_with("127.0.0.1")
        || rest
            .as_bytes()
            .get(..9)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"localhost"))
    {
        9
    } else {
        return Err(TransportError::new(
            code,
            "http:// URL is only allowed for loopback hosts (127.0.0.1, localhost, [::1])",
        ));
    };
    let mut tail = &rest[host_len..];
    if let Some(port_rest) = tail.strip_prefix(':') {
        let digits = port_rest.bytes().take_while(u8::is_ascii_digit).count();
        let valid_port = digits > 0
            && digits <= 5
            && port_rest[..digits]
                .parse::<u32>()
                .is_ok_and(|port| (1..=65_535).contains(&port));
        if !valid_port {
            return Err(TransportError::new(code, "http:// URL has an invalid port"));
        }
        tail = &port_rest[digits..];
    }
    if tail.is_empty() || tail.starts_with('/') {
        Ok(())
    } else {
        Err(TransportError::new(
            code,
            "http:// URL must be a loopback host with optional port and /path",
        ))
    }
}

pub fn redact_secret(text: &str, secret: Option<&str>) -> String {
    match secret {
        Some(secret) if !secret.is_empty() => text.replace(secret, "[REDACTED]"),
        _ => text.to_owned(),
    }
}

#[derive(Debug, Clone)]
pub struct SecretStore {
    fallback_dir: PathBuf,
    /// 系统钥匙串可用时为 `true`；测试与降级场景置 `false`，只读写 0600 回退文件。
    pub use_keychain: bool,
}

impl SecretStore {
    pub fn new(fallback_dir: PathBuf) -> Self {
        Self {
            fallback_dir,
            use_keychain: true,
        }
    }

    fn fallback_path(&self) -> PathBuf {
        self.fallback_dir.join(SECRETS_FILE)
    }

    pub fn set_api_key(&self, key: &str) -> Result<(), TransportError> {
        validate_secret_or_url(key, false)?;
        if self.use_keychain {
            match keychain_set(key) {
                Ok(()) => {
                    let _ = fs::remove_file(self.fallback_path());
                    return Ok(());
                }
                Err(keychain_err) => {
                    return self.write_fallback(key).map_err(|fallback_err| {
                        TransportError::new(
                            fallback_err.code,
                            format!(
                                "Keychain unavailable ({}) and fallback failed: {}",
                                keychain_err.message, fallback_err.message
                            ),
                        )
                    });
                }
            }
        }
        self.write_fallback(key)
    }

    pub fn get_api_key(&self) -> Result<Option<String>, TransportError> {
        if self.use_keychain {
            if let Some(key) = keychain_get() {
                return Ok(Some(key));
            }
        }
        self.read_fallback()
    }

    pub fn delete_api_key(&self) -> Result<(), TransportError> {
        if self.use_keychain {
            let _ = keychain_delete();
        }
        match fs::remove_file(self.fallback_path()) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(io_store_error(&self.fallback_path(), err)),
        }
    }

    fn write_fallback(&self, key: &str) -> Result<(), TransportError> {
        fs::create_dir_all(&self.fallback_dir)
            .map_err(|err| io_store_error(&self.fallback_dir, err))?;
        let path = self.fallback_path();
        let body = serde_json::to_vec(&serde_json::json!({ "apiKey": key })).map_err(|err| {
            TransportError::new("DIRECTOR_SECRET_STORE_SERIALIZE", err.to_string())
        })?;
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = self
            .fallback_dir
            .join(format!(".{SECRETS_FILE}.{}.{seq}.tmp", std::process::id()));
        let write = || -> io::Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp)?;
            file.write_all(&body)?;
            file.sync_all()?;
            Ok(())
        };
        if let Err(err) = write() {
            let _ = fs::remove_file(&tmp);
            return Err(io_store_error(&tmp, err));
        }
        if let Err(err) = fs::rename(&tmp, &path) {
            let _ = fs::remove_file(&tmp);
            return Err(io_store_error(&path, err));
        }
        Ok(())
    }

    fn read_fallback(&self) -> Result<Option<String>, TransportError> {
        let path = self.fallback_path();
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(io_store_error(&path, err)),
        };
        let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|err| {
            TransportError::new(
                "DIRECTOR_SECRET_STORE_CORRUPT",
                format!("{}: {err}", path.display()),
            )
        })?;
        value
            .get("apiKey")
            .and_then(|v| v.as_str())
            .map(|key| Some(key.to_owned()))
            .ok_or_else(|| {
                TransportError::new(
                    "DIRECTOR_SECRET_STORE_CORRUPT",
                    format!("{}: missing apiKey", path.display()),
                )
            })
    }
}

fn io_store_error(path: &std::path::Path, err: io::Error) -> TransportError {
    TransportError::new(
        "DIRECTOR_SECRET_STORE_IO",
        format!("{}: {err}", path.display()),
    )
}

fn keychain_set(key: &str) -> Result<(), TransportError> {
    let mut child = Command::new(SECURITY_BIN)
        .arg("-i")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| {
            TransportError::new(
                "DIRECTOR_SECRET_KEYCHAIN",
                format!("cannot start security: {err}"),
            )
        })?;
    let input = format!(
        "add-generic-password -U -s {KEYCHAIN_SERVICE} -a {KEYCHAIN_ACCOUNT} -w \"{key}\"\n"
    );
    let write_result = match child.stdin.take() {
        Some(mut stdin) => stdin.write_all(input.as_bytes()),
        None => Err(io::Error::other("security stdin unavailable")),
    };
    let status = child.wait().map_err(|err| {
        TransportError::new(
            "DIRECTOR_SECRET_KEYCHAIN",
            format!("security did not exit: {err}"),
        )
    })?;
    write_result.map_err(|err| {
        TransportError::new(
            "DIRECTOR_SECRET_KEYCHAIN",
            format!("security stdin failed: {err}"),
        )
    })?;
    if status.success() {
        Ok(())
    } else {
        Err(TransportError::new(
            "DIRECTOR_SECRET_KEYCHAIN",
            "Keychain write failed",
        ))
    }
}

fn keychain_get() -> Option<String> {
    let output = Command::new(SECURITY_BIN)
        .args([
            "find-generic-password",
            "-s",
            KEYCHAIN_SERVICE,
            "-a",
            KEYCHAIN_ACCOUNT,
            "-w",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    Some(text.trim_end_matches(['\r', '\n']).to_owned())
}

fn keychain_delete() -> Result<(), TransportError> {
    let status = Command::new(SECURITY_BIN)
        .args([
            "delete-generic-password",
            "-s",
            KEYCHAIN_SERVICE,
            "-a",
            KEYCHAIN_ACCOUNT,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|err| {
            TransportError::new(
                "DIRECTOR_SECRET_KEYCHAIN",
                format!("cannot start security: {err}"),
            )
        })?;
    if status.success() {
        Ok(())
    } else {
        Err(TransportError::new(
            "DIRECTOR_SECRET_KEYCHAIN",
            "Keychain delete failed",
        ))
    }
}
