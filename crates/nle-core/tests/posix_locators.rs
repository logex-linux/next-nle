#[test]
fn valid_posix_names_are_not_rejected_as_platform_devices() {
    for path in [
        "media/CON.txt",
        "media/NUL",
        "media/COM1.mov",
        "media/LPT9.wav",
        "素材/末尾.",
        "素材/末尾 ",
        "media/what?.mp4",
        "media/star*.png",
    ] {
        assert_eq!(nle_core::normalize_locator(path).unwrap(), path);
    }
    for path in ["/outside", "../outside", "a/../b", "a//b", "a\0b"] {
        assert!(nle_core::normalize_locator(path).is_err(), "{path}");
    }
}
