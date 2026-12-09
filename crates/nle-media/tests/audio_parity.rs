use nle_media::consistency::audio_alignment;
#[test]
fn stereo_alignment_must_detect_a_muted_right_channel() {
    let expected: Vec<f32> = (0..640)
        .flat_map(|i| {
            [
                ((i * 17 % 101) as f32) / 101.0,
                ((i * 29 % 137) as f32) / 137.0,
            ]
        })
        .collect();
    let mut actual = expected.clone();
    for frame in actual.chunks_exact_mut(2) {
        frame[1] = 0.0;
    }
    let measured = audio_alignment(&expected, &actual);
    assert_eq!(measured["status"], "measured");
    assert!(
        measured["rmsError"].as_f64().unwrap() > 0.1,
        "a perfect left channel cannot certify a missing right channel"
    );
    assert!(!nle_media::consistency::audio_parity_passes(&measured));
}
#[test]
fn a_measured_offset_is_not_automatically_acceptable_audio_parity() {
    let expected: Vec<f32> = (0..640)
        .flat_map(|i| [i as f32 / 640.0, 0.5 + i as f32 / 1280.0])
        .collect();
    let mut shifted = vec![0.0; 18];
    shifted.extend(&expected);
    shifted.truncate(expected.len());
    let measured = audio_alignment(&expected, &shifted);
    assert_eq!(measured["status"], "measured");
    assert_eq!(measured["sampleOffsetFrames"], 9);
    assert_eq!(measured["sampleCountDeltaFrames"], 0);
    assert!(!nle_media::consistency::audio_parity_passes(&measured));
    assert!(nle_media::consistency::audio_parity_passes(
        &audio_alignment(&expected, &expected)
    ));
}
