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
pub fn validate_project(p: &Value) -> Result<()> {
    contract(Contract::Project).validate(p)?;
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
