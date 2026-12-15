//! Ordered variant matrix evaluation and atomic rebase.
//!
//! Both paths share one stable-identity resolver: every array segment of a `path` or `from`
//! pointer is decoded through the collection's own IDs before any value is compared, so an
//! insertion, deletion or displacement cannot be mistaken for "the same element with the
//! same value". A pointer whose identity cannot be proven fails closed.

use crate::digest;
use crate::editor::History;
use crate::patch;
use crate::schema::{contract, Contract};
use crate::truth::{Allow, Ctx, Protected};
use crate::{EditError, Result};
use next_nle_contracts::{
    JsonPatchOp, Project, VariantConflict, VariantConflictReason, VariantMatrixConflict,
    VariantMatrixEvaluated, VariantMatrixLayer, VariantMatrixResult, VariantSelection,
};
use serde_json::{json, Value};

/// Collections whose array elements carry a stable ID that survives reordering. Every other
/// array (streams, trials, id lists, free-form props) has no provable identity.
const ID_BEARING: [&str; 10] = [
    "canvases",
    "tracks",
    "clips",
    "assets",
    "semanticAnchors",
    "cueToSfx",
    "variants",
    "checkpoints",
    "perceptionRuns",
    "perceptionReviewEvents",
];

/// Project members an overlay may never write.
pub(crate) const IMMUTABLE: [&str; 6] = [
    "id",
    "schemaVersion",
    "createdAt",
    "updatedAt",
    "revision",
    "perceptionRuns",
];

/// Why a pointer or an overlay could not be replayed against the current document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rejection {
    /// The indexed element is no longer the element the base document addressed.
    ArrayIndexDrift,
    /// The pointer no longer addresses provable identity at all.
    UnprovableIdentity,
    /// The overlay writes project identity, metadata or protected truth.
    ImmutableTarget,
}

impl Rejection {
    fn reason(self) -> VariantConflictReason {
        match self {
            Self::ArrayIndexDrift => VariantConflictReason::ArrayIndexDrift,
            Self::UnprovableIdentity => VariantConflictReason::UnprovableIdentity,
            Self::ImmutableTarget => VariantConflictReason::ImmutableTarget,
        }
    }
}

/// One structured rebase/evaluation conflict.
#[derive(Debug, Clone)]
pub(crate) struct Conflict {
    pub variant_id: String,
    pub other_variant_id: Option<String>,
    pub base_revision: u64,
    pub target_revision: u64,
    pub op: JsonPatchOp,
    pub path: String,
    pub from: Option<String>,
    pub reason: VariantConflictReason,
    pub base_value: Option<Value>,
    pub current_value: Option<Value>,
}

fn op_of(op: &Value) -> JsonPatchOp {
    match op["op"].as_str() {
        Some("add") => JsonPatchOp::Add,
        Some("remove") => JsonPatchOp::Remove,
        Some("move") => JsonPatchOp::Move,
        Some("copy") => JsonPatchOp::Copy,
        Some("test") => JsonPatchOp::Test,
        _ => JsonPatchOp::Replace,
    }
}

impl Conflict {
    fn new(
        variant_id: &str,
        other: Option<&str>,
        base_revision: u64,
        target_revision: u64,
        op: JsonPatchOp,
        path: &str,
        reason: VariantConflictReason,
    ) -> Self {
        Self {
            variant_id: variant_id.to_owned(),
            other_variant_id: other.map(str::to_owned),
            base_revision,
            target_revision,
            op,
            path: path.to_owned(),
            from: None,
            reason,
            base_value: None,
            current_value: None,
        }
    }

    fn typed(&self) -> VariantConflict {
        VariantConflict {
            variant_id: self.variant_id.clone(),
            other_variant_id: self.other_variant_id.clone(),
            base_revision: self.base_revision,
            target_revision: self.target_revision,
            op: self.op,
            path: self.path.clone(),
            from: self.from.clone(),
            reason: self.reason.clone(),
            base_value: self.base_value.clone(),
            current_value: self.current_value.clone(),
        }
    }

    pub fn to_json(&self) -> Value {
        serde_json::to_value(self.typed()).unwrap_or(Value::Null)
    }

