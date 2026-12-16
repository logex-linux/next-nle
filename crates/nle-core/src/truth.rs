//! Immutable perception truth: the protected-state guard, the core-derived review journal
//! and the v1.2 document invariants that JSON Schema cannot express.
//!
//! Every mutating command runs [`guard`] against the state captured before it, so
//! `project.patch` roots, `move`/`copy` sources, variant overlays and forged anchor commands
//! cannot rewrite raw runs, the review journal, a sourced anchor's source/confidence/review
//! or a sourced cue's provenance. The only authorized writers are the dedicated v1.2
//! commands implemented in this module, and each of them passes an explicit [`Allow`].

use crate::digest;
use crate::schema::{contract, Contract};
use crate::timeline::micros;
use crate::{EditError, Result};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The only project schema version that may carry v1.2 perception data.
pub const V12: &str = "1.2.0";

/// Identity of the outer `EditorCommand` a mutation belongs to.
#[derive(Debug, Clone)]
pub struct Ctx {
    pub command_id: String,
    pub expected_revision: u64,
    pub applied_revision: u64,
}

impl Ctx {
    pub fn new(command_id: &str, expected_revision: u64, applied_revision: u64) -> Self {
        Self {
            command_id: command_id.to_owned(),
            expected_revision,
            applied_revision,
        }
    }
}

/// Which protected fields the currently running command is allowed to change.
#[derive(Debug, Clone, Copy, Default)]
pub struct Mask {
    /// The anchor's review state (`status`, `actor`, `overriddenFields`).
    pub review: bool,
    /// The anchor's `startMicros`/`endMicros`; timeline commands legitimately shift them.
    pub time: bool,
    /// The anchor's `label` and `bbox`; only the review commands may rewrite them.
    pub shape: bool,
}

impl Mask {
    pub const ALL: Mask = Mask {
        review: true,
        time: true,
        shape: true,
    };
    pub const TIME: Mask = Mask {
        review: false,
        time: true,
        shape: false,
    };
}

/// Explicit authorization for one command's protected-state diff.
#[derive(Debug, Clone, Default)]
pub struct Allow {
    /// The complete run document `perception.runs.record` appends.
    pub run: Option<Value>,
    /// The exact journal events core derived for this command, in order.
    pub events: Vec<Value>,
    /// The single anchor whose masked fields may change.
    pub anchor: Option<String>,
    /// The single cue whose provenance may change.
    pub cue: Option<String>,
    /// Mask applied to `anchor` when set, otherwise to every sourced anchor.
    pub mask: Mask,
}

/// The protected projection of a project document.
#[derive(Debug, Clone, PartialEq)]
pub struct Protected {
    runs: Vec<Value>,
    journal: Vec<Value>,
    /// Every anchor id in document order: a protected position may not be shuffled.
    anchor_order: Vec<String>,
    anchors: Vec<AnchorView>,
    /// Every cue id in document order: an accepted cue may not be displaced either.
    cue_order: Vec<String>,
    cues: Vec<CueView>,
}

