//! Versioned tool catalogs and typed parameter/result schemas.
//!
//! Three frozen surfaces exist: `1.0.0` (16 full methods), `1.1.0` (22) and `1.2.0` (26).
//! An omitted `contractVersion` selects the legacy `1.1.0` surface; the four M3 read-only
//! methods and the six M3 command bodies exist only on `1.2.0`. Older catalogs are never
//! rewritten to declare a newer method, and an unknown version never negotiates forward.
use crate::ToolTier;
use next_nle_contracts::ContractVersion;
use serde_json::{json, Value};
use std::sync::OnceLock;

/// The surface an omitted `contractVersion` selects.
pub const LEGACY: ContractVersion = ContractVersion::V1_1_0;

/// The four read-only v1.2 methods. They are absent from every older tier.
pub const V12_METHODS: [&str; 4] = [
    "perception.capabilities.get",
    "perception.runs.analyze",
    "perception.cues.suggest",
    "perception.variants.evaluate_matrix",
];

/// The v1.3 methods. They only exist on the `1.3.0` surface.
pub const V13_METHODS: [&str; 1] = ["motion.webscene.render"];

/// Whether `method` only exists on the v1.3 surface.
pub fn requires_v13(method: &str) -> bool {
    V13_METHODS.contains(&method)
}

/// The six v1.2 `EditorCommand` bodies. They require an explicit `1.2.0` selection.
pub const V12_BODIES: [&str; 6] = [
    "perception.runs.record",
    "anchors.propose",
    "anchors.review",
    "anchors.override",
    "cue.accept_suggestion",
    "variants.rebase",
];

/// The v1.3 `EditorCommand` bodies. They require an explicit `1.3.0` selection.
pub const V13_BODIES: [&str; 1] = ["timeline.set_color_grade"];

/// Whether `method` only exists on the v1.2 surface.
pub fn requires_v12(method: &str) -> bool {
    V12_METHODS.contains(&method)
}

/// Whether `body_type` is one of the six v1.2 command bodies.
pub fn body_requires_v12(body_type: &str) -> bool {
    V12_BODIES.contains(&body_type)
}

/// Whether `body_type` is one of the v1.3 command bodies.
pub fn body_requires_v13(body_type: &str) -> bool {
    V13_BODIES.contains(&body_type)
}

/// The frozen typed request document of one v1.2 method, if it has one.
pub fn params_definition(method: &str) -> Option<&'static str> {
    match method {
        "perception.capabilities.get" => Some("PerceptionCapabilitiesParams"),
        "perception.runs.analyze" => Some("PerceptionRunsAnalyzeParams"),
        "perception.cues.suggest" => Some("PerceptionCuesSuggestParams"),
        "perception.variants.evaluate_matrix" => Some("PerceptionVariantsEvaluateMatrixParams"),
        "motion.webscene.render" => Some("WebSceneRenderParams"),
        _ => None,
    }
}

/// The frozen typed result document of one v1.2 method, if it has one.
pub fn result_definition(method: &str) -> Option<&'static str> {
    match method {
        "perception.capabilities.get" => Some("PerceptionCapabilities"),
        "perception.runs.analyze" => Some("PerceptionRunResult"),
        "perception.cues.suggest" => Some("CueSfxSuggestion"),
        "perception.variants.evaluate_matrix" => Some("VariantMatrixResult"),
        "motion.webscene.render" => Some("WebSceneRenderResult"),
        "full.session.capabilities" => Some("SessionCapabilitiesResult"),
        _ => None,
    }
}

fn catalog_fixture(version: ContractVersion) -> &'static Value {
    static V10: OnceLock<Value> = OnceLock::new();
    static V11: OnceLock<Value> = OnceLock::new();
    static V12: OnceLock<Value> = OnceLock::new();
    static V13: OnceLock<Value> = OnceLock::new();
    let (slot, text) = match version {
        ContractVersion::V1_0_0 => (
            &V10,
            include_str!("../../../packages/contracts/fixtures/rpc-catalog.valid.json"),
        ),
        ContractVersion::V1_1_0 => (
            &V11,
            include_str!("../../../packages/contracts/fixtures/rpc-catalog-v11.valid.json"),
        ),
        ContractVersion::V1_2_0 => (
            &V12,
            include_str!("../../../packages/contracts/fixtures/rpc-catalog-v12.valid.json"),
        ),
        ContractVersion::V1_3_0 => (
            &V13,
            include_str!("../../../packages/contracts/fixtures/rpc-catalog-v13.valid.json"),
        ),
    };
    slot.get_or_init(|| serde_json::from_str(text).expect("approved catalog fixture"))
}