    pub fn to_error(&self) -> EditError {
        let message = match self.reason {
            VariantConflictReason::CrossLayerOverlap => {
                "two overlays write overlapping paths".to_owned()
            }
            VariantConflictReason::MissingBase => "variant base snapshot is unavailable".to_owned(),
            VariantConflictReason::StaleBase => "variant base revision is stale".to_owned(),
            VariantConflictReason::ValueMismatch => {
                "variant rebase overlaps an upstream edit".to_owned()
            }
            VariantConflictReason::ArrayIndexDrift => {
                "array index no longer addresses the same element".to_owned()
            }
            VariantConflictReason::ImmutableTarget => {
                "overlay targets immutable project state".to_owned()
            }
            VariantConflictReason::UnprovableIdentity => {
                "pointer identity cannot be proven".to_owned()
            }
            _ => "variant conflict".to_owned(),
        };
        let mut error = EditError::new("TRANSACTION_CONFLICT", message, &self.path);
        error.data = self.to_json();
        error.data["path"] = json!(self.path);
        error
    }
}

fn id_key(collection: Option<&str>) -> Option<&'static str> {
    match collection {
        Some("observations") => Some("observationId"),
        Some(name) if ID_BEARING.contains(&name) => Some("id"),
        _ => None,
    }
}

fn is_immutable(path: &str) -> bool {
    match patch::tokens(path) {
        Ok(parts) => match parts.first() {
            None => true,
            Some(first) => IMMUTABLE.contains(&first.as_str()) || first == "perceptionReviewEvents",
        },
        Err(_) => true,
    }
}

fn id_at<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

/// Verify that `path` still addresses the same document position in `current`.
fn resolve(base: &Value, current: &Value, path: &str) -> std::result::Result<(), Rejection> {
    let parts = patch::tokens(path).map_err(|_| Rejection::UnprovableIdentity)?;
    let mut base_cursor = base;
    let mut current_cursor = current;
    let mut collection: Option<&str> = None;
    for token in &parts {
        match (base_cursor, current_cursor) {
            (Value::Object(base_map), Value::Object(current_map)) => {
                base_cursor = base_map.get(token).ok_or(Rejection::UnprovableIdentity)?;
                current_cursor = current_map.get(token).ok_or(Rejection::ArrayIndexDrift)?;
                collection = Some(token.as_str());
            }
            (Value::Array(base_items), Value::Array(current_items)) => {
                let index = patch::index_of(token, base_items.len())
                    .map_err(|_| Rejection::UnprovableIdentity)?;
                let base_element = base_items.get(index).ok_or(Rejection::UnprovableIdentity)?;
                match id_key(collection) {
                    Some(key) => {
                        let wanted =
                            id_at(base_element, key).ok_or(Rejection::UnprovableIdentity)?;
                        let current_element =
                            current_items.get(index).ok_or(Rejection::ArrayIndexDrift)?;
                        if id_at(current_element, key) != Some(wanted) {
                            return Err(Rejection::ArrayIndexDrift);
                        }
                        // The identity must be unique in both documents, otherwise the
                        // pointer cannot prove which element it addresses.
                        let count = |items: &Vec<Value>| {
                            items
                                .iter()
                                .filter(|item| id_at(item, key) == Some(wanted))
                                .count()
                        };
                        if count(base_items) != 1 || count(current_items) != 1 {
                            return Err(Rejection::UnprovableIdentity);
                        }
                        // Every enclosing position up to this one must hold the same IDs.
                        let base_ids = base_items[..=index].iter().map(|item| id_at(item, key));
                        let current_ids =
                            current_items[..=index].iter().map(|item| id_at(item, key));
                        if base_ids.ne(current_ids) {
                            return Err(Rejection::ArrayIndexDrift);
                        }
                        base_cursor = base_element;
                        current_cursor = current_element;
                    }
                    None => {
                        // A nested array without stable identity must be unchanged.
                        if base_items != current_items {
                            return Err(Rejection::UnprovableIdentity);
                        }
                        base_cursor = base_element;
                        current_cursor = &current_items[index];
                    }
                }
            }
            _ => return Err(Rejection::UnprovableIdentity),
        }
    }
    Ok(())
}