#[derive(Debug, Clone, PartialEq)]
struct AnchorView {
    id: String,
    kind: Value,
    confidence: Value,
    source: Value,
    review: Value,
    label: Value,
    start: Value,
    end: Value,
    bbox: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
struct CueView {
    id: String,
    cue_id: Value,
    at: Value,
    sfx: Value,
    gain: Value,
    reason: Value,
    source: Value,
    approval: Value,
}

fn array(value: &Value, key: &str) -> Vec<Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// Whether an object carries perception provenance (`source`) and therefore protected truth.
pub fn is_sourced(object: &Value) -> bool {
    object.get("source").is_some()
}

/// Whether the document carries perception truth only an admitted core command may create.
/// An inline document that does is not admitted by this predicate alone: its review journal
/// still has to locate every sourced anchor and describe the values the anchor carries.
pub fn carries_perception_truth(project: &Value) -> bool {
    let anchors = array(project, "semanticAnchors");
    !array(project, "perceptionRuns").is_empty()
        || !array(project, "perceptionReviewEvents").is_empty()
        || anchors.iter().any(is_sourced)
        || array(project, "cueToSfx").iter().any(is_sourced)
        // Review state without provenance is a perception claim that no run backs.
        || anchors
            .iter()
            .any(|anchor| !is_sourced(anchor) && anchor.get("review").is_some())
}

fn cue_view(cue: &Value) -> CueView {
    CueView {
        id: cue["id"].as_str().unwrap_or_default().to_owned(),
        cue_id: cue["cueId"].clone(),
        at: cue["atMicros"].clone(),
        sfx: cue["sfxAssetId"].clone(),
        gain: cue["gainDb"].clone(),
        reason: cue["reason"].clone(),
        source: cue["source"].clone(),
        approval: cue["approval"].clone(),
    }
}

fn ids(values: &[Value]) -> Vec<String> {
    values
        .iter()
        .map(|value| value["id"].as_str().unwrap_or_default().to_owned())
        .collect()
}

fn anchor_view(anchor: &Value) -> AnchorView {
    AnchorView {
        id: anchor["id"].as_str().unwrap_or_default().to_owned(),
        kind: anchor["kind"].clone(),
        confidence: anchor["confidence"].clone(),
        source: anchor["source"].clone(),
        review: anchor["review"].clone(),
        label: anchor["label"].clone(),
        start: anchor["startMicros"].clone(),
        end: anchor["endMicros"].clone(),
        bbox: anchor.get("bbox").cloned(),
    }
}

impl Protected {
    /// Capture only the protected subset, so an unrelated command never clones the project.
    pub fn capture(project: &Value) -> Self {
        let anchors = array(project, "semanticAnchors");
        let cues = array(project, "cueToSfx");
        Self {
            runs: array(project, "perceptionRuns"),
            journal: array(project, "perceptionReviewEvents"),
            anchor_order: ids(&anchors),
            anchors: anchors
                .iter()
                .filter(|anchor| is_sourced(anchor))
                .map(anchor_view)
                .collect(),
            cue_order: ids(&cues),
            cues: cues
                .iter()
                .filter(|cue| is_sourced(cue))
                .map(cue_view)
                .collect(),
        }
    }
}

fn immutable(message: &str, path: &str) -> EditError {
    let mut error = EditError::new("TRANSACTION_CONFLICT", message, path);
    error.data["reason"] = json!("immutable_target");
    error
}

fn reorder(path: &str) -> EditError {
    let mut error = EditError::new(
        "TRANSACTION_CONFLICT",
        "protected collection order changed",
        path,
    );
    error.data["reason"] = json!("array_index_drift");
    error
}

/// Reject any protected change the command was not authorized to make.
pub fn guard(before: &Protected, after: &Value, allow: &Allow) -> Result<()> {
    let now = Protected::capture(after);

    let mut runs = before.runs.clone();
    if let Some(run) = &allow.run {
        runs.push(run.clone());
    }
    if now.runs != runs {
        return Err(immutable(
            "perception runs are immutable after commit",
            "/perceptionRuns",
        ));
    }

    let mut journal = before.journal.clone();
    journal.extend(allow.events.iter().cloned());
    if now.journal != journal {
        return Err(immutable(
            "the review journal is derived by core only",
            "/perceptionReviewEvents",
        ));
    }

    compare_anchors(before, &now, allow)?;
    compare_cues(before, &now, allow)?;
    Ok(())
}

fn mask_for(allow: &Allow, id: &str) -> Mask {
    match &allow.anchor {
        Some(target) if target == id => allow.mask,
        Some(_) => Mask::default(),
        None => allow.mask,
    }
}

/// A protected position is displaced when the ids both documents share are ordered
/// differently, or when a surviving id was duplicated. Appending a genuinely new member at
/// the end keeps every shared position, so it stays compatible.
fn displaced(before: &[String], after: &[String]) -> bool {
    let retained: Vec<&String> = after.iter().filter(|id| before.contains(id)).collect();
    let expected: Vec<&String> = before.iter().filter(|id| after.contains(id)).collect();
    retained != expected
}

fn compare_anchors(before: &Protected, after: &Protected, allow: &Allow) -> Result<()> {
    for old in &before.anchors {
        if !after.anchors.iter().any(|anchor| anchor.id == old.id) {
            return Err(immutable(
                "a sourced anchor cannot be removed",
                "/semanticAnchors",
            ));
        }
    }
    // A sourced anchor may not be shuffled past a manual one by remove+reinsert or `move`
    // either, so the whole protected order is compared, not only the sourced subsequence.
    if displaced(&before.anchor_order, &after.anchor_order) {
        return Err(reorder("/semanticAnchors"));
    }
    for old in &before.anchors {
        let new = after
            .anchors
            .iter()
            .find(|anchor| anchor.id == old.id)
            .expect("membership checked above");
        let mask = mask_for(allow, &old.id);
        let path = format!("/semanticAnchors/{}", old.id);
        if new.source != old.source || new.confidence != old.confidence || new.kind != old.kind {
            return Err(immutable(
                "sourced anchor identity, kind and confidence are immutable",
                &path,
            ));
        }
        if !mask.review && new.review != old.review {
            return Err(immutable(
                "sourced anchor review state changes only through anchors.review",
                &path,
            ));
        }
        if !mask.time && (new.start != old.start || new.end != old.end) {
            return Err(immutable(
                "sourced anchor times change only through anchors.override",
                &path,
            ));
        }
        if !mask.shape && (new.label != old.label || new.bbox != old.bbox) {
            return Err(immutable(
                "sourced anchor label and bbox change only through anchors.override",
                &path,
            ));
        }
    }
    for new in &after.anchors {
        if before.anchors.iter().any(|old| old.id == new.id) {
            continue;
        }
        if allow.anchor.as_deref() != Some(new.id.as_str()) {
            return Err(immutable(
                "a sourced anchor is created only by anchors.propose",
                "/semanticAnchors",
            ));
        }
    }
    Ok(())
}

fn compare_cues(before: &Protected, after: &Protected, allow: &Allow) -> Result<()> {
    for old in &before.cues {
        if !after.cues.iter().any(|cue| cue.id == old.id) {
            return Err(immutable("a sourced cue cannot be removed", "/cueToSfx"));
        }
    }
    if displaced(&before.cue_order, &after.cue_order) {
        return Err(reorder("/cueToSfx"));
    }
    for old in &before.cues {
        let new = after
            .cues
            .iter()
            .find(|cue| cue.id == old.id)
            .expect("membership checked above");
        // Only `cue.accept_suggestion` may rewrite an accepted cue at all.
        if allow.cue.as_deref() == Some(old.id.as_str()) {
            continue;
        }
        cue_follow(before, after, old, new)?;
    }
    for new in &after.cues {
        if before.cues.iter().any(|old| old.id == new.id) {
            continue;
        }
        if allow.cue.as_deref() != Some(new.id.as_str()) {
            return Err(immutable(
                "a sourced cue is created only by cue.accept_suggestion",
                "/cueToSfx",
            ));
        }
    }
    Ok(())
}

/// The only legal change to an already accepted cue: its time follows the approved anchor
/// that produced it by exactly the same delta, and the acceptance itself — source, approval,
/// asset, gain and algorithm — stays byte-identical. Anything else is not a follow.
fn cue_follow(before: &Protected, after: &Protected, old: &CueView, new: &CueView) -> Result<()> {
    let path = format!("/cueToSfx/{}", old.id);
    for (field, previous, current) in [
        ("cueId", &old.cue_id, &new.cue_id),
        ("sfxAssetId", &old.sfx, &new.sfx),
        ("gainDb", &old.gain, &new.gain),
        ("reason", &old.reason, &new.reason),
        ("source", &old.source, &new.source),
        ("approval", &old.approval, &new.approval),
    ] {
        if previous != current {
            return Err(immutable(
                "an accepted cue keeps its source, approval and gain",
                &format!("{path}/{field}"),
            ));
        }
    }
    if old.at == new.at {
        return Ok(());
    }
    let at_path = format!("{path}/atMicros");
    let time = |value: &Value| {
        micros(value).map_err(|_| immutable("a cue time is canonical microseconds", &at_path))
    };
    let cue_delta = i128::from(time(&new.at)?) - i128::from(time(&old.at)?);
    let anchor_id = old.source["anchorId"].as_str().unwrap_or_default();
    let (Some(previous), Some(current)) = (
        before.anchors.iter().find(|anchor| anchor.id == anchor_id),
        after.anchors.iter().find(|anchor| anchor.id == anchor_id),
    ) else {
        return Err(immutable(
            "a followed cue needs its sourced anchor",
            &at_path,
        ));
    };
    if current.review["status"] != json!("approved")
        || current.source["runId"] != old.source["runId"]
        || current.source["observationId"] != old.source["observationId"]
    {
        return Err(immutable(
            "a followed cue needs its approved anchor source",
            &at_path,
        ));
    }
    let shift = i128::from(time(&current.start)?) - i128::from(time(&previous.start)?);
    if cue_delta != shift {
        return Err(immutable(
            "a cue time follows its approved anchor exactly",
            &at_path,
        ));
    }
    Ok(())
}

/// The persisted acceptance boundary: after anchor solving, the only change to a sourced cue
/// is the exact follow shift. The solver runs outside the per-command guard, so the committed
/// candidate is compared against the document the command started from.
pub(crate) fn verify_follow(before: &Value, after: &Value) -> Result<()> {
    let before = Protected::capture(before);
    let after = Protected::capture(after);
    for old in &before.cues {
        if let Some(new) = after.cues.iter().find(|cue| cue.id == old.id) {
            cue_follow(&before, &after, old, new)?;
        }
    }
    Ok(())
}

fn conflict(message: &str, path: &str) -> EditError {
    EditError::new("TRANSACTION_CONFLICT", message, path)
}

fn missing(message: &str, path: &str) -> EditError {
    EditError::new("NOT_FOUND", message, path)
}

fn invalid(message: &str, path: &str) -> EditError {
    EditError::new("VALIDATION_FAILED", message, path)
}

/// v1.2 commands cannot inject their fields into a pre-1.2 document, and core never bumps
/// the declared version on their behalf.
pub fn require_v12(project: &Value) -> Result<()> {
    if matches!(project["schemaVersion"].as_str(), Some("1.2.0" | "1.3.0")) {
        return Ok(());
    }
    Err(EditError::new(
        "UNSUPPORTED",
        "v1.2 perception data requires schemaVersion 1.2.0",
        "/schemaVersion",
    ))
}

fn find_run<'a>(project: &'a Value, id: &str) -> Option<&'a Value> {
    project["perceptionRuns"]
        .as_array()?
        .iter()
        .find(|run| run["id"] == id)
}

