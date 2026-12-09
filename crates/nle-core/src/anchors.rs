//! Pure dependency solving. Source-clock/session bindings produce EditorCommand
//! patches; approved v1.1 clip AnchorRefs are solved on private editor candidates.
use crate::{patch, timeline::micros, EditError, Result};
use serde_json::{json, Value};

#[derive(Debug, Clone)]
pub struct AnchorRef {
    pub anchor_id: String,
    pub at_end: bool,
    pub offset_micros: i64,
}
#[derive(Debug, Clone)]
pub struct SourceAnchor {
    pub anchor_id: String,
    pub clip_id: String,
    pub source_start: i64,
    pub source_end: i64,
}
#[derive(Debug, Clone)]
pub struct ClipBinding {
    pub clip_id: String,
    pub anchor: AnchorRef,
}
#[derive(Debug, Clone)]
pub struct CueBinding {
    pub cue_id: String,
    pub anchor: AnchorRef,
}

pub fn resolve_anchors(
    project: &Value,
    sources: &[SourceAnchor],
    clips: &[ClipBinding],
    cues: &[CueBinding],
) -> Result<Vec<Value>> {
    let missing = |what| EditError::new("TRANSACTION_CONFLICT", what, "/bindings");
    let mut candidate = project.clone();
    let mut operations = Vec::new();
    for source in sources {
        let clip = candidate["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|t| t["clips"].as_array().unwrap())
            .find(|c| c["id"] == source.clip_id)
            .ok_or_else(|| missing("bound source clip removed"))?;
        let (input, out) = crate::timeline::source_range(clip)?;
        if source.source_start < input
            || source.source_end > out
            || source.source_end < source.source_start
        {
            return Err(missing("bound anchor trimmed out of source interval"));
        }
        let rate = &clip["playbackRate"];
        let (n, d) = if clip["type"] == "footage" {
            (
                rate["numerator"].as_i64().unwrap(),
                rate["denominator"].as_i64().unwrap(),
            )
        } else {
            (1, 1)
        };
        let start = micros(&clip["startMicros"])?;
        let map = |s: i64| {
            i64::try_from(i128::from(start) + i128::from(s - input) * i128::from(d) / i128::from(n))
                .map_err(|_| missing("anchor time overflow"))
        };
        let i = candidate["semanticAnchors"]
            .as_array()
            .unwrap()
            .iter()
            .position(|a| a["id"] == source.anchor_id)
            .ok_or_else(|| missing("anchor removed"))?;
        for (key, t) in [
            ("startMicros", map(source.source_start)?),
            ("endMicros", map(source.source_end)?),
        ] {
            let op = json!({"op":"replace","path":format!("/semanticAnchors/{i}/{key}"),"value":t.to_string()});
            patch::apply_one(&mut candidate, &op)?;
            operations.push(op);
        }
    }
    let resolve = |r: &AnchorRef| -> Result<i64> {
        let a = candidate["semanticAnchors"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == r.anchor_id)
            .ok_or_else(|| missing("anchor reference missing"))?;
        micros(&a[if r.at_end { "endMicros" } else { "startMicros" }])?
            .checked_add(r.offset_micros)
            .ok_or_else(|| missing("anchor offset overflow"))
    };
    for binding in clips {
        let (ti, ci) = candidate["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .find_map(|(ti, t)| {
                t["clips"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .position(|c| c["id"] == binding.clip_id)
                    .map(|ci| (ti, ci))
            })
            .ok_or_else(|| missing("bound clip removed"))?;
        operations.push(json!({"op":"replace","path":format!("/tracks/{ti}/clips/{ci}/startMicros"),"value":resolve(&binding.anchor)?.to_string()}));
    }
    for binding in cues {
        let i = candidate["cueToSfx"]
            .as_array()
            .unwrap()
            .iter()
            .position(|c| c["id"] == binding.cue_id)
            .ok_or_else(|| missing("bound SFX removed"))?;
        operations.push(json!({"op":"replace","path":format!("/cueToSfx/{i}/atMicros"),"value":resolve(&binding.anchor)?.to_string()}));
    }
    patch::apply(&mut candidate, &operations)?;
    crate::timeline::validate_project(&candidate)?;
    Ok(operations)
}

/// Follow preserves the caller's existing temporal offset. Attach uses the explicit
/// offset from anchor start. Avoid is a spatial hint, not a temporal mutation.
pub(crate) fn resolve_persisted(before: &Value, candidate: &mut Value) -> Result<()> {
    use std::collections::BTreeMap;
    let old_anchors: BTreeMap<_, _> = before["semanticAnchors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| (a["id"].as_str().unwrap(), a))
        .collect();
    let anchors: BTreeMap<String, i64> = candidate["semanticAnchors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| Ok((a["id"].as_str().unwrap().into(), micros(&a["startMicros"])?)))
        .collect::<Result<_>>()?;
    let old_clips: BTreeMap<_, _> = before["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|t| t["clips"].as_array().unwrap())
        .map(|c| (c["id"].as_str().unwrap(), c))
        .collect();
    let mut moved = BTreeMap::new();
    for (ti, track) in candidate["tracks"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        let locked = track["locked"] == true;
        for (ci, clip) in track["clips"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .enumerate()
        {
            let Some(refs) = clip["anchorRefs"].as_array() else {
                continue;
            };
            let original = micros(&clip["startMicros"])?;
            let mut target = None;
            for (ri, r) in refs.iter().enumerate() {
                let path = format!("/tracks/{ti}/clips/{ci}/anchorRefs/{ri}");
                let conflict = |m| EditError::new("TRANSACTION_CONFLICT", m, &path);
                let id = r["anchorId"].as_str().unwrap();
                let at = *anchors
                    .get(id)
                    .ok_or_else(|| conflict("anchor reference removed"))?;
                let mode = r["mode"].as_str().unwrap_or("follow");
                if mode == "avoid" {
                    continue;
                }
                let next = if mode == "attach" {
                    at.checked_add(r.get("offsetMicros").map(micros).transpose()?.unwrap_or(0))
                        .ok_or_else(|| conflict("anchor offset overflow"))?
                } else if let (Some(old_anchor), Some(old_clip)) = (
                    old_anchors.get(id),
                    old_clips.get(clip["id"].as_str().unwrap()),
                ) {
                    if old_clip["startMicros"] == clip["startMicros"] {
                        let delta = at
                            .checked_sub(micros(&old_anchor["startMicros"])?)
                            .ok_or_else(|| conflict("anchor delta overflow"))?;
                        original
                            .checked_add(delta)
                            .ok_or_else(|| conflict("follow time overflow"))?
                    } else {
                        original
                    }
                } else {
                    original
                };
                if next < 0 || target.is_some_and(|prior| prior != next) {
                    return Err(conflict(
                        "anchor constraints disagree or move before timeline zero",
                    ));
                }
                target = Some(next);
            }
            if let Some(next) = target.filter(|t| *t != original) {
                if locked {
                    return Err(EditError::new(
                        "TRANSACTION_CONFLICT",
                        "anchor solve affects a locked track",
                        &format!("/tracks/{ti}"),
                    ));
                }
                moved.insert(clip["id"].as_str().unwrap().to_owned(), next - original);
                clip["startMicros"] = next.to_string().into();
            }
        }
    }
    for cue in candidate["cueToSfx"].as_array_mut().unwrap() {
        let id = cue["cueId"].as_str().unwrap();
        let delta = if let Some(delta) = moved.get(id) {
            Some(*delta)
        } else if let (Some(old), Some(next)) = (old_anchors.get(id), anchors.get(id)) {
            let unchanged = before["cueToSfx"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["id"] == cue["id"])
                .is_some_and(|c| c["atMicros"] == cue["atMicros"]);
            if unchanged {
                Some(next - micros(&old["startMicros"])?)
            } else {
                None
            }
        } else {
            None
        };
        if let Some(delta) = delta {
            let at = micros(&cue["atMicros"])?
                .checked_add(delta)
                .filter(|t| *t >= 0)
                .ok_or_else(|| {
                    EditError::new(
                        "TRANSACTION_CONFLICT",
                        "bound Cue SFX time overflow",
                        "/cueToSfx",
                    )
                })?;
            cue["atMicros"] = at.to_string().into();
        }
    }
    Ok(())
}
