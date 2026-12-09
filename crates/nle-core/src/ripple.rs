//! Revision-scoped ripple edits. All work happens on the editor's private candidate.
use crate::{timeline::micros, EditError, Result};
use serde_json::Value;
use std::collections::BTreeSet;

fn fail(message: &str, path: &str) -> EditError {
    EditError::new("TRANSACTION_CONFLICT", message, path)
}
fn clips(track: &Value) -> Result<&Vec<Value>> {
    track["clips"]
        .as_array()
        .ok_or_else(|| fail("track clips missing", "/tracks"))
}
fn interval(clip: &Value) -> Result<(i64, i64)> {
    let start = micros(&clip["startMicros"])?;
    let duration = micros(&clip["durationMicros"])?;
    if start < 0 || duration <= 0 {
        return Err(fail("invalid ripple interval", "/body/clip"));
    }
    Ok((
        start,
        start
            .checked_add(duration)
            .ok_or_else(|| fail("time overflow", "/body/clip"))?,
    ))
}
fn locked(track: &Value) -> Result<()> {
    if track["locked"].as_bool() != Some(false) {
        return Err(fail(
            "ripple affects a locked or malformed track",
            "/tracks",
        ));
    }
    Ok(())
}
fn shifted(time: i64, delta: i64) -> Result<i64> {
    time.checked_add(delta)
        .filter(|t| *t >= 0)
        .ok_or_else(|| fail("ripple time outside nonnegative i64", "/body/timeMicros"))
}
fn map_time(time: i64, from: i64, to: i64, delta: i64) -> Result<i64> {
    if time >= to {
        shifted(time, delta)
    } else if time >= from {
        Ok(from)
    } else {
        Ok(time)
    }
}

fn move_downstream(
    p: &mut Value,
    ti: usize,
    from: i64,
    to: i64,
    delta: i64,
    excluded: &BTreeSet<String>,
    remove_cues: bool,
) -> Result<()> {
    let tracks = p["tracks"]
        .as_array()
        .ok_or_else(|| fail("tracks missing", "/tracks"))?;
    let mut groups = BTreeSet::new();
    for clip in clips(&tracks[ti])? {
        if !excluded.contains(clip["id"].as_str().unwrap_or("")) && interval(clip)?.0 >= to {
            if let Some(group) = clip["linkGroupId"].as_str() {
                groups.insert(group.to_owned());
            }
        }
    }
    for (index, track) in p["tracks"].as_array_mut().unwrap().iter_mut().enumerate() {
        let changes: Vec<usize> = clips(track)?
            .iter()
            .enumerate()
            .filter_map(|(ci, clip)| {
                if excluded.contains(clip["id"].as_str().unwrap_or("")) {
                    return None;
                }
                let linked = clip["linkGroupId"]
                    .as_str()
                    .is_some_and(|g| groups.contains(g));
                let downstream = index == ti && micros(&clip["startMicros"]).is_ok_and(|t| t >= to);
                (linked || downstream).then_some(ci)
            })
            .collect();
        if !changes.is_empty() {
            locked(track)?;
        }
        for ci in changes {
            let time = micros(&track["clips"][ci]["startMicros"])?;
            track["clips"][ci]["startMicros"] = shifted(time, delta)?.to_string().into();
        }
    }
    let anchors = p["semanticAnchors"]
        .as_array_mut()
        .ok_or_else(|| fail("anchors missing", "/semanticAnchors"))?;
    let mut removed_anchors = BTreeSet::new();
    anchors.retain(|a| {
        let contained = from < to
            && micros(&a["startMicros"]).is_ok_and(|s| s >= from)
            && micros(&a["endMicros"]).is_ok_and(|e| e <= to);
        if contained {
            if let Some(id) = a["id"].as_str() {
                removed_anchors.insert(id.to_owned());
            }
        }
        !contained
    });
    for anchor in anchors {
        for key in ["startMicros", "endMicros"] {
            anchor[key] = map_time(micros(&anchor[key])?, from, to, delta)?
                .to_string()
                .into();
        }
    }
    let cues = p["cueToSfx"]
        .as_array_mut()
        .ok_or_else(|| fail("cues missing", "/cueToSfx"))?;
    cues.retain(|c| {
        !removed_anchors.contains(c["cueId"].as_str().unwrap_or(""))
            && !(remove_cues && excluded.contains(c["cueId"].as_str().unwrap_or("")))
    });
    for cue in cues {
        cue["atMicros"] = map_time(micros(&cue["atMicros"])?, from, to, delta)?
            .to_string()
            .into();
    }
    if let Some(checkpoints) = p.get_mut("checkpoints") {
        for checkpoint in checkpoints
            .as_array_mut()
            .ok_or_else(|| fail("checkpoints malformed", "/checkpoints"))?
        {
            checkpoint["timeMicros"] =
                map_time(micros(&checkpoint["timeMicros"])?, from, to, delta)?
                    .to_string()
                    .into();
        }
    }
    Ok(())
}