fn find_observation<'a>(run: &'a Value, id: &str) -> Option<&'a Value> {
    run["observations"]
        .as_array()?
        .iter()
        .find(|observation| observation["observationId"] == id)
}

fn anchor_index(project: &Value, id: &str) -> Option<usize> {
    project["semanticAnchors"]
        .as_array()?
        .iter()
        .position(|anchor| anchor["id"] == id)
}

fn canvas_exists(project: &Value, id: &Value) -> bool {
    project["canvases"]
        .as_array()
        .is_some_and(|canvases| canvases.iter().any(|canvas| canvas["id"] == *id))
}

fn variant_exists(project: &Value, id: &Value) -> bool {
    project["variants"]
        .as_array()
        .is_some_and(|variants| variants.iter().any(|variant| variant["id"] == *id))
}

/// Validate a tagged `VariantSelection` against the project's own variants.
fn check_selection(project: &Value, selection: &Value, path: &str) -> Result<()> {
    match selection["kind"].as_str() {
        Some("base") => Ok(()),
        Some("single") => {
            if variant_exists(project, &selection["variantId"]) {
                Ok(())
            } else {
                Err(invalid("selection names an unknown variant", path))
            }
        }
        Some("matrix") => {
            let Some(ids) = selection["variantIds"].as_array() else {
                return Err(invalid("matrix selection requires variantIds", path));
            };
            if ids.is_empty() {
                return Err(invalid("an empty matrix is not base", path));
            }
            let mut seen = BTreeSet::new();
            for id in ids {
                if !seen.insert(id.as_str().unwrap_or_default()) {
                    return Err(invalid("duplicate matrix variant id", path));
                }
                if !variant_exists(project, id) {
                    return Err(invalid("selection names an unknown variant", path));
                }
            }
            Ok(())
        }
        _ => Err(invalid("unknown variant selection", path)),
    }
}

/// Typed perception rectangle: finite, positive and inside the unit square.
fn measurement_rect(value: &Value, path: &str) -> Result<()> {
    let number = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite() && (0.0..=1.0).contains(n))
    };
    let (x, y, width, height) = (number("x"), number("y"), number("width"), number("height"));
    let (Some(x), Some(y), Some(width), Some(height)) = (x, y, width, height) else {
        return Err(invalid(
            "rectangle coordinates must be finite numbers in [0, 1]",
            path,
        ));
    };
    if width <= 0.0 || height <= 0.0 {
        return Err(invalid("measurement rectangle needs a positive size", path));
    }
    if x + width > 1.0 || y + height > 1.0 {
        return Err(invalid("rectangle extends outside normalized canvas", path));
    }
    Ok(())
}

fn check_observation(observation: &Value, path: &str) -> Result<()> {
    let start = micros(&observation["startMicros"])?;
    let end = micros(&observation["endMicros"])?;
    if end < start {
        return Err(invalid("inverted observation interval", path));
    }
    if let Some(bbox) = observation.get("bbox") {
        measurement_rect(bbox, &format!("{path}/bbox"))?;
    }
    Ok(())
}

/// `perception.runs.record`: append one complete, admitted run.
pub fn record_run(project: &mut Value, body: &Value) -> Result<Value> {
    require_v12(project)?;
    let run = body
        .get("run")
        .cloned()
        .ok_or_else(|| invalid("a complete run is required", "/run"))?;
    contract(Contract::Command).definition("PerceptionRun", &run)?;
    let id = run["id"].as_str().unwrap_or_default().to_owned();
    if find_run(project, &id).is_some() {
        return Err(conflict(
            "a recorded run is immutable; its id is already taken",
            "/run/id",
        ));
    }
    if run["projectId"] != project["id"] {
        return Err(invalid("run belongs to another project", "/run/projectId"));
    }
    if !canvas_exists(project, &run["canvasId"]) {
        return Err(invalid("run canvas is missing", "/run/canvasId"));
    }
    let revision = project["revision"].as_u64().unwrap_or(0);
    match run["sourceRevision"].as_u64() {
        Some(source) if source <= revision => {}
        _ => {
            return Err(invalid(
                "run source revision is in the future",
                "/run/sourceRevision",
            ))
        }
    }
    check_selection(project, &run["selection"], "/run/selection")?;
    let observations = run["observations"]
        .as_array()
        .ok_or_else(|| invalid("run observations are required", "/run/observations"))?;
    let mut ids = BTreeSet::new();
    for (index, observation) in observations.iter().enumerate() {
        let path = format!("/run/observations/{index}");
        if !ids.insert(observation["observationId"].as_str().unwrap_or_default()) {
            return Err(invalid("duplicate observation id", &path));
        }
        check_observation(observation, &path)?;
    }
    if project.get("perceptionRuns").is_none() {
        project["perceptionRuns"] = json!([]);
    }
    project["perceptionRuns"]
        .as_array_mut()
        .ok_or_else(|| invalid("runs collection is not an array", "/perceptionRuns"))?
        .push(run.clone());
    Ok(run)
}

/// Append one core-derived journal entry; the guard then verifies the exact append.
fn push_event(project: &mut Value, event: &Value) -> Result<()> {
    if project.get("perceptionReviewEvents").is_none() {
        project["perceptionReviewEvents"] = json!([]);
    }
    project["perceptionReviewEvents"]
        .as_array_mut()
        .ok_or_else(|| invalid("journal is not an array", "/perceptionReviewEvents"))?
        .push(event.clone());
    Ok(())
}

fn anchor_values(anchor: &Value) -> Value {
    let mut values = json!({
        "label": anchor["label"],
        "startMicros": anchor["startMicros"],
        "endMicros": anchor["endMicros"],
    });
    if let Some(bbox) = anchor.get("bbox") {
        values["bbox"] = bbox.clone();
    }
    values
}

fn event(ctx: &Ctx, anchor_id: &str, run_id: &str, observation_id: &str, actor: &str) -> Value {
    json!({
        "eventId": ctx.command_id,
        "anchorId": anchor_id,
        "runId": run_id,
        "observationId": observation_id,
        "actor": actor,
        "expectedRevision": ctx.expected_revision,
        "appliedRevision": ctx.applied_revision,
        "status": "proposed",
        "fields": [],
        "before": Value::Null,
        "after": Value::Null,
    })
}

fn sourced_anchor<'a>(project: &'a Value, id: &str) -> Result<&'a Value> {
    let index =
        anchor_index(project, id).ok_or_else(|| missing("anchor is missing", "/anchorId"))?;
    let anchor = &project["semanticAnchors"][index];
    if anchor.get("source").is_none() {
        return Err(invalid(
            "a manual anchor carries no perception review state",
            "/anchorId",
        ));
    }
    Ok(anchor)
}

