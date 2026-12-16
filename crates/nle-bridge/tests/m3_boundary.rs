//! M3 boundary regressions — the seams between the public RPC, MCP, CLI and native lanes.
//!
//! Everything here is a boundary that the frozen contracts leave to the bridge: the inline
//! project lane, the confined reopen lane, the outgoing CLI envelope, the published tool
//! catalog and the MG scope a matrix analysis is pinned to. The service is built with a
//! deliberately non-media executable; the only rendered content is a synthetic MG cache, so
//! nothing here decodes or encodes real media.
use nle_bridge::{
    catalog,
    cli::{Client, Options, VersionFault},
    request, ContractVersion, Service, ToolTier,
};
use nle_core::schema::{contract, Contract, Validator};
use nle_media::{MediaConfig, ProjectRoot};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

const CANVAS: &str = "22222222-2222-4222-8222-222222222222";
const MG_CLIP: &str = "55555555-5555-4555-8555-555555555556";
const MG_SHOT: &str = "kinetic-hook-card";
const RUN_ID: &str = "44444444-4444-4444-8444-444444444444";
const OBSERVATION_ID: &str = "44444444-4444-4444-8444-444444444445";
const ANCHOR_ID: &str = "55555555-5555-4555-8555-555555555555";
const AUDIO_ASSET: &str = "33333333-3333-4333-8333-333333333334";
const VARIANT: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const VARIANT_NAME: &str = "aaaaaaaa-0000-4000-8000-000000000002";

struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nle-m3-boundary-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }

    /// Write one project document below the service root and return its locator.
    fn write(&self, locator: &str, document: &Value) -> String {
        let path = self.0.join(locator);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, serde_json::to_vec_pretty(document).unwrap()).unwrap();
        locator.to_owned()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn service_at(scratch: &Scratch) -> Service {
    Service::new(
        ProjectRoot::new(scratch.path()).unwrap(),
        ToolTier::Full,
        MediaConfig {
            ffmpeg: Some(std::env::current_exe().unwrap()),
            ..MediaConfig::default()
        },
    )
}

fn fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project-v12.valid.json"
    ))
    .unwrap()
}

