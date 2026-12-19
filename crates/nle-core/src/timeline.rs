use crate::{
    schema::{contract, Contract},
    EditError, Result,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub fn micros(v: &Value) -> Result<i64> {
    v.as_str()
        .and_then(|s| s.parse::<next_nle_contracts::I64Micros>().ok())
        .map(|t| t.as_i64())
        .ok_or_else(|| {
            EditError::new(
                "VALIDATION_FAILED",
                "canonical i64 microseconds required",
                "",
            )
        })
}
fn fail(path: &str, message: &str) -> EditError {
    EditError::new("VALIDATION_FAILED", message, path)
}
/// Legacy placement rectangle: finite coordinates inside `[0, 1]` whose total does not leave
/// the normalized canvas. Zero size stays legal for placements; measurement rectangles use
/// the positive-size rule in `crate::truth`.
fn rect(v: &Value, path: &str) -> Result<()> {
    let mut coordinates = [0.0f64; 4];
    for (slot, key) in coordinates.iter_mut().zip(["x", "y", "width", "height"]) {
        *slot = v
            .get(key)
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite() && (0.0..=1.0).contains(n))
            .ok_or_else(|| {
                fail(
                    path,
                    "rectangle coordinates must be finite numbers in [0, 1]",
                )
            })?;
    }
    if coordinates[0] + coordinates[2] > 1.0 || coordinates[1] + coordinates[3] > 1.0 {
        return Err(fail(path, "rectangle extends outside normalized canvas"));
    }
    Ok(())
}
const COLOR_GRADE_KEYS: [&str; 12] = [
    "enabled",
    "preset",
    "temperature",
    "tint",
    "exposure",
    "contrast",
    "saturation",
    "highlights",
    "shadows",
    "fade",
    "vignette",
    "grain",
];
const COLOR_GRADE_RANGES: [(&str, f64, f64); 10] = [
    ("temperature", -100.0, 100.0),
    ("tint", -100.0, 100.0),
    ("exposure", -2.0, 2.0),
    ("contrast", -100.0, 100.0),
    ("saturation", -100.0, 100.0),
    ("highlights", -100.0, 100.0),
    ("shadows", -100.0, 100.0),
    ("fade", 0.0, 100.0),
    ("vignette", 0.0, 100.0),
    ("grain", 0.0, 100.0),
];
const COLOR_GRADE_PRESETS: [&str; 6] = [
    "clean_editorial",
    "cine_warm",
    "teal_orange",
    "kodak_2383",
    "noir_mono",
    "custom",
];

/// Validate an optional `ColorGradeSpec`: boolean enable, known preset, finite slider
/// values inside the schema bounds and no unknown members.
pub fn validate_color_grade(value: &Value, path: &str) -> Result<()> {
    let object = value
        .as_object()
        .ok_or_else(|| fail(path, "colorGrade must be an object"))?;
    if !object.get("enabled").is_some_and(Value::is_boolean) {
        return Err(fail(
            &format!("{path}/enabled"),
            "colorGrade enabled must be boolean",
        ));
    }
    let preset = object.get("preset").and_then(Value::as_str).unwrap_or("");
    if !COLOR_GRADE_PRESETS.contains(&preset) {
        return Err(fail(
            &format!("{path}/preset"),
            "colorGrade preset must be a known preset",
        ));
    }
    for key in object.keys() {
        if !COLOR_GRADE_KEYS.contains(&key.as_str()) {
            return Err(fail(path, "unknown colorGrade field"));
        }
    }
    for (key, min, max) in COLOR_GRADE_RANGES {
        if let Some(field) = object.get(key) {
            if !field
                .as_f64()
                .is_some_and(|n| n.is_finite() && (min..=max).contains(&n))
            {
                return Err(fail(
                    &format!("{path}/{key}"),
                    "colorGrade slider must be a finite number inside schema bounds",
                ));
            }
        }
    }
    Ok(())
}

