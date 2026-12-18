use crate::{
    patch,
    schema::{contract, Contract},
    timeline, truth, variants, EditError, Result,
};
use next_nle_contracts::VariantMatrixResult;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

pub type Snapshot = Arc<Value>;
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub command_id: String,
    pub revision: u64,
    pub command_type: String,
}

/// Retained snapshots a rebase may resolve a variant's declared base revision against.
pub(crate) struct History<'a> {
    current: &'a Value,
    undo: &'a VecDeque<Snapshot>,
    checkpoints: &'a BTreeMap<String, Snapshot>,
}

impl History<'_> {
    /// The live document for its own revision, else a retained snapshot.
    pub(crate) fn snapshot(&self, revision: u64) -> Option<Snapshot> {
        if revision == self.current["revision"].as_u64().unwrap_or(0) {
            return Some(Arc::new(self.current.clone()));
        }
        self.undo
            .iter()
            .chain(self.checkpoints.values())
            .find(|snapshot| snapshot["revision"].as_u64() == Some(revision))
            .cloned()
    }
}

pub struct Editor {
    project: Snapshot,
    undo: VecDeque<Snapshot>,
    redo: Vec<Snapshot>,
    events: VecDeque<Event>,
    checkpoints: BTreeMap<String, Snapshot>,
    history_limit: usize,
}
impl Editor {
    pub fn new(project: Value) -> Result<Self> {
        timeline::validate_project(&project)?;
        Ok(Self {
            project: Arc::new(project),
            undo: VecDeque::new(),
            redo: Vec::new(),
            events: VecDeque::new(),
            checkpoints: BTreeMap::new(),
            history_limit: 128,
        })
    }
    pub fn from_json(input: &str) -> Result<Self> {
        Self::new(crate::project_round_trip(input)?)
    }
    pub fn project(&self) -> &Value {
        &self.project
    }
    pub fn snapshot(&self) -> Snapshot {
        Arc::clone(&self.project)
    }
    pub fn revision(&self) -> u64 {
        self.project["revision"].as_u64().unwrap()
    }
    pub fn events(&self) -> &VecDeque<Event> {
        &self.events
    }
    fn history(&self) -> History<'_> {
        History {
            current: self.project.as_ref(),
            undo: &self.undo,
            checkpoints: &self.checkpoints,
        }
    }
    /// Session-only named immutable snapshots; restoring still requires project.patch.
    pub fn checkpoint(&mut self, name: &str) -> Result<Snapshot> {
        if name.is_empty()
            || name.len() > 128
            || (!self.checkpoints.contains_key(name) && self.checkpoints.len() >= 32)
        {
            return Err(EditError::new(
                "VALIDATION_FAILED",
                "checkpoint capacity/name invalid",
                "/name",
            ));
        }
        let snapshot = self.snapshot();
        self.checkpoints.insert(name.into(), snapshot.clone());
        Ok(snapshot)
    }
    pub fn get_checkpoint(&self, name: &str) -> Option<Snapshot> {
        self.checkpoints.get(name).cloned()
    }
    pub fn apply(&mut self, command: Value) -> Result<Event> {
        contract(Contract::Command).definition("EditorCommand", &command)?;
        let expected = command["expectedRevision"].as_u64().unwrap();
        if expected != self.revision() {
            return Err(EditError {
                code: "REVISION_CONFLICT".into(),
                message: "stale project revision".into(),
                data: json!({"expectedRevision":expected,"actualRevision":self.revision(),"commandId":command["commandId"]}),
                retryable: false,
            });
        }
        let id = command["commandId"].as_str().unwrap();
        let revision = self
            .revision()
            .checked_add(1)
            .ok_or_else(|| EditError::new("VALIDATION_FAILED", "revision overflow", "/revision"))?;
        let kind = command["body"]["type"].as_str().unwrap();
        let mut candidate = match kind {
            "history.undo" => self
                .undo
                .back()
                .ok_or_else(|| EditError::new("NOT_FOUND", "nothing to undo", "/body"))?
                .as_ref()
                .clone(),
            "history.redo" => self
                .redo
                .last()
                .ok_or_else(|| EditError::new("NOT_FOUND", "nothing to redo", "/body"))?
                .as_ref()
                .clone(),
            _ => {
                let mut p = self.project.as_ref().clone();
                let mut coordinates = Vec::new();
                let context = truth::Ctx::new(id, expected, revision);
                let history = self.history();
                mutate(
                    &mut p,
                    &command["body"],
                    &context,
                    &history,
                    &mut coordinates,
                    0,
                )?;
                for field in ["id", "schemaVersion", "createdAt", "revision"] {
                    if p[field] != self.project[field] {
                        return Err(EditError::new(
                            "VALIDATION_FAILED",
                            "immutable project metadata",
                            &format!("/{field}"),
                        ));
                    }
                }
                p
            }
        };
        // The idempotency check runs after the body so a body that cannot be applied reports
        // its own conflict instead of a duplicate-id error; nothing is committed either way.
        if self.events.iter().any(|e| e.command_id == id) {
            return Err(EditError::new(
                "VALIDATION_FAILED",
                "command id already committed",
                "/commandId",
            ));
        }
        candidate["revision"] = revision.into();
        contract(Contract::Project)
            .validate(&candidate)
            .and_then(|_| {
                if !matches!(kind, "history.undo" | "history.redo") {
                    crate::anchors::resolve_persisted(self.project.as_ref(), &mut candidate)?;
                    // Anchor solving runs after the per-command guard, so the committed
                    // candidate is checked against the document the command started from:
                    // a sourced cue may only follow its approved anchor by an exact delta.
                    truth::verify_follow(self.project.as_ref(), &candidate)?;
                }
                timeline::validate_project(&candidate)
            })
            .map_err(|mut e| {
                if kind == "transaction.apply" {
                    e.code = "TRANSACTION_CONFLICT".into();
                    e.data["phase"] = "constraintSolve".into();
                }
                e
            })?;
        match kind {
            "history.undo" => {
                self.undo.pop_back();
                self.redo.push(self.snapshot());
            }
            "history.redo" => {
                self.redo.pop();
                self.undo.push_back(self.snapshot());
            }
            _ => {
                self.undo.push_back(self.snapshot());
                self.redo.clear();
            }
        }
        while self.undo.len() > self.history_limit {
            self.undo.pop_front();
        }
        self.project = Arc::new(candidate);
        let event = Event {
            command_id: id.into(),
            revision,
            command_type: kind.into(),
        };
        self.events.push_back(event.clone());
        while self.events.len() > 4096 {
            self.events.pop_front();
        }
        Ok(event)
    }
    pub fn evaluate_variant(&self, id: Option<&str>) -> Result<Snapshot> {
        let Some(id) = id else {
            return Ok(self.snapshot());
        };
        let variant = self.project["variants"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["id"] == id)
            .ok_or_else(|| EditError::new("NOT_FOUND", "variant missing", "/variantId"))?;
        if variant["baseRevision"] != self.project["revision"] {
            return Err(EditError::new(
                "TRANSACTION_CONFLICT",
                "variant requires explicit rebase",
                "/baseRevision",
            ));
        }
        if variant["enabled"] == false {
            return Ok(self.snapshot());
        }
        let protected = truth::Protected::capture(self.project.as_ref());
        let mut p = self.project.as_ref().clone();
        patch::apply(&mut p, variant["overrides"].as_array().unwrap())?;
        // The legacy single-variant path rejects the same immutable roots the ordered matrix
        // resolver rejects, so neither spelling of an overlay is a weaker door.
        for field in variants::IMMUTABLE {
            if p.get(field) != self.project.get(field) {
                return Err(EditError::new(
                    "VALIDATION_FAILED",
                    "variant changes immutable metadata",
                    &format!("/{field}"),
                ));
            }
        }
        // An overlay is never a back door to raw perception truth.
        truth::guard(&protected, &p, &truth::Allow::default())?;
        timeline::validate_project(&p)?;
        Ok(Arc::new(p))
    }
    /// Read-only ordered matrix evaluation. No mutation, no snapshot token.
    pub fn evaluate_matrix(
        &self,
        expected_revision: u64,
        selection: &Value,
    ) -> Result<VariantMatrixResult> {
        variants::evaluate_matrix(self.project.as_ref(), expected_revision, selection)
    }
    /// Produce a revision-safe body, not a mutation. Array-index drift is a conflict.
    pub fn rebase_variant_body(&self, id: &str) -> Result<Value> {
        let target = self.revision().checked_add(1).ok_or_else(|| {
            EditError::new("VALIDATION_FAILED", "revision overflow", "/baseRevision")
        })?;
        let rebased =
            variants::rebased_variant(self.project.as_ref(), &self.history(), id, target)?;
        Ok(json!({"type":"variants.upsert","variant":rebased}))
    }
}

