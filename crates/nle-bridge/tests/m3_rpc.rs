//! M3 Sprint 1 Red regressions — bridge contract negotiation and the read-only v1.2 surface.
//!
//! The service is built with a deliberately non-media executable, so nothing here decodes or
//! encodes media: an empty timeline renders in-process. All expectations come from the frozen
//! `packages/contracts` schemas and fixtures and from `SYNC-M3-C01`/`C02`.
use nle_bridge::{catalog, request, Service, ToolTier};
use nle_core::schema::{contract, Contract, Validator};
use nle_media::{MediaConfig, ProjectRoot};
use serde_json::{json, Value};
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};

const VARIANT_A: &str = "88888888-8888-4888-8888-888888888888";
const VARIANT_B: &str = "88888888-8888-4888-8888-888888888889";
const CANVAS: &str = "22222222-2222-4222-8222-222222222222";

const NEW_METHODS: [&str; 4] = [
    "perception.capabilities.get",
    "perception.runs.analyze",
    "perception.cues.suggest",
    "perception.variants.evaluate_matrix",
];

struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nle-m3-rpc-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project.valid.json"
    ))
    .unwrap()
}

/// The approved v1.1 document with an empty timeline: renders in-process without FFmpeg.
fn empty_timeline() -> Value {
    let mut project = fixture();
    for key in [
        "assets",
        "tracks",
        "semanticAnchors",
        "cueToSfx",
        "variants",
    ] {
        project[key] = json!([]);
    }
    project["timebase"]["fps"] = json!({"numerator":30,"denominator":1});
    project
}

/// Two enabled overlays on disjoint canvases, both based on the current revision.
fn two_variants(second_path: &str, second_value: f64) -> Value {
    let mut project = fixture();
    for key in ["assets", "tracks", "semanticAnchors", "cueToSfx"] {
        project[key] = json!([]);
    }
    project["timebase"]["fps"] = json!({"numerator":30,"denominator":1});
    project["variants"] = json!([
        {
            "id": VARIANT_A,
            "name": "Vertical safe-area",
            "baseRevision": 0,
            "enabled": true,
            "overrides": [{"op": "replace", "path": "/canvases/1/safeArea/bottom", "value": 0.2}]
        },
        {
            "id": VARIANT_B,
            "name": "Caption emphasis",
            "baseRevision": 0,
            "enabled": true,
            "overrides": [{"op": "replace", "path": second_path, "value": second_value}]
        }
    ]);
    project
}

fn open_service(scratch: &Scratch, project: Value) -> Service {
    let service = Service::new(
        ProjectRoot::new(&scratch.0).unwrap(),
        ToolTier::Full,
        MediaConfig {
            ffmpeg: Some(std::env::current_exe().unwrap()),
            ..MediaConfig::default()
        },
    );
    let opened = service.handle(request(
        json!(0),
        "core.project.open",
        json!({"project": project}),
    ));
    assert!(opened.get("result").is_some(), "{opened}");
    service
}

fn call(service: &Service, version: Option<&str>, method: &str, params: Value) -> Value {
    let mut request = request(json!(1), method, params);
    if let Some(version) = version {
        request["contractVersion"] = json!(version);
    }
    service.handle(request)
}

fn error_code(response: &Value) -> i64 {
    response["error"]["code"].as_i64().unwrap_or(0)
}

fn revision(service: &Service) -> Value {
    let response = service.handle(request(json!(2), "core.project.get", json!({})));
    response["result"]["project"]["revision"].clone()
}

#[test]
fn an_omitted_version_keeps_the_frozen_1_1_catalog_and_legacy_analyze_result() {
    let full = catalog::catalog(ToolTier::Full);
    assert_eq!(full["schemaVersion"], "1.1.0");
    let approved: Value = serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/rpc-catalog-v11.valid.json"
    ))
    .unwrap();
    assert_eq!(full["tiers"], approved["tiers"]);
    for method in NEW_METHODS {
        assert!(
            !catalog::allowed(ToolTier::Full, method),
            "{method} must stay out of the 1.1 catalog"
        );
    }
    for tool in full["tools"].as_array().unwrap() {
        Validator::new(tool["inputSchema"].clone()).unwrap();
    }

    let scratch = Scratch::new();
    let service = open_service(&scratch, empty_timeline());
    let legacy = call(
        &service,
        None,
        "perception.analyze.frame",
        json!({"timeMicros": "0"}),
    );
    let result = &legacy["result"];
    assert_eq!(result["algorithm"], "rgba-edge-saliency-v1");
    assert_eq!(result["subjectDetection"], "heuristic-not-semantic");
    assert!(result.get("run").is_none(), "{result}");
    assert!(result.get("runHandle").is_none(), "{result}");

    let capabilities = call(&service, None, "full.session.capabilities", json!({}));
    let result = &capabilities["result"];
    assert_eq!(result["schemaVersion"], "1.1.0");
    assert_eq!(result["supportedSchemaVersions"], json!(["1.0.0", "1.1.0"]));
    assert!(
        result.get("contractVersion").is_none(),
        "the legacy session envelope keeps its shape: {result}"
    );
}

