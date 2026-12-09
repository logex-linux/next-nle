//! Pure high-level compilers. Every result is one approved EditorCommand transaction.
use nle_core::{schema::Validator, timeline::micros, EditError, Result};
use serde_json::{json, Value};
fn bad(message: &str, path: &str) -> EditError {
    EditError::new("VALIDATION_FAILED", message, path)
}
fn uuid(seed: &str) -> String {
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
pub fn compile(project: &Value, params: &Value) -> Result<Value> {
    Validator::new(crate::catalog::composite_schema())?.validate(params)?;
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