fn rpc_schema() -> &'static Value {
    static S: OnceLock<Value> = OnceLock::new();
    S.get_or_init(|| {
        serde_json::from_str(include_str!(
            "../../../packages/contracts/schemas/rpc-mcp.schema.json"
        ))
        .expect("approved rpc contract")
    })
}

/// One typed contract definition, self-contained so a standalone `Validator` can resolve it.
fn typed_schema(definition: &str) -> Value {
    let mut schema = rpc_schema()["definitions"][definition].clone();
    schema["definitions"] = rpc_schema()["definitions"].clone();
    schema
}

/// The request envelope shape without per-method parameter typing.
///
/// Parameter documents are validated separately against the selected catalog's exact input
/// schema, so a malformed parameter document reports the frozen `-32602` class rather than a
/// transport-level request error.
pub fn request_envelope_schema() -> Value {
    let mut schema = json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["jsonrpc", "id", "method", "params"],
        "properties": {
            "jsonrpc": {"const": "2.0"},
            "id": {"$ref": "#/definitions/RequestId"},
            "method": {"$ref": "#/definitions/RpcMethod"},
            "params": {"type": "object"},
            "contractVersion": {"$ref": "#/definitions/ContractVersion"}
        }
    });
    schema["definitions"] = rpc_schema()["definitions"].clone();
    schema
}

fn tier_name(tier: ToolTier) -> &'static str {
    match tier {
        ToolTier::Core => "core",
        ToolTier::Motion => "motion",
        ToolTier::Full => "full",
    }
}

/// The frozen tier policy of one surface, exactly as the approved fixture declares it.
pub fn tiers(version: ContractVersion) -> &'static Value {
    &catalog_fixture(version)["tiers"]
}

/// Methods of `tier` on the selected surface, in catalog order.
pub fn methods_for(tier: ToolTier, version: ContractVersion) -> Vec<String> {
    tiers(version)[tier_name(tier)]
        .as_array()
        .expect("approved tier policy")
        .iter()
        .map(|v| v.as_str().expect("method name").to_owned())
        .collect()
}

/// Whether `method` is in the selected tier on the selected surface.
pub fn allowed_for(tier: ToolTier, version: ContractVersion, method: &str) -> bool {
    tiers(version)[tier_name(tier)]
        .as_array()
        .expect("approved tier policy")
        .iter()
        .any(|m| m == method)
}

/// Methods of `tier` on the legacy `1.1.0` surface.
pub fn methods(tier: ToolTier) -> Vec<String> {
    methods_for(tier, LEGACY)
}

/// Whether `method` is in the selected tier on the legacy `1.1.0` surface.
pub fn allowed(tier: ToolTier, method: &str) -> bool {
    allowed_for(tier, LEGACY, method)
}

/// The exact result schema of a v1.2 tool. Legacy tools keep their frozen anonymous
/// result shape; the four M3 read-only methods and the versioned session capability
/// result publish the typed contract definition instead.
pub fn output_schema(method: &str) -> Value {
    if method == "perception.cues.suggest" {
        return json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["suggestions"],
            "properties": {
                "suggestions": {
                    "type": "array",
                    "items": { "$ref": "#/definitions/CueSfxSuggestion" }
                }
            },
            "definitions": rpc_schema()["definitions"].clone(),
        });
    }
    if method == "perception.variants.evaluate_matrix" {
        // The typed result is a discriminated oneOf; stamp the object type the MCP
        // JsonSchema vocabulary requires while keeping the exact two arms.
        let mut schema = typed_schema("VariantMatrixResult");
        schema["type"] = json!("object");
        return schema;
    }
    match result_definition(method) {
        Some(definition) => typed_schema(definition),
        None => json!({"type":"object"}),
    }
}

