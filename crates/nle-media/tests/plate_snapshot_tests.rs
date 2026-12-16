//! M4 Sprint 2B — plate-domain evidence must never depend on MG state.
//!
//! The live-action plate of a project is its non-MG picture material. A recorded
//! plate-domain run is bound to that plate only, so an MG clip with a stale (wrong key)
//! or missing MG cache binding may not fail, block or pollute plate evidence — while the
//! picture domain, which really needs the MG layer, still fails closed.
//!
//! Every case here runs with a deliberately non-media executable: an empty plate needs
//! no FFmpeg, so a case that tried to decode anything would fail loudly.
use next_nle_contracts::{PerceptionBackend, PerceptionEvidenceDomain, VariantSelection};
use nle_media::render::plate_picture_determinant;
use nle_media::{Ffmpeg, MediaConfig, ProjectRoot, RenderEngine};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

const MG_CLIP: &str = "55555555-5555-4555-8555-555555555556";
const CANVAS: &str = "22222222-2222-4222-8222-222222222222";

struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nle-plate-snapshot-{}-{}",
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

fn engine(scratch: &Scratch) -> RenderEngine {
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = Ffmpeg::discover(MediaConfig {
        // A deliberately non-media executable: an empty plate must never need FFmpeg.
        ffmpeg: Some(std::env::current_exe().unwrap()),
        ..MediaConfig::default()
    })
    .unwrap();
    RenderEngine::new(root, ffmpeg, 1024 * 1024)
}

/// A v1.3 project whose only picture layer is one MG clip (no footage, no audio).
fn project_with_mg() -> Value {
    let mut project: Value = serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project.valid.json"
    ))
    .unwrap();
    project["schemaVersion"] = json!("1.3.0");
    project["revision"] = json!(1);
    project["canvases"] = json!([project["canvases"][0].clone()]);
    project["canvases"][0]["width"] = json!(64);
    project["canvases"][0]["height"] = json!(36);
    assert_eq!(project["canvases"][0]["id"], CANVAS);
    project["timebase"]["fps"] = json!({"numerator":30,"denominator":1});
    project["assets"] = json!([]);
    project["semanticAnchors"] = json!([]);
    project["cueToSfx"] = json!([]);
    project["variants"] = json!([]);
    let mut tracks = project["tracks"].as_array().unwrap().clone();
    tracks.retain(|track| track["kind"] == "mg");
    assert_eq!(tracks.len(), 1);
    project["tracks"] = json!(tracks);
    project
}

/// The same project with every MG track/clip stripped.
fn plate_only_project() -> Value {
    let mut project = project_with_mg();
    project["tracks"] = json!([]);
    project
}

/// An MG cache baked for a *different* shot: binding it to the live MG clip is stale.
fn stale_cache() -> nle_media::mg::MgCache {
    let project = project_with_mg();
    let key: nle_media::mg::MgKey = serde_json::from_value(json!({
        "shotId": "stale-shot",
        "sourceHash": format!("sha256:{}", nle_media::digest(b"stale-source")),
        "props": {"headline": "stale"},
        "viewport": project["canvases"][0],
        "seed": 7,
        "handoffIn": {},
        "handoffOut": {},
        "codec": "ffv1",
        "fps": {"numerator": 30, "denominator": 1}
    }))
    .unwrap();
    let hash = key.hash().unwrap();
    serde_json::from_value(json!({
        "key": hash,
        "determinants": key,
        "frameCount": 60,
        "relativePath": ".mg-cache/stale/frames.rgba",
        "encodedRelativePath": ".mg-cache/stale/frames.mkv",
        "encodedCodec": "ffv1",
        "rawBytes": 0,
        "encodedBytes": 0,
        "frameHashes": [],
        "fallbacks": [],
        "codecValidation": {}
    }))
    .unwrap()
}

fn project_snapshot(project: Value) -> nle_core::Snapshot {
    nle_core::Editor::new(project).unwrap().snapshot()
}

fn plate_analysis(
    engine: &RenderEngine,
    snapshot: &nle_media::RenderSnapshot,
) -> nle_media::perception::PerceptionAnalysis {
    engine
        .analyze_perception_run_in_domain(
            snapshot,
            0,
            Some(PerceptionBackend::RgbaEdgeSaliencyV1),
            &VariantSelection::Base,
            Some(PerceptionEvidenceDomain::Plate),
        )
        .expect("plate-domain saliency analysis must succeed")
}