fn parent_pointer(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some((parent, _)) => parent,
        None => path,
    }
}

fn overlaps(left: &str, right: &str) -> bool {
    if left == right {
        return true;
    }
    let nested = |outer: &str, inner: &str| {
        inner.len() > outer.len()
            && inner.starts_with(outer)
            && (outer.is_empty() || inner.as_bytes().get(outer.len()) == Some(&b'/'))
    };
    nested(left, right) || nested(right, left)
}

fn pointer_targets(op: &Value) -> Vec<&str> {
    ["path", "from"]
        .iter()
        .filter_map(|key| op[key].as_str())
        .collect()
}

/// One base/current pair shared by every layer of a rebase or a matrix evaluation.
pub(crate) struct Replay<'a> {
    pub base: &'a Value,
    pub current: &'a Value,
    pub base_revision: u64,
    pub target_revision: u64,
}

impl Replay<'_> {
    /// Replay one overlay operation against the base and current documents.
    pub fn check(&self, variant_id: &str, other: Option<&str>, op: &Value) -> Option<Conflict> {
        let path = op["path"].as_str().unwrap_or_default();
        let from = op["from"].as_str();
        let rejection = |target: &str, why: Rejection| {
            let mut conflict = Conflict::new(
                variant_id,
                other,
                self.base_revision,
                self.target_revision,
                op_of(op),
                target,
                why.reason(),
            );
            conflict.from = from.map(str::to_owned);
            conflict.base_value = patch::read(self.base, target).ok().cloned();
            conflict.current_value = patch::read(self.current, target).ok().cloned();
            conflict
        };
        if is_immutable(path) || from.is_some_and(is_immutable) {
            return Some(rejection(path, Rejection::ImmutableTarget));
        }
        // The overlay must still be a well-formed operation against the base document, and
        // applying it to that base may never rewrite protected perception truth.
        let protected = Protected::capture(self.base);
        let mut scratch = self.base.clone();
        if patch::apply_one(&mut scratch, op).is_err() {
            return Some(rejection(path, Rejection::UnprovableIdentity));
        }
        if crate::truth::guard(&protected, &scratch, &Allow::default()).is_err() {
            return Some(rejection(path, Rejection::ImmutableTarget));
        }
        let mismatch = |target: &str| {
            let mut conflict = Conflict::new(
                variant_id,
                other,
                self.base_revision,
                self.target_revision,
                op_of(op),
                target,
                VariantConflictReason::ValueMismatch,
            );
            conflict.from = from.map(str::to_owned);
            conflict.base_value = patch::read(self.base, target).ok().cloned();
            conflict.current_value = patch::read(self.current, target).ok().cloned();
            conflict
        };
        // `from` is an identity of its own and must still address the same value.
        if let Some(from) = from {
            if let Err(why) = resolve(self.base, self.current, from) {
                return Some(rejection(from, why));
            }
            if patch::read(self.base, from).ok() != patch::read(self.current, from).ok() {
                return Some(mismatch(from));
            }
        }
        // `add` and the destination of `move`/`copy` compare their parent container,
        // because the addressed element may not exist yet.
        let compared = match op["op"].as_str() {
            Some("add" | "move" | "copy") => parent_pointer(path),
            _ => path,
        };
        if let Err(why) = resolve(self.base, self.current, compared) {
            return Some(rejection(compared, why));
        }
        if patch::read(self.base, compared).ok() != patch::read(self.current, compared).ok() {
            return Some(mismatch(compared));
        }
        None
    }
}

fn variant_of<'a>(project: &'a Value, id: &str) -> Option<&'a Value> {
    project["variants"]
        .as_array()?
        .iter()
        .find(|variant| variant["id"] == id)
}