/// The exact input schema on the selected contract surface.
pub fn input_schema_for(method: &str, version: ContractVersion) -> Value {
    if let Some(definition) = params_definition(method) {
        return typed_schema(definition);
    }
    match method {
        "core.health"
        | "core.project.get"
        | "full.session.capabilities"
        | "motion.shots.list"
        | "perception.anchors.list" => json!({"type":"object","additionalProperties":false}),
        "core.project.open" => {
            json!({"type":"object","properties":{"project":{"type":"object"},"locator":{"type":"string"}},"oneOf":[{"required":["project"]},{"required":["locator"]}],"additionalProperties":false})
        }
        "core.command.apply" => {
            let c: Value = serde_json::from_str(include_str!(
                "../../../packages/contracts/schemas/command.schema.json"
            ))
            .unwrap();
            json!({"type":"object","required":["command"],"properties":{"command":{"$ref":"#/definitions/EditorCommand"}},"definitions":c["definitions"],"additionalProperties":false})
        }
        "core.command.undo" | "core.command.redo" => {
            json!({"type":"object","required":["commandId","expectedRevision"],"properties":{"commandId":{"type":"string","format":"uuid"},"expectedRevision":{"type":"integer","minimum":0}},"additionalProperties":false})
        }
        "core.timeline.inspect" => {
            json!({"type":"object","required":["timeMicros"],"properties":{"timeMicros":{"type":"string","pattern":"^-?(0|[1-9][0-9]*)$"}},"additionalProperties":false})
        }
        "motion.preview.frame" | "perception.analyze.frame" => {
            json!({"type":"object","required":["timeMicros"],"properties":{"timeMicros":{"type":"string","pattern":"^-?(0|[1-9][0-9]*)$"},"variantId":{"type":"string","format":"uuid"},"canvasId":{"type":"string","format":"uuid"},"inline":{"type":"boolean"}},"additionalProperties":false})
        }
        "motion.preview.window" => json!({
            "type":"object",
            "anyOf":[
                capture_schema(version),
                object(&["timesMicros"], json!({
                    "timesMicros":{"type":"array","minItems":1,"maxItems":64,"items":time()},
                    "variantId":uuid(), "canvasId":uuid()
                }))
            ]
        }),
        "motion.audit.run" => quality_schema(version),
        "motion.shots.get" => {
            json!({"type":"object","required":["shotId"],"properties":{"shotId":{"type":"string"}},"additionalProperties":false})
        }
        "perception.variants.evaluate" => {
            json!({"type":"object","required":["variantId"],"properties":{"variantId":{"type":"string","format":"uuid"}},"additionalProperties":false})
        }
        "motion.composite.compile" => composite_schema_for(version),
        "media.probe" => object(&["locator"], json!({"locator":locator()})),
        "media.proxy.prepare" => object(
            &["locator"],
            json!({"locator":locator(),"maxWidth":{"type":"integer","minimum":2,"maximum":8192}}),
        ),
        "media.cache.ingest" => ingest_schema(version),
        "media.export.start" => object(
            &["expectedRevision", "exports"],
            json!({"expectedRevision":{"type":"integer","minimum":0},"exports":{"type":"array","minItems":1,"maxItems":16,"items":export_schema()}}),
        ),
        "media.export.status" => object(
            &["jobId"],
            json!({"jobId":{"type":"string","pattern":"^export-[a-f0-9]{16}$"}}),
        ),
        _ => object(&[], json!({})),
    }
}

/// The legacy `1.1.0` input schema used by callers that do not name a surface.
pub fn input_schema(method: &str) -> Value {
    input_schema_for(method, LEGACY)
}

fn object(required: &[&str], properties: Value) -> Value {
    json!({"type":"object","required":required,"properties":properties,"additionalProperties":false})
}

fn uuid() -> Value {
    json!({"type":"string","format":"uuid"})
}