#[test]
fn plate_analysis_succeeds_with_a_stale_mg_binding_and_matches_the_stripped_plate() {
    let scratch = Scratch::new();
    let engine = engine(&scratch);
    // The picture snapshot of the live project (taken before any binding exists): its MG
    // layer needs an MG cache, so the picture domain fails closed on it.
    let full = engine
        .snapshot(project_snapshot(project_with_mg()), None)
        .unwrap();

    // Picture domain: no MG cache is bound for the live MG clip -> MG_CACHE_MISSING.
    let picture = engine.analyze_perception_run_in_domain(
        &full,
        0,
        Some(PerceptionBackend::RgbaEdgeSaliencyV1),
        &VariantSelection::Base,
        None,
    );
    assert_eq!(picture.unwrap_err().code, "MG_CACHE_MISSING");

    // Bind a stale (wrong key) MG cache to the live clip: the picture snapshot path now
    // refuses to build at all (`MG_CACHE_STALE`), which proves the binding is really stale.
    engine
        .bind_mg_scoped(MG_CLIP, CANVAS, None, stale_cache())
        .unwrap();
    let stale_picture = engine.snapshot_variant(project_snapshot(project_with_mg()), None, None);
    assert_eq!(stale_picture.unwrap_err().code, "MG_CACHE_STALE");

    // Plate domain: the plate snapshot is derived without consulting MG state at all, so
    // the stale binding cannot fail or pollute it.
    let plate = engine
        .plate_snapshot_for(project_snapshot(project_with_mg()), None, None)
        .expect("the plate snapshot must not depend on MG bindings");
    assert!(
        plate.mg.is_empty(),
        "a plate snapshot carries no MG binding"
    );
    assert!(
        plate.project["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|track| track["clips"].as_array().unwrap())
            .all(|clip| clip["type"] != "mg"),
        "a plate snapshot carries no MG clip"
    );
    assert_eq!(
        plate.determinant, plate.picture_determinant,
        "a plate snapshot is pinned by the plate determinant only"
    );
    assert_eq!(
        plate.picture_determinant,
        plate_picture_determinant(&full).unwrap(),
        "the plate determinant is unchanged by MG clips, bindings or the plate snapshot"
    );
    // Rendering the plate snapshot must not need any MG cache; a leftover MG layer would
    // fail here with MG_CACHE_MISSING.
    let plate_frame = engine
        .render_frame(&plate, 0)
        .expect("the plate snapshot renders without MG");
    assert_eq!(
        plate_frame.hash(),
        engine.plate_frame(&full, 0).unwrap().hash(),
        "the plate frame never contains MG pixels"
    );

    // (a) plate-domain saliency analysis succeeds and matches the MG-stripped project.
    let analyzed = plate_analysis(&engine, &plate);
    assert_eq!(
        analyzed.run.evidence_domain,
        Some(PerceptionEvidenceDomain::Plate)
    );
    let stripped = engine
        .snapshot(project_snapshot(plate_only_project()), None)
        .unwrap();
    let reference = plate_analysis(&engine, &stripped);
    assert_eq!(
        analyzed.run.input_fingerprint, reference.run.input_fingerprint,
        "MG state must not enter the plate fingerprint"
    );
    assert_eq!(analyzed.run.id, reference.run.id);
    assert_eq!(analyzed.run.observations, reference.run.observations);
    assert_eq!(analyzed.payload, reference.payload);
    assert_eq!(analyzed.run.source_revision, reference.run.source_revision);
    assert_eq!(analyzed.run.canvas_id, reference.run.canvas_id);
}

#[test]
fn plate_snapshot_is_idempotent_and_ignores_mg_picture_identity() {
    let scratch = Scratch::new();
    let engine = engine(&scratch);
    let full = engine
        .snapshot(project_snapshot(project_with_mg()), None)
        .unwrap();
    let plate = engine.plate_snapshot(&full).unwrap();
    let twice = engine.plate_snapshot(&plate).unwrap();
    assert_eq!(plate.determinant, twice.determinant);
    assert_eq!(plate.picture_determinant, twice.picture_determinant);
    assert_eq!(plate.project["tracks"], twice.project["tracks"]);
    assert_eq!(
        plate_picture_determinant(&full).unwrap(),
        plate_picture_determinant(&plate).unwrap()
    );
    assert_ne!(
        full.picture_determinant, plate.picture_determinant,
        "the full picture identity still contains the MG clip"
    );
    assert_eq!(
        engine.plate_frame(&full, 0).unwrap().hash(),
        engine.plate_frame(&plate, 0).unwrap().hash()
    );
    assert_eq!(
        engine.plate_frame(&full, 1_000_000).unwrap().hash(),
        engine.plate_frame(&plate, 1_000_000).unwrap().hash()
    );
}
