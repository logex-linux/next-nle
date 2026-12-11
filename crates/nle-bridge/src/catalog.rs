use crate::ToolTier;
use serde_json::{json, Value};
use std::sync::OnceLock;
fn policy() -> &'static Value {
    static P: OnceLock<Value> = OnceLock::new();
    P.get_or_init(|| {
        serde_json::from_str::<Value>(include_str!(
            "../../../packages/contracts/fixtures/rpc-catalog-v11.valid.json"
        ))
        .unwrap()["tiers"]
            .clone()
    })
}
fn name(tier: ToolTier) -> &'static str {
    match tier {
        ToolTier::Core => "core",
        ToolTier::Motion => "motion",
        ToolTier::Full => "full",
    }
}
pub fn methods(tier: ToolTier) -> Vec<String> {
    policy()[name(tier)]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}
pub fn allowed(tier: ToolTier, method: &str) -> bool {
    policy()[name(tier)]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m == method)
}
pub fn input_schema(method: &str) -> Value {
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
                capture_schema(),
                object(&["timesMicros"], json!({
                    "timesMicros":{"type":"array","minItems":1,"maxItems":64,"items":time()},
                    "variantId":uuid(), "canvasId":uuid()
                }))
            ]
        }),
        "motion.audit.run" => quality_schema(),
        "motion.shots.get" => {
            json!({"type":"object","required":["shotId"],"properties":{"shotId":{"type":"string"}},"additionalProperties":false})
        }
        "perception.variants.evaluate" => {
            json!({"type":"object","required":["variantId"],"properties":{"variantId":{"type":"string","format":"uuid"}},"additionalProperties":false})
        }
        "motion.composite.compile" => composite_schema(),
        "media.probe" => object(&["locator"], json!({"locator":locator()})),
        "media.proxy.prepare" => object(
            &["locator"],
            json!({"locator":locator(),"maxWidth":{"type":"integer","minimum":2,"maximum":8192}}),
        ),
        "media.cache.ingest" => ingest_schema(),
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
fn capture_schema() -> Value {
    object(
        &[],
        json!({"clipId":uuid(),"startMicros":time(),"endMicros":time(),"timesMicros":{"type":"array","minItems":1,"maxItems":24,"items":time()},"autoMg":{"type":"boolean"},"sampleCount":{"type":"integer","minimum":1,"maximum":24},"columns":{"type":"integer","minimum":1,"maximum":8},"thumbnailWidth":{"type":"integer","minimum":96,"maximum":640},"variantId":uuid(),"canvasId":uuid(),"expectedRevision":{"type":"integer","minimum":0}}),
    )
}
fn quality_schema() -> Value {
    let rect = object(
        &["x", "y", "width", "height"],
        json!({"x":{"type":"number","minimum":0,"maximum":1},"y":{"type":"number","minimum":0,"maximum":1},"width":{"type":"number","exclusiveMinimum":0,"maximum":1},"height":{"type":"number","exclusiveMinimum":0,"maximum":1}}),
    );
    object(
        &[],
        json!({"capture":capture_schema(),"exportLocator":locator(),"exportProfile":{"enum":["ffv1","h264","hevc"]},"exportStartMicros":time(),"exportAudioEndMicros":time(),"exportTimesMicros":{"type":"array","minItems":1,"maxItems":32,"items":time()},"subjectBox":rect,"maxLayoutJump":{"type":"number","minimum":0,"maximum":1},"maxSubjectOverlap":{"type":"number","minimum":0,"maximum":1}}),
    )
}
fn export_schema() -> Value {
    object(
        &["locator", "startMicros", "endMicros"],
        json!({"locator":locator(),"startMicros":time(),"endMicros":time(),"variantId":uuid(),"canvasId":uuid(),"profile":{"enum":["ffv1","h264","hevc"]},"voiceIntervals":{"type":"array","maxItems":4096,"items":object(&["clipId","startMicros","endMicros"],json!({"clipId":uuid(),"startMicros":time(),"endMicros":time()}))}}),
    )
}
fn ingest_schema() -> Value {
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
        json!({
            "shotId":{"type":"string","minLength":1},"sourceHash":{"type":"string","pattern":"^sha256:[a-f0-9]{64}$"},"props":{"type":"object"},
            "viewport":{"$ref":"#/definitions/CanvasSpec"},"seed":{"type":"integer","minimum":0,"maximum":u32::MAX},
            "handoffIn":{"type":"object"},"handoffOut":{"type":"object"},"codec":{"enum":["preferred","ffv1","lossless","hevc-alpha","prores4444"]},"fps":{"$ref":"#/definitions/Rational"},"durationMicros":time()
        }),
    );
    let mut schema = object(
        &["clipId", "key", "locator", "expectedRevision"],
        json!({"clipId":uuid(),"key":key,"locator":locator(),"expectedRevision":{"type":"integer","minimum":0},"variantId":uuid(),"video":{"type":"boolean"}}),
    );
    schema["definitions"] = project_schema()["definitions"].clone();
    schema
}

pub fn composite_schema() -> Value {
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
    let mut schema = object(
        &["commandId", "expectedRevision", "recipe"],
        json!({"commandId":uuid(),"expectedRevision":{"type":"integer","minimum":0},"recipe":{"type":"object","oneOf":[captions,beats,cuts,shots]}}),
    );
    schema["definitions"] = json!({"AnchorRef":project_schema()["definitions"]["AnchorRef"],"Uuid":project_schema()["definitions"]["Uuid"],"I64Micros":project_schema()["definitions"]["I64Micros"]});
    schema
}

pub fn catalog(tier: ToolTier) -> Value {
    let tools:Vec<_>=methods(tier).into_iter().map(|m|{
        let owner=if m.starts_with("core."){ToolTier::Core}else if m.starts_with("motion."){ToolTier::Motion}else{ToolTier::Full};
        json!({"name":m.replace('.',"_"),"tier":owner,"method":m,"description":format!("Project-scoped {m}; canonical microseconds and explicit revision checks."),"inputSchema":input_schema(&m),"outputSchema":{"type":"object"}})
    }).collect();
    json!({"schemaVersion":"1.1.0","serverName":"next-nle","serverVersion":env!("CARGO_PKG_VERSION"),"tiers":policy(),"tools":tools})
}