fn time() -> Value {
    json!({"type":"string","pattern":"^-?(0|[1-9][0-9]*)$","maxLength":20})
}

fn project_schema() -> &'static Value {
    static S: OnceLock<Value> = OnceLock::new();
    S.get_or_init(|| {
        serde_json::from_str(include_str!(
            "../../../packages/contracts/schemas/project.schema.json"
        ))
        .unwrap()
    })
}

fn locator() -> Value {
    project_schema()["definitions"]["Asset"]["properties"]["relativePath"].clone()
}

fn capture_schema(version: ContractVersion) -> Value {
    let mut properties = json!({"clipId":uuid(),"startMicros":time(),"endMicros":time(),"timesMicros":{"type":"array","minItems":1,"maxItems":24,"items":time()},"autoMg":{"type":"boolean"},"sampleCount":{"type":"integer","minimum":1,"maximum":24},"columns":{"type":"integer","minimum":1,"maximum":8},"thumbnailWidth":{"type":"integer","minimum":96,"maximum":640},"variantId":uuid(),"canvasId":uuid(),"expectedRevision":{"type":"integer","minimum":0}});
    if version >= ContractVersion::V1_3_0 {
        properties["waveform"] = json!({"type":"boolean"});
    }
    object(&[], properties)
}

/// A normalized measurement rectangle: positive size, every field inside `[0, 1]`.
fn measurement_rect() -> Value {
    object(
        &["x", "y", "width", "height"],
        json!({"x":{"type":"number","minimum":0,"maximum":1},"y":{"type":"number","minimum":0,"maximum":1},"width":{"type":"number","exclusiveMinimum":0,"maximum":1},"height":{"type":"number","exclusiveMinimum":0,"maximum":1}}),
    )
}

/// The v1.2 discriminated subject evidence accepted by the audit.
///
/// `approved_anchor` carries an ID only, so a UI box can never ride along. `manual` is the
/// reviewed human measurement and needs a non-empty actor and rationale. The two forms are
/// mutually exclusive with each other and with the legacy `subjectBox`.
fn subject_evidence_schema() -> Value {
    json!({
        "oneOf": [
            object(
                &["mode", "anchorId"],
                json!({"mode":{"const":"approved_anchor"},"anchorId":uuid()}),
            ),
            object(
                &["mode", "box", "actor", "rationale"],
                json!({"mode":{"const":"manual"},"box":measurement_rect(),"actor":{"type":"string","minLength":1},"rationale":{"type":"string","minLength":1}}),
            ),
        ]
    })
}

/// The audit request. `subjectEvidence` and the legacy `subjectBox` are declared side by side
/// here; their mutual exclusion is enforced by the strict option parse and by `nle-media`,
/// because the frozen `JsonSchema` tool vocabulary has no `not`/`allOf` applicator.
fn quality_schema(version: ContractVersion) -> Value {
    let mut properties = json!({"capture":capture_schema(version),"exportLocator":locator(),"exportProfile":{"enum":["ffv1","h264","hevc"]},"exportStartMicros":time(),"exportAudioEndMicros":time(),"exportTimesMicros":{"type":"array","minItems":1,"maxItems":32,"items":time()},"subjectBox":measurement_rect(),"maxLayoutJump":{"type":"number","minimum":0,"maximum":1},"maxSubjectOverlap":{"type":"number","minimum":0,"maximum":1}});
    if version >= ContractVersion::V1_2_0 {
        properties["subjectEvidence"] = subject_evidence_schema();
    }
    object(&[], properties)
}

fn export_schema() -> Value {
    object(
        &["locator", "startMicros", "endMicros"],
        json!({"locator":locator(),"startMicros":time(),"endMicros":time(),"variantId":uuid(),"canvasId":uuid(),"profile":{"enum":["ffv1","h264","hevc"]},"voiceIntervals":{"type":"array","maxItems":4096,"items":object(&["clipId","startMicros","endMicros"],json!({"clipId":uuid(),"startMicros":time(),"endMicros":time()}))}}),
    )
}