/// `anchors.propose`: copy an identified semantic observation into a sourced anchor.
pub fn propose(project: &mut Value, body: &Value, ctx: &Ctx) -> Result<(String, Value)> {
    require_v12(project)?;
    let run_id = body["runId"].as_str().unwrap_or_default().to_owned();
    let observation_id = body["observationId"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let actor = body["actor"].as_str().unwrap_or_default().to_owned();
    if actor.is_empty() {
        return Err(invalid("an actor is required", "/actor"));
    }
    let recorded =
        find_run(project, &run_id).ok_or_else(|| missing("run is not recorded", "/runId"))?;
    let observation = find_observation(recorded, &observation_id)
        .ok_or_else(|| missing("observation is not part of the run", "/observationId"))?;
    if observation["classification"] != "semantic" {
        return Err(invalid(
            "only a semantic observation can be proposed as an anchor",
            "/observationId",
        ));
    }
    let anchor_id = body["anchorId"]
        .as_str()
        .filter(|id| !id.is_empty())
        .unwrap_or(&observation_id)
        .to_owned();
    // A proposal is the single admission of an observation into the journal. Re-proposing it,
    // under its own id or under a new alias, would reset a review decision and rewrite the
    // proposal history, so it is a conflict before anything changes.
    let already_proposed = project["semanticAnchors"]
        .as_array()
        .is_some_and(|anchors| {
            anchors.iter().any(|anchor| {
                anchor["source"]["runId"] == json!(run_id)
                    && anchor["source"]["observationId"] == json!(observation_id)
            })
        });
    if already_proposed {
        return Err(conflict(
            "this observation is already proposed as an anchor",
            "/observationId",
        ));
    }
    if anchor_index(project, &anchor_id).is_some() {
        return Err(conflict(
            "anchor id is already taken by different truth",
            "/anchorId",
        ));
    }
    let mut anchor = json!({
        "id": anchor_id,
        "kind": observation["kind"],
        "label": observation["label"],
        "startMicros": observation["startMicros"],
        "endMicros": observation["endMicros"],
        "confidence": observation["confidence"],
        "source": {"runId": run_id, "observationId": observation_id},
        "review": {"status": "proposed", "actor": actor},
    });
    if let Some(bbox) = observation.get("bbox") {
        anchor["bbox"] = bbox.clone();
    }
    let values = anchor_values(&anchor);
    project["semanticAnchors"]
        .as_array_mut()
        .ok_or_else(|| invalid("anchors collection missing", "/semanticAnchors"))?
        .push(anchor);
    let mut entry = event(ctx, &anchor_id, &run_id, &observation_id, &actor);
    entry["fields"] = json!(["label", "startMicros", "endMicros", "bbox"]);
    entry["before"] = values.clone();
    entry["after"] = values;
    push_event(project, &entry)?;
    Ok((anchor_id, entry))
}

/// `anchors.review`: explicitly approve or reject a proposal.
pub fn review(project: &mut Value, body: &Value, ctx: &Ctx) -> Result<(String, Value)> {
    require_v12(project)?;
    let anchor_id = body["anchorId"].as_str().unwrap_or_default().to_owned();
    let actor = body["actor"].as_str().unwrap_or_default().to_owned();
    let status = body["status"].as_str().unwrap_or_default();
    if actor.is_empty() {
        return Err(invalid("an actor is required", "/actor"));
    }
    if !matches!(status, "approved" | "rejected") {
        return Err(invalid(
            "a review decision is approved or rejected",
            "/status",
        ));
    }
    let index = anchor_index(project, &anchor_id)
        .ok_or_else(|| missing("anchor is missing", "/anchorId"))?;
    if project["semanticAnchors"][index].get("source").is_none() {
        return Err(invalid(
            "a manual anchor carries no perception review state",
            "/anchorId",
        ));
    }
    let before = anchor_values(&project["semanticAnchors"][index]);
    project["semanticAnchors"][index]["review"]["status"] = json!(status);
    project["semanticAnchors"][index]["review"]["actor"] = json!(actor);
    let after = anchor_values(&project["semanticAnchors"][index]);
    let (run_id, observation_id) = {
        let source = &project["semanticAnchors"][index]["source"];
        (
            source["runId"].as_str().unwrap_or_default().to_owned(),
            source["observationId"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
        )
    };
    let mut entry = event(ctx, &anchor_id, &run_id, &observation_id, &actor);
    entry["status"] = json!(status);
    entry["before"] = before;
    entry["after"] = after;
    if let Some(rationale) = body.get("rationale") {
        entry["rationale"] = rationale.clone();
    }
    push_event(project, &entry)?;
    Ok((anchor_id, entry))
}

/// `anchors.override`: rewrite only label, times and bbox of an approved sourced anchor.
pub fn override_anchor(project: &mut Value, body: &Value, ctx: &Ctx) -> Result<(String, Value)> {
    require_v12(project)?;
    let anchor_id = body["anchorId"].as_str().unwrap_or_default().to_owned();
    let actor = body["actor"].as_str().unwrap_or_default().to_owned();
    if actor.is_empty() {
        return Err(invalid("an actor is required", "/actor"));
    }
    let index = anchor_index(project, &anchor_id)
        .ok_or_else(|| missing("anchor is missing", "/anchorId"))?;
    if project["semanticAnchors"][index].get("source").is_none() {
        return Err(invalid(
            "a manual anchor carries no perception review state",
            "/anchorId",
        ));
    }
    if project["semanticAnchors"][index]["review"]["status"] != "approved" {
        return Err(conflict(
            "an override requires an approved anchor",
            "/anchorId",
        ));
    }
    let before = anchor_values(&project["semanticAnchors"][index]);
    let operations = body["patch"]["operations"]
        .as_array()
        .ok_or_else(|| invalid("override operations are required", "/patch/operations"))?;
    let mut fields: Vec<&str> = Vec::new();
    for (index_of_op, operation) in operations.iter().enumerate() {
        let path = format!("/patch/operations/{index_of_op}");
        let value = operation.get("value");
        let field = match (operation["op"].as_str(), operation["path"].as_str()) {
            (Some("replace"), Some("/label")) => {
                match value.and_then(Value::as_str) {
                    Some(label) if !label.is_empty() => {
                        project["semanticAnchors"][index]["label"] = json!(label)
                    }
                    _ => return Err(invalid("a label must be a non-empty string", &path)),
                }
                "label"
            }
            (Some("replace"), Some("/startMicros")) => {
                let time = micros(value.unwrap_or(&Value::Null))?;
                project["semanticAnchors"][index]["startMicros"] = json!(time.to_string());
                "startMicros"
            }
            (Some("replace"), Some("/endMicros")) => {
                let time = micros(value.unwrap_or(&Value::Null))?;
                project["semanticAnchors"][index]["endMicros"] = json!(time.to_string());
                "endMicros"
            }
            (Some("replace" | "add"), Some("/bbox")) => {
                let bbox = value.ok_or_else(|| invalid("a bbox value is required", &path))?;
                measurement_rect(bbox, &path)?;
                project["semanticAnchors"][index]["bbox"] = bbox.clone();
                "bbox"
            }
            (Some("remove"), Some("/bbox")) => {
                project["semanticAnchors"][index]
                    .as_object_mut()
                    .ok_or_else(|| invalid("anchor is not an object", &path))?
                    .remove("bbox");
                "bbox"
            }
            _ => {
                return Err(invalid(
                    "only label, startMicros, endMicros and bbox are overridable",
                    &path,
                ))
            }
        };
        if !fields.contains(&field) {
            fields.push(field);
        }
    }
    let start = micros(&project["semanticAnchors"][index]["startMicros"])?;
    let end = micros(&project["semanticAnchors"][index]["endMicros"])?;
    if end < start {
        return Err(invalid("inverted anchor interval", "/endMicros"));
    }
    let mut overridden: Vec<Value> = project["semanticAnchors"][index]["review"]
        .get("overriddenFields")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for field in &fields {
        let name = json!(field);
        if !overridden.contains(&name) {
            overridden.push(name);
        }
    }
    project["semanticAnchors"][index]["review"]["overriddenFields"] = Value::Array(overridden);
    // The override journals a fresh approved decision by this actor, so the anchor's review
    // actor moves with it; the previous actor survives only in the earlier journal events.
    project["semanticAnchors"][index]["review"]["actor"] = json!(actor);
    let after = anchor_values(&project["semanticAnchors"][index]);
    let source = project["semanticAnchors"][index]["source"].clone();
    let mut entry = event(
        ctx,
        &anchor_id,
        source["runId"].as_str().unwrap_or_default(),
        source["observationId"].as_str().unwrap_or_default(),
        &actor,
    );
    entry["status"] = json!("approved");
    entry["fields"] = json!(fields);
    entry["before"] = before;
    entry["after"] = after;
    if let Some(rationale) = body.get("rationale") {
        entry["rationale"] = rationale.clone();
    }
    push_event(project, &entry)?;
    Ok((anchor_id, entry))
}

/// Canonical cue-suggestion hash: `sha256` over the sorted-key JSON of the suggestion
/// without its own `suggestionHash`.
pub fn cue_suggestion_hash(suggestion: &Value) -> Result<String> {
    let mut payload = suggestion
        .as_object()
        .ok_or_else(|| invalid("a suggestion is an object", "/suggestion"))?
        .clone();
    payload.remove("suggestionHash");
    Ok(digest::digest(&Value::Object(payload)))
}

/// `cue.accept_suggestion`: recompute the whole suggestion against the current project.
pub fn accept_suggestion(project: &mut Value, body: &Value, ctx: &Ctx) -> Result<String> {
    require_v12(project)?;
    let suggestion = body
        .get("suggestion")
        .ok_or_else(|| invalid("a suggestion is required", "/suggestion"))?;
    let actor = body["actor"]
        .as_str()
        .filter(|actor| !actor.is_empty())
        .ok_or_else(|| invalid("an actor is required", "/actor"))?
        .to_owned();
    let text = |key: &str| suggestion[key].as_str().unwrap_or_default().to_owned();
    if text("projectId") != project["id"].as_str().unwrap_or_default() {
        return Err(conflict(
            "suggestion belongs to another project",
            "/suggestion/projectId",
        ));
    }
    if suggestion["sourceRevision"].as_u64() != Some(ctx.expected_revision) {
        return Err(conflict(
            "suggestion is stale for this revision",
            "/suggestion/sourceRevision",
        ));
    }
    let run_id = text("runId");
    let observation_id = text("observationId");
    let anchor_id = text("anchorId");
    let recorded =
        find_run(project, &run_id).ok_or_else(|| missing("run is not recorded", "/runId"))?;
    if recorded["projectId"] != project["id"] {
        return Err(conflict(
            "the recorded run belongs to another project",
            "/suggestion/runId",
        ));
    }
    let observation = find_observation(recorded, &observation_id)
        .ok_or_else(|| missing("observation is not part of the run", "/observationId"))?;
    let anchor = sourced_anchor(project, &anchor_id)?;
    if anchor["source"]["runId"] != json!(run_id)
        || anchor["source"]["observationId"] != json!(observation_id)
    {
        return Err(conflict(
            "suggestion does not name the anchor's own source",
            "/suggestion/anchorId",
        ));
    }
    if anchor["review"]["status"] != "approved" {
        return Err(conflict(
            "only an approved anchor can be linked to a cue",
            "/suggestion/anchorId",
        ));
    }
    if !["subject", "beat", "action"].contains(&anchor["kind"].as_str().unwrap_or_default()) {
        return Err(conflict(
            "only an approved subject, beat or action anchor can be linked to a cue",
            "/suggestion/anchorId",
        ));
    }
    if observation["classification"] != "semantic" {
        return Err(conflict(
            "only a semantic observation can back a cue suggestion",
            "/suggestion/observationId",
        ));
    }
    if text("cueId") != anchor_id {
        return Err(conflict(
            "the cue id is the approved anchor id",
            "/suggestion/cueId",
        ));
    }
    if text("reason") != "approved-anchor-audio-v1" {
        return Err(conflict(
            "unexpected cue suggestion algorithm",
            "/suggestion/reason",
        ));
    }
    let at = micros(&suggestion["atMicros"])?;
    let start = micros(&anchor["startMicros"])?;
    let end = micros(&anchor["endMicros"])?;
    if at < start || at >= end {
        return Err(conflict(
            "suggestion time is outside the approved anchor interval",
            "/suggestion/atMicros",
        ));
    }
    // The fixed `approved-anchor-audio-v1` recipe always suggests at the anchor start.
    if at != start {
        return Err(conflict(
            "suggestion time is not the approved anchor start",
            "/suggestion/atMicros",
        ));
    }
    // The recorded run is the authoritative canvas/selection context of the suggestion.
    if recorded["canvasId"] != suggestion["canvasId"] {
        return Err(conflict(
            "suggestion canvas differs from the recorded run",
            "/suggestion/canvasId",
        ));
    }
    if recorded["selection"] != suggestion["selection"] {
        return Err(conflict(
            "suggestion selection differs from the recorded run",
            "/suggestion/selection",
        ));
    }
    if !canvas_exists(project, &suggestion["canvasId"]) {
        return Err(conflict(
            "suggestion canvas is missing",
            "/suggestion/canvasId",
        ));
    }
    check_selection(project, &suggestion["selection"], "/suggestion/selection")?;
    let Some(asset) = project["assets"].as_array().and_then(|assets| {
        assets
            .iter()
            .find(|asset| asset["id"] == suggestion["sfxAssetId"])
    }) else {
        return Err(conflict(
            "suggestion asset is missing",
            "/suggestion/sfxAssetId",
        ));
    };
    if asset["kind"] != "audio" {
        return Err(conflict(
            "suggestion asset is not an audio asset of this project",
            "/suggestion/sfxAssetId",
        ));
    }
    if !suggestion["confidence"]
        .as_f64()
        .is_some_and(|confidence| confidence.is_finite() && (0.0..=1.0).contains(&confidence))
    {
        return Err(invalid(
            "confidence must be in [0, 1]",
            "/suggestion/confidence",
        ));
    }
    if suggestion["confidence"].as_f64() != anchor["confidence"].as_f64()
        || anchor["confidence"].as_f64() != observation["confidence"].as_f64()
    {
        return Err(conflict(
            "suggestion confidence is not the approved observation confidence",
            "/suggestion/confidence",
        ));
    }
    if suggestion["gainDb"].as_f64() != Some(0.0) {
        return Err(conflict(
            "the approved anchor audio recipe uses 0 dB",
            "/suggestion/gainDb",
        ));
    }
    // Recompute the recipe's deterministic identity against the current project and run.
    let expected_suggestion_id = digest::deterministic_uuid(&json!({
        "recipe": "approved-anchor-audio-v1",
        "projectId": project["id"],
        "sourceRevision": ctx.expected_revision,
        "runId": run_id,
        "observationId": observation_id,
        "anchorId": anchor_id,
        "atMicros": anchor["startMicros"],
        "sfxAssetId": suggestion["sfxAssetId"],
        "canvasId": suggestion["canvasId"],
        "selection": suggestion["selection"],
    }));
    if text("suggestionId") != expected_suggestion_id {
        return Err(conflict(
            "suggestion id is not the deterministic result for this project and source run",
            "/suggestion/suggestionId",
        ));
    }
    if cue_suggestion_hash(suggestion)? != text("suggestionHash") {
        return Err(conflict(
            "suggestion hash does not match its canonical payload",
            "/suggestion/suggestionHash",
        ));
    }
    let cue_id = text("suggestionId");
    // Acceptance creates the cue once: a second acceptance would rewrite an approval receipt.
    if project["cueToSfx"]
        .as_array()
        .is_some_and(|cues| cues.iter().any(|cue| cue["id"] == json!(cue_id)))
    {
        return Err(conflict(
            "this cue id is already taken by an accepted or linked cue",
            "/suggestion/suggestionId",
        ));
    }
    let cue = json!({
        "id": cue_id,
        "cueId": anchor_id,
        "atMicros": suggestion["atMicros"],
        "sfxAssetId": suggestion["sfxAssetId"],
        "gainDb": suggestion["gainDb"],
        "reason": suggestion["reason"],
        "source": {
            "runId": run_id,
            "observationId": observation_id,
            "anchorId": anchor_id,
            "suggestionId": suggestion["suggestionId"],
            "canvasId": suggestion["canvasId"],
            "selection": suggestion["selection"],
            "suggestionHash": suggestion["suggestionHash"],
            "confidence": suggestion["confidence"],
        },
        "approval": {"actor": actor, "approvedRevision": ctx.applied_revision},
    });
    let cues = project["cueToSfx"]
        .as_array_mut()
        .ok_or_else(|| invalid("cue collection missing", "/cueToSfx"))?;
    cues.push(cue);
    Ok(cue_id)
}

fn canonical_micros(value: &Value, path: &str) -> Result<i64> {
    micros(value).map_err(|_| invalid("perception times must be canonical microseconds", path))
}

/// The review journal is the only authority for a sourced anchor's review state: it has to
/// locate the anchor's own source observation, and its last entry has to describe exactly the
/// status, actor and values the anchor carries. A review field that no journal event produced
/// cannot be swapped in, and `overriddenFields` cannot claim an override nobody performed.
fn check_anchor_journal(path: &str, anchor: &Value, journal: &[Value]) -> Result<()> {
    let id = anchor["id"].as_str().unwrap_or_default();
    let events: Vec<&Value> = journal
        .iter()
        .filter(|entry| entry["anchorId"].as_str() == Some(id))
        .collect();
    let Some(last) = events.last() else {
        return Err(invalid(
            "a sourced anchor requires a review journal event",
            &format!("{path}/review"),
        ));
    };
    let review = &anchor["review"];
    if last["status"] != review["status"] {
        return Err(invalid(
            "the journal's last status must be the anchor's review status",
            &format!("{path}/review/status"),
        ));
    }
    if last["actor"] != review["actor"] {
        return Err(invalid(
            "the journal's last actor must be the anchor's review actor",
            &format!("{path}/review/actor"),
        ));
    }
    if last["after"]["label"] != anchor["label"] {
        return Err(invalid(
            "the journal's last label must be the anchor's label",
            &format!("{path}/label"),
        ));
    }
    if last["after"].get("bbox") != anchor.get("bbox") {
        return Err(invalid(
            "the journal's last bbox must be the anchor's bbox",
            &format!("{path}/bbox"),
        ));
    }
    // Times are pinned to the recorded interval: a timeline command translates the whole
    // interval, so a moved edge that changes the duration is not an authorized shift.
    let start = canonical_micros(&anchor["startMicros"], &format!("{path}/startMicros"))?;
    let end = canonical_micros(&anchor["endMicros"], &format!("{path}/endMicros"))?;
    let recorded_start = canonical_micros(
        &last["after"]["startMicros"],
        &format!("{path}/startMicros"),
    )?;
    let recorded_end = canonical_micros(&last["after"]["endMicros"], &format!("{path}/endMicros"))?;
    if i128::from(start) - i128::from(recorded_start) != i128::from(end) - i128::from(recorded_end)
    {
        return Err(invalid(
            "sourced anchor times must follow the journal interval",
            &format!("{path}/startMicros"),
        ));
    }
    // `overriddenFields` is the journal's own claim: the union of the fields the approved
    // review commands actually changed, in first-change order.
    let mut overridden: Vec<String> = Vec::new();
    for entry in &events {
        if entry["status"] != json!("approved") {
            continue;
        }
        for field in entry["fields"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            if let Some(name) = field.as_str() {
                if !overridden.iter().any(|seen| seen == name) {
                    overridden.push(name.to_owned());
                }
            }
        }
    }
    let declared: Vec<String> = review
        .get("overriddenFields")
        .and_then(Value::as_array)
        .map(|fields| {
            fields
                .iter()
                .filter_map(|field| field.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    if declared != overridden {
        return Err(invalid(
            "overridden fields must match the journal's overrides",
            &format!("{path}/review/overriddenFields"),
        ));
    }
    Ok(())
}

/// Core-enforced v1.2 document invariants. Runs on load and on every committed write.
pub fn validate(project: &Value) -> Result<()> {
    if !carries_perception_truth(project) {
        return Ok(());
    }
    if !matches!(project["schemaVersion"].as_str(), Some("1.2.0" | "1.3.0")) {
        return Err(invalid(
            "v1.2 perception data requires schemaVersion 1.2.0 or 1.3.0",
            "/schemaVersion",
        ));
    }
    let runs = array(project, "perceptionRuns");
    let journal = array(project, "perceptionReviewEvents");
    let anchors = array(project, "semanticAnchors");
    let cues = array(project, "cueToSfx");

    let revision = project["revision"].as_u64().unwrap_or(0);
    let mut run_ids = BTreeSet::new();
    let mut observations: BTreeMap<(&str, &str), &Value> = BTreeMap::new();
    for (index, run) in runs.iter().enumerate() {
        let path = format!("/perceptionRuns/{index}");
        let id = run["id"].as_str().unwrap_or_default();
        if !run_ids.insert(id) {
            return Err(invalid("duplicate run id", &path));
        }
        if run["projectId"] != project["id"] {
            return Err(invalid("run belongs to another project", &path));
        }
        if !canvas_exists(project, &run["canvasId"]) {
            return Err(invalid("run canvas is missing", &path));
        }
        if !run["sourceRevision"]
            .as_u64()
            .is_some_and(|source| source <= revision)
        {
            return Err(invalid("run source revision is in the future", &path));
        }
        check_selection(project, &run["selection"], &path)?;
        for (position, observation) in run["observations"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .enumerate()
        {
            let observation_path = format!("{path}/observations/{position}");
            check_observation(observation, &observation_path)?;
            let observation_id = observation["observationId"].as_str().unwrap_or_default();
            if observations
                .insert((id, observation_id), observation)
                .is_some()
            {
                return Err(invalid("duplicate observation id", &observation_path));
            }
        }
    }

    for (index, anchor) in anchors.iter().enumerate() {
        let path = format!("/semanticAnchors/{index}");
        let Some(source) = anchor.get("source") else {
            // Legacy and manual anchors keep their pre-1.2 semantics, but a review block
            // without provenance claims perception review state that no run backs.
            if anchor.get("review").is_some() {
                return Err(invalid(
                    "a manual anchor carries no perception review state",
                    &format!("{path}/review"),
                ));
            }
            continue;
        };
        let run_id = source["runId"].as_str().unwrap_or_default();
        let observation_id = source["observationId"].as_str().unwrap_or_default();
        let observation = *observations
            .get(&(run_id, observation_id))
            .ok_or_else(|| invalid("sourced anchor has no immutable run link", &path))?;
        if observation["classification"] != "semantic" {
            return Err(invalid(
                "a sourced anchor must come from a semantic observation",
                &path,
            ));
        }
        if anchor["kind"] != observation["kind"] {
            return Err(invalid(
                "sourced anchor kind must match its observation",
                &path,
            ));
        }
        if anchor["confidence"].as_f64() != observation["confidence"].as_f64() {
            return Err(invalid(
                "a sourced anchor keeps its raw observation confidence",
                &format!("{path}/confidence"),
            ));
        }
        if anchor.get("review").is_none() {
            return Err(invalid("a sourced anchor requires review state", &path));
        }
        match anchor.get("bbox") {
            Some(bbox) => measurement_rect(bbox, &format!("{path}/bbox"))?,
            None if anchor["kind"] == "subject" => {
                return Err(invalid(
                    "a sourced subject anchor requires a bbox",
                    &format!("{path}/bbox"),
                ))
            }
            None => {}
        }
        check_anchor_journal(&path, anchor, &journal)?;
    }

    for (index, cue) in cues.iter().enumerate() {
        let Some(source) = cue.get("source") else {
            continue;
        };
        let path = format!("/cueToSfx/{index}");
        let approval = cue.get("approval").filter(|approval| approval.is_object());
        let approved = approval.is_some_and(|approval| {
            approval["actor"]
                .as_str()
                .is_some_and(|actor| !actor.is_empty())
                && approval["approvedRevision"].as_u64().is_some()
        });
        if !approved {
            return Err(invalid(
                "a sourced cue requires an explicit approval",
                &path,
            ));
        }
        let run_id = source["runId"].as_str().unwrap_or_default();
        let observation_id = source["observationId"].as_str().unwrap_or_default();
        let observation = *observations
            .get(&(run_id, observation_id))
            .ok_or_else(|| invalid("sourced cue has no immutable run link", &path))?;
        let run = find_run(project, run_id)
            .ok_or_else(|| invalid("sourced cue has no immutable run link", &path))?;
        if run["canvasId"] != source["canvasId"] {
            return Err(invalid(
                "a sourced cue canvas must match its recorded run",
                &format!("{path}/source/canvasId"),
            ));
        }
        if run["selection"] != source["selection"] {
            return Err(invalid(
                "a sourced cue selection must match its recorded run",
                &format!("{path}/source/selection"),
            ));
        }
        let anchor_id = source["anchorId"].as_str().unwrap_or_default();
        let anchor = anchors
            .iter()
            .find(|anchor| anchor["id"] == anchor_id)
            .ok_or_else(|| invalid("sourced cue anchor is missing", &path))?;
        if anchor["review"]["status"] != "approved" {
            return Err(invalid("a sourced cue requires an approved anchor", &path));
        }
        // The acceptance receipt is the approved anchor itself: one identity, one source and
        // the raw observation confidence, never an authored substitute.
        if cue["cueId"] != json!(anchor_id) {
            return Err(invalid(
                "a sourced cue is identified by its approved anchor",
                &format!("{path}/cueId"),
            ));
        }
        if anchor["source"]["runId"] != json!(run_id)
            || anchor["source"]["observationId"] != json!(observation_id)
        {
            return Err(invalid(
                "a sourced cue shares its anchor's run link",
                &format!("{path}/source"),
            ));
        }
        if cue["reason"] != json!("approved-anchor-audio-v1") {
            return Err(invalid(
                "a sourced cue keeps the approved suggestion algorithm",
                &format!("{path}/reason"),
            ));
        }
        if source["confidence"] != anchor["confidence"]
            || observation["confidence"] != source["confidence"]
        {
            return Err(invalid(
                "a sourced cue keeps its raw observation confidence",
                &format!("{path}/source/confidence"),
            ));
        }
        if !cue["gainDb"]
            .as_f64()
            .is_some_and(|gain| gain.is_finite() && (-60.0..=12.0).contains(&gain))
        {
            return Err(invalid(
                "sourced cue gain must be in [-60, 12]",
                &format!("{path}/gainDb"),
            ));
        }
        if !canvas_exists(project, &source["canvasId"]) {
            return Err(invalid("sourced cue canvas is missing", &path));
        }
        check_selection(project, &source["selection"], &path)?;
        let Some(asset) = project["assets"]
            .as_array()
            .and_then(|assets| assets.iter().find(|asset| asset["id"] == cue["sfxAssetId"]))
        else {
            return Err(invalid("sourced cue asset is missing", &path));
        };
        if asset["kind"] != "audio" {
            return Err(invalid(
                "a sourced cue requires an audio asset",
                &format!("{path}/sfxAssetId"),
            ));
        }
    }

    for (index, entry) in journal.iter().enumerate() {
        let path = format!("/perceptionReviewEvents/{index}");
        // A journal event is the record of exactly one applied command.
        let applied = match (
            entry["expectedRevision"].as_u64(),
            entry["appliedRevision"].as_u64(),
        ) {
            (Some(expected), Some(applied)) if applied == expected.saturating_add(1) => applied,
            _ => {
                return Err(invalid(
                    "a journal event belongs to exactly one revision",
                    &format!("{path}/appliedRevision"),
                ))
            }
        };
        if applied > revision {
            return Err(invalid(
                "journal revision is in the future",
                &format!("{path}/appliedRevision"),
            ));
        }
        let anchor_id = entry["anchorId"].as_str().unwrap_or_default();
        let anchor = anchors
            .iter()
            .find(|anchor| anchor["id"] == anchor_id)
            .ok_or_else(|| invalid("journal entry has no anchor", &path))?;
        if anchor.get("source").is_none() {
            return Err(invalid("journal entries belong to sourced anchors", &path));
        }
        let run_id = entry["runId"].as_str().unwrap_or_default();
        let observation_id = entry["observationId"].as_str().unwrap_or_default();
        if !observations.contains_key(&(run_id, observation_id)) {
            return Err(invalid("journal entry has no immutable run link", &path));
        }
        // The journal records the anchor's own source, never an unrelated observation.
        if anchor["source"]["runId"] != json!(run_id)
            || anchor["source"]["observationId"] != json!(observation_id)
        {
            return Err(invalid(
                "journal entry does not match the anchor source",
                &path,
            ));
        }
        for side in ["before", "after"] {
            if let Some(bbox) = entry[side].get("bbox") {
                measurement_rect(bbox, &format!("{path}/{side}/bbox"))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> Value {
        json!({
            "schemaVersion": "1.2.0",
            "id": "11111111-1111-4111-8111-111111111111",
            "revision": 1,
            "canvases": [{"id": "22222222-2222-4222-8222-222222222222"}],
            "assets": [],
            "semanticAnchors": [
                {"id": "55555555-5555-4555-8555-555555555555", "kind": "subject",
                 "label": "manual", "startMicros": "0", "endMicros": "1000000",
                 "confidence": 0.5}
            ],
            "cueToSfx": [],
            "variants": [],
            "perceptionRuns": [],
            "perceptionReviewEvents": []
        })
    }

    #[test]
    fn guard_rejects_protected_changes_and_accepts_the_authorized_ones() {
        let mut before = project();
        before["semanticAnchors"][0]["source"] = json!({"runId": "44444444-4444-4444-8444-444444444444",
                   "observationId": "44444444-4444-4444-8444-444444444445"});
        before["semanticAnchors"][0]["review"] = json!({"status": "approved", "actor": "editor"});
        let protected = Protected::capture(&before);

        // A generic mutation may not touch confidence, review, label or times.
        for mutate in [
            |value: &mut Value| value["semanticAnchors"][0]["confidence"] = json!(0.1),
            |value: &mut Value| value["semanticAnchors"][0]["review"]["status"] = json!("rejected"),
            |value: &mut Value| value["semanticAnchors"][0]["label"] = json!("forged"),
            |value: &mut Value| value["semanticAnchors"][0]["startMicros"] = json!("5"),
            |value: &mut Value| value["perceptionRuns"] = json!([{"id": "forged"}]),
            |value: &mut Value| value["perceptionReviewEvents"] = json!([{"eventId": "forged"}]),
            |value: &mut Value| value["semanticAnchors"] = json!([]),
        ] {
            let mut after = before.clone();
            mutate(&mut after);
            let error = guard(&protected, &after, &Allow::default())
                .expect_err("a protected change must be rejected");
            assert_eq!(error.code, "TRANSACTION_CONFLICT");
        }

        // Timeline commands legitimately shift times, nothing else.
        let mut shifted = before.clone();
        shifted["semanticAnchors"][0]["startMicros"] = json!("250000");
        guard(
            &protected,
            &shifted,
            &Allow {
                mask: Mask::TIME,
                ..Allow::default()
            },
        )
        .expect("a timeline shift is authorized");

        // The review commands may rewrite their masked fields for their own anchor only.
        let mut overridden = before.clone();
        overridden["semanticAnchors"][0]["label"] = json!("performer");
        overridden["semanticAnchors"][0]["review"]["overriddenFields"] = json!(["label"]);
        guard(
            &protected,
            &overridden,
            &Allow {
                anchor: Some("55555555-5555-4555-8555-555555555555".to_owned()),
                mask: Mask::ALL,
                ..Allow::default()
            },
        )
        .expect("an authorized override");
        assert!(guard(
            &protected,
            &overridden,
            &Allow {
                anchor: Some("55555555-5555-4555-8555-555555555556".to_owned()),
                mask: Mask::ALL,
                ..Allow::default()
            }
        )
        .is_err());

        // A new sourced anchor appears only through the authorized command.
        let mut added = before.clone();
        added["semanticAnchors"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "id": "55555555-5555-4555-8555-555555555557", "kind": "beat",
                "label": "x", "startMicros": "0", "endMicros": "1", "confidence": 0.5,
                "source": {"runId": "a", "observationId": "b"},
                "review": {"status": "proposed", "actor": "editor"}
            }));
        assert!(guard(&protected, &added, &Allow::default()).is_err());
        guard(
            &protected,
            &added,
            &Allow {
                anchor: Some("55555555-5555-4555-8555-555555555557".to_owned()),
                mask: Mask::ALL,
                ..Allow::default()
            },
        )
        .expect("an authorized proposal");
    }

    #[test]
    fn the_approved_v12_fixture_satisfies_the_core_invariants() {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../packages/contracts/fixtures/project-v12.valid.json"
        ))
        .expect("approved v1.2 fixture");
        validate(&fixture).expect("the approved v1.2 document is internally consistent");

        // Every link the chain relies on is enforced, not just recorded.
        for mutate in [
            |value: &mut Value| {
                value["perceptionRuns"][0]["observations"][0]["classification"] = json!("saliency")
            },
            |value: &mut Value| {
                value["perceptionRuns"][0]["projectId"] =
                    json!("11111111-1111-4111-8111-111111111115")
            },
            |value: &mut Value| value["perceptionRuns"][0]["sourceRevision"] = json!(9),
            |value: &mut Value| {
                value["perceptionReviewEvents"][0]["observationId"] =
                    json!("44444444-4444-4444-8444-444444444446")
            },
            |value: &mut Value| value["cueToSfx"][0]["approval"] = Value::Null,
            |value: &mut Value| value["semanticAnchors"][1]["bbox"]["y"] = json!(0.9),
        ] {
            let mut broken = fixture.clone();
            mutate(&mut broken);
            assert!(
                validate(&broken).is_err(),
                "a broken perception chain must not load"
            );
        }
    }

    #[test]
    fn the_version_gate_keeps_v12_fields_out_of_older_documents() {
        let mut older = project();
        older["schemaVersion"] = json!("1.1.0");
        validate(&older).expect("a pre-1.2 document without perception data is unchanged");
        older["perceptionRuns"] = json!([{"id": "44444444-4444-4444-8444-444444444444"}]);
        assert_eq!(validate(&older).unwrap_err().code, "VALIDATION_FAILED");
        assert_eq!(require_v12(&older).unwrap_err().code, "UNSUPPORTED");
    }

    #[test]
    fn the_suggestion_hash_covers_every_identity_field() {
        let suggestion = json!({
            "suggestionId": "88888888-8888-4888-8888-888888888888",
            "projectId": "11111111-1111-4111-8111-111111111111",
            "sourceRevision": 4,
            "runId": "44444444-4444-4444-8444-444444444444",
            "observationId": "44444444-4444-4444-8444-444444444445",
            "anchorId": "55555555-5555-4555-8555-555555555555",
            "cueId": "55555555-5555-4555-8555-555555555555",
            "atMicros": "100000",
            "sfxAssetId": "33333333-3333-4333-8333-333333333334",
            "gainDb": 0,
            "reason": "approved-anchor-audio-v1",
            "confidence": 0.91,
            "canvasId": "22222222-2222-4222-8222-222222222222",
            "selection": {"kind": "base"}
        });
        let hash = cue_suggestion_hash(&suggestion).expect("hash");
        assert!(hash.starts_with("sha256:"));
        assert_eq!(hash, cue_suggestion_hash(&suggestion).expect("stable"));
        let mut reordered = serde_json::Map::new();
        for key in [
            "selection",
            "canvasId",
            "confidence",
            "reason",
            "gainDb",
            "sfxAssetId",
            "atMicros",
            "cueId",
            "anchorId",
            "observationId",
            "runId",
            "sourceRevision",
            "projectId",
            "suggestionId",
        ] {
            reordered.insert(key.to_owned(), suggestion[key].clone());
        }
        assert_eq!(
            hash,
            cue_suggestion_hash(&Value::Object(reordered)).expect("key order is presentation")
        );
        let mut tampered = suggestion.clone();
        tampered["atMicros"] = json!("100001");
        assert_ne!(
            hash,
            cue_suggestion_hash(&tampered).expect("tamper detected")
        );
    }
}