#[test]
fn an_explicit_1_0_selection_hides_1_1_methods_and_an_unknown_version_never_negotiates() {
    // `motion.composite.compile` is a 1.1 method; its `arrange_beats` recipe addresses the
    // approved fixture's own clip, and compiling is read-only (nothing is rendered).
    let scratch = Scratch::new();
    let service = open_service(&scratch, fixture());
    let params = json!({
        "commandId": "99999999-9999-4999-8999-999999999970",
        "expectedRevision": 0,
        "recipe": {"type": "arrange_beats",
                   "clipIds": ["55555555-5555-4555-8555-555555555555"],
                   "beatsMicros": ["0", "1000000"]}
    });
    assert_eq!(
        error_code(&call(
            &service,
            Some("1.0.0"),
            "motion.composite.compile",
            params.clone()
        )),
        -32601
    );
    assert!(call(
        &service,
        Some("1.1.0"),
        "motion.composite.compile",
        params.clone()
    )
    .get("result")
    .is_some());
    assert!(call(&service, None, "motion.composite.compile", params)
        .get("result")
        .is_some());

    let unknown = call(&service, Some("9.9.9"), "core.health", json!({}));
    assert!(unknown.get("error").is_some(), "{unknown}");
    assert!(unknown.get("result").is_none(), "{unknown}");
    // The rejection is not a fallback: the negotiated surface stays untouched afterwards.
    let health = call(&service, None, "core.health", json!({}));
    assert_eq!(health["result"]["schemaVersion"], "1.1.0");
}

#[test]
fn the_four_new_methods_require_an_explicit_1_2_selection() {
    let scratch = Scratch::new();
    let service = open_service(&scratch, empty_timeline());
    for method in NEW_METHODS {
        for version in [None, Some("1.0.0"), Some("1.1.0")] {
            let response = call(&service, version, method, json!({}));
            assert_eq!(
                error_code(&response),
                -32601,
                "{method} under {version:?} must be unavailable: {response}"
            );
        }
    }
    // Not only the full tier: an older catalog never declares the new enum methods either.
    for tier in [ToolTier::Core, ToolTier::Motion] {
        for method in NEW_METHODS {
            assert!(!catalog::allowed(tier, method));
        }
    }
}