fn ingest_schema(version: ContractVersion) -> Value {
    let mut key_properties = json!({
        "shotId":{"type":"string","minLength":1},"sourceHash":{"type":"string","pattern":"^sha256:[a-f0-9]{64}$"},"props":{"type":"object"},
        "viewport":{"$ref":"#/definitions/CanvasSpec"},"seed":{"type":"integer","minimum":0,"maximum":u32::MAX},
        "handoffIn":{"type":"object"},"handoffOut":{"type":"object"},"codec":{"enum":["preferred","ffv1","lossless","hevc-alpha","prores4444"]},"fps":{"$ref":"#/definitions/Rational"},"durationMicros":time()
    });
    let mut params = json!({"clipId":uuid(),"locator":locator(),"expectedRevision":{"type":"integer","minimum":0},"variantId":uuid(),"video":{"type":"boolean"}});
    if version >= ContractVersion::V1_3_0 {
        params["admissionId"] = uuid();
        key_properties["overrides"] =
            json!({"type":"array","maxItems":64,"items":{"$ref":"#/definitions/MgOverride"}});
        key_properties["webScene"] = json!({"type":"object"});
    }
    let key = object(
        &[
            "shotId",
            "sourceHash",
            "props",
            "viewport",
            "seed",
            "handoffIn",
            "handoffOut",
            "codec",
            "fps",
        ],
        key_properties,
    );
    params["key"] = key;
    let mut schema = object(&["clipId", "key", "locator", "expectedRevision"], params);
    schema["definitions"] = project_schema()["definitions"].clone();
    schema
}

pub fn composite_schema() -> Value {
    composite_schema_for(ContractVersion::V1_2_0)
}

/// The versioned composite recipe schema. `hybrid_aroll_package` is v1.3-only.
pub fn composite_schema_for(version: ContractVersion) -> Value {
    let text = json!({"type":"string","minLength":1});
    let captions = object(
        &["type", "trackId", "language", "words"],
        json!({"type":{"const":"word_captions"},"trackId":uuid(),"trackName":text,"styleRef":{"type":"string"},"language":{"type":"string","pattern":"^[A-Za-z]{2,3}(-[A-Za-z0-9]{2,8})*$"},"words":{"type":"array","minItems":1,"maxItems":1000,"items":object(&["text","startMicros","endMicros"],json!({"text":text,"startMicros":time(),"endMicros":time()}))}}),
    );
    let beats = object(
        &["type", "clipIds", "beatsMicros"],
        json!({"type":{"const":"arrange_beats"},"clipIds":{"type":"array","minItems":1,"maxItems":999,"uniqueItems":true,"items":uuid()},"beatsMicros":{"type":"array","minItems":2,"maxItems":1000,"items":time()}}),
    );
    let cuts = object(
        &["type", "intervals"],
        json!({"type":{"const":"cut_pauses"},"intervals":{"type":"array","minItems":1,"maxItems":1000,"items":object(&["startMicros","endMicros"],json!({"startMicros":time(),"endMicros":time()}))}}),
    );
    let shot = object(
        &[
            "shotId",
            "props",
            "handoffIn",
            "handoffOut",
            "startMicros",
            "durationMicros",
            "seed",
        ],
        json!({"shotId":text,"props":{"type":"object"},"handoffIn":{"type":"object"},"handoffOut":{"type":"object"},"startMicros":time(),"durationMicros":time(),"seed":{"type":"integer","minimum":0,"maximum":u32::MAX},"linkGroupId":uuid(),"anchorRefs":{"type":"array","maxItems":64,"items":{"$ref":"#/definitions/AnchorRef"}}}),
    );
    let shots = object(
        &["type", "trackId", "shots"],
        json!({"type":{"const":"instantiate_mg"},"trackId":uuid(),"trackName":text,"shots":{"type":"array","minItems":1,"maxItems":1000,"items":shot}}),
    );
    let mut arms = vec![captions, beats, cuts, shots];
    if version >= ContractVersion::V1_3_0 {
        arms.push(hybrid_aroll_arm());
    }
    let mut schema = object(
        &["commandId", "expectedRevision", "recipe"],
        json!({"commandId":uuid(),"expectedRevision":{"type":"integer","minimum":0},"recipe":{"type":"object","oneOf":arms}}),
    );
    let mut definitions = json!({"AnchorRef":project_schema()["definitions"]["AnchorRef"],"Uuid":project_schema()["definitions"]["Uuid"],"I64Micros":project_schema()["definitions"]["I64Micros"]});
    if version >= ContractVersion::V1_3_0 {
        definitions["WebSceneRef"] = project_schema()["definitions"]["WebSceneRef"].clone();
        definitions["MgOverride"] = project_schema()["definitions"]["MgOverride"].clone();
    }
    schema["definitions"] = definitions;
    schema
}

