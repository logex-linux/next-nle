//! Pure high-level compilers. Every result is one approved EditorCommand transaction.
use next_nle_contracts::ContractVersion;
use nle_core::{schema::Validator, timeline::micros, EditError, Result};
use serde_json::{json, Value};
use std::collections::BTreeSet;
fn bad(message: &str, path: &str) -> EditError {
    EditError::new("VALIDATION_FAILED", message, path)
}
pub(crate) fn uuid(seed: &str) -> String {
    let h = nle_media::digest(seed.as_bytes());
    format!(
        "{}-{}-4{}-8{}-{}",
        &h[..8],
        &h[8..12],
        &h[13..16],
        &h[17..20],
        &h[20..32]
    )
}
fn list<'a>(recipe: &'a Value, key: &str) -> Result<&'a Vec<Value>> {
    let list = recipe[key]
        .as_array()
        .ok_or_else(|| bad("recipe array required", key))?;
    if list.is_empty() || list.len() > 1000 {
        return Err(bad("recipe supports 1..1000 items", key));
    }
    Ok(list)
}
fn project_patch(operations: Vec<Value>) -> Value {
    json!({"type":"project.patch","patch":{"operations":operations}})
}
fn track(project: &Value, recipe: &Value, kind: &str, commands: &mut Vec<Value>) -> Result<String> {
    let id = recipe["trackId"]
        .as_str()
        .ok_or_else(|| bad("trackId required", "/recipe/trackId"))?;
    if let Some(t) = project["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == id)
    {
        if t["kind"] != kind {
            return Err(bad("recipe track kind mismatch", "/recipe/trackId"));
        }
    } else {
        let name = recipe["trackName"]
            .as_str()
            .filter(|n| !n.is_empty())
            .ok_or_else(|| bad("trackName required for new track", "/recipe/trackName"))?;
        commands.push(project_patch(vec![json!({"op":"add","path":"/tracks/-","value":{"id":id,"kind":kind,"name":name,"muted":false,"locked":false,"clips":[]}})]));
    }
    Ok(id.into())
}
pub fn compile(project: &Value, params: &Value, version: ContractVersion) -> Result<Value> {
    Validator::new(crate::catalog::composite_schema_for(version))?.validate(params)?;
    nle_core::timeline::validate_project(project)?;
    if params["expectedRevision"] != project["revision"] {
        return Err(EditError {
            code: "REVISION_CONFLICT".into(),
            message: "composite snapshot revision changed".into(),
            data: json!({"expectedRevision":params["expectedRevision"],"actualRevision":project["revision"],"commandId":params["commandId"]}),
            retryable: false,
        });
    }
    let recipe = &params["recipe"];
    let command_id = params["commandId"].as_str().unwrap();
    let mut commands = Vec::new();
    match recipe["type"].as_str().unwrap_or("") {
        "word_captions" => {
            let id = track(project, recipe, "subtitle", &mut commands)?;
            for (i, word) in list(recipe, "words")?.iter().enumerate() {
                let start = micros(&word["startMicros"])?;
                let end = micros(&word["endMicros"])?;
                if start < 0 || end <= start {
                    return Err(bad("word interval must be positive", "/words"));
                }
                let mut clip = json!({"type":"subtitle","id":uuid(&format!("{command_id}:word:{i}")),"name":word["text"],"startMicros":start.to_string(),"durationMicros":(end-start).to_string(),"text":word["text"],"language":recipe["language"]});
                if let Some(style) = recipe.get("styleRef") {
                    clip["styleRef"] = style.clone();
                }
                commands.push(json!({"type":"timeline.insert_clip","trackId":id,"clip":clip}));
            }
        }
        "arrange_beats" => {
            let ids = list(recipe, "clipIds")?;
            let beats = list(recipe, "beatsMicros")?
                .iter()
                .map(micros)
                .collect::<Result<Vec<_>>>()?;
            if beats.len() != ids.len() + 1
                || beats[0] < 0
                || beats.windows(2).any(|w| w[1] <= w[0])
            {
                return Err(bad(
                    "beats must be increasing and bound each clip",
                    "/beatsMicros",
                ));
            }
            let mut ops = Vec::new();
            for (i, id) in ids.iter().enumerate() {
                let position = project["tracks"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .enumerate()
                    .find_map(|(ti, t)| {
                        t["clips"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .position(|c| c["id"] == *id)
                            .map(|ci| (ti, ci))
                    })
                    .ok_or_else(|| bad("beat clip missing", "/clipIds"))?;
                ops.push(json!({"op":"replace","path":format!("/tracks/{}/clips/{}/startMicros",position.0,position.1),"value":beats[i].to_string()}));
                ops.push(json!({"op":"replace","path":format!("/tracks/{}/clips/{}/durationMicros",position.0,position.1),"value":(beats[i+1]-beats[i]).to_string()}));
            }
            commands.push(project_patch(ops));
        }
        "instantiate_mg" => {
            let id = track(project, recipe, "mg", &mut commands)?;
            let mut previous = None;
            for (i, entry) in list(recipe, "shots")?.iter().enumerate() {
                let shot = crate::service::library()["shots"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|s| s["shotId"] == entry["shotId"])
                    .ok_or_else(|| bad("shot must exist in approved library", "/shotId"))?;
                Validator::new(shot["propsSchema"].clone())?.validate(&entry["props"])?;
                let handoff = Validator::new(shot["handoffSchema"].clone())?;
                handoff.validate(&entry["handoffIn"])?;
                handoff.validate(&entry["handoffOut"])?;
                if previous
                    .as_ref()
                    .is_some_and(|out| out != &entry["handoffIn"])
                {
                    return Err(EditError::new(
                        "TRANSACTION_CONFLICT",
                        "causal shots must carry previous handoffOut into handoffIn",
                        "/handoffIn",
                    ));
                }
                previous = Some(entry["handoffOut"].clone());
                let mut clip = json!({"type":"mg","id":uuid(&format!("{command_id}:shot:{i}")),"name":shot["title"],"startMicros":entry["startMicros"],"durationMicros":entry["durationMicros"],"shotId":entry["shotId"],"seed":entry["seed"],"props":entry["props"],"handoff":entry["handoffIn"],"handoffIn":entry["handoffIn"],"handoffOut":entry["handoffOut"]});
                for field in ["anchorRefs", "linkGroupId"] {
                    if let Some(value) = entry.get(field) {
                        clip[field] = value.clone();
                    }
                }
                commands.push(json!({"type":"timeline.insert_clip","trackId":id,"clip":clip}));
            }
        }
        "cut_pauses" => commands.push(cut_pauses(project, recipe, command_id)?),
        "hybrid_aroll_package" => hybrid_aroll(project, recipe, command_id, &mut commands)?,
        _ => {
            return Err(EditError::new(
                "UNSUPPORTED",
                "unknown composite recipe",
                "/recipe/type",
            ))
        }
    }
    let command = json!({"commandId":params["commandId"],"expectedRevision":params["expectedRevision"],"body":{"type":"transaction.apply","mode":"all_or_nothing","commands":commands}});
    nle_core::schema::contract(nle_core::schema::Contract::Command)
        .definition("EditorCommand", &command)?;
    let mut check = nle_core::Editor::new(project.clone())?;
    check.apply(command.clone())?;
    Ok(command)
}
fn truncate(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

fn positive_rect(value: &Value) -> bool {
    let (x, y, width, height) = (
        value["x"].as_f64(),
        value["y"].as_f64(),
        value["width"].as_f64(),
        value["height"].as_f64(),
    );
    match (x, y, width, height) {
        (Some(x), Some(y), Some(width), Some(height)) => {
            x >= 0.0
                && y >= 0.0
                && width > 0.0
                && height > 0.0
                && x + width <= 1.0 + 1e-9
                && y + height <= 1.0 + 1e-9
        }
        _ => false,
    }
}

/// Canvas safe rect as `(x, y, width, height)` in normalised canvas coordinates. Fails closed
/// (`None`) unless the canvas exists and its insets form a usable safe area: a negative inset on
/// any side would push the safe rect outside the canvas and insets summing to >= 1 leave no
/// interior, so neither may ever be used as a clamping target.
fn canvas_safe_rect(project: &Value, canvas_id: &str) -> Option<(f64, f64, f64, f64)> {
    let canvas = project["canvases"]
        .as_array()?
        .iter()
        .find(|canvas| canvas["id"] == json!(canvas_id))?;
    let inset = |key: &str| canvas["safeArea"][key].as_f64();
    let (left, right, top, bottom) = (
        inset("left")?,
        inset("right")?,
        inset("top")?,
        inset("bottom")?,
    );
    let usable_inset = |value: f64| (0.0..1.0).contains(&value);
    if !(usable_inset(left) && usable_inset(right) && usable_inset(top) && usable_inset(bottom))
        || left + right >= 1.0
        || top + bottom >= 1.0
    {
        return None;
    }
    Some((left, top, 1.0 - left - right, 1.0 - top - bottom))
}

/// Clamp a normalised subject box into the canvas safe rect. A box that already fits keeps its
/// exact coordinates, one that pokes out is shifted first and only shrinks when it is larger than
/// the safe rect itself, and it then shrinks by one shared scale factor so the subject box keeps
/// its shape. Fails closed (`None`) on a degenerate box or safe rect instead of inventing a box
/// that was never certified to sit inside the safe area.
fn clamp_rect_to_safe(bbox: &Value, safe: (f64, f64, f64, f64)) -> Option<Value> {
    let (x, y, width, height) = (
        bbox["x"].as_f64()?,
        bbox["y"].as_f64()?,
        bbox["width"].as_f64()?,
        bbox["height"].as_f64()?,
    );
    let (safe_x, safe_y, safe_width, safe_height) = safe;
    if [x, y, width, height, safe_x, safe_y, safe_width, safe_height]
        .iter()
        .any(|value| !value.is_finite())
        || width <= 0.0
        || height <= 0.0
        || safe_width <= 0.0
        || safe_height <= 0.0
    {
        return None;
    }
    // One shared factor keeps the box aspect ratio; `1.0` leaves a box that already fits intact.
    let scale = (safe_width / width).min(safe_height / height).min(1.0);
    let width = width * scale;
    let height = height * scale;
    let max_x = (safe_x + safe_width - width).max(safe_x);
    let max_y = (safe_y + safe_height - height).max(safe_y);
    let x = x.clamp(safe_x, max_x);
    let y = y.clamp(safe_y, max_y);
    Some(json!({"x": x, "y": y, "width": width, "height": height}))
}

fn set_prop(props: &mut Value, schema: &Value, key: &str, value: Value) {
    if schema["properties"].get(key).is_some() {
        props[key] = value;
    }
}

fn library_shot(shot_id: &str) -> Result<&'static Value> {
    crate::service::library()["shots"]
        .as_array()
        .and_then(|shots| shots.iter().find(|shot| shot["shotId"] == shot_id))
        .ok_or_else(|| bad("shot must exist in approved library", "/recipe/type"))
}

fn tracked_props(
    project: &Value,
    selected_run: &str,
    selected_canvas: &str,
    aroll_start: i64,
    clip_duration: i64,
) -> Result<Vec<Value>> {
    let mut samples = Vec::new();
    let mut previous_end: Option<i64> = None;
    let mut previous_micros: Option<i64> = None;
    let anchors = project["semanticAnchors"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let runs = project["perceptionRuns"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut ordered = anchors.to_vec();
    ordered.sort_by_key(|anchor| {
        (
            micros(&anchor["startMicros"]).unwrap_or(i64::MAX),
            micros(&anchor["endMicros"]).unwrap_or(i64::MAX),
        )
    });
    for anchor in ordered {
        if anchor["kind"] != "subject"
            || anchor["review"]["status"] != "approved"
            || !anchor["review"]["actor"]
                .as_str()
                .is_some_and(|actor| !actor.trim().is_empty())
        {
            continue;
        }
        let run_id = anchor["source"]["runId"].as_str().unwrap_or_default();
        if run_id != selected_run {
            continue;
        }
        let Some(run) = runs.iter().find(|run| run["id"] == run_id) else {
            continue;
        };
        if run["canvasId"].as_str() != Some(selected_canvas) {
            continue;
        }
        let (Ok(start), Ok(end)) = (micros(&anchor["startMicros"]), micros(&anchor["endMicros"]))
        else {
            continue;
        };
        let clip_end = aroll_start + clip_duration;
        if end <= start
            || start >= clip_end
            || end <= aroll_start
            || !positive_rect(&anchor["bbox"])
        {
            continue;
        }
        let Some(confidence) = anchor["confidence"]
            .as_f64()
            .filter(|value| (0.0..=1.0).contains(value))
        else {
            continue;
        };
        let local = start.max(aroll_start) - aroll_start;
        if local > clip_duration || previous_micros.is_some_and(|previous| previous >= local) {
            continue;
        }
        let mut sample = json!({
            "micros": local.to_string(),
            "bbox": anchor["bbox"],
            "confidence": confidence,
        });
        if previous_end.is_some_and(|previous| start > previous) {
            sample["breakBefore"] = json!(true);
        }
        previous_micros = Some(local);
        previous_end = Some(end);
        samples.push(sample);
    }
    Ok(samples)
}

/// Per-canvas layout entry for one clip window: the approved anchor bbox of one canvas plus
/// the deterministic clip-local tracking samples of that canvas' own run. Anchors are only
/// accepted when they are approved, sourced subject evidence of a run bound to `canvas_id`
/// and the project, and only those intersecting the clip window produce samples.
fn canvas_tracking_props(
    project: &Value,
    run_id: &str,
    canvas_id: &str,
    clip_start: i64,
    clip_duration: i64,
    anchor_bbox: &Value,
) -> Result<Value> {
    // Every per-canvas box is clamped into that canvas' own safe area (the 9:16 safe area is
    // much tighter than 16:9), so the two variants never reuse an unsafe subject box. An
    // unusable safe area or box fails closed instead of emitting an uncertified layout.
    let safe = canvas_safe_rect(project, canvas_id).ok_or_else(|| {
        bad(
            "canvas safe area must be usable for a per-canvas layout",
            "/recipe/approvedAnchors",
        )
    })?;
    let clamp = |bbox: &Value| -> Result<Value> {
        clamp_rect_to_safe(bbox, safe).ok_or_else(|| {
            bad(
                "subject box must clamp into the canvas safe area",
                "/recipe/approvedAnchors",
            )
        })
    };
    let anchor_bbox = clamp(anchor_bbox)?;
    let entry_without_tracking = || json!({ "target": anchor_bbox });
    let clip_end = clip_start
        .checked_add(clip_duration)
        .ok_or_else(|| bad("clip window overflow", "/recipe/startMicros"))?;
    let runs = project["perceptionRuns"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let Some(run) = runs.iter().find(|run| run["id"] == json!(run_id)) else {
        return Ok(entry_without_tracking());
    };
    if run["projectId"] != project["id"] || run["canvasId"].as_str() != Some(canvas_id) {
        return Ok(entry_without_tracking());
    }
    let mut samples = Vec::new();
    let mut previous_end: Option<i64> = None;
    let mut previous_micros: Option<i64> = None;
    let anchors = project["semanticAnchors"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut ordered = anchors.to_vec();
    ordered.sort_by_key(|anchor| {
        (
            micros(&anchor["startMicros"]).unwrap_or(i64::MAX),
            micros(&anchor["endMicros"]).unwrap_or(i64::MAX),
        )
    });
    for anchor in ordered {
        if anchor["kind"] != "subject"
            || anchor["review"]["status"] != "approved"
            || !anchor["review"]["actor"]
                .as_str()
                .is_some_and(|actor| !actor.trim().is_empty())
        {
            continue;
        }
        // Only sourced anchors of this canvas' approved run may drive the layout.
        if anchor["source"]["runId"].as_str() != Some(run_id)
            || anchor["source"]["observationId"].as_str().is_none()
        {
            continue;
        }
        let (Ok(start), Ok(end)) = (micros(&anchor["startMicros"]), micros(&anchor["endMicros"]))
        else {
            continue;
        };
        if end <= start || end <= clip_start || start >= clip_end || !positive_rect(&anchor["bbox"])
        {
            continue;
        }
        let Some(confidence) = anchor["confidence"]
            .as_f64()
            .filter(|value| (0.0..=1.0).contains(value))
        else {
            continue;
        };
        let local = start.max(clip_start) - clip_start;
        if local > clip_duration || previous_micros.is_some_and(|previous| previous >= local) {
            continue;
        }
        let clamped = clamp(&anchor["bbox"])?;
        let mut sample = json!({
            "micros": local.to_string(),
            "bbox": clamped,
            "confidence": confidence,
        });
        if previous_end.is_some_and(|previous| start > previous) {
            sample["breakBefore"] = json!(true);
        }
        previous_micros = Some(local);
        previous_end = Some(end);
        samples.push(sample);
    }
    if samples.is_empty() {
        return Ok(entry_without_tracking());
    }
    Ok(json!({
        "target": anchor_bbox,
        "tracking": {
            "clipStartMicros": clip_start.to_string(),
            "samples": samples,
            "fallback": "static"
        }
    }))
}

/// `canvasLayout` JSON for one clip window: one entry per hybrid canvas, keyed by aspect ratio
/// so the 16:9 and 9:16 variants never share a subject box or tracking sequence.
fn canvas_layout(
    project: &Value,
    evidence: &[(String, Value)],
    horizontal_id: &str,
    vertical_id: &str,
    clip_start: i64,
    clip_duration: i64,
) -> Result<Value> {
    let mut layout = serde_json::Map::new();
    for (canvas_id, anchor) in evidence {
        let ratio = if canvas_id == horizontal_id {
            "16:9"
        } else if canvas_id == vertical_id {
            "9:16"
        } else {
            continue;
        };
        let run_id = anchor["source"]["runId"].as_str().unwrap_or_default();
        layout.insert(
            ratio.to_owned(),
            canvas_tracking_props(
                project,
                run_id,
                canvas_id,
                clip_start,
                clip_duration,
                &anchor["bbox"],
            )?,
        );
    }
    Ok(Value::Object(layout))
}

fn approved_evidence(
    project: &Value,
    anchor_id: &str,
    canvas_id: &str,
    window_start: i64,
    window_end: i64,
) -> Result<Value> {
    let not_approved = || {
        EditError::new(
            "ANCHOR_NOT_APPROVED",
            "approvedAnchors must name approved, sourced, plate-domain semantic subject anchors",
            "/recipe/approvedAnchors",
        )
    };
    let anchor = project["semanticAnchors"]
        .as_array()
        .and_then(|anchors| anchors.iter().find(|anchor| anchor["id"] == anchor_id))
        .cloned()
        .ok_or_else(not_approved)?;
    if anchor["kind"] != "subject"
        || anchor["review"]["status"] != "approved"
        || !anchor["review"]["actor"]
            .as_str()
            .is_some_and(|actor| !actor.trim().is_empty())
    {
        return Err(not_approved());
    }
    let (Some(run_id), Some(observation_id)) = (
        anchor["source"]["runId"].as_str(),
        anchor["source"]["observationId"].as_str(),
    ) else {
        return Err(not_approved());
    };
    let run = project["perceptionRuns"]
        .as_array()
        .and_then(|runs| runs.iter().find(|run| run["id"] == run_id))
        .cloned()
        .ok_or_else(not_approved)?;
    if run["projectId"] != project["id"]
        || run["canvasId"].as_str() != Some(canvas_id)
        || run["selection"]["kind"] != "base"
    {
        return Err(not_approved());
    }
    if run["evidenceDomain"].as_str() != Some("plate") {
        return Err(EditError::new(
            "ANCHOR_EVIDENCE_NOT_PLATE",
            "approved anchors must come from a plate-domain run",
            "/recipe/approvedAnchors",
        ));
    }
    let observation = run["observations"]
        .as_array()
        .and_then(|observations| {
            observations
                .iter()
                .find(|observation| observation["observationId"] == observation_id)
        })
        .cloned()
        .ok_or_else(not_approved)?;
    if observation["classification"] != "semantic" || !positive_rect(&observation["bbox"]) {
        return Err(not_approved());
    }
    if !positive_rect(&anchor["bbox"]) {
        return Err(not_approved());
    }
    let (Ok(anchor_start), Ok(anchor_end)) =
        (micros(&anchor["startMicros"]), micros(&anchor["endMicros"]))
    else {
        return Err(not_approved());
    };
    let (Ok(observation_start), Ok(observation_end)) = (
        micros(&observation["startMicros"]),
        micros(&observation["endMicros"]),
    ) else {
        return Err(not_approved());
    };
    if anchor_end <= anchor_start
        || observation_end <= observation_start
        || anchor_end <= window_start
        || anchor_start >= window_end
        || observation_end <= window_start
        || observation_start >= window_end
    {
        return Err(not_approved());
    }
    Ok(anchor)
}

fn hybrid_track(
    project: &Value,
    commands: &mut Vec<Value>,
    package_id: &str,
    role: &str,
    name: &str,
) -> Result<String> {
    let id = uuid(&format!("{package_id}:track:{role}"));
    if let Some(track) = project["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|track| track["id"] == json!(id))
    {
        if track["kind"] != "mg" {
            return Err(EditError::new(
                "TRANSACTION_CONFLICT",
                "a managed hybrid track id is already used by another track kind",
                "/tracks",
            ));
        }
    } else {
        commands.push(project_patch(vec![json!({
            "op":"add",
            "path":"/tracks/-",
            "value":{"id":id,"kind":"mg","name":name,"muted":false,"locked":false,"clips":[]}
        })]));
    }
    Ok(id)
}

fn emit_managed_clip(
    project: &Value,
    commands: &mut Vec<Value>,
    track_id: &str,
    clip: &Value,
) -> Result<()> {
    let id = clip["id"].as_str().unwrap();
    let existing = project["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|track| track["clips"].as_array().unwrap())
        .find(|existing| existing["id"] == json!(id));
    match existing {
        Some(existing) => {
            if existing["type"] != "mg" {
                return Err(EditError::new(
                    "TRANSACTION_CONFLICT",
                    "a managed hybrid clip id is already used by another clip type",
                    "/tracks",
                ));
            }
            for field in [
                "name",
                "startMicros",
                "durationMicros",
                "shotId",
                "seed",
                "props",
                "handoff",
                "handoffIn",
                "handoffOut",
                "depthLayer",
                "webScene",
            ] {
                if let Some(value) = clip.get(field) {
                    commands.push(json!({
                        "type":"timeline.update_clip",
                        "clipId":id,
                        "patch":{"op":"add","path":format!("/{field}"),"value":value}
                    }));
                }
            }
        }
        None => commands.push(json!({
            "type":"timeline.insert_clip",
            "trackId":track_id,
            "clip":clip
        })),
    }
    Ok(())
}

fn hybrid_aroll(
    project: &Value,
    recipe: &Value,
    _command_id: &str,
    commands: &mut Vec<Value>,
) -> Result<()> {
    let start = micros(&recipe["startMicros"])?;
    let duration = micros(&recipe["durationMicros"])?;
    if start < 0 || duration <= 0 || duration > 300_000_000 {
        return Err(bad(
            "hybrid window must be positive and at most 300s",
            "/recipe/durationMicros",
        ));
    }
    let end = start
        .checked_add(duration)
        .ok_or_else(|| bad("hybrid window overflow", "/recipe/durationMicros"))?;
    let canvases = project["canvases"].as_array().unwrap();
    let find_canvas = |ratio: &str| -> Result<&Value> {
        let matches: Vec<_> = canvases
            .iter()
            .filter(|canvas| canvas["aspectRatio"] == ratio)
            .collect();
        if matches.len() != 1 {
            return Err(EditError::new(
                "CANVAS_NOT_FOUND",
                "hybrid packages require exactly one 16:9 and one 9:16 canvas",
                "/canvases",
            ));
        }
        Ok(matches[0])
    };
    let horizontal = find_canvas("16:9")?;
    let vertical = find_canvas("9:16")?;
    let horizontal_id = horizontal["id"].as_str().unwrap();
    let vertical_id = vertical["id"].as_str().unwrap();

    let package_id = recipe["packageId"].as_str().unwrap();
    let entries = recipe["approvedAnchors"].as_array().unwrap();
    let mut covered = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut evidence = Vec::new();
    for entry in entries {
        let canvas_id = entry["canvasId"].as_str().unwrap();
        if canvas_id != horizontal_id && canvas_id != vertical_id {
            return Err(bad(
                "approvedAnchors may only target the 16:9 and 9:16 canvases",
                "/recipe/approvedAnchors",
            ));
        }
        let anchor_id = entry["anchorId"].as_str().unwrap();
        if !seen.insert(canvas_id.to_owned()) {
            return Err(bad(
                "approvedAnchors must not repeat a canvasId",
                "/recipe/approvedAnchors",
            ));
        }
        let anchor = approved_evidence(project, anchor_id, canvas_id, start, end)?;
        covered.insert(canvas_id.to_owned());
        evidence.push((canvas_id.to_owned(), anchor));
    }
    if !covered.contains(horizontal_id) || !covered.contains(vertical_id) {
        return Err(EditError::new(
            "ANCHOR_NOT_APPROVED",
            "approvedAnchors must cover both the 16:9 and 9:16 canvases",
            "/recipe/approvedAnchors",
        ));
    }

    let footage_id = recipe["footageClipId"].as_str().unwrap();
    let mut footage = None;
    for track in project["tracks"].as_array().unwrap() {
        for clip in track["clips"].as_array().unwrap() {
            if clip["id"] == footage_id && clip["type"] == "footage" {
                footage = Some((track, clip));
            }
        }
    }
    let Some((footage_track, footage_clip)) = footage else {
        return Err(EditError::new(
            "FOOTAGE_RANGE_REQUIRED",
            "footageClipId must name a footage clip on an active video track",
            "/recipe/footageClipId",
        ));
    };
    let footage_start = micros(&footage_clip["startMicros"])?;
    let footage_duration = micros(&footage_clip["durationMicros"])?;
    let footage_end = footage_start
        .checked_add(footage_duration)
        .ok_or_else(|| bad("footage range overflow", "/recipe/footageClipId"))?;
    if footage_track["kind"] != "video"
        || footage_track["muted"] == true
        || footage_start < 0
        || footage_duration <= 0
        || footage_start > start
        || footage_end < end
    {
        return Err(EditError::new(
            "FOOTAGE_RANGE_REQUIRED",
            "the footage clip must be active, unmuted and cover the whole window",
            "/recipe/footageClipId",
        ));
    }

    // Deterministic beat map, optionally aligned to pause boundaries.
    let percent = |part: i64| -> i64 {
        let value = i128::from(duration) * i128::from(part);
        i64::try_from(value / 100).unwrap_or(i64::MAX)
    };
    let mut title_end = start + percent(40);
    let mut callout_end = start + percent(75);
    if let Some(intervals) = recipe.get("pauseIntervals").and_then(Value::as_array) {
        let mut pauses = intervals
            .iter()
            .map(|interval| {
                Ok((
                    micros(&interval["startMicros"])?,
                    micros(&interval["endMicros"])?,
                ))
            })
            .collect::<Result<Vec<_>>>()?;
        pauses.sort_unstable();
        if pauses.iter().any(|&(s, e)| s < start || e > end || e <= s)
            || pauses.windows(2).any(|window| window[0].1 > window[1].0)
        {
            return Err(bad(
                "pause intervals must be positive, non-overlapping and inside the window",
                "/recipe/pauseIntervals",
            ));
        }
        let min_title = start + percent(10);
        let max_title = start + percent(80);
        title_end = pauses[0].0.clamp(min_title, max_title);
        let after: Vec<i64> = pauses
            .iter()
            .map(|(s, _)| *s)
            .filter(|s| *s > title_end)
            .collect();
        let max_callout = end - percent(5).max(1);
        let min_callout = (title_end + percent(10)).min(max_callout);
        if min_callout <= max_callout {
            callout_end = after
                .last()
                .copied()
                .unwrap_or(callout_end)
                .clamp(min_callout, max_callout);
        }
    }
    if title_end <= start || callout_end <= title_end || end <= callout_end {
        return Err(bad(
            "hybrid beat map must leave three positive segments",
            "/recipe/pauseIntervals",
        ));
    }

    let selected = evidence
        .iter()
        .find(|(canvas, _)| canvas == horizontal_id)
        .or_else(|| evidence.first())
        .unwrap();
    let selected_anchor = &selected.1;
    let selected_canvas = &selected.0;
    let selected_run = selected_anchor["source"]["runId"].as_str().unwrap();
    let target = selected_anchor["bbox"].clone();

    let palette = recipe["palette"].as_str().unwrap_or("ink");
    let seed = recipe["seed"].as_u64().unwrap_or(0) as u32;
    let title = recipe["title"].as_str().unwrap();
    let subtitle = recipe["subtitle"].as_str().unwrap_or("");
    let callout_recipe = &recipe["callout"];
    let callout_label = truncate(callout_recipe["label"].as_str().unwrap(), 36);
    let callout_detail = truncate(callout_recipe["detail"].as_str().unwrap_or(""), 80);

    let roles = [
        ("behind", "Hybrid · Behind"),
        ("callout", "Hybrid · Callout"),
        ("transition", "Hybrid · Transition"),
        ("web", "Hybrid · Web Scene"),
        ("speaker", "Hybrid · Speaker"),
    ];
    let mut tracks = std::collections::BTreeMap::new();
    for (role, name) in roles {
        tracks.insert(
            role,
            hybrid_track(project, commands, package_id, role, name)?,
        );
    }

    let title_shot = library_shot("hero-kinetic-title")?;
    let mut title_props = title_shot["defaultProps"].clone();
    set_prop(
        &mut title_props,
        &title_shot["propsSchema"],
        "title",
        json!(truncate(title, 60)),
    );
    if !subtitle.is_empty() {
        set_prop(
            &mut title_props,
            &title_shot["propsSchema"],
            "subtitle",
            json!(truncate(subtitle, 90)),
        );
    }
    set_prop(
        &mut title_props,
        &title_shot["propsSchema"],
        "align",
        json!("center"),
    );
    set_prop(
        &mut title_props,
        &title_shot["propsSchema"],
        "palette",
        json!(palette),
    );
    set_prop(
        &mut title_props,
        &title_shot["propsSchema"],
        "depthLayer",
        json!("behind_subject"),
    );
    // Per-canvas layout: the 16:9 and 9:16 canvases each carry their own anchor box and
    // clip-local tracking samples for this clip window.
    set_prop(
        &mut title_props,
        &title_shot["propsSchema"],
        "canvasLayout",
        canvas_layout(
            project,
            &evidence,
            horizontal_id,
            vertical_id,
            start,
            title_end - start,
        )?,
    );
    Validator::new(title_shot["propsSchema"].clone())?.validate(&title_props)?;
    let title_handoff = title_shot["defaultHandoff"].clone();
    Validator::new(title_shot["handoffSchema"].clone())?.validate(&title_handoff)?;
    emit_managed_clip(
        project,
        commands,
        &tracks["behind"],
        &json!({
            "type":"mg",
            "id":uuid(&format!("{package_id}:clip:behind-title")),
            "name":"Hybrid · Behind title",
            "startMicros":start.to_string(),
            "durationMicros":(title_end - start).to_string(),
            "shotId":"hero-kinetic-title",
            "seed":seed,
            "props":title_props,
            "handoff":title_handoff,
            "handoffIn":title_handoff,
            "handoffOut":title_handoff,
            "depthLayer":"behind_subject"
        }),
    )?;

    let callout_shot = library_shot("aroll-smart-callout")?;
    let mut callout_props = callout_shot["defaultProps"].clone();
    set_prop(
        &mut callout_props,
        &callout_shot["propsSchema"],
        "label",
        json!(callout_label),
    );
    set_prop(
        &mut callout_props,
        &callout_shot["propsSchema"],
        "detail",
        json!(callout_detail),
    );
    set_prop(
        &mut callout_props,
        &callout_shot["propsSchema"],
        "target",
        target.clone(),
    );
    set_prop(
        &mut callout_props,
        &callout_shot["propsSchema"],
        "shape",
        json!("ring"),
    );
    set_prop(
        &mut callout_props,
        &callout_shot["propsSchema"],
        "placement",
        json!("auto"),
    );
    set_prop(
        &mut callout_props,
        &callout_shot["propsSchema"],
        "palette",
        json!(palette),
    );
    set_prop(
        &mut callout_props,
        &callout_shot["propsSchema"],
        "depthLayer",
        json!("above_subject"),
    );
    let callout_duration = callout_end - title_end;
    let samples = tracked_props(
        project,
        selected_run,
        selected_canvas,
        title_end,
        callout_duration,
    )?;
    if !samples.is_empty()
        && callout_shot["propsSchema"]["properties"]
            .get("tracking")
            .is_some()
    {
        callout_props["tracking"] = json!({
            "clipStartMicros":title_end.to_string(),
            "samples":samples,
            "fallback":"static"
        });
    }
    set_prop(
        &mut callout_props,
        &callout_shot["propsSchema"],
        "canvasLayout",
        canvas_layout(
            project,
            &evidence,
            horizontal_id,
            vertical_id,
            title_end,
            callout_duration,
        )?,
    );
    Validator::new(callout_shot["propsSchema"].clone())?.validate(&callout_props)?;
    let callout_handoff = callout_shot["defaultHandoff"].clone();
    Validator::new(callout_shot["handoffSchema"].clone())?.validate(&callout_handoff)?;
    emit_managed_clip(
        project,
        commands,
        &tracks["callout"],
        &json!({
            "type":"mg",
            "id":uuid(&format!("{package_id}:clip:callout")),
            "name":"Hybrid · A-roll callout",
            "startMicros":title_end.to_string(),
            "durationMicros":callout_duration.to_string(),
            "shotId":"aroll-smart-callout",
            "seed":seed,
            "props":callout_props,
            "handoff":callout_handoff,
            "handoffIn":callout_handoff,
            "handoffOut":callout_handoff,
            "depthLayer":"above_subject"
        }),
    )?;

    let transition_shot = library_shot("focus-handoff-bridge")?;
    let mut transition_props = transition_shot["defaultProps"].clone();
    set_prop(
        &mut transition_props,
        &transition_shot["propsSchema"],
        "label",
        json!("虚实融合"),
    );
    set_prop(
        &mut transition_props,
        &transition_shot["propsSchema"],
        "palette",
        json!(palette),
    );
    set_prop(
        &mut transition_props,
        &transition_shot["propsSchema"],
        "depthLayer",
        json!("above_subject"),
    );
    set_prop(
        &mut transition_props,
        &transition_shot["propsSchema"],
        "canvasLayout",
        canvas_layout(
            project,
            &evidence,
            horizontal_id,
            vertical_id,
            callout_end,
            end - callout_end,
        )?,
    );
    Validator::new(transition_shot["propsSchema"].clone())?.validate(&transition_props)?;
    let transition_handoff = transition_shot["defaultHandoff"].clone();
    Validator::new(transition_shot["handoffSchema"].clone())?.validate(&transition_handoff)?;
    emit_managed_clip(
        project,
        commands,
        &tracks["transition"],
        &json!({
            "type":"mg",
            "id":uuid(&format!("{package_id}:clip:transition")),
            "name":"Hybrid · Focus bridge",
            "startMicros":callout_end.to_string(),
            "durationMicros":(end - callout_end).to_string(),
            "shotId":"focus-handoff-bridge",
            "seed":seed,
            "props":transition_props,
            "handoff":transition_handoff,
            "handoffIn":transition_handoff,
            "handoffOut":transition_handoff,
            "depthLayer":"above_subject"
        }),
    )?;

    if let Some(path) = recipe.get("webScenePath").and_then(Value::as_str) {
        let depth = recipe["webSceneDepthLayer"]
            .as_str()
            .unwrap_or("behind_subject");
        // The behind title already owns [start, title_end) on the behind_subject depth, so the
        // web scene takes only the tail of the hybrid window instead of stacking under it.
        emit_managed_clip(
            project,
            commands,
            &tracks["web"],
            &json!({
                "type":"mg",
                "id":uuid(&format!("{package_id}:clip:web-scene")),
                "name":"Hybrid · Web Scene",
                "startMicros":title_end.to_string(),
                "durationMicros":(end - title_end).to_string(),
                "shotId":"web-scene",
                "seed":seed,
                "props":{"palette":palette},
                "handoff":{},
                "handoffIn":{},
                "handoffOut":{},
                "depthLayer":depth,
                "webScene":{"path":path}
            }),
        )?;
    }

    if let Some(speaker) = recipe.get("speaker") {
        let speaker_shot = library_shot("speaker-lower-third")?;
        let mut props = speaker_shot["defaultProps"].clone();
        let name = truncate(speaker["name"].as_str().unwrap(), 24);
        set_prop(
            &mut props,
            &speaker_shot["propsSchema"],
            "name",
            json!(name),
        );
        if let Some(role) = speaker.get("role").and_then(Value::as_str) {
            set_prop(
                &mut props,
                &speaker_shot["propsSchema"],
                "role",
                json!(truncate(role, 48)),
            );
        }
        if let Some(index) = speaker.get("chapterIndex").and_then(Value::as_u64) {
            let index = index.clamp(1, 12);
            set_prop(
                &mut props,
                &speaker_shot["propsSchema"],
                "chapterIndex",
                json!(index),
            );
        }
        if let Some(total) = speaker.get("chapterTotal").and_then(Value::as_u64) {
            let total = total.clamp(1, 12);
            set_prop(
                &mut props,
                &speaker_shot["propsSchema"],
                "chapterTotal",
                json!(total),
            );
        }
        if let Some(label) = speaker.get("chapterLabel").and_then(Value::as_str) {
            set_prop(
                &mut props,
                &speaker_shot["propsSchema"],
                "chapterLabel",
                json!(truncate(label, 20)),
            );
        }
        set_prop(
            &mut props,
            &speaker_shot["propsSchema"],
            "side",
            json!("left"),
        );
        set_prop(
            &mut props,
            &speaker_shot["propsSchema"],
            "subject",
            target.clone(),
        );
        set_prop(
            &mut props,
            &speaker_shot["propsSchema"],
            "palette",
            json!(palette),
        );
        set_prop(
            &mut props,
            &speaker_shot["propsSchema"],
            "depthLayer",
            json!("above_subject"),
        );
        set_prop(
            &mut props,
            &speaker_shot["propsSchema"],
            "canvasLayout",
            canvas_layout(
                project,
                &evidence,
                horizontal_id,
                vertical_id,
                start,
                duration,
            )?,
        );
        Validator::new(speaker_shot["propsSchema"].clone())?.validate(&props)?;
        let handoff = speaker_shot["defaultHandoff"].clone();
        Validator::new(speaker_shot["handoffSchema"].clone())?.validate(&handoff)?;
        emit_managed_clip(
            project,
            commands,
            &tracks["speaker"],
            &json!({
                "type":"mg",
                "id":uuid(&format!("{package_id}:clip:speaker")),
                "name":"Hybrid · Speaker",
                "startMicros":start.to_string(),
                "durationMicros":duration.to_string(),
                "shotId":"speaker-lower-third",
                "seed":seed,
                "props":props,
                "handoff":handoff,
                "handoffIn":handoff,
                "handoffOut":handoff,
                "depthLayer":"above_subject"
            }),
        )?;
    }
    Ok(())
}

fn cut_pauses(project: &Value, recipe: &Value, command_id: &str) -> Result<Value> {
    let mut cuts = list(recipe, "intervals")?
        .iter()
        .map(|v| Ok((micros(&v["startMicros"])?, micros(&v["endMicros"])?)))
        .collect::<Result<Vec<_>>>()?;
    cuts.sort_unstable();
    if cuts.iter().any(|&(s, e)| s < 0 || e <= s) || cuts.windows(2).any(|w| w[0].1 > w[1].0) {
        return Err(bad(
            "cut intervals must be positive and nonoverlapping",
            "/intervals",
        ));
    }
    let map = |t: i64| {
        t - cuts
            .iter()
            .map(|&(s, e)| (t - s).clamp(0, e - s))
            .sum::<i64>()
    };
    let mut tracks = project["tracks"].clone();
    for (ti, track) in project["tracks"].as_array().unwrap().iter().enumerate() {
        let mut clips = Vec::new();
        for clip in track["clips"].as_array().unwrap() {
            let start = micros(&clip["startMicros"])?;
            let end = start + micros(&clip["durationMicros"])?;
            let mut cursor = start;
            let mut segments = Vec::new();
            for &(s, e) in &cuts {
                if e <= cursor || s >= end {
                    continue;
                }
                if s > cursor {
                    segments.push((cursor, s.min(end)));
                }
                cursor = cursor.max(e).min(end);
            }
            if cursor < end {
                segments.push((cursor, end));
            }
            if !matches!(clip["type"].as_str(), Some("footage" | "audio"))
                && segments != vec![(start, end)]
            {
                return Err(EditError::new("UNSUPPORTED","pause cuts cannot trim MG/subtitle/overlay without an approved source-clock contract","/tracks"));
            }
            for (part, (s, e)) in segments.into_iter().enumerate() {
                let mut c = clip.clone();
                c["startMicros"] = map(s).to_string().into();
                c["durationMicros"] = (e - s).to_string().into();
                if let Some(input) = clip.get("sourceInMicros") {
                    let (n, d) = if clip["type"] == "footage" {
                        (
                            clip["playbackRate"]["numerator"].as_i64().unwrap(),
                            clip["playbackRate"]["denominator"].as_i64().unwrap(),
                        )
                    } else {
                        (1, 1)
                    };
                    let delta = i128::from(s - start) * i128::from(n);
                    if delta % i128::from(d) != 0 {
                        return Err(EditError::new(
                            "UNSUPPORTED",
                            "cut source boundary is not representable in integer microseconds",
                            "/sourceInMicros",
                        ));
                    }
                    let input = i64::try_from(i128::from(micros(input)?) + delta / i128::from(d))
                        .map_err(|_| bad("source offset overflow", "/sourceInMicros"))?;
                    c["sourceInMicros"] = input.to_string().into();
                }
                if part > 0 {
                    c["id"] = uuid(&format!("{command_id}:{}:{s}:{e}", clip["id"])).into();
                }
                clips.push(c);
            }
        }
        tracks[ti]["clips"] = Value::Array(clips);
    }
    let mut anchors = Vec::new();
    for a in project["semanticAnchors"].as_array().unwrap() {
        let s = map(micros(&a["startMicros"])?);
        let e = map(micros(&a["endMicros"])?);
        if e > s {
            let mut a = a.clone();
            a["startMicros"] = s.to_string().into();
            a["endMicros"] = e.to_string().into();
            anchors.push(a);
        }
    }
    let mut cues = Vec::new();
    for c in project["cueToSfx"].as_array().unwrap() {
        let t = micros(&c["atMicros"])?;
        if !cuts.iter().any(|&(s, e)| t >= s && t < e) {
            let mut c = c.clone();
            c["atMicros"] = map(t).to_string().into();
            cues.push(c);
        }
    }
    Ok(project_patch(vec![
        json!({"op":"replace","path":"/tracks","value":tracks}),
        json!({"op":"replace","path":"/semanticAnchors","value":anchors}),
        json!({"op":"replace","path":"/cueToSfx","value":cues}),
    ]))
}

#[cfg(test)]
mod safe_rect_tests {
    use super::{canvas_safe_rect, clamp_rect_to_safe};
    use serde_json::{json, Value};

    fn project(safe_area: Value) -> Value {
        json!({"canvases": [{"id": "c1", "safeArea": safe_area}]})
    }

    fn fits(bbox: &Value, safe: (f64, f64, f64, f64)) -> bool {
        let (sx, sy, sw, sh) = safe;
        let (x, y, width, height) = (
            bbox["x"].as_f64().unwrap(),
            bbox["y"].as_f64().unwrap(),
            bbox["width"].as_f64().unwrap(),
            bbox["height"].as_f64().unwrap(),
        );
        x >= sx - 1e-12
            && y >= sy - 1e-12
            && x + width <= sx + sw + 1e-12
            && y + height <= sy + sh + 1e-12
    }

    #[test]
    fn canvas_safe_rect_fails_closed_on_unusable_insets() {
        let usable = json!({"left": 0.08, "right": 0.08, "top": 0.12, "bottom": 0.16});
        let safe = canvas_safe_rect(&project(usable.clone()), "c1").unwrap();
        assert!((safe.2 - 0.84).abs() < 1e-12 && (safe.3 - 0.72).abs() < 1e-12);
        // A negative inset on any side, `right`/`bottom` included, would push the safe rect
        // outside the canvas, so it must never be used as a clamping target.
        for side in ["left", "right", "top", "bottom"] {
            let mut negative = json!({"left": 0.08, "right": 0.08, "top": 0.12, "bottom": 0.16});
            negative[side] = json!(-0.05);
            assert!(
                canvas_safe_rect(&project(negative.clone()), "c1").is_none(),
                "negative {side} must fail closed: {negative}"
            );
        }
        // Insets that leave no interior fail closed as well, as does an unknown canvas.
        let empty = json!({"left": 0.6, "right": 0.4, "top": 0.1, "bottom": 0.1});
        assert!(canvas_safe_rect(&project(empty), "c1").is_none());
        assert!(canvas_safe_rect(&project(usable), "missing").is_none());
    }

    #[test]
    fn clamp_rect_to_safe_scales_proportionally_and_keeps_fitting_boxes() {
        let safe = (0.08, 0.12, 0.84, 0.72);
        // A box that already fits keeps its exact coordinates.
        let inside = json!({"x": 0.3, "y": 0.3, "width": 0.4, "height": 0.5});
        assert_eq!(clamp_rect_to_safe(&inside, safe).unwrap(), inside);
        // A box larger than the safe rect shrinks by one shared factor (aspect ratio preserved)
        // and is then shifted inside.
        let oversized = json!({"x": 0.02, "y": 0.05, "width": 0.9, "height": 0.9});
        let clamped = clamp_rect_to_safe(&oversized, safe).unwrap();
        assert!(fits(&clamped, safe), "{clamped} must fit {safe:?}");
        let ratio =
            |bbox: &Value| bbox["width"].as_f64().unwrap() / bbox["height"].as_f64().unwrap();
        assert!(
            (ratio(&clamped) - ratio(&oversized)).abs() < 1e-12,
            "{clamped} must keep the subject aspect ratio"
        );
        // Degenerate boxes and safe rects fail closed instead of yielding a bogus box.
        let flat = json!({"x": 0.1, "y": 0.1, "width": 0.0, "height": 0.2});
        assert!(clamp_rect_to_safe(&flat, safe).is_none());
        assert!(clamp_rect_to_safe(&inside, (0.08, 0.12, 0.0, 0.72)).is_none());
        assert!(clamp_rect_to_safe(&json!({"x": 0.1, "y": 0.1}), safe).is_none());
    }
}
