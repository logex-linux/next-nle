//! Read-only director preview helpers: audio pause analysis and ephemeral keyframes.
//!
//! Both functions are side-effect free with respect to the open project: nothing here
//! touches `Service`'s editor or `project.json`. Keyframes are rendered from an in-memory
//! `Editor` clone and written under `<root>/.nle-chat/previews/<turnId>/`.

use crate::director_store::{validate_turn_id, DirectorError, DirectorPreviewFrame};
use crate::Service;
use nle_core::Editor;
use serde_json::{json, Value};
use std::path::Path;

fn edit_error(err: nle_core::EditError) -> DirectorError {
    DirectorError::new(err.code, err.message)
}

fn media_error(err: nle_media::MediaError) -> DirectorError {
    DirectorError::new(err.code, err.message)
}

fn io_error(path: &Path, err: std::io::Error) -> DirectorError {
    DirectorError::new("DIRECTOR_PREVIEW_IO", format!("{}: {err}", path.display()))
}

/// Silence/beat measurement for one audio or footage asset.
///
/// `asset_id_or_path` is either a project asset id or a project-relative locator. An asset
/// record supplies the locator (and its recorded hash/duration when present); a bare
/// locator that no asset names is hashed and probed from disk. Every missing file, hash
/// mismatch or probe failure is reported as an error, never as an empty result.
pub fn analyze_pauses(service: &Service, asset_id_or_path: &str) -> Result<Value, DirectorError> {
    let project = service.project_snapshot(None).map_err(edit_error)?;
    let assets = project["assets"].as_array().cloned().unwrap_or_default();
    let asset = assets
        .iter()
        .find(|asset| asset["id"] == asset_id_or_path)
        .or_else(|| {
            assets
                .iter()
                .find(|asset| asset["relativePath"] == asset_id_or_path)
        });
    if let Some(asset) = asset {
        let kind = asset["kind"].as_str().unwrap_or_default();
        if !matches!(kind, "audio" | "footage") {
            return Err(DirectorError::new(
                "DIRECTOR_ASSET_UNSUPPORTED",
                format!("asset {asset_id_or_path} is {kind:?}, not audio or footage"),
            ));
        }
    }
    let locator = match asset {
        Some(asset) => asset["relativePath"].as_str().ok_or_else(|| {
            DirectorError::new(
                "DIRECTOR_ASSET_INVALID",
                format!("asset {asset_id_or_path} has no relativePath"),
            )
        })?,
        None => asset_id_or_path,
    };
    let engine = service.engine().map_err(media_error)?;
    let recorded = asset.map(|asset| {
        (
            asset["contentHash"].as_str().map(str::to_owned),
            asset["probe"]["durationMicros"].as_str().map(str::to_owned),
        )
    });
    let (hash, duration_micros) = match recorded {
        Some((Some(hash), Some(duration))) => (
            hash,
            nle_core::timeline::micros(&Value::from(duration)).map_err(edit_error)?,
        ),
        _ => {
            let path = service.root.resolve(locator).map_err(media_error)?;
            let probe = engine
                .ffmpeg
                .probe(&service.root, locator)
                .map_err(media_error)?;
            (
                nle_media::hash_file(&path).map_err(media_error)?,
                nle_core::timeline::micros(&probe["durationMicros"]).map_err(edit_error)?,
            )
        }
    };
    engine
        .analyze_audio(
            locator,
            &hash,
            duration_micros,
            &nle_media::analysis::AudioAnalysisConfig::default(),
        )
        .map_err(media_error)
}

/// Cached preview frames of `commands` applied to a throwaway copy of the live project.
///
/// `times_micros` is clamped to `1..=4` entries. The transaction runs in an in-memory
/// `Editor` only: a rejected command leaves no artifact and never advances the service
/// revision. Frames land at `.nle-chat/previews/<turnId>/k<idx>.png` and are returned in
/// request order; if any frame fails, the error is returned and no frames are listed.
pub fn render_keyframes_ephemeral(
    service: &Service,
    turn_id: &str,
    commands: &[Value],
    times_micros: &[i64],
) -> Result<Vec<DirectorPreviewFrame>, DirectorError> {
    validate_turn_id(turn_id)?;
    if times_micros.is_empty() {
        return Err(DirectorError::new(
            "DIRECTOR_PREVIEW_TIMES_INVALID",
            "at least one preview time is required",
        ));
    }
    let times = &times_micros[..times_micros.len().min(4)];
    let project = service.project_snapshot(None).map_err(edit_error)?;
    let mut editor = Editor::new(project.as_ref().clone()).map_err(edit_error)?;
    let command = json!({
        "commandId": crate::composite::uuid(&format!("director-preview:{turn_id}")),
        "expectedRevision": editor.revision(),
        "body": {"type":"transaction.apply","mode":"all_or_nothing","commands": commands}
    });
    editor.apply(command).map_err(edit_error)?;
    let engine = service.engine().map_err(media_error)?;
    let snapshot = engine
        .snapshot(editor.snapshot(), None)
        .map_err(media_error)?;
    let dir = format!(".nle-chat/previews/{turn_id}");
    std::fs::create_dir_all(service.root.path().join(&dir))
        .map_err(|err| io_error(&service.root.path().join(&dir), err))?;
    let mut frames = Vec::with_capacity(times.len());
    for (idx, &time_micros) in times.iter().enumerate() {
        let locator = format!("{dir}/k{idx}.png");
        let staged = format!("{dir}/k{idx}.{}.tmp.png", std::process::id());
        let frame = engine
            .render_frame(&snapshot, time_micros)
            .map_err(media_error)?;
        let temp_path = service.root.output(&staged).map_err(media_error)?;
        // `write_png` refuses an existing destination; a stale sibling temp is ours to clear.
        if temp_path.exists() {
            std::fs::remove_file(&temp_path).map_err(|err| io_error(&temp_path, err))?;
        }
        engine.write_png(&frame, &staged).map_err(media_error)?;
        let path = service.root.output(&locator).map_err(media_error)?;
        std::fs::rename(&temp_path, &path).map_err(|err| {
            let _ = std::fs::remove_file(&temp_path);
            io_error(&path, err)
        })?;
        frames.push(DirectorPreviewFrame {
            time_micros,
            path: locator,
        });
    }
    Ok(frames)
}