/// A v1.2 document with no perception truth at all, at revision 0.
fn empty_project() -> Value {
    let mut project = fixture();
    project["revision"] = json!(0);
    project["assets"] = json!([]);
    project["tracks"] = json!([]);
    project["semanticAnchors"] = json!([]);
    project["cueToSfx"] = json!([]);
    project["perceptionRuns"] = json!([]);
    project["perceptionReviewEvents"] = json!([]);
    project["timebase"]["fps"] = json!({"numerator":30,"denominator":1});
    for variant in project["variants"].as_array_mut().unwrap() {
        variant["baseRevision"] = json!(0);
        variant["enabled"] = json!(true);
    }
    project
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

fn open_inline(service: &Service, project: Value) -> Value {
    service.handle(request(
        json!(0),
        "core.project.open",
        json!({"project": project}),
    ))
}

fn open_locator(service: &Service, locator: &str) -> Value {
    service.handle(request(
        json!(0),
        "core.project.open",
        json!({"locator": locator}),
    ))
}

#[test]
fn the_published_v12_catalog_is_a_contract_valid_toolset_of_real_json_schemas() {
    // The catalog the server publishes is checked against the frozen `McpToolsetCatalog`
    // definition, and every tool schema against the frozen `JsonSchema` definition. A
    // schema that only *looks* typed is not accepted: each tool input schema must also load
    // as a standalone `Validator` (the MCP `tools/call` path) and enforce its own closure.
    let rpc = contract(Contract::Rpc);
    for version in [
        ContractVersion::V1_0_0,
        ContractVersion::V1_1_0,
        ContractVersion::V1_2_0,
    ] {
        for tier in [ToolTier::Core, ToolTier::Motion, ToolTier::Full] {
            let published = catalog::catalog_for(tier, version);
            rpc.definition("McpToolsetCatalog", &published)
                .unwrap_or_else(|error| {
                    panic!("{tier:?}/{version:?} catalog: {error:?}: {published}")
                });
            assert_eq!(published["schemaVersion"], version.as_str());
            for tool in published["tools"].as_array().unwrap() {
                for key in ["inputSchema", "outputSchema"] {
                    rpc.definition("JsonSchema", &tool[key])
                        .unwrap_or_else(|error| {
                            panic!("{tier:?}/{version:?} {} {key}: {error:?}", tool["method"])
                        });
                }
                Validator::new(tool["inputSchema"].clone()).unwrap_or_else(|error| {
                    panic!("{} inputSchema does not compile: {error:?}", tool["method"])
                });
            }
        }
    }

    // The published 1.2 surface declares every frozen v1.2 method with a closed schema.
    let full = catalog::catalog_for(ToolTier::Full, ContractVersion::V1_2_0);
    for method in catalog::V12_METHODS {
        let tool = full["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["method"] == method)
            .unwrap_or_else(|| panic!("{method} missing from the published catalog"));
        let schema = tool["inputSchema"].clone();
        assert_eq!(schema["type"], "object", "{method}: {schema}");
        assert_eq!(schema["additionalProperties"], false, "{method}: {schema}");
        let validator = Validator::new(schema).unwrap();
        assert!(
            validator.validate(&json!({"bogus": 1})).is_err(),
            "{method} must reject an unknown member"
        );
        let output = tool["outputSchema"].clone();
        assert_eq!(output["type"], "object", "{method}: {output}");
        if output.get("additionalProperties").is_some() {
            assert_eq!(
                output["additionalProperties"], false,
                "{method} result schema must be closed: {output}"
            );
        }
        Validator::new(output)
            .unwrap_or_else(|error| panic!("{method} outputSchema does not compile: {error:?}"));
    }
    let cues = full["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["method"] == "perception.cues.suggest")
        .unwrap()
        .clone();
    assert_eq!(
        cues["outputSchema"]["properties"]["suggestions"]["items"]["$ref"],
        "#/definitions/CueSfxSuggestion",
        "{cues}"
    );
    let analyze = full["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["method"] == "perception.runs.analyze")
        .unwrap()
        .clone();
    let validator = Validator::new(analyze["inputSchema"].clone()).unwrap();
    assert!(validator
        .validate(&json!({"expectedRevision":0,"analysisMicros":"0",
                          "selection":{"kind":"base"}}))
        .is_ok());
    assert!(
        validator
            .validate(&json!({"expectedRevision":0,"analysisMicros":"0"}))
            .is_err(),
        "the tagged selection stays required"
    );
}

/// The perception truth of the approved v1.2 fixture: a recorded run, its review journal,
/// the approved sourced anchor and a sourced cue.
fn saved_truth() -> Value {
    fixture()
}

#[test]
fn an_inline_project_is_an_empty_document_and_never_a_perception_truth_write() {
    let truth = saved_truth();
    let mut cases: Vec<(&str, Value)> = Vec::new();
    let mut runs = empty_project();
    runs["perceptionRuns"] = truth["perceptionRuns"].clone();
    cases.push(("perceptionRuns", runs));
    let mut journal = empty_project();
    journal["perceptionReviewEvents"] = truth["perceptionReviewEvents"].clone();
    cases.push(("perceptionReviewEvents", journal));
    let mut anchors = empty_project();
    anchors["semanticAnchors"] = truth["semanticAnchors"].clone();
    cases.push(("semanticAnchors", anchors));
    let mut cues = empty_project();
    cues["cueToSfx"] = json!([{
        "id": "66666666-6666-4666-8666-666666666661",
        "cueId": ANCHOR_ID,
        "atMicros": "0",
        "sfxAssetId": AUDIO_ASSET,
        "gainDb": 0,
        "source": {"runId": RUN_ID, "observationId": OBSERVATION_ID, "anchorId": ANCHOR_ID,
                   "canvasId": CANVAS, "selection": {"kind": "base"}},
        "approval": {"actor": "editor", "approvedRevision": 4}
    }]);
    cases.push(("cueToSfx", cues));

    for (member, project) in cases {
        let scratch = Scratch::new();
        let service = service_at(&scratch);
        let refused = open_inline(&service, project);
        assert!(refused.get("result").is_none(), "{member}: {refused}");
        let cause = &refused["error"]["data"]["commandError"];
        assert_eq!(cause["code"], "VALIDATION_FAILED", "{member}: {refused}");
        assert_eq!(
            cause["data"]["path"],
            format!("/project/{member}"),
            "{refused}"
        );
        // A refused open never installs a document.
        let after = call(&service, None, "core.project.get", json!({}));
        assert_eq!(error_code(&after), -32000, "{member}: {after}");
        assert_eq!(after["error"]["data"]["commandError"]["code"], "NOT_FOUND");
    }

    // An inline document that carries no perception truth is still the creation lane, and a
    // legacy 1.1 document with manual (unsourced) anchors keeps its exact meaning.
    let scratch = Scratch::new();
    let service = service_at(&scratch);
    let opened = open_inline(&service, empty_project());
    assert!(opened.get("result").is_some(), "{opened}");
    let legacy: Value = serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project.valid.json"
    ))
    .unwrap();
    let legacy_scratch = Scratch::new();
    let legacy_service = service_at(&legacy_scratch);
    let opened = open_inline(&legacy_service, legacy.clone());
    assert!(opened.get("result").is_some(), "{opened}");
    assert_eq!(
        opened["result"]["project"]["schemaVersion"],
        legacy["schemaVersion"]
    );
    assert_eq!(
        opened["result"]["project"]["semanticAnchors"],
        legacy["semanticAnchors"]
    );
}

#[test]
fn saved_perception_truth_reopens_from_a_confined_locator_and_stays_core_validated() {
    let scratch = Scratch::new();
    let truth = saved_truth();
    let locator = scratch.write("state/project.json", &truth);

    // The saved document is opened through its confined, project-relative locator: runs, the
    // review journal, the approved sourced anchor and the cue are all preserved, not stripped.
    let service = service_at(&scratch);
    let opened = open_locator(&service, &locator);
    assert!(opened.get("result").is_some(), "{opened}");
    let project = opened["result"]["project"].clone();
    for member in [
        "perceptionRuns",
        "perceptionReviewEvents",
        "semanticAnchors",
        "cueToSfx",
    ] {
        assert_eq!(project[member], truth[member], "{member} not preserved");
    }
    // The loaded truth is served through the ordinary read surface.
    let anchors = call(&service, None, "perception.anchors.list", json!({}));
    assert!(
        anchors["result"]["anchors"]
            .as_array()
            .unwrap()
            .iter()
            .any(|anchor| anchor["id"] == ANCHOR_ID && anchor["review"]["status"] == "approved"),
        "{anchors}"
    );

    // A normal save keeps the truth, and the saved copy reopens in a fresh instance.
    let revision = project["revision"].as_u64().unwrap();
    let saved = service
        .save_project("state/saved.json", revision, None)
        .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(saved["relativePath"], "state/saved.json");
    let reopened = service_at(&scratch);
    let opened = open_locator(&reopened, "state/saved.json");
    assert!(opened.get("result").is_some(), "{opened}");
    assert_eq!(
        opened["result"]["project"]["perceptionRuns"],
        truth["perceptionRuns"]
    );

    // A document that core rejects on load is still rejected through the locator: opening a
    // file is not a way around document validation.
    let mut forged = truth.clone();
    forged["perceptionRuns"][0]["observations"][0]["confidence"] = json!(1.5);
    let forged_locator = scratch.write("state/forged.json", &forged);
    let strict = service_at(&scratch);
    let refused = open_locator(&strict, &forged_locator);
    assert!(refused.get("result").is_none(), "{refused}");
    assert_eq!(error_code(&refused), -32000, "{refused}");

    // The locator lane is confined to the project root.
    for locator in ["../escape.json", "/etc/hosts", "state/../../escape.json"] {
        let escaped = service_at(&scratch);
        let refused = open_locator(&escaped, locator);
        assert!(refused.get("result").is_none(), "{locator}: {refused}");
        assert_eq!(
            refused["error"]["data"]["commandError"]["code"], "VALIDATION_FAILED",
            "{locator}: {refused}"
        );
    }
}

fn versioned(request: Value) -> Value {
    request
}

/// The outgoing envelope helper: an unversioned request inherits only an explicit selection.
#[test]
fn the_cli_envelope_helper_names_the_selected_surface_and_never_the_default() {
    let root = std::env::temp_dir().to_string_lossy().into_owned();
    let selected = Options::parse_args(vec![
        "--project-root".into(),
        root.clone(),
        "--toolset".into(),
        "full".into(),
        "--contract-version".into(),
        "1.2.0".into(),
    ])
    .unwrap();
    assert!(selected.contract_version_explicit);
    assert_eq!(selected.contract_version, ContractVersion::V1_2_0);
    let outgoing = selected
        .outgoing(versioned(request(
            json!(1),
            "perception.capabilities.get",
            json!({}),
        )))
        .unwrap();
    assert_eq!(outgoing["contractVersion"], "1.2.0");
    // A request that already names the selected surface keeps its own envelope.
    let mut consistent = request(json!(1), "perception.capabilities.get", json!({}));
    consistent["contractVersion"] = json!("1.2.0");
    assert_eq!(
        selected.outgoing(consistent).unwrap()["contractVersion"],
        "1.2.0"
    );
    // A disagreement is a client error, never a silent renegotiation.
    let mut conflicting = request(json!(1), "perception.capabilities.get", json!({}));
    conflicting["contractVersion"] = json!("1.1.0");
    assert_eq!(
        selected.outgoing(conflicting),
        Err(VersionFault::Conflict {
            request: "1.1.0".into(),
            selected: "1.2.0".into()
        })
    );
    assert_eq!(
        VersionFault::Conflict {
            request: String::new(),
            selected: String::new()
        }
        .code(),
        -32600
    );
    // An unsupported version in the request is refused, not negotiated forward.
    let mut unknown = request(json!(1), "core.health", json!({}));
    unknown["contractVersion"] = json!("9.9.9");
    assert_eq!(
        selected.outgoing(unknown),
        Err(VersionFault::Unsupported("9.9.9".into()))
    );
    // A supported but differently selected surface is still a client conflict.
    let mut newer = request(json!(1), "core.health", json!({}));
    newer["contractVersion"] = json!("1.3.0");
    assert_eq!(
        selected.outgoing(newer),
        Err(VersionFault::Conflict {
            request: "1.3.0".into(),
            selected: "1.2.0".into()
        })
    );
    assert_eq!(VersionFault::Unsupported(String::new()).code(), -32601);

    // The default 1.1.0 selection is never injected: the legacy request envelope stays frozen.
    let default = Options::parse_args(vec![
        "--project-root".into(),
        root,
        "--toolset".into(),
        "full".into(),
    ])
    .unwrap();
    assert!(!default.contract_version_explicit);
    assert_eq!(default.contract_version, ContractVersion::V1_1_0);
    let outgoing = default
        .outgoing(request(json!(1), "core.health", json!({})))
        .unwrap();
    assert!(outgoing.get("contractVersion").is_none(), "{outgoing}");
    // A request that names 1.2.0 without a CLI selection keeps it.
    let mut named = request(json!(1), "perception.capabilities.get", json!({}));
    named["contractVersion"] = json!("1.2.0");
    assert_eq!(default.outgoing(named).unwrap()["contractVersion"], "1.2.0");
}

/// The same envelope over the resident client, observed from the service side.
#[test]
fn a_selected_surface_reaches_the_service_over_the_resident_client() {
    let scratch = Scratch::new();
    let service = Arc::new(service_at(&scratch));
    let endpoint = scratch
        .path()
        .join("ipc/bridge.sock")
        .to_string_lossy()
        .into_owned();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let server = {
        let service = service.clone();
        let endpoint = endpoint.clone();
        runtime.spawn(async move { nle_bridge::transport::serve_local(service, &endpoint).await })
    };
    for _ in 0..500 {
        if std::path::Path::new(&endpoint).exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        std::path::Path::new(&endpoint).exists(),
        "resident endpoint never appeared"
    );

    let root = scratch.path().to_string_lossy().into_owned();
    let options = Options::parse_args(vec![
        "--project-root".into(),
        root.clone(),
        "--socket".into(),
        endpoint.clone(),
        "--toolset".into(),
        "full".into(),
        "--contract-version".into(),
        "1.2.0".into(),
    ])
    .unwrap();
    let mut client = Client::new(&options);
    let outgoing = options
        .outgoing(request(json!(1), "perception.capabilities.get", json!({})))
        .unwrap();
    let response = runtime.block_on(client.call(outgoing)).unwrap();
    assert!(response.get("error").is_none(), "{response}");
    assert_eq!(response["result"]["contractVersion"], "1.2.0");

    // Without the explicit selection the same request stays on the legacy surface, which is
    // exactly what the service answers for an omitted version.
    let legacy = Options::parse_args(vec![
        "--project-root".into(),
        root,
        "--socket".into(),
        endpoint.clone(),
        "--toolset".into(),
        "full".into(),
    ])
    .unwrap();
    let mut client = Client::new(&legacy);
    let outgoing = legacy
        .outgoing(request(json!(2), "perception.capabilities.get", json!({})))
        .unwrap();
    assert!(outgoing.get("contractVersion").is_none(), "{outgoing}");
    let response = runtime.block_on(client.call(outgoing)).unwrap();
    assert_eq!(response["error"]["code"], -32601, "{response}");
    server.abort();
}

/// The shipped CLI binary applies the same envelope rule.
#[test]
fn nle_ctl_puts_the_selected_surface_on_the_wire_and_refuses_a_disagreement() {
    let scratch = Scratch::new();
    let root = scratch.path().to_string_lossy().into_owned();
    let run = |args: &[&str]| -> (Option<i32>, Value) {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_nle-ctl"))
            .args(["--project-root", &root, "--toolset", "full", "--embedded"])
            .args(args)
            .output()
            .unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        let value = serde_json::from_str(text.trim()).unwrap();
        (output.status.code(), value)
    };
    let body = json!({"jsonrpc":"2.0","id":7,"method":"perception.capabilities.get","params":{}});

    let (code, response) = run(&["--contract-version", "1.2.0", "--json", &body.to_string()]);
    assert_eq!(code, Some(0), "{response}");
    assert_eq!(response["result"]["contractVersion"], "1.2.0");

    // The legacy default is not injected, so a v1.2 method stays unavailable there.
    let (code, response) = run(&["--json", &body.to_string()]);
    assert_eq!(code, Some(2), "{response}");
    assert_eq!(response["error"]["code"], -32601, "{response}");

    // A request that disagrees with the selection is a client error.
    let mut conflicting = body.clone();
    conflicting["contractVersion"] = json!("1.1.0");
    let (code, response) = run(&[
        "--contract-version",
        "1.2.0",
        "--json",
        &conflicting.to_string(),
    ]);
    assert_eq!(code, Some(2), "{response}");
    assert_eq!(response["error"]["code"], -32600, "{response}");
    assert_eq!(response["id"], 7);
}

/// The base MG cache of a project whose MG clip is untouched by the variant. A matrix
/// analysis must never reuse it.
fn mg_project() -> Value {
    let mut project = empty_project();
    project["canvases"][0]["width"] = json!(64);
    project["canvases"][0]["height"] = json!(36);
    project["tracks"] = json!([{
        "id": "44444444-4444-4444-8444-444444444445",
        "name": "Motion graphics",
        "kind": "mg",
        "muted": false,
        "locked": false,
        "clips": [{
            "type": "mg",
            "id": MG_CLIP,
            "name": "Hook card",
            "startMicros": "0",
            "durationMicros": "2000000",
            "shotId": MG_SHOT,
            "seed": 42,
            "props": {"headline": "Ship faster", "accent": "#5B8CFF"},
            "handoff": {"focusX": 0.5, "focusY": 0.4, "momentum": 0.65}
        }]
    }]);
    // Two variants: one rewrites the MG provider determinants, one changes the document but
    // leaves every MG determinant identical (the case a base-scoped lookup would silently
    // match).
    project["variants"] = json!([
        {
            "id": VARIANT,
            "name": "Hook rewrite",
            "baseRevision": 0,
            "enabled": true,
            "overrides": [{"op": "replace", "path": "/tracks/0/clips/0/props/headline",
                           "value": "Ship slower"}]
        },
        {
            "id": VARIANT_NAME,
            "name": "Retitle",
            "baseRevision": 0,
            "enabled": true,
            "overrides": [{"op": "replace", "path": "/name", "value": "retitled"}]
        }
    ]);
    project
}

/// Bind a synthetic, content-verified base MG cache for the project's MG clip.
fn bind_base_mg(service: &Service, project: &Value) {
    use next_nle_contracts::I64Micros;
    use nle_media::mg::{MgCache, MgKey};
    let canvas = project["canvases"][0].clone();
    let key = MgKey {
        shot_id: MG_SHOT.into(),
        source_hash: format!("sha256:{}", "0".repeat(64)),
        props: json!({"headline": "Ship faster", "accent": "#5B8CFF"}),
        viewport: canvas,
        seed: 42,
        handoff_in: json!({"focusX": 0.5, "focusY": 0.4, "momentum": 0.65}),
        handoff_out: json!({}),
        codec: "ffv1".into(),
        fps: json!({"numerator":30,"denominator":1}),
        duration_micros: Some(I64Micros::from_i64(2_000_000)),
        overrides: None,
        web_scene: None,
    };
    let hash = key.hash().unwrap();
    let bytes = nle_media::render::frame_bytes(64, 36).unwrap();
    let frames: Vec<nle_media::Frame> = (0..2)
        .map(|index| nle_media::Frame::new(64, 36, vec![index as u8 + 1; bytes]).unwrap())
        .collect();
    let frame_hashes: Vec<String> = frames.iter().map(nle_media::Frame::hash).collect();
    let locator = format!(".mg-cache/{hash}.rgba");
    let raw: Vec<u8> = frames
        .iter()
        .flat_map(|frame| frame.rgba.to_vec())
        .collect();
    std::fs::write(service.root.output(&locator).unwrap(), &raw).unwrap();
    let cache = MgCache {
        key: hash.clone(),
        determinants: key,
        frame_count: frames.len() as u64,
        relative_path: locator,
        encoded_relative_path: format!(".mg-cache/{hash}.mkv"),
        encoded_codec: "ffv1".into(),
        raw_bytes: raw.len() as u64,
        encoded_bytes: 0,
        frame_hashes,
        fallbacks: Vec::new(),
        codec_validation: json!({}),
    };
    service
        .engine()
        .unwrap()
        .bind_mg_scoped(MG_CLIP, CANVAS, None, cache)
        .unwrap();
}

#[test]
fn a_matrix_analysis_is_scoped_to_its_own_mg_layer_and_never_the_base_cache() {
    let scratch = Scratch::new();
    let service = service_at(&scratch);
    let project = mg_project();
    bind_base_mg(&service, &project);
    let opened = open_inline(&service, project);
    assert!(opened.get("result").is_some(), "{opened}");

    // The base analysis renders from the bound base cache: the fixture is real.
    let base = call(
        &service,
        Some("1.2.0"),
        "perception.runs.analyze",
        json!({"expectedRevision":0,"analysisMicros":"0","canvasId":CANVAS,
               "selection":{"kind":"base"}}),
    );
    assert!(base.get("error").is_none(), "{base}");
    let base_run = base["result"]["run"].clone();
    let base_handle = base["result"]["runHandle"].as_str().unwrap().to_owned();

    // The matrix selection that leaves every MG determinant identical is the dangerous case:
    // a base-scoped lookup matches and would silently reuse the base cache. A matrix analysis
    // is pinned to its own scope, so no base layer is offered at all.
    let retitled = call(
        &service,
        Some("1.2.0"),
        "perception.runs.analyze",
        json!({"expectedRevision":0,"analysisMicros":"0","canvasId":CANVAS,
               "selection":{"kind":"matrix","variantIds":[VARIANT_NAME]}}),
    );
    assert!(retitled.get("result").is_none(), "{retitled}");
    assert_eq!(
        retitled["error"]["data"]["commandError"]["code"], "MG_CACHE_MISSING",
        "a matrix analysis must never reuse the base MG cache: {retitled}"
    );

    // The matrix selection that rewrites the MG props can never reuse the base cache either.
    let rewritten = call(
        &service,
        Some("1.2.0"),
        "perception.runs.analyze",
        json!({"expectedRevision":0,"analysisMicros":"0","canvasId":CANVAS,
               "selection":{"kind":"matrix","variantIds":[VARIANT]}}),
    );
    assert!(rewritten.get("result").is_none(), "{rewritten}");
    assert_eq!(
        rewritten["error"]["data"]["commandError"]["code"], "MG_CACHE_MISSING",
        "{rewritten}"
    );
    assert_eq!(service.pending_run_handles(), vec![base_handle.clone()]);

    // The admitted base run still records: the base scope is unchanged by this rule.
    let recorded = call(
        &service,
        Some("1.2.0"),
        "core.command.apply",
        json!({"command": {
            "commandId": "99999999-9999-4999-8999-999999999980",
            "expectedRevision": 0,
            "body": {"type": "perception.runs.record", "run": base_run,
                     "runHandle": base_handle}
        }}),
    );
    assert!(recorded.get("error").is_none(), "{recorded}");
}
