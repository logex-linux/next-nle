use crate::backend::{ManagedBackend, NativeError, Result};
use serde::Serialize;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupTarget {
    pub project_root: String,
    pub locator: String,
    #[serde(skip)]
    create_if_missing: bool,
}
fn text(value: OsString) -> Result<String> {
    value.into_string().map_err(|_| {
        NativeError::new(
            "VALIDATION_FAILED",
            "startup paths must be UTF-8",
            "/startup",
        )
    })
}
pub fn resolve(
    args: impl IntoIterator<Item = OsString>,
    env: impl Fn(&str) -> Option<OsString>,
    app_data: &Path,
) -> Result<StartupTarget> {
    let mut root = None;
    let mut locator = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let arg = text(arg)?;
        if arg.starts_with("-psn_") {
            continue;
        }
        let (flag, inline) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(f, v)| (f, Some(v)));
        let slot = match flag {
            "--project-root" => &mut root,
            "--project-locator" => &mut locator,
            _ => {
                return Err(NativeError::new(
                    "VALIDATION_FAILED",
                    "use --project-root and optional --project-locator",
                    "/startup/args",
                ))
            }
        };
        let value = match inline {
            Some(value) => value.to_owned(),
            None => args
                .next()
                .map(text)
                .transpose()?
                .filter(|value| !value.starts_with("--"))
                .ok_or_else(|| {
                    NativeError::new(
                        "VALIDATION_FAILED",
                        "startup option requires a value; use --option=value for leading --",
                        "/startup/args",
                    )
                })?,
        };
        if value.is_empty() || value.contains('\0') || slot.replace(value).is_some() {
            return Err(NativeError::new(
                "VALIDATION_FAILED",
                "empty or duplicate startup option",
                "/startup/args",
            ));
        }
    }
    let root = root.map(OsString::from).or_else(|| env("NLE_PROJECT_ROOT"));
    let root = match root {
        Some(root) => PathBuf::from(text(root)?),
        None => app_data.join("projects/default"),
    };
    let locator = locator
        .map(OsString::from)
        .or_else(|| env("NLE_PROJECT_LOCATOR"));
    let create_if_missing = locator.is_none();
    let locator = locator
        .map(text)
        .transpose()?
        .unwrap_or_else(|| "project.json".into());
    nle_core::normalize_locator(&locator)?;
    if !root
        .to_str()
        .is_some_and(|path| !path.is_empty() && !path.chars().any(char::is_control))
    {
        return Err(NativeError::new(
            "VALIDATION_FAILED",
            "project root must be a nonempty UTF-8 path without control characters",
            "/startup/projectRoot",
        ));
    }
    if create_if_missing {
        std::fs::create_dir_all(&root)?;
    }
    let root = nle_media::ProjectRoot::new(root)?;
    if !root.path().is_dir() {
        return Err(NativeError::new(
            "VALIDATION_FAILED",
            "project root must be a directory",
            "/startup/projectRoot",
        ));
    }
    if create_if_missing {
        root.output(&locator)?;
    } else {
        existing_project(&root, &locator)?;
    }
    Ok(StartupTarget {
        project_root: root
            .path()
            .to_str()
            .ok_or_else(|| {
                NativeError::new(
                    "VALIDATION_FAILED",
                    "project root must be UTF-8",
                    "/startup/projectRoot",
                )
            })?
            .into(),
        locator,
        create_if_missing,
    })
}

fn existing_project(root: &nle_media::ProjectRoot, locator: &str) -> Result<()> {
    let path = root.resolve(locator)?;
    if !path.is_file() {
        return Err(NativeError::new(
            "VALIDATION_FAILED",
            "startup locator must name a regular project file",
            "/startup/locator",
        ));
    }
    Ok(())
}

