use super::*;

#[test]
fn child_file_limit_rejects_a_real_oversized_write() {
    let path = std::env::temp_dir().join(format!("nle-fsize-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let output = path.join("encoded");
    let shell = Path::new("/bin/sh");
    let ffmpeg = Ffmpeg::discover(MediaConfig {
        ffmpeg: Some(shell.into()),
        ..MediaConfig::default()
    })
    .unwrap();
    let result = ffmpeg.run_with_writer::<fn(&mut std::process::ChildStdin) -> Result<()>>(
        shell,
        &[
            "-c".into(),
            "exec /bin/dd if=/dev/zero of=\"$1\" bs=4096 count=2".into(),
            "sh".into(),
            output.as_os_str().into(),
        ],
        None,
        1024,
        Some(4096),
    );
    let bytes = std::fs::metadata(&output).unwrap().len();
    std::fs::remove_dir_all(&path).unwrap();
    assert_eq!(result.unwrap_err().code, "RESOURCE_LIMIT");
    assert_eq!(bytes, 4096);
}