fn source_shift(clip: &Value, amount: i64) -> Result<i64> {
    let (n, d) = if clip["type"] == "footage" {
        (
            clip["playbackRate"]["numerator"].as_i64().unwrap_or(0),
            clip["playbackRate"]["denominator"].as_i64().unwrap_or(0),
        )
    } else {
        (1, 1)
    };
    if n <= 0 || d <= 0 {
        return Err(fail("invalid playback rate", "/playbackRate"));
    }
    let scaled = i128::from(amount) * i128::from(n);
    if scaled % i128::from(d) != 0 {
        return Err(fail(
            "trim edge is not exactly representable in source microseconds",
            "/body/timeMicros",
        ));
    }
    i64::try_from(scaled / i128::from(d))
        .map_err(|_| fail("source trim overflow", "/body/timeMicros"))
}

pub(crate) fn apply(p: &mut Value, body: &Value) -> Result<()> {
    let tracks = p["tracks"]
        .as_array()
        .ok_or_else(|| fail("tracks missing", "/tracks"))?;
    let ti = tracks
        .iter()
        .position(|t| t["id"] == body["trackId"])
        .ok_or_else(|| fail("ripple track missing", "/body/trackId"))?;
    locked(&tracks[ti])?;
    if body["type"] == "timeline.ripple_insert" {
        let (from, end) = interval(&body["clip"])?;
        for clip in clips(&tracks[ti])? {
            let (start, out) = interval(clip)?;
            if start < from && from < out {
                return Err(fail(
                    "ripple insertion requires a clip boundary or gap",
                    "/body/clip/startMicros",
                ));
            }
        }
        move_downstream(p, ti, from, from, end - from, &BTreeSet::new(), false)?;
        p["tracks"][ti]["clips"]
            .as_array_mut()
            .unwrap()
            .push(body["clip"].clone());
        return Ok(());
    }
    let ci = clips(&tracks[ti])?
        .iter()
        .position(|c| c["id"] == body["clipId"])
        .ok_or_else(|| fail("clip is not on requested ripple track", "/body/clipId"))?;
    let selected = tracks[ti]["clips"][ci].clone();
    let (start, end) = interval(&selected)?;
    let remove = body["type"] == "timeline.ripple_remove";
    let group = selected["linkGroupId"].as_str();
    let mut targets = Vec::new();
    let mut excluded = BTreeSet::new();
    for (index, track) in tracks.iter().enumerate() {
        for (index_clip, clip) in clips(track)?.iter().enumerate() {
            let linked = group.is_some() && clip["linkGroupId"].as_str() == group;
            let media = clip["type"] == "footage" || clip["type"] == "audio";
            if (index == ti && index_clip == ci)
                || (linked && (remove || (media && interval(clip)? == (start, end))))
            {
                locked(track)?;
                targets.push((index, index_clip));
                excluded.insert(clip["id"].as_str().unwrap_or("").to_owned());
            }
        }
    }
    if remove {
        for track in p["tracks"].as_array_mut().unwrap() {
            track["clips"]
                .as_array_mut()
                .ok_or_else(|| fail("clips missing", "/tracks"))?
                .retain(|c| !excluded.contains(c["id"].as_str().unwrap_or("")));
        }
        return move_downstream(p, ti, start, end, start - end, &excluded, true);
    }
    let edge = micros(&body["timeMicros"])?;
    let is_in = body["edge"] == "in";
    if edge < 0 || (is_in && edge >= end) || (!is_in && edge <= start) {
        return Err(fail(
            "trim must leave a positive nonnegative timeline interval",
            "/body/timeMicros",
        ));
    }
    let amount = if is_in { edge - start } else { edge - end };
    let duration = if is_in { end - edge } else { edge - start };
    for (index, index_clip) in targets {
        let clip = &mut p["tracks"][index]["clips"][index_clip];
        if clip["type"] == "footage" || clip["type"] == "audio" {
            if is_in {
                let input = shifted(
                    micros(&clip["sourceInMicros"])?,
                    source_shift(clip, amount)?,
                )?;
                clip["sourceInMicros"] = input.to_string().into();
            }
            clip["durationMicros"] = duration.to_string().into();
            if !is_in && clip.get("sourceOutMicros").is_some() {
                let mut derived = clip.clone();
                derived.as_object_mut().unwrap().remove("sourceOutMicros");
                clip["sourceOutMicros"] = crate::timeline::source_range(&derived)?
                    .1
                    .to_string()
                    .into();
            }
        } else {
            clip["durationMicros"] = duration.to_string().into();
        }
    }
    let (from, to, delta) = if is_in {
        if amount >= 0 {
            (start, edge, -amount)
        } else {
            (start, start, -amount)
        }
    } else if amount >= 0 {
        (end, end, amount)
    } else {
        (edge, end, amount)
    };
    move_downstream(p, ti, from, to, delta, &excluded, false)
}