pub fn bootstrap(
    target: &StartupTarget,
    backend: &ManagedBackend,
    observer: Option<nle_bridge::exports::JobObserver>,
) -> Result<()> {
    let root = nle_media::ProjectRoot::new(&target.project_root)?;
    let output = root.path().join(&target.locator);
    if target.create_if_missing && !output.try_exists()? {
        let mut project: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../packages/contracts/fixtures/project.valid.json"
        ))?;
        for key in [
            "assets",
            "tracks",
            "semanticAnchors",
            "cueToSfx",
            "variants",
        ] {
            project[key] = serde_json::json!([]);
        }
        let hash = nle_media::digest(target.project_root.as_bytes());
        project["id"] = format!(
            "{}-{}-4{}-8{}-{}",
            &hash[..8],
            &hash[8..12],
            &hash[13..16],
            &hash[17..20],
            &hash[20..32]
        )
        .into();
        // New native projects declare the highest supported contract surface so
        // they can carry v1.2 members later. This never rewrites an existing
        // saved project: `existing_project` below only checks the file, so an
        // opened v1.1.0 document keeps its own `schemaVersion` untouched.
        project["schemaVersion"] = "1.2.0".into();
        project["name"] = "默认工程".into();
        let date = std::process::Command::new("/bin/date")
            .args(["-u", "+%Y-%m-%dT%H:%M:%SZ"])
            .output()?;
        if !date.status.success() {
            return Err(NativeError::new(
                "IO_ERROR",
                "cannot determine project creation time",
                "/startup",
            ));
        }
        let date = String::from_utf8(date.stdout)
            .map_err(|_| NativeError::new("IO_ERROR", "invalid UTC date", "/startup"))?;
        project["createdAt"] = date.trim().into();
        project["updatedAt"] = date.trim().into();
        nle_core::Editor::new(project.clone())?;
        publish_new(&output, &serde_json::to_vec_pretty(&project)?)?;
    }
    existing_project(&root, &target.locator)?;
    backend.activate(
        target.project_root.clone(),
        None,
        Some(target.locator.clone()),
        observer,
    )?;
    Ok(())
}

pub(crate) fn publish_new(output: &Path, bytes: &[u8]) -> Result<bool> {
    publish_with_temporary(output, bytes, || nle_media::temporary_sibling(output))
}

pub(crate) fn publish_with_temporary(
    output: &Path,
    bytes: &[u8],
    mut candidate: impl FnMut() -> nle_media::Result<PathBuf>,
) -> Result<bool> {
    use std::io::{ErrorKind, Write};
    for _ in 0..128 {
        let temporary = candidate()?;
        let mut file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        };
        let mut moved = false;
        let result: std::io::Result<bool> = (|| {
            file.write_all(bytes)?;
            file.sync_all()?;
            match rename_exclusive(&temporary, output) {
                Ok(()) => {
                    moved = true;
                    Ok(true)
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(false),
                Err(error)
                    if matches!(error.raw_os_error(), Some(libc::ENOTSUP | libc::EINVAL)) =>
                {
                    match std::fs::hard_link(&temporary, output) {
                        Ok(()) => Ok(true),
                        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(false),
                        Err(error) => Err(error),
                    }
                }
                Err(error) => Err(error),
            }
        })();
        let cleanup = if moved {
            Ok(())
        } else {
            std::fs::remove_file(&temporary)
        };
        let published = result?;
        cleanup?;
        return Ok(published);
    }
    Err(NativeError::new(
        "RESOURCE_LIMIT",
        "could not allocate a unique project staging file",
        "/startup",
    ))
}

fn rename_exclusive(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let from = std::ffi::CString::new(from.as_os_str().as_bytes())?;
    let to = std::ffi::CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both pointers remain valid, NUL-terminated C strings for the call.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

pub fn initialization_script(target: &StartupTarget, dev_origin: Option<&str>) -> Result<String> {
    let json = serde_json::to_string(target)?
        .replace('<', "\\u003c")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    let origin = serde_json::to_string(&dev_origin)?;
    Ok(format!("(() => {{ const dev = {origin}; if (!(dev === null ? location.protocol === 'tauri:' && location.host === 'localhost' : location.origin === dev)) return; Object.defineProperty(window, '__NLE_PROJECT__', {{value: Object.freeze({json})}}); Object.defineProperty(window, '__NLE_TITLEBAR__', {{value: 'overlay'}}); }})();"))
}