fn collection_mut<'a>(p: &'a mut Value, key: &str) -> Result<&'a mut Vec<Value>> {
    p[key]
        .as_array_mut()
        .ok_or_else(|| EditError::new("VALIDATION_FAILED", "collection missing", key))
}
fn locate(p: &Value, id: &str) -> Result<(usize, usize)> {
    for (ti, t) in p["tracks"].as_array().unwrap().iter().enumerate() {
        if let Some(ci) = t["clips"]
            .as_array()
            .unwrap()
            .iter()
            .position(|c| c["id"] == id)
        {
            return Ok((ti, ci));
        }
    }
    Err(EditError::new("NOT_FOUND", "clip missing", "/clipId"))
}
fn unlocked(p: &Value, ti: usize) -> Result<()> {
    if p["tracks"][ti]["locked"] == true {
        return Err(EditError::new(
            "TRANSACTION_CONFLICT",
            "track is locked",
            &format!("/tracks/{ti}"),
        ));
    }
    Ok(())
}
fn mutate(
    p: &mut Value,
    b: &Value,
    ctx: &truth::Ctx,
    history: &History,
    coordinates: &mut Vec<usize>,
    depth: usize,
) -> Result<()> {
    if depth > 32 {
        return Err(EditError::new(
            "VALIDATION_FAILED",
            "transaction nesting limit",
            "/commands",
        ));
    }
    let string = |key: &str| b[key].as_str().unwrap_or("");
    let kind = string("type");
    if !matches!(kind, "transaction.apply" | "project.patch") {
        contract(Contract::Project).validate(p)?;
    }
    if kind == "transaction.apply" {
        let commands = b["commands"].as_array().unwrap();
        if commands.len() > 1024 {
            return Err(EditError::new(
                "VALIDATION_FAILED",
                "transaction command limit",
                "/commands",
            ));
        }
        for (i, body) in commands.iter().enumerate() {
            coordinates.push(i);
            mutate(p, body, ctx, history, coordinates, depth + 1).map_err(|mut e| {
                if e.code != "TRANSACTION_CONFLICT" {
                    e.data["causeCode"] = e.code.clone().into();
                    e.code = "TRANSACTION_CONFLICT".into();
                }
                if e.data.get("commandPath").is_none() {
                    e.data["commandPath"] = json!(coordinates);
                }
                e
            })?;
            coordinates.pop();
        }
        return Ok(());
    }

    // Every leaf command is compared against the protected state it found.
    let protected = truth::Protected::capture(p);
    let mut allow = truth::Allow::default();
    match kind {
        "project.patch" => {
            let prior = p.clone();
            patch::apply(p, b["patch"]["operations"].as_array().unwrap())?;
            for t in prior["tracks"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|t| t["locked"] == true)
            {
                let after = p["tracks"]
                    .as_array()
                    .and_then(|ts| ts.iter().find(|a| a["id"] == t["id"]));
                let mut original = t.clone();
                original.as_object_mut().unwrap().remove("locked");
                let mut changed = after.cloned().unwrap_or(Value::Null);
                if let Some(m) = changed.as_object_mut() {
                    m.remove("locked");
                }
                if original != changed {
                    return Err(EditError::new(
                        "TRANSACTION_CONFLICT",
                        "patch changes locked track",
                        "/tracks",
                    ));
                }
            }
        }
        "timeline.insert_clip" => {
            let ti = p["tracks"]
                .as_array()
                .unwrap()
                .iter()
                .position(|t| t["id"] == string("trackId"))
                .ok_or_else(|| EditError::new("NOT_FOUND", "track missing", "/trackId"))?;
            unlocked(p, ti)?;
            p["tracks"][ti]["clips"]
                .as_array_mut()
                .unwrap()
                .push(b["clip"].clone());
            allow.mask = truth::Mask::TIME;
        }
        "timeline.update_clip" | "timeline.remove_clip" => {
            let (ti, ci) = locate(p, string("clipId"))?;
            unlocked(p, ti)?;
            if kind == "timeline.remove_clip" {
                p["tracks"][ti]["clips"].as_array_mut().unwrap().remove(ci);
            } else {
                patch::apply(&mut p["tracks"][ti]["clips"][ci], &[b["patch"].clone()])?;
            }
            allow.mask = truth::Mask::TIME;
        }
        "timeline.set_color_grade" => match b.get("colorGrade") {
            None | Some(Value::Null) => {
                if let Some(object) = p.as_object_mut() {
                    object.remove("colorGrade");
                }
            }
            Some(grade) => {
                timeline::validate_color_grade(grade, "/colorGrade")?;
                p["colorGrade"] = grade.clone();
            }
        },
        "timeline.ripple_insert" | "timeline.ripple_remove" | "timeline.ripple_trim" => {
            crate::ripple::apply(p, b)?;
            allow.mask = truth::Mask::TIME;
        }
        "anchors.upsert" | "cue.link_sfx" | "variants.upsert" | "checkpoints.upsert" => {
            let (key, item) = match kind {
                "anchors.upsert" => ("semanticAnchors", "anchor"),
                "cue.link_sfx" => ("cueToSfx", "cue"),
                "checkpoints.upsert" => ("checkpoints", "checkpoint"),
                _ => ("variants", "variant"),
            };
            if key == "checkpoints" && p.get(key).is_none() {
                p[key] = json!([]);
            }
            let items = collection_mut(p, key)?;
            if let Some(i) = items.iter().position(|v| v["id"] == b[item]["id"]) {
                items[i] = b[item].clone();
            } else {
                items.push(b[item].clone());
            }
        }
        "anchors.remove" | "variants.remove" | "checkpoints.remove" => {
            let (key, id) = match kind {
                "anchors.remove" => ("semanticAnchors", "anchorId"),
                "checkpoints.remove" => ("checkpoints", "checkpointId"),
                _ => ("variants", "variantId"),
            };
            if p.get(key).is_none() {
                return Err(EditError::new("NOT_FOUND", "collection missing", key));
            }
            let items = collection_mut(p, key)?;
            let i = items
                .iter()
                .position(|v| v["id"] == b[id])
                .ok_or_else(|| EditError::new("NOT_FOUND", "object missing", id))?;
            items.remove(i);
        }
        "perception.runs.record" => {
            allow.run = Some(truth::record_run(p, b)?);
        }
        "anchors.propose" => {
            let (anchor, event) = truth::propose(p, b, ctx)?;
            allow.anchor = Some(anchor);
            allow.mask = truth::Mask::ALL;
            allow.events.push(event);
        }
        "anchors.review" => {
            let (anchor, event) = truth::review(p, b, ctx)?;
            allow.anchor = Some(anchor);
            allow.mask = truth::Mask {
                review: true,
                ..truth::Mask::default()
            };
            allow.events.push(event);
        }
        "anchors.override" => {
            let (anchor, event) = truth::override_anchor(p, b, ctx)?;
            allow.anchor = Some(anchor);
            allow.mask = truth::Mask::ALL;
            allow.events.push(event);
        }
        "cue.accept_suggestion" => {
            allow.cue = Some(truth::accept_suggestion(p, b, ctx)?);
        }
        "variants.rebase" => {
            variants::rebase(p, b, ctx, history)?;
        }
        _ => {
            return Err(EditError::new(
                "UNSUPPORTED",
                "history commands may not appear inside a transaction",
                "/body/type",
            ))
        }
    }
    truth::guard(&protected, p, &allow)
}
