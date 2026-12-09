use super::*;
use serde_json::json;

#[test]
fn fractional_clip_endpoint_carries_into_the_second_programme_sample() {
    let mut project: serde_json::Value = serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project.valid.json"
    ))
    .unwrap();
    let asset = project["assets"][1].clone();
    let asset_id = asset["id"].clone();
    project["assets"] = json!([asset]);
    for key in ["semanticAnchors", "cueToSfx", "variants"] {
        project[key] = json!([]);
    }
    project["tracks"] = json!([{
        "id":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", "name":"Audio", "kind":"audio",
        "muted":false, "locked":false, "clips":[{
            "id":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb", "type":"audio", "name":"Clip",
            "startMicros":"1", "durationMicros":"41", "sourceInMicros":"0",
            "assetId":asset_id, "gainDb":0, "pan":0
        }]
    }]);
    let editor = nle_core::Editor::new(project).unwrap();
    let ffmpeg = crate::Ffmpeg::discover(crate::MediaConfig {
        ffmpeg: Some("/usr/bin/true".into()),
        ..crate::MediaConfig::default()
    })
    .unwrap();
    let engine = RenderEngine::new(
        crate::ProjectRoot::new(std::env::temp_dir()).unwrap(),
        ffmpeg,
        1024,
    );
    let snapshot = engine.snapshot(editor.snapshot(), None).unwrap();

    let mixed = mix_project_using(&snapshot, 0..42, 0..42, &[], |_, _, slice| {
        Ok([0.25, -0.5, 0.75, -1.0][..sample_at(slice.duration_us) * 2].to_vec())
    })
    .unwrap();
    assert_eq!(mixed, [0.25, -0.5, 0.75, -1.0]);
}