/// Validate `webScene.motionBlur`: boolean enable, integral sample count in `2..=16` and a
/// finite shutter angle in `0..=360`, with no unknown members.
fn validate_motion_blur(value: &Value, path: &str) -> Result<()> {
    let object = value
        .as_object()
        .ok_or_else(|| fail(path, "motionBlur must be an object"))?;
    if !object.get("enabled").is_some_and(Value::is_boolean) {
        return Err(fail(
            &format!("{path}/enabled"),
            "motionBlur enabled must be boolean",
        ));
    }
    for key in object.keys() {
        if !["enabled", "samples", "shutterAngle"].contains(&key.as_str()) {
            return Err(fail(path, "unknown motionBlur field"));
        }
    }
    let samples_ok = object
        .get("samples")
        .and_then(Value::as_f64)
        .is_some_and(|n| n.is_finite() && n.fract() == 0.0 && (2.0..=16.0).contains(&n));
    if !samples_ok {
        return Err(fail(
            &format!("{path}/samples"),
            "motionBlur samples must be an integer in [2, 16]",
        ));
    }
    let shutter_ok = object
        .get("shutterAngle")
        .and_then(Value::as_f64)
        .is_some_and(|n| n.is_finite() && (0.0..=360.0).contains(&n));
    if !shutter_ok {
        return Err(fail(
            &format!("{path}/shutterAngle"),
            "motionBlur shutterAngle must be a finite number in [0, 360]",
        ));
    }
    Ok(())
}