/// The v1.3 `hybrid_aroll_package` recipe arm.
fn hybrid_aroll_arm() -> Value {
    let anchor = object(
        &["canvasId", "anchorId"],
        json!({"canvasId":uuid(),"anchorId":uuid()}),
    );
    let callout = object(
        &["label"],
        json!({"label":{"type":"string","minLength":1,"maxLength":60},"detail":{"type":"string","maxLength":120}}),
    );
    let speaker = object(
        &["name"],
        json!({"name":{"type":"string","minLength":1,"maxLength":40},"role":{"type":"string","maxLength":60},"chapterIndex":{"type":"integer","minimum":0,"maximum":99},"chapterTotal":{"type":"integer","minimum":1,"maximum":99},"chapterLabel":{"type":"string","maxLength":40}}),
    );
    let pause = object(
        &["startMicros", "endMicros"],
        json!({"startMicros":time(),"endMicros":time()}),
    );
    let scene_path = project_schema()["definitions"]["WebSceneRef"]["properties"]["path"].clone();
    object(
        &[
            "type",
            "packageId",
            "footageClipId",
            "startMicros",
            "durationMicros",
            "title",
            "callout",
            "approvedAnchors",
        ],
        json!({
            "type":{"const":"hybrid_aroll_package"},
            "packageId":{"type":"string","minLength":1,"maxLength":128,"pattern":"^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$"},
            "footageClipId":uuid(),
            "startMicros":{"$ref":"#/definitions/I64Micros"},
            "durationMicros":{"$ref":"#/definitions/I64Micros"},
            "title":{"type":"string","minLength":1,"maxLength":80},
            "subtitle":{"type":"string","maxLength":90},
            "callout":callout,
            "approvedAnchors":{"type":"array","minItems":1,"maxItems":8,"items":anchor},
            "webScenePath":scene_path,
            "webSceneDepthLayer":{"enum":["above_subject","behind_subject"]},
            "speaker":speaker,
            "palette":{"enum":["ink","paper","aurora","ember"]},
            "seed":{"type":"integer","minimum":0,"maximum":u32::MAX},
            "pauseIntervals":{"type":"array","minItems":1,"maxItems":32,"items":pause},
            "autoPauseAnalysis":{"type":"boolean"}
        }),
    )
}

/// The versioned MCP tool catalog: the selected surface's tier policy and its exact schemas.
pub fn catalog_for(tier: ToolTier, version: ContractVersion) -> Value {
    let tools:Vec<_>=methods_for(tier,version).into_iter().map(|m|{
        let owner=if m.starts_with("core."){ToolTier::Core}else if m.starts_with("motion."){ToolTier::Motion}else{ToolTier::Full};
        let output = if version >= ContractVersion::V1_2_0 {
            output_schema(&m)
        } else {
            // Legacy catalogs keep their frozen anonymous result shape.
            json!({"type":"object"})
        };
        json!({"name":m.replace('.',"_"),"tier":owner,"method":m,"description":format!("Project-scoped {m}; canonical microseconds and explicit revision checks."),"inputSchema":input_schema_for(&m, version),"outputSchema":output})
    }).collect();
    json!({"schemaVersion":version.as_str(),"serverName":"next-nle","serverVersion":env!("CARGO_PKG_VERSION"),"tiers":tiers(version),"tools":tools})
}

/// The legacy `1.1.0` catalog an omitted version selects.
pub fn catalog(tier: ToolTier) -> Value {
    catalog_for(tier, LEGACY)
}
