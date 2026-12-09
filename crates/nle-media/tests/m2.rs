fn project_and_key() -> (serde_json::Value, nle_media::mg::MgKey) {
    let mut project: serde_json::Value = serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project.valid.json"
    ))
    .unwrap();
    let key: nle_media::mg::MgKey = serde_json::from_value(serde_json::json!({
        "shotId":"test-shot", "sourceHash":format!("sha256:{}", nle_media::digest(b"runtime")),
        "props":{}, "viewport":project["canvases"][0], "seed":42,
        "handoffIn":{}, "handoffOut":{}, "codec":"ffv1", "fps":{"numerator":30,"denominator":1}
    }))
    .unwrap();
    project["tracks"] = serde_json::json!([{"clips":[{"type":"mg", "shotId":"test-shot", "props":{}, "seed":42, "handoff":{}, "durationMicros":"1000000"}]}]);
    (project, key)
}

#[test]
fn mg_duration_change_invalidates_a_bound_cache() {
    let (mut project, key) = project_and_key();
    let cache = nle_media::mg::MgCache {
        key: key.hash().unwrap(),
        determinants: key.clone(),
        frame_count: 30,
        relative_path: ".mg-cache/test.rgba".into(),
        encoded_relative_path: ".mg-cache/test.mkv".into(),
        encoded_codec: "ffv1".into(),
        raw_bytes: 64 * 36 * 4 * 30,
        encoded_bytes: 1,
        frame_hashes: Vec::new(),
        fallbacks: Vec::new(),
        codec_validation: serde_json::Value::Null,
    };
    let clip = &mut project["tracks"][0]["clips"][0];
    cache.matches_clip(clip, &key.viewport, &key.fps).unwrap();
    clip["durationMicros"] = "500000".into();
    assert_eq!(
        cache
            .matches_clip(clip, &key.viewport, &key.fps)
            .unwrap_err()
            .code,
        "MG_CACHE_STALE"
    );
}

#[test]
fn every_render_determinant_changes_the_key_and_aliases_are_canonical() {
    let (_, key) = project_and_key();
    let value = serde_json::to_value(&key).unwrap();
    let original = key.hash().unwrap();
    for (field, replacement) in [
        ("shotId", serde_json::json!("different")),
        (
            "sourceHash",
            serde_json::json!(format!("sha256:{}", nle_media::digest(b"different"))),
        ),
        ("props", serde_json::json!({"title":"changed"})),
        ("seed", serde_json::json!(43)),
        ("handoffIn", serde_json::json!({"x":0.1})),
        ("handoffOut", serde_json::json!({"x":0.8})),
        ("fps", serde_json::json!({"numerator":60,"denominator":1})),
        ("durationMicros", serde_json::json!("2000000")),
        ("codec", serde_json::json!("prores4444")),
    ] {
        let mut changed = value.clone();
        changed[field] = replacement;
        let changed: nle_media::mg::MgKey = serde_json::from_value(changed).unwrap();
        assert_ne!(original, changed.hash().unwrap(), "{field}");
    }
    let mut changed = key.clone();
    changed.viewport["width"] = 1280.into();
    assert_ne!(original, changed.hash().unwrap());
    changed = key.clone();
    changed.codec = "lossless".into();
    assert_eq!(original, changed.hash().unwrap());
}

#[test]
fn parity_metrics_detect_alpha_loss_and_premultiplied_black_edges() {
    let expected = nle_media::Frame::new(2, 1, vec![200, 100, 50, 128, 0, 0, 0, 0]).unwrap();
    let identical = nle_media::consistency::compare(&expected, &expected, 2).unwrap();
    assert_eq!(identical.rgb_mae, 0.0);
    assert_eq!(identical.transparent_pixels_preserved, 1);
    let black_edge = nle_media::Frame::new(2, 1, vec![100, 50, 25, 128, 0, 0, 0, 255]).unwrap();
    let bad = nle_media::consistency::compare(&expected, &black_edge, 2).unwrap();
    assert!(bad.rgb_mae > 20.0 && bad.alpha_mae > 100.0);
    assert!(bad.black_composite_mae > 10.0 && bad.white_composite_mae > 10.0);
    assert_eq!(bad.over_tolerance_ratio, 1.0);
}

#[test]
fn audio_alignment_measures_real_offsets_without_inventing_silence_alignment() {
    let expected: Vec<f32> = (0..8000)
        .flat_map(|i| {
            let sample = (((i as u32).wrapping_mul(1664525).wrapping_add(1013904223) >> 12) % 1000)
                as f32
                / 1000.0
                - 0.5;
            [sample, sample]
        })
        .collect();
    let mut actual = vec![0.0; 18];
    actual.extend_from_slice(&expected);
    let report = nle_media::consistency::audio_alignment(&expected, &actual);
    assert_eq!(report["sampleOffsetFrames"], 9);
    assert_eq!(report["rmsError"], 0.0);
    let silent = nle_media::consistency::audio_alignment(&[0.0; 100], &[0.0; 100]);
    assert!(silent["sampleOffsetFrames"].is_null());
    assert_eq!(silent["status"], "not-identifiable-silent-reference");
}