pub fn validate_project(p: &Value) -> Result<()> {
    contract(Contract::Project).validate(p)?;
    if let Some(grade) = p.get("colorGrade") {
        validate_color_grade(grade, "/colorGrade")?;
    }
    crate::truth::validate(p)?;
    let mut ids = BTreeSet::new();
    let mut unique = |v: &Value, path: &str| -> Result<()> {
        if !ids.insert(v["id"].as_str().unwrap().to_string()) {
            return Err(fail(path, "duplicate object id"));
        }
        Ok(())
    };
    unique(p, "/id")?;
    if p["timebase"]["fps"]["numerator"].as_i64().unwrap_or(0) <= 0
        || p["timebase"]["fps"]["denominator"].as_i64().unwrap_or(0) <= 0
    {
        return Err(fail("/timebase/fps", "fps must be a positive i64 rational"));
    }
    for (i, c) in p["canvases"].as_array().unwrap().iter().enumerate() {
        unique(c, &format!("/canvases/{i}/id"))?;
        let s = &c["safeArea"];
        if s["left"].as_f64().unwrap() + s["right"].as_f64().unwrap() >= 1.0
            || s["top"].as_f64().unwrap() + s["bottom"].as_f64().unwrap() >= 1.0
        {
            return Err(fail(
                &format!("/canvases/{i}/safeArea"),
                "safe area has no interior",
            ));
        }
    }
    let assets: BTreeMap<&str, &Value> = p["assets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| (a["id"].as_str().unwrap(), a))
        .collect();
    let variants: BTreeSet<&str> = p["variants"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["id"].as_str().unwrap())
        .collect();
    let anchor_ids: BTreeSet<&str> = p["semanticAnchors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["id"].as_str().unwrap())
        .collect();
    for (i, a) in p["assets"].as_array().unwrap().iter().enumerate() {
        unique(a, &format!("/assets/{i}/id"))?;
        crate::normalize_locator(a["relativePath"].as_str().unwrap())?;
        if let Some(probe) = a.get("probe") {
            if micros(&probe["durationMicros"])? < 0 {
                return Err(fail("/assets/probe", "negative source duration"));
            }
        }
    }
    for (ti, t) in p["tracks"].as_array().unwrap().iter().enumerate() {
        unique(t, &format!("/tracks/{ti}/id"))?;
        let mut intervals = Vec::new();
        for (ci, c) in t["clips"].as_array().unwrap().iter().enumerate() {
            let path = format!("/tracks/{ti}/clips/{ci}");
            unique(c, &path)?;
            let start = micros(&c["startMicros"])?;
            let duration = micros(&c["durationMicros"])?;
            let end = start
                .checked_add(duration)
                .ok_or_else(|| fail(&path, "timeline time overflow"))?;
            if start < 0 || duration <= 0 {
                return Err(fail(
                    &path,
                    "clip start must be nonnegative and duration positive",
                ));
            }
            let expected = match c["type"].as_str().unwrap() {
                "footage" => "video",
                "audio" => "audio",
                "subtitle" => "subtitle",
                "mg" => "mg",
                "overlay" => "overlay",
                _ => unreachable!(),
            };
            if t["kind"] != expected {
                return Err(fail(&path, "clip and track kind mismatch"));
            }
            if let Some(aid) = c["assetId"].as_str() {
                let asset = assets
                    .get(aid)
                    .ok_or_else(|| fail(&path, "asset reference missing"))?;
                let (_, out) = source_range(c)?;
                if let Some(probe) = asset.get("probe") {
                    let length = micros(&probe["durationMicros"])?;
                    if length > 0 && out > length {
                        return Err(fail(&path, "clip source interval exceeds source duration"));
                    }
                }
            }
            if c["type"] == "mg" {
                validate_mg_v13(c, &path, p["schemaVersion"].as_str().unwrap_or(""))?;
            }
            if c["type"] == "overlay" && !variants.contains(c["variantId"].as_str().unwrap()) {
                return Err(fail(&path, "variant reference missing"));
            }
            if let Some(r) = c.get("transform") {
                rect(r, &path)?;
            }
            if let Some(refs) = c["anchorRefs"].as_array() {
                for (ri, r) in refs.iter().enumerate() {
                    if !anchor_ids.contains(r["anchorId"].as_str().unwrap()) {
                        return Err(fail(
                            &format!("{path}/anchorRefs/{ri}/anchorId"),
                            "anchor reference missing",
                        ));
                    }
                    if let Some(offset) = r.get("offsetMicros") {
                        micros(offset)?;
                    }
                }
            }
            intervals.push((start, end, ci));
        }
        intervals.sort_unstable();
        for pair in intervals.windows(2) {
            if pair[0].1 > pair[1].0 {
                let mut e = fail(
                    &format!("/tracks/{ti}/clips/{}", pair[1].2),
                    "same-track intervals overlap",
                );
                e.data["trackId"] = t["id"].clone();
                e.data["clipIndices"] = json!([pair[0].2, pair[1].2]);
                return Err(e);
            }
        }
    }
    for (i, a) in p["semanticAnchors"].as_array().unwrap().iter().enumerate() {
        unique(a, &format!("/semanticAnchors/{i}/id"))?;
        if micros(&a["startMicros"])? < 0 || micros(&a["endMicros"])? < micros(&a["startMicros"])? {
            return Err(fail("/semanticAnchors", "inverted anchor interval"));
        }
        if let Some(r) = a.get("bbox") {
            rect(r, "/semanticAnchors/bbox")?;
        }
    }
    for (i, c) in p["cueToSfx"].as_array().unwrap().iter().enumerate() {
        unique(c, &format!("/cueToSfx/{i}/id"))?;
        if !assets.contains_key(c["sfxAssetId"].as_str().unwrap()) || micros(&c["atMicros"])? < 0 {
            return Err(fail("/cueToSfx", "invalid SFX asset/time"));
        }
    }
    if let Some(checkpoints) = p["checkpoints"].as_array() {
        let mut names = BTreeSet::new();
        for (i, c) in checkpoints.iter().enumerate() {
            let path = format!("/checkpoints/{i}");
            unique(c, &path)?;
            if micros(&c["timeMicros"])? < 0 || !names.insert(c["name"].as_str().unwrap()) {
                return Err(fail(&path, "checkpoint time/name invalid or duplicated"));
            }
        }
    }
    for (i, v) in p["variants"].as_array().unwrap().iter().enumerate() {
        unique(v, &format!("/variants/{i}/id"))?;
        if v["baseRevision"].as_u64().unwrap() > p["revision"].as_u64().unwrap() {
            return Err(fail(
                "/variants/baseRevision",
                "future variant base revision",
            ));
        }
    }
    Ok(())
}
pub fn source_range(c: &Value) -> Result<(i64, i64)> {
    let input = micros(&c["sourceInMicros"])?;
    let duration = micros(&c["durationMicros"])?;
    let (n, d) = if c["type"] == "footage" {
        (
            c["playbackRate"]["numerator"].as_i64().unwrap_or(0),
            c["playbackRate"]["denominator"].as_i64().unwrap_or(0),
        )
    } else {
        (1, 1)
    };
    if input < 0 || duration <= 0 || n <= 0 || d <= 0 {
        return Err(fail(
            "/sourceInMicros",
            "source range/rate must be positive",
        ));
    }
    let span = (i128::from(duration) * i128::from(n) + i128::from(d) - 1) / i128::from(d);
    let required_out = i64::try_from(i128::from(input) + span)
        .map_err(|_| fail("/sourceInMicros", "source interval overflow"))?;
    let out = c
        .get("sourceOutMicros")
        .map(micros)
        .transpose()?
        .unwrap_or(required_out);
    if out < required_out || out <= input {
        return Err(fail(
            "/sourceOutMicros",
            "declared source interval cannot cover the timeline duration",
        ));
    }
    Ok((input, out))
}
pub fn inspect(p: &Value, at: i64) -> Value {
    let clips: Vec<Value> = p["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["muted"] != true)
        .flat_map(|t| {
            t["clips"]
                .as_array()
                .unwrap()
                .iter()
                .filter(move |c| {
                    let s = micros(&c["startMicros"]).unwrap();
                    let d = micros(&c["durationMicros"]).unwrap();
                    at >= s && at < s + d
                })
                .map(move |c| json!({"trackId":t["id"],"clip":c}))
        })
        .collect();
    json!({"revision":p["revision"],"timeMicros":at.to_string(),"activeClips":clips})
}

/// v1.3 MgClip Web Scene / structured overrides / tracking invariants.
fn validate_mg_v13(c: &Value, path: &str, schema_version: &str) -> Result<()> {
    let override_properties = [
        "value", "text", "x", "y", "width", "height", "fontSize", "color", "opacity", "rotation",
        "scale", "visible",
    ];
    let scene_properties = [
        "text", "x", "y", "width", "height", "fontSize", "color", "opacity", "rotation", "scale",
        "visible",
    ];
    let shot_id = c["shotId"].as_str().unwrap_or("");
    match c.get("webScene") {
        Some(scene) => {
            if shot_id != "web-scene" {
                return Err(fail(
                    &format!("{path}/shotId"),
                    "a Web Scene clip must use shotId web-scene",
                ));
            }
            let relative = scene["path"].as_str().unwrap_or("");
            if !relative.ends_with(".html")
                || relative.starts_with('/')
                || relative.contains('\\')
                || relative.chars().any(|ch| ch.is_control())
            {
                return Err(fail(
                    &format!("{path}/webScene/path"),
                    "Web Scene path must be a project-relative POSIX .html path",
                ));
            }
            if relative
                .split('/')
                .any(|component| component.is_empty() || component == "." || component == "..")
            {
                return Err(fail(
                    &format!("{path}/webScene/path"),
                    "Web Scene path must not traverse or contain empty components",
                ));
            }
            crate::normalize_locator(relative)?;
            if let Some(graphics) = scene.get("graphics") {
                if !matches!(graphics.as_str(), Some("dom" | "canvas2d" | "webgl")) {
                    return Err(fail(
                        &format!("{path}/webScene/graphics"),
                        "webScene graphics must be dom, canvas2d or webgl",
                    ));
                }
            }
            if let Some(motion_blur) = scene.get("motionBlur") {
                validate_motion_blur(motion_blur, &format!("{path}/webScene/motionBlur"))?;
            }
        }
        None => {
            if shot_id == "web-scene" {
                return Err(fail(
                    &format!("{path}/shotId"),
                    "shotId web-scene requires webScene",
                ));
            }
        }
    }
    if let Some(overrides) = c.get("overrides") {
        let list = overrides
            .as_array()
            .ok_or_else(|| fail(&format!("{path}/overrides"), "overrides must be an array"))?;
        if list.len() > 64 {
            return Err(fail(&format!("{path}/overrides"), "at most 64 overrides"));
        }
        let mut seen = BTreeSet::new();
        let has_scene = c.get("webScene").is_some();
        for (i, item) in list.iter().enumerate() {
            let at = format!("{path}/overrides/{i}");
            let target = item["target"].as_str().unwrap_or("");
            let key = item["key"].as_str().unwrap_or("");
            let property = item["property"].as_str().unwrap_or("");
            if key.is_empty() || key.len() > 128 || key.chars().any(|ch| ch.is_control()) {
                return Err(fail(&format!("{at}/key"), "invalid override key"));
            }
            if target != "template" && target != "scene" {
                return Err(fail(&format!("{at}/target"), "invalid override target"));
            }
            if target == "scene" && !has_scene {
                return Err(fail(
                    &format!("{at}/target"),
                    "scene override requires webScene",
                ));
            }
            if target == "template" && property != "value" {
                return Err(fail(
                    &format!("{at}/property"),
                    "template overrides only replace a prop value",
                ));
            }
            if target == "scene" && !scene_properties.contains(&property) {
                return Err(fail(
                    &format!("{at}/property"),
                    "unsupported scene override property",
                ));
            }
            if !override_properties.contains(&property) {
                return Err(fail(
                    &format!("{at}/property"),
                    "unsupported override property",
                ));
            }
            if target == "template" && matches!(key, "depthLayer" | "tracking" | "adaptive") {
                return Err(fail(
                    &format!("{at}/key"),
                    "structural prop cannot be overridden",
                ));
            }
            if !seen.insert((target.to_owned(), key.to_owned(), property.to_owned())) {
                return Err(fail(&at, "duplicate override target/key/property"));
            }
            if target == "scene" {
                let ok = match property {
                    "text" | "color" => matches!(&item["value"], Value::String(_)),
                    "visible" => matches!(&item["value"], Value::Bool(_)),
                    _ => matches!(&item["value"], Value::Number(_)),
                };
                if !ok {
                    return Err(fail(
                        &format!("{at}/value"),
                        "override value type does not match property",
                    ));
                }
            }
            match &item["value"] {
                Value::String(text) => {
                    if text.len() > 2000 {
                        return Err(fail(&format!("{at}/value"), "override string too long"));
                    }
                    if property == "color"
                        && (text.len() > 64
                            || text.is_empty()
                            || !text.chars().all(|ch| {
                                ch.is_ascii_alphanumeric()
                                    || matches!(ch, '#' | '(' | ')' | ',' | '.' | '%' | ' ' | '-')
                            }))
                    {
                        return Err(fail(&format!("{at}/value"), "unsafe color override"));
                    }
                }
                Value::Number(number) => {
                    if !number.as_f64().is_some_and(|n| n.is_finite()) {
                        return Err(fail(&format!("{at}/value"), "non-finite override number"));
                    }
                    let n = number.as_f64().unwrap();
                    match property {
                        "opacity" if !(0.0..=1.0).contains(&n) => {
                            return Err(fail(&format!("{at}/value"), "opacity must be in [0,1]"))
                        }
                        "scale" if !(0.01..=10.0).contains(&n) => {
                            return Err(fail(&format!("{at}/value"), "scale out of range"))
                        }
                        "x" | "y" | "width" | "height" | "fontSize" if n < 0.0 => {
                            return Err(fail(&format!("{at}/value"), "negative layout override"))
                        }
                        _ => {}
                    }
                }
                Value::Bool(_) => {
                    if property != "visible" && property != "value" {
                        return Err(fail(
                            &format!("{at}/value"),
                            "boolean override only allowed for visible/value",
                        ));
                    }
                }
                _ => {
                    return Err(fail(
                        &format!("{at}/value"),
                        "override value must be a scalar",
                    ))
                }
            }
        }
    }
    let validate_tracking =
        schema_version == "1.3.0" || c.get("overrides").is_some() || c.get("webScene").is_some();
    if validate_tracking {
        if let Some(props) = c["props"].as_object() {
            if let Some(tracking) = props.get("tracking") {
                let at = format!("{path}/props/tracking");
                let clip_start = micros(&c["startMicros"])?;
                let duration = micros(&c["durationMicros"])?;
                let declared_start = micros(
                    tracking
                        .get("clipStartMicros")
                        .ok_or_else(|| fail(&at, "tracking.clipStartMicros is required"))?,
                )?;
                if let Some(fallback) = tracking.get("fallback") {
                    if !matches!(fallback.as_str(), Some("static" | "hold")) {
                        return Err(fail(
                            &format!("{at}/fallback"),
                            "tracking fallback must be static or hold",
                        ));
                    }
                }
                if declared_start != clip_start {
                    return Err(EditError::new("TRACKING_RECOMPILE_REQUIRED", "tracking samples are bound to clipStartMicros; recompile after move/trim/split", &at));
                }
                let samples = tracking
                    .get("samples")
                    .and_then(Value::as_array)
                    .ok_or_else(|| fail(&at, "tracking.samples is required"))?;
                if samples.is_empty() || samples.len() > 256 {
                    return Err(fail(&at, "tracking supports 1..256 samples"));
                }
                let mut previous: Option<i64> = None;
                for (i, sample) in samples.iter().enumerate() {
                    let sat = format!("{at}/samples/{i}");
                    if let Some(flag) = sample.get("breakBefore") {
                        if !flag.is_boolean() {
                            return Err(fail(
                                &format!("{sat}/breakBefore"),
                                "breakBefore must be boolean",
                            ));
                        }
                    }
                    let t = micros(&sample["micros"])
                        .map_err(|_| fail(&format!("{sat}/micros"), "canonical micros required"))?;
                    if t < 0 || t > duration {
                        return Err(EditError::new(
                            "TRACKING_RECOMPILE_REQUIRED",
                            "tracking sample lies outside clip duration; recompile",
                            &format!("{sat}/micros"),
                        ));
                    }
                    if previous.is_some_and(|p| t <= p) {
                        return Err(fail(
                            &format!("{sat}/micros"),
                            "tracking samples must be strictly increasing",
                        ));
                    }
                    previous = Some(t);
                    let bbox = &sample["bbox"];
                    let mut sum = [0.0f64; 4];
                    for (slot, key) in sum.iter_mut().zip(["x", "y", "width", "height"]) {
                        *slot = bbox
                            .get(key)
                            .and_then(Value::as_f64)
                            .filter(|n| n.is_finite())
                            .ok_or_else(|| fail(&sat, "invalid tracking bbox"))?;
                    }
                    if sum[2] <= 0.0
                        || sum[3] <= 0.0
                        || sum[0] < 0.0
                        || sum[1] < 0.0
                        || sum[0] + sum[2] > 1.0 + 1e-9
                        || sum[1] + sum[3] > 1.0 + 1e-9
                    {
                        return Err(fail(&sat, "tracking bbox out of normalized canvas"));
                    }
                    if !sample["confidence"]
                        .as_f64()
                        .is_some_and(|n| n.is_finite() && (0.0..=1.0).contains(&n))
                    {
                        return Err(fail(&sat, "invalid tracking confidence"));
                    }
                }
            }
        }
    }
    Ok(())
}