#[test]
fn negotiated_capabilities_report_real_environment_and_semantic_backend_availability() {
    let scratch = Scratch::new();
    let service = open_service(&scratch, empty_timeline());
    let response = call(
        &service,
        Some("1.2.0"),
        "perception.capabilities.get",
        json!({}),
    );
    let result = response["result"].clone();
    assert!(response.get("error").is_none(), "{response}");
    contract(Contract::Rpc)
        .definition("PerceptionCapabilities", &result)
        .unwrap_or_else(|error| panic!("{error:?}: {result}"));
    assert_eq!(result["contractVersion"], "1.2.0");
    let entries = result["capabilities"].as_array().unwrap();
    assert_eq!(entries.len(), 3, "{result}");

    let rust = entries
        .iter()
        .find(|entry| entry["backend"] == "rgba-edge-saliency-v1")
        .expect("rust fallback listed");
    assert_eq!(rust["available"], true);
    assert_eq!(rust["determinism"], "deterministic");
    assert_eq!(rust["platform"], "macos-arm64");

    let coreml = entries
        .iter()
        .find(|entry| entry["backend"] == "coreml")
        .expect("coreml listed");
    assert_eq!(coreml["available"], false, "{coreml}");
    assert_eq!(coreml["determinism"], "unverified", "{coreml}");
    assert!(
        coreml["reason"].as_str().is_some_and(|r| !r.is_empty()),
        "an unavailable backend needs an explicit reason: {coreml}"
    );
    let vision = entries
        .iter()
        .find(|entry| entry["backend"] == "apple-vision")
        .expect("apple-vision listed");
    assert_eq!(vision["determinism"], "unverified", "{vision}");
    if vision["available"] == true {
        assert_eq!(vision["modelId"], "VNDetectHumanRectangles", "{vision}");
    } else {
        assert!(
            vision["reason"].as_str().is_some_and(|r| !r.is_empty()),
            "an unavailable backend needs an explicit reason: {vision}"
        );
    }
    assert_eq!(vision["fallback"]["backend"], "rgba-edge-saliency-v1");
    assert!(vision["fallback"]["reason"]
        .as_str()
        .is_some_and(|r| !r.is_empty()));

    // The same request is unavailable on the older catalog.
    assert_eq!(
        error_code(&call(
            &service,
            Some("1.1.0"),
            "perception.capabilities.get",
            json!({})
        )),
        -32601
    );

    // v1.2 session capabilities add the negotiated version instead of replacing the envelope.
    let session = call(
        &service,
        Some("1.2.0"),
        "full.session.capabilities",
        json!({}),
    );
    let result = session["result"].clone();
    contract(Contract::Rpc)
        .definition("SessionCapabilitiesResult", &result)
        .unwrap_or_else(|error| panic!("{error:?}: {result}"));
    assert_eq!(result["contractVersion"], "1.2.0");
    let supported: Vec<&str> = result["supportedSchemaVersions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(supported.contains(&"1.2.0"), "{supported:?}");
    let methods: Vec<&str> = result["methods"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m.as_str().unwrap())
        .collect();
    for method in NEW_METHODS {
        assert!(
            methods.contains(&method),
            "{method} missing from {methods:?}"
        );
    }
}

#[test]
fn run_analysis_binds_revision_canvas_and_tagged_selection_and_tracks_the_input() {
    let scratch = Scratch::new();
    let service = open_service(&scratch, two_variants("/canvases/2/safeArea/top", 0.09));
    let base = call(
        &service,
        Some("1.2.0"),
        "perception.runs.analyze",
        json!({"expectedRevision": 0, "analysisMicros": "0", "canvasId": CANVAS,
               "selection": {"kind": "base"}}),
    );
    assert!(base.get("error").is_none(), "{base}");
    let run = base["result"]["run"].clone();
    contract(Contract::Rpc)
        .definition("PerceptionRun", &run)
        .unwrap_or_else(|error| panic!("{error:?}: {run}"));
    assert_eq!(run["projectId"], fixture()["id"]);
    assert_eq!(run["sourceRevision"], 0);
    assert_eq!(run["canvasId"], CANVAS);
    assert_eq!(run["selection"], json!({"kind": "base"}));
    assert_eq!(run["backend"], "rgba-edge-saliency-v1");
    assert!(!run["algorithmId"].as_str().unwrap().is_empty());
    assert!(!run["algorithmVersion"].as_str().unwrap().is_empty());
    for field in ["backendFingerprint", "inputFingerprint"] {
        let value = run[field].as_str().unwrap();
        assert!(
            value.starts_with("sha256:") && value.len() == 71,
            "{field}={value}"
        );
    }
    // Determinism is claimed only with measured evidence from at least three fresh processes
    // plus one verified cache-hit comparison. A cold run publishes the payload but has no
    // pre-existing cache to compare against, so it is honestly unverified.
    assert_eq!(run["determinism"]["status"], "unverified");
    assert_eq!(run["determinism"]["cacheHit"]["matched"], false);
    let trials = run["determinism"]["trials"].as_array().unwrap();
    assert!(trials.len() >= 3, "{trials:?}");
    let processes: std::collections::BTreeSet<_> = trials
        .iter()
        .map(|trial| trial["processId"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(processes.len(), trials.len(), "{trials:?}");
    let payloads: std::collections::BTreeSet<_> = trials
        .iter()
        .map(|trial| trial["payloadHash"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(payloads.len(), 1, "{trials:?}");
    // Provenance names the machine that actually ran, never a placeholder.
    assert_eq!(run["provenance"]["platform"], "macos-arm64");
    let environment = &run["provenance"]["environment"];
    for field in ["osVersion", "osBuild", "hardware"] {
        assert!(
            environment[field].as_str().is_some_and(|v| !v.is_empty()),
            "{field}: {environment}"
        );
    }
    assert!(
        ["cpu", "gpu", "ane", "cpu+gpu", "unknown"]
            .contains(&environment["computeUnit"].as_str().unwrap()),
        "{environment}"
    );
    assert!(base["result"]["runHandle"]
        .as_str()
        .is_some_and(|h| !h.is_empty()));

    // Same immutable input, same measurement.
    let again = call(
        &service,
        Some("1.2.0"),
        "perception.runs.analyze",
        json!({"expectedRevision": 0, "analysisMicros": "0", "canvasId": CANVAS,
               "selection": {"kind": "base"}}),
    );
    assert_eq!(
        again["result"]["run"]["inputFingerprint"],
        run["inputFingerprint"]
    );
    assert_eq!(again["result"]["run"]["observations"], run["observations"]);
    // The re-analysis of the same immutable input is the verified cache-hit comparison, so it
    // is the first point at which determinism may be claimed.
    assert_eq!(
        again["result"]["run"]["determinism"]["status"],
        "deterministic"
    );
    assert_eq!(
        again["result"]["run"]["determinism"]["cacheHit"]["matched"],
        true
    );

    // Selection order, single vs matrix, and the canvas are part of the input fingerprint.
    let fingerprints: Vec<Value> = [
        json!({"kind": "single", "variantId": VARIANT_A}),
        json!({"kind": "matrix", "variantIds": [VARIANT_A, VARIANT_B]}),
        json!({"kind": "matrix", "variantIds": [VARIANT_B, VARIANT_A]}),
    ]
    .into_iter()
    .map(|selection| {
        let response = call(
            &service,
            Some("1.2.0"),
            "perception.runs.analyze",
            json!({"expectedRevision": 0, "analysisMicros": "0", "canvasId": CANVAS,
                   "selection": selection}),
        );
        assert!(response.get("error").is_none(), "{response}");
        response["result"]["run"]["inputFingerprint"].clone()
    })
    .collect();
    let mut distinct = std::collections::BTreeSet::new();
    distinct.insert(run["inputFingerprint"].as_str().unwrap().to_owned());
    for fingerprint in &fingerprints {
        distinct.insert(fingerprint.as_str().unwrap().to_owned());
    }
    assert_eq!(
        distinct.len(),
        4,
        "each selection identity is a distinct input"
    );

    // A semantic request either uses the measured helper or fails closed with a reason.
    let capabilities = call(
        &service,
        Some("1.2.0"),
        "perception.capabilities.get",
        json!({}),
    );
    let vision_available = capabilities["result"]["capabilities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["backend"] == "apple-vision")
        .is_some_and(|entry| entry["available"] == true);
    let semantic = call(
        &service,
        Some("1.2.0"),
        "perception.runs.analyze",
        json!({"expectedRevision": 0, "analysisMicros": "0", "canvasId": CANVAS,
               "backend": "apple-vision", "selection": {"kind": "base"}}),
    );
    if vision_available {
        assert!(semantic.get("error").is_none(), "{semantic}");
        assert_eq!(
            semantic["result"]["run"]["backend"], "apple-vision",
            "{semantic}"
        );
        assert_eq!(
            semantic["result"]["run"]["determinism"]["status"], "unverified",
            "{semantic}"
        );
    } else {
        assert!(semantic.get("error").is_some(), "{semantic}");
        assert!(semantic.get("result").is_none(), "{semantic}");
    }
}

#[test]
fn matrix_evaluation_is_ordered_tagged_read_only_and_conflicts_carry_no_project() {
    let scratch = Scratch::new();
    let service = open_service(&scratch, two_variants("/canvases/2/safeArea/top", 0.09));
    let live = service.project_snapshot(None).unwrap();

    let evaluate = |selection: Value| {
        call(
            &service,
            Some("1.2.0"),
            "perception.variants.evaluate_matrix",
            json!({"expectedRevision": 0, "selection": selection}),
        )
    };

    let single_matrix = evaluate(json!({"kind": "matrix", "variantIds": [VARIANT_A]}));
    assert!(single_matrix.get("error").is_none(), "{single_matrix}");
    let evaluated = single_matrix["result"].clone();
    contract(Contract::Rpc)
        .definition("VariantMatrixResult", &evaluated)
        .unwrap_or_else(|error| panic!("{error:?}: {evaluated}"));
    assert_eq!(evaluated["status"], "evaluated");
    assert_eq!(evaluated["inputRevision"], 0);
    assert_eq!(
        evaluated["selection"],
        json!({"kind": "matrix", "variantIds": [VARIANT_A]})
    );
    assert_eq!(
        evaluated["project"]["canvases"][1]["safeArea"]["bottom"],
        0.2
    );
    assert_eq!(evaluated["appliedLayers"][0]["variantId"], VARIANT_A);
    assert_eq!(evaluated["appliedLayers"][0]["enabled"], true);
    assert_eq!(evaluated["conflicts"], json!([]));
    assert!(evaluated["evaluationHash"]
        .as_str()
        .is_some_and(|hash| hash.starts_with("sha256:")));
    assert!(
        evaluated.get("snapshotToken").is_none(),
        "matrix evaluation is read-only and never mints a native pin token: {evaluated}"
    );
    // Read-only: the live project and revision are untouched.
    assert_eq!(
        service.project_snapshot(None).unwrap().as_ref(),
        live.as_ref()
    );
    assert_eq!(revision(&service), 0);

    // Deterministic and order/identity sensitive.
    let repeat = evaluate(json!({"kind": "matrix", "variantIds": [VARIANT_A]}))["result"].clone();
    assert_eq!(repeat["evaluationHash"], evaluated["evaluationHash"]);
    assert_eq!(repeat["project"], evaluated["project"]);
    let single = evaluate(json!({"kind": "single", "variantId": VARIANT_A}))["result"].clone();
    assert_eq!(
        single["selection"],
        json!({"kind": "single", "variantId": VARIANT_A})
    );
    assert_ne!(
        single["evaluationHash"], evaluated["evaluationHash"],
        "a one-element matrix stays distinct from single"
    );
    let forward =
        evaluate(json!({"kind": "matrix", "variantIds": [VARIANT_A, VARIANT_B]}))["result"].clone();
    let reverse =
        evaluate(json!({"kind": "matrix", "variantIds": [VARIANT_B, VARIANT_A]}))["result"].clone();
    assert_eq!(forward["appliedLayers"][0]["variantId"], VARIANT_A);
    assert_eq!(reverse["appliedLayers"][0]["variantId"], VARIANT_B);
    assert_ne!(forward["evaluationHash"], reverse["evaluationHash"]);
    let base = evaluate(json!({"kind": "base"}))["result"].clone();
    assert_eq!(base["appliedLayers"], json!([]));
    assert_eq!(base["project"], live.as_ref().clone());
    assert_ne!(base["evaluationHash"], forward["evaluationHash"]);

    // Empty and duplicate matrices are invalid, not another spelling of base.
    assert_eq!(
        error_code(&evaluate(json!({"kind": "matrix", "variantIds": []}))),
        -32602
    );
    assert_eq!(
        error_code(&evaluate(
            json!({"kind": "matrix", "variantIds": [VARIANT_A, VARIANT_A]})
        )),
        -32602
    );

    // Two layers writing the same path conflict without any partial project.
    let scratch = Scratch::new();
    let conflicting = open_service(&scratch, two_variants("/canvases/1/safeArea/bottom", 0.3));
    let live = conflicting.project_snapshot(None).unwrap();
    let response = call(
        &conflicting,
        Some("1.2.0"),
        "perception.variants.evaluate_matrix",
        json!({"expectedRevision": 0,
               "selection": {"kind": "matrix", "variantIds": [VARIANT_A, VARIANT_B]}}),
    );
    let result = response["result"].clone();
    contract(Contract::Rpc)
        .definition("VariantMatrixResult", &result)
        .unwrap_or_else(|error| panic!("{error:?}: {result}"));
    assert_eq!(result["status"], "conflict");
    assert!(result.get("project").is_none(), "{result}");
    assert!(result.get("evaluationHash").is_none(), "{result}");
    let conflicts = result["conflicts"].as_array().unwrap();
    assert!(!conflicts.is_empty(), "{result}");
    assert_eq!(conflicts[0]["reason"], "value_mismatch", "{result}");
    assert_eq!(result["selection"]["kind"], "matrix");
    assert_eq!(
        conflicting.project_snapshot(None).unwrap().as_ref(),
        live.as_ref()
    );
    assert_eq!(revision(&conflicting), 0);
}

fn mcp(requests: &[Value]) -> Vec<Value> {
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_nle-mcp"))
        .args(["--toolset", "full", "--embedded"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        for request in requests {
            writeln!(stdin, "{request}").unwrap();
        }
    }
    drop(child.stdin.take());
    let output = child.wait_with_output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn initialize(contract_version: Option<&str>) -> Value {
    let mut params = json!({
        "protocolVersion": "2025-03-26",
        "capabilities": {},
        "clientInfo": {"name": "m3-red", "version": "0.0.0"}
    });
    if let Some(version) = contract_version {
        params["contractVersion"] = json!(version);
    }
    json!({"jsonrpc":"2.0","id":"init","method":"initialize","params":params})
}

fn tool_names(response: &Value) -> Vec<String> {
    response["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn an_unnegotiated_mcp_server_leaves_tools_call_unversioned() {
    let call = |id: &str, name: &str| {
        json!({"jsonrpc":"2.0","id":id,"method":"tools/call",
               "params":{"name":name,"arguments":{}}})
    };

    // No `initialize` at all: the internal request carries no `contractVersion`, so the service
    // resolves the legacy surface itself and the frozen 1.1 result envelopes keep their exact
    // keys instead of gaining a negotiated one.
    let responses = mcp(&[
        call("session", "full_session_capabilities"),
        call("health", "core_health"),
    ]);
    let session = &responses[0]["result"]["structuredContent"];
    assert_eq!(session["schemaVersion"], "1.1.0");
    assert!(session.get("contractVersion").is_none(), "{session}");
    assert_eq!(
        session["supportedSchemaVersions"],
        json!(["1.0.0", "1.1.0"])
    );
    assert!(
        !session["methods"]
            .as_array()
            .unwrap()
            .iter()
            .any(|method| method == "perception.runs.analyze"),
        "{session}"
    );
    let health = &responses[1]["result"]["structuredContent"];
    assert_eq!(health["schemaVersion"], "1.1.0");
    assert!(health.get("contractVersion").is_none(), "{health}");

    // An explicit 1.1.0 negotiation stays explicit: the negotiated member is added on top of
    // the same legacy values.
    let responses = mcp(&[
        initialize(Some("1.1.0")),
        call("session", "full_session_capabilities"),
    ]);
    let session = &responses[1]["result"]["structuredContent"];
    assert_eq!(session["schemaVersion"], "1.1.0");
    assert_eq!(session["contractVersion"], "1.1.0");

    // An explicit 1.2.0 negotiation injects the selected surface.
    let responses = mcp(&[
        initialize(Some("1.2.0")),
        call("session", "full_session_capabilities"),
    ]);
    let session = &responses[1]["result"]["structuredContent"];
    assert_eq!(session["contractVersion"], "1.2.0");
}

#[test]
fn mcp_initialize_negotiates_the_tool_catalog_and_rejects_an_unknown_version() {
    // Omitted contractVersion keeps the frozen 1.1 tool catalog.
    let responses = mcp(&[
        initialize(None),
        json!({"jsonrpc":"2.0","id":"list","method":"tools/list","params":{}}),
        json!({"jsonrpc":"2.0","id":"call","method":"tools/call",
               "params":{"name":"perception_runs_analyze","arguments":{}}}),
    ]);
    let tools = tool_names(&responses[1]);
    assert!(tools.contains(&"perception_variants_evaluate".to_owned()));
    assert!(
        !tools.contains(&"perception_runs_analyze".to_owned()),
        "{tools:?}"
    );
    assert_eq!(responses[2]["error"]["code"], -32601, "{}", responses[2]);

    // An explicit 1.2 negotiation exposes the new tools and their real input schemas.
    let responses = mcp(&[
        initialize(Some("1.2.0")),
        json!({"jsonrpc":"2.0","id":"list","method":"tools/list","params":{}}),
    ]);
    let tools = tool_names(&responses[1]);
    for name in [
        "perception_capabilities_get",
        "perception_runs_analyze",
        "perception_cues_suggest",
        "perception_variants_evaluate_matrix",
    ] {
        assert!(
            tools.contains(&name.to_owned()),
            "{name} missing: {tools:?}"
        );
    }
    let analyze = responses[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "perception_runs_analyze")
        .unwrap()
        .clone();
    assert_eq!(analyze["inputSchema"]["type"], "object");
    assert_eq!(analyze["inputSchema"]["additionalProperties"], false);

    // An unsupported version fails instead of negotiating to the newest catalog.
    let responses = mcp(&[
        initialize(Some("9.9.9")),
        json!({"jsonrpc":"2.0","id":"list","method":"tools/list","params":{}}),
    ]);
    assert!(
        responses[0].get("error").is_some(),
        "unsupported version must fail: {}",
        responses[0]
    );
    let tools = tool_names(&responses[1]);
    assert!(
        !tools.contains(&"perception_runs_analyze".to_owned()),
        "no silent upgrade after a rejected version: {tools:?}"
    );
}
