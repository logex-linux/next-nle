//! Apple Vision helper capability check.
//!
//! The helper is compiled by `scripts/build-vision-helper.sh` and bundled by the
//! desktop build. A developer checkout that has not built it skips this case;
//! the packaged acceptance harness separately proves the executable and its
//! detections on real material.

use std::path::Path;

#[test]
fn a_bundled_vision_helper_is_measured_as_available() {
    let helper = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps/desktop/src-tauri/resources/nle-vision-helper");
    if !helper.is_file() {
        eprintln!("skipping: {}", helper.display());
        return;
    }
    std::env::set_var("NLE_VISION_HELPER", &helper);
    let capabilities = nle_media::perception::perception_capabilities();
    std::env::remove_var("NLE_VISION_HELPER");
    let vision = capabilities
        .capabilities
        .iter()
        .find(|capability| capability.backend == next_nle_contracts::PerceptionBackend::AppleVision)
        .expect("the capability matrix always lists Vision");
    assert!(
        vision.available,
        "the bundled helper should be available: {vision:?}"
    );
    assert_eq!(vision.model_id.as_deref(), Some("VNDetectHumanRectangles"));
    assert_eq!(
        vision.determinism,
        next_nle_contracts::PerceptionDeterminismStatus::Unverified,
        "a helper run is not certified deterministic without cache-hit evidence"
    );
}