fn overrides(variant: &Value) -> &[Value] {
    variant["overrides"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// Rebased body for one variant, shared by the legacy helper and the atomic command.
pub(crate) fn rebased_variant(
    project: &Value,
    history: &History,
    id: &str,
    target_revision: u64,
) -> Result<Value> {
    let variant = variant_of(project, id)
        .ok_or_else(|| EditError::new("NOT_FOUND", "variant missing", "/variantId"))?;
    let base_revision = variant["baseRevision"].as_u64().unwrap_or(0);
    let base = history.snapshot(base_revision).ok_or_else(|| {
        Conflict::new(
            id,
            None,
            base_revision,
            target_revision,
            JsonPatchOp::Test,
            "",
            VariantConflictReason::MissingBase,
        )
        .to_error()
    })?;
    let replay = Replay {
        base: base.as_ref(),
        current: project,
        base_revision,
        target_revision,
    };
    for op in overrides(variant) {
        if let Some(conflict) = replay.check(id, None, op) {
            return Err(conflict.to_error());
        }
    }
    let mut rebased = variant.clone();
    rebased["baseRevision"] = json!(target_revision);
    Ok(rebased)
}

/// `variants.rebase`: rebase every selected overlay to `expectedRevision + 1`, all or none.
pub(crate) fn rebase(
    project: &mut Value,
    body: &Value,
    ctx: &Ctx,
    history: &History,
) -> Result<()> {
    // `variants.rebase` is additive: it rewrites only `baseRevision`, so it is valid for
    // every supported project version and never injects v1.2-only fields.
    let ids: Vec<String> = body["variantIds"]
        .as_array()
        .ok_or_else(|| EditError::new("VALIDATION_FAILED", "variant ids required", "/variantIds"))?
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    if ids.is_empty() {
        return Err(EditError::new(
            "VALIDATION_FAILED",
            "an empty rebase is not a no-op",
            "/variantIds",
        ));
    }
    let mut seen = std::collections::BTreeSet::new();
    for id in &ids {
        if !seen.insert(id.clone()) {
            return Err(EditError::new(
                "VALIDATION_FAILED",
                "duplicate variant id",
                "/variantIds",
            ));
        }
        if variant_of(project, id).is_none() {
            return Err(EditError::new(
                "NOT_FOUND",
                "variant missing",
                "/variantIds",
            ));
        }
    }
    let target_revision = ctx.applied_revision;

    // Cross-layer overlap: two selected overlays writing overlapping paths cannot be
    // ordered into a plausible result.
    for (position, left) in ids.iter().enumerate() {
        let left_variant = variant_of(project, left).expect("checked above");
        for right in ids.iter().skip(position + 1) {
            let right_variant = variant_of(project, right).expect("checked above");
            for left_op in overrides(left_variant) {
                for right_op in overrides(right_variant) {
                    let overlap = pointer_targets(left_op).iter().any(|left_path| {
                        pointer_targets(right_op)
                            .iter()
                            .any(|right_path| overlaps(left_path, right_path))
                    });
                    if overlap {
                        let mut conflict = Conflict::new(
                            right,
                            Some(left),
                            right_variant["baseRevision"].as_u64().unwrap_or(0),
                            target_revision,
                            op_of(right_op),
                            right_op["path"].as_str().unwrap_or_default(),
                            VariantConflictReason::CrossLayerOverlap,
                        );
                        conflict.from = right_op["from"].as_str().map(str::to_owned);
                        return Err(conflict.to_error());
                    }
                }
            }
        }
    }

    let mut rebased = Vec::new();
    for id in &ids {
        rebased.push(rebased_variant(project, history, id, target_revision)?);
    }
    let variants = project["variants"]
        .as_array_mut()
        .ok_or_else(|| EditError::new("VALIDATION_FAILED", "variants missing", "/variants"))?;
    for variant in rebased {
        let id = variant["id"].clone();
        let index = variants
            .iter()
            .position(|existing| existing["id"] == id)
            .expect("selected variants exist");
        variants[index] = variant;
    }
    Ok(())
}

fn layer(variant: &Value, applied: Option<u64>) -> VariantMatrixLayer {
    VariantMatrixLayer {
        variant_id: variant["id"].as_str().unwrap_or_default().to_owned(),
        enabled: variant["enabled"] == true,
        applied_operation_count: applied,
    }
}

fn selection_of(selection: &Value) -> Result<VariantSelection> {
    contract(Contract::Command).definition("VariantSelection", selection)?;
    serde_json::from_value(selection.clone())
        .map_err(|error| EditError::new("VALIDATION_FAILED", error.to_string(), "/selection"))
}

/// Ordered, read-only variant matrix evaluation.
pub(crate) fn evaluate_matrix(
    project: &Value,
    expected_revision: u64,
    selection: &Value,
) -> Result<VariantMatrixResult> {
    if expected_revision != project["revision"].as_u64().unwrap_or(0) {
        return Err(EditError {
            code: "REVISION_CONFLICT".into(),
            message: "stale project revision".into(),
            data: json!({"expectedRevision": expected_revision,
                         "actualRevision": project["revision"]}),
            retryable: false,
        });
    }
    let typed = selection_of(selection)?;
    let revision = project["revision"].as_u64().unwrap_or(0);
    let ids: Vec<String> = match &typed {
        VariantSelection::Base => Vec::new(),
        VariantSelection::Single { variant_id } => vec![variant_id.clone()],
        VariantSelection::Matrix { variant_ids } => variant_ids.clone(),
    };
    let mut layers = Vec::new();
    for id in &ids {
        let variant = variant_of(project, id)
            .ok_or_else(|| EditError::new("NOT_FOUND", "variant missing", "/selection"))?;
        layers.push(variant.clone());
    }

    let mut working = project.clone();
    let mut conflicts: Vec<Conflict> = Vec::new();
    let mut applied_layers = Vec::new();
    for variant in &layers {
        let id = variant["id"].as_str().unwrap_or_default();
        let base_revision = variant["baseRevision"].as_u64().unwrap_or(0);
        let enabled = variant["enabled"] == true;
        if base_revision != revision {
            let mut conflict = Conflict::new(
                id,
                None,
                base_revision,
                revision,
                JsonPatchOp::Test,
                "",
                if base_revision > revision {
                    VariantConflictReason::StaleBase
                } else {
                    VariantConflictReason::MissingBase
                },
            );
            conflict.current_value = Some(json!(revision));
            conflicts.push(conflict);
            applied_layers.push(layer(variant, None));
            continue;
        }
        let mut applied = 0;
        let mut failed = false;
        if enabled {
            for op in overrides(variant) {
                let replay = Replay {
                    base: project,
                    current: &working,
                    base_revision,
                    target_revision: revision,
                };
                if let Some(conflict) = replay.check(id, None, op) {
                    conflicts.push(conflict);
                    failed = true;
                    break;
                }
                if patch::apply_one(&mut working, op).is_err() {
                    conflicts.push(Conflict::new(
                        id,
                        None,
                        base_revision,
                        revision,
                        op_of(op),
                        op["path"].as_str().unwrap_or_default(),
                        VariantConflictReason::UnprovableIdentity,
                    ));
                    failed = true;
                    break;
                }
                applied += 1;
            }
        }
        applied_layers.push(layer(variant, if failed { None } else { Some(applied) }));
    }

    // The evaluated document must still satisfy every project invariant, and no overlay may
    // have rewritten protected truth.
    if conflicts.is_empty() {
        let protected = Protected::capture(project);
        if let Err(error) = crate::truth::guard(&protected, &working, &Allow::default()) {
            let mut conflict = Conflict::new(
                ids.first().map(String::as_str).unwrap_or_default(),
                None,
                revision,
                revision,
                JsonPatchOp::Replace,
                "",
                VariantConflictReason::ImmutableTarget,
            );
            conflict.current_value = Some(json!(error.message));
            conflicts.push(conflict);
        } else {
            crate::timeline::validate_project(&working)?;
        }
    }

    let project_id = project["id"].as_str().unwrap_or_default().to_owned();
    if !conflicts.is_empty() {
        let conflict = VariantMatrixConflict::new(
            project_id,
            revision,
            typed,
            applied_layers,
            conflicts.iter().map(Conflict::typed).collect(),
        )
        .map_err(|error| EditError::new("INTERNAL", error.to_string(), "/selection"))?;
        return Ok(VariantMatrixResult::Conflict(conflict));
    }

    let payload = json!({
        "kind": "variant-matrix-evaluation",
        "projectId": project_id,
        "inputRevision": revision,
        "selection": selection,
        "base": project,
        "layers": applied_layers.iter().map(|layer| json!({
            "variantId": layer.variant_id,
            "enabled": layer.enabled,
            "appliedOperationCount": layer.applied_operation_count,
        })).collect::<Vec<_>>(),
        "patches": layers.iter().map(|variant| json!({
            "variantId": variant["id"],
            "baseRevision": variant["baseRevision"],
            "enabled": variant["enabled"],
            "overrides": variant["overrides"],
        })).collect::<Vec<_>>(),
    });
    let evaluated: Project = serde_json::from_value(working).map_err(|error| {
        EditError::new(
            "VALIDATION_FAILED",
            format!("evaluated project is not a typed document: {error}"),
            "",
        )
    })?;
    Ok(VariantMatrixResult::Evaluated(VariantMatrixEvaluated::new(
        project_id,
        revision,
        typed,
        evaluated,
        applied_layers,
        digest::digest(&payload),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Editor;

    const A: &str = "88888888-8888-4888-8888-888888888888";
    const B: &str = "88888888-8888-4888-8888-888888888889";

    fn project(bottom: f64, top: f64) -> Value {
        let mut project: Value = serde_json::from_str(include_str!(
            "../../../packages/contracts/fixtures/project.valid.json"
        ))
        .unwrap();
        project["variants"] = json!([
            {
                "id": A, "name": "Vertical safe-area", "baseRevision": 0, "enabled": true,
                "overrides": [{"op": "replace", "path": "/canvases/1/safeArea/bottom",
                               "value": bottom}]
            },
            {
                "id": B, "name": "Caption emphasis", "baseRevision": 0, "enabled": true,
                "overrides": [{"op": "replace", "path": "/canvases/2/safeArea/top",
                               "value": top}]
            }
        ]);
        project
    }

    fn hash(result: &VariantMatrixResult) -> String {
        result
            .evaluated()
            .expect("evaluated arm")
            .evaluation_hash
            .clone()
    }

    #[test]
    fn matrix_evaluation_is_ordered_tagged_read_only_and_deterministic() {
        let editor = Editor::new(project(0.2, 0.09)).unwrap();
        let live = editor.project().clone();
        let matrix = json!({"kind": "matrix", "variantIds": [A, B]});
        let forward = editor.evaluate_matrix(0, &matrix).expect("evaluated");
        let arm = forward.evaluated().expect("evaluated arm");
        assert_eq!(arm.input_revision, 0);
        assert_eq!(
            arm.selection,
            VariantSelection::Matrix {
                variant_ids: vec![A.to_owned(), B.to_owned()]
            }
        );
        assert_eq!(arm.project.canvases[1].safe_area.bottom, 0.2);
        assert_eq!(arm.project.canvases[2].safe_area.top, 0.09);
        assert_eq!(arm.applied_layers[0].variant_id, A);
        assert_eq!(arm.applied_layers[0].applied_operation_count, Some(1));
        assert!(arm.conflicts().is_empty());
        assert!(arm.evaluation_hash.starts_with("sha256:"));
        // Read-only: the live document and revision are untouched.
        assert_eq!(editor.project(), &live);
        assert_eq!(editor.revision(), 0);

        // Same input, same identity.
        let repeat = editor.evaluate_matrix(0, &matrix).expect("evaluated");
        assert_eq!(hash(&forward), hash(&repeat));

        // A one-element matrix stays distinct from a single variant.
        let single = editor
            .evaluate_matrix(0, &json!({"kind": "single", "variantId": A}))
            .expect("evaluated");
        let one = editor
            .evaluate_matrix(0, &json!({"kind": "matrix", "variantIds": [A]}))
            .expect("evaluated");
        assert_ne!(hash(&single), hash(&one));
        assert_ne!(hash(&single), hash(&forward));

        // Disjoint layers reach the same values in either order, but the identity is ordered.
        let reverse = editor
            .evaluate_matrix(0, &json!({"kind": "matrix", "variantIds": [B, A]}))
            .expect("evaluated");
        assert_eq!(
            reverse.evaluated().unwrap().project.canvases,
            arm.project.canvases
        );
        assert_eq!(reverse.evaluated().unwrap().applied_layers[0].variant_id, B);
        assert_ne!(hash(&forward), hash(&reverse));

        // Base is its own identity and applies nothing.
        let base = editor
            .evaluate_matrix(0, &json!({"kind": "base"}))
            .expect("evaluated");
        assert!(base.evaluated().unwrap().applied_layers.is_empty());
        assert_ne!(hash(&base), hash(&forward));

        // An unknown variant or a stale revision is an error, not a conflict result.
        assert!(editor
            .evaluate_matrix(0, &json!({"kind": "single", "variantId": A}))
            .is_ok());
        assert_eq!(
            editor.evaluate_matrix(1, &matrix).unwrap_err().code,
            "REVISION_CONFLICT"
        );
        assert_eq!(
            editor
                .evaluate_matrix(
                    0,
                    &json!({"kind": "matrix", "variantIds": [
                        "88888888-8888-4888-8888-88888888888a"
                    ]})
                )
                .unwrap_err()
                .code,
            "NOT_FOUND"
        );
    }

    #[test]
    fn a_conflicting_layer_returns_a_typed_conflict_without_a_project() {
        // Both layers write the same path, so the second cannot be ordered plausibly.
        let editor = Editor::new(project(0.2, 0.09)).unwrap();
        let mut conflicting = editor.project().clone();
        conflicting["variants"][1]["overrides"] =
            json!([{"op": "replace", "path": "/canvases/1/safeArea/bottom", "value": 0.3}]);
        let editor = Editor::new(conflicting).unwrap();
        let live = editor.project().clone();
        let result = editor
            .evaluate_matrix(0, &json!({"kind": "matrix", "variantIds": [A, B]}))
            .expect("a conflict is a result, not an error");
        assert_eq!(
            result.status(),
            next_nle_contracts::VariantMatrixStatus::Conflict
        );
        assert!(result.evaluated().is_none());
        let arm = result.conflict().expect("conflict arm");
        assert_eq!(arm.conflicts().len(), 1);
        assert_eq!(arm.conflicts()[0].variant_id, B);
        assert_eq!(
            arm.conflicts()[0].reason,
            VariantConflictReason::ValueMismatch
        );
        assert_eq!(arm.conflicts()[0].base_value, Some(json!(0.16)));
        assert_eq!(arm.conflicts()[0].current_value, Some(json!(0.2)));
        let wire = serde_json::to_value(&result).expect("wire");
        assert_eq!(wire["status"], "conflict");
        assert!(wire.get("project").is_none());
        assert!(wire.get("evaluationHash").is_none());
        // Nothing was mutated.
        assert_eq!(editor.project(), &live);
        assert_eq!(editor.revision(), 0);
    }

    #[test]
    fn stable_identity_resolution_rejects_index_drift_and_unprovable_arrays() {
        let mut project: Value = serde_json::from_str(include_str!(
            "../../../packages/contracts/fixtures/project.valid.json"
        ))
        .unwrap();
        let mut current = project.clone();
        // Appending an element keeps every earlier identity provable.
        let mut appended = project["semanticAnchors"][0].clone();
        appended["id"] = json!("66666666-6666-4666-8666-666666666667");
        current["semanticAnchors"]
            .as_array_mut()
            .unwrap()
            .push(appended);
        resolve(&project, &current, "/semanticAnchors/0/label").expect("append keeps identity");
        // Inserting at the addressed position does not.
        let mut inserted = current.clone();
        inserted["semanticAnchors"][0] = json!({
            "id": "66666666-6666-4666-8666-666666666668", "kind": "beat", "label": "speaker",
            "startMicros": "0", "endMicros": "1", "confidence": 0.5
        });
        assert_eq!(
            resolve(&project, &inserted, "/semanticAnchors/0/label"),
            Err(Rejection::ArrayIndexDrift)
        );
        // A nested array without stable IDs must be unchanged.
        project["canvases"][0]["fpsProbe"] = json!([1, 2]);
        let mut reordered = project.clone();
        reordered["canvases"][0]["fpsProbe"] = json!([2, 1]);
        assert_eq!(
            resolve(&project, &reordered, "/canvases/0/fpsProbe/0"),
            Err(Rejection::UnprovableIdentity)
        );
    }
}
