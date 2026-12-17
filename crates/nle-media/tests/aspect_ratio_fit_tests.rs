#![cfg(feature = "external-tools")]
//! Aspect-ratio preservation for persistent decode sessions: footage whose aspect
//! ratio differs from the canvas must never be stretched. `Fit::Cover` scales the
//! source up proportionally and center-crops; `Fit::Contain` scales it down
//! proportionally and letterboxes with the renderer background color.
use nle_media::stream::{DecodeRequest, DecoderPool, Fit};
use nle_media::{Ffmpeg, Frame, MediaConfig, ProjectRoot};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nle-aspect-fit-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn real_ffmpeg() -> Ffmpeg {
    let ffmpeg = Ffmpeg::discover(MediaConfig {
        ffmpeg: std::env::var_os("NLE_FFMPEG").map(Into::into),
        ..MediaConfig::default()
    })
    .expect("aspect ratio test requires real FFmpeg");
    let version = ffmpeg.run(&["-version".into()], None, 64 * 1024).unwrap();
    assert!(String::from_utf8(version)
        .unwrap()
        .starts_with("ffmpeg version"));
    ffmpeg
}

/// `width x height` raw rgb24 frames, each a black field with a centered white
/// square of `side x side` pixels. The square is a geometric marker: any
/// non-uniform scaling shows up as a non-square bounding box.
fn square_frames(width: u32, height: u32, side: u32, frames: usize) -> Vec<u8> {
    let left = (width - side) / 2;
    let top = (height - side) / 2;
    let mut raw = Vec::with_capacity((width * height * 3) as usize * frames);
    for _ in 0..frames {
        for y in 0..height {
            for x in 0..width {
                let inside = x >= left && x < left + side && y >= top && y < top + side;
                raw.extend_from_slice(if inside { &[255, 255, 255] } else { &[0, 0, 0] });
            }
        }
    }
    raw
}

fn generate_video(
    ffmpeg: &Ffmpeg,
    root: &ProjectRoot,
    locator: &str,
    width: u32,
    height: u32,
    side: u32,
) {
    let output = root.output(locator).unwrap();
    let args: Vec<std::ffi::OsString> = [
        "-n".into(),
        "-protocol_whitelist".into(),
        "file,pipe".into(),
        "-f".into(),
        "rawvideo".into(),
        "-pixel_format".into(),
        "rgb24".into(),
        "-video_size".into(),
        format!("{width}x{height}").into(),
        "-framerate".into(),
        "30".into(),
        "-i".into(),
        "pipe:0".into(),
        "-frames:v".into(),
        "4".into(),
        "-threads".into(),
        "1".into(),
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "ultrafast".into(),
        "-bf".into(),
        "0".into(),
        "-g".into(),
        "1".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-video_track_timescale".into(),
        "90000".into(),
        "-movflags".into(),
        "+faststart".into(),
        output.as_os_str().to_owned(),
    ]
    .into_iter()
    .collect();
    ffmpeg
        .run(
            &args,
            Some(square_frames(width, height, side, 4)),
            1024 * 1024,
        )
        .unwrap();
}

/// Bounding box `(width, height)` of the bright marker square, plus its top-left
/// origin, measured on the decoded frame.
fn marker_bbox(frame: &Frame) -> (u32, u32, u32, u32) {
    let luma = |x: u32, y: u32| -> u8 {
        let i = ((y * frame.width + x) * 4) as usize;
        let px = &frame.rgba[i..i + 4];
        ((u32::from(px[0]) + u32::from(px[1]) + u32::from(px[2])) / 3) as u8
    };
    let mut min = (frame.width, frame.height);
    let mut max = (0_u32, 0_u32);
    let mut found = false;
    for y in 0..frame.height {
        for x in 0..frame.width {
            if luma(x, y) >= 128 {
                found = true;
                min.0 = min.0.min(x);
                min.1 = min.1.min(y);
                max.0 = max.0.max(x);
                max.1 = max.1.max(y);
            }
        }
    }
    assert!(found, "marker square not visible in decoded frame");
    (min.0, min.1, max.0 - min.0 + 1, max.1 - min.1 + 1)
}

fn decode(
    ffmpeg: &Ffmpeg,
    root: &ProjectRoot,
    locator: &str,
    width: u32,
    height: u32,
    fit: Fit,
) -> Frame {
    let mut pool = DecoderPool::new(1, Duration::from_secs(30));
    let pts = [0_i64, 33_334, 66_667, 100_000];
    pool.get(DecodeRequest {
        key: locator,
        executable: &ffmpeg.executable,
        input: &root.resolve(locator).unwrap(),
        index: 0,
        pts: &pts,
        width,
        height,
        fit,
    })
    .unwrap()
}

#[test]
fn portrait_footage_in_landscape_canvas_keeps_centered_square_square() {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = real_ffmpeg();
    generate_video(&ffmpeg, &root, "fixtures/portrait.mp4", 360, 640, 200);

    let frame = decode(
        &ffmpeg,
        &root,
        "fixtures/portrait.mp4",
        640,
        360,
        Fit::Cover,
    );
    assert_eq!((frame.width, frame.height), (640, 360));
    let (x, _y, w, h) = marker_bbox(&frame);
    // Cover scales 9:16 up to 640x1138 and center-crops to 640x360: the square
    // stays square, is centered, and fills the frame height.
    assert!(
        w.abs_diff(h) <= 2,
        "square stretched: {w}x{h} (expected ~1:1)"
    );
    assert!(w >= 350, "square should fill the cropped axis, got {w}");
    assert!(
        x.abs_diff((640 - w) / 2) <= 2,
        "square not centered: x={x} width={w}"
    );
}

#[test]
fn landscape_footage_in_portrait_canvas_keeps_centered_square_square() {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = real_ffmpeg();
    generate_video(&ffmpeg, &root, "fixtures/landscape.mp4", 640, 360, 200);

    let frame = decode(
        &ffmpeg,
        &root,
        "fixtures/landscape.mp4",
        360,
        640,
        Fit::Cover,
    );
    assert_eq!((frame.width, frame.height), (360, 640));
    let (x, _y, w, h) = marker_bbox(&frame);
    // Cover scales 16:9 up to 1138x640 and center-crops to 360x640: the square
    // keeps 1:1 and fills the cropped axis.
    assert!(
        w.abs_diff(h) <= 2,
        "square stretched: {w}x{h} (expected ~1:1)"
    );
    assert!(h >= 350, "square should fill the cropped axis, got {h}");
    assert!(
        x.abs_diff((360 - w) / 2) <= 2,
        "square not centered: x={x} width={w}"
    );
}

#[test]
fn contain_letterboxes_instead_of_cropping_or_stretching() {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = real_ffmpeg();
    generate_video(&ffmpeg, &root, "fixtures/portrait.mp4", 360, 640, 200);

    let frame = decode(
        &ffmpeg,
        &root,
        "fixtures/portrait.mp4",
        640,
        360,
        Fit::Contain,
    );
    assert_eq!((frame.width, frame.height), (640, 360));
    let (x, y, w, h) = marker_bbox(&frame);
    // Contain fits the whole 9:16 source into 640x360 (~202x360 content box):
    // the square shrinks proportionally to ~113 px and stays 1:1.
    assert!(
        w.abs_diff(h) <= 2,
        "square stretched: {w}x{h} (expected ~1:1)"
    );
    assert!(
        (108..=118).contains(&w),
        "contain should scale the whole source down, got square {w}x{h}"
    );
    assert!(
        x.abs_diff((640 - w) / 2) <= 2 && y.abs_diff((360 - h) / 2) <= 2,
        "content not centered: origin=({x},{y}) size={w}x{h}"
    );
    // Letterbox bars use the renderer background color #0B0F17.
    let pad = &frame.rgba[..4];
    assert!(
        pad[0].abs_diff(11) <= 8 && pad[1].abs_diff(15) <= 8 && pad[2].abs_diff(23) <= 8,
        "letterbox bar is not #0B0F17: {pad:?}"
    );
}

#[test]
fn contain_blur_preserves_subject_aspect_and_fills_flanks() {
    let scratch = Scratch::new();
    let root = ProjectRoot::new(&scratch.0).unwrap();
    let ffmpeg = real_ffmpeg();
    generate_video(&ffmpeg, &root, "fixtures/portrait.mp4", 360, 640, 200);

    let frame = decode(
        &ffmpeg,
        &root,
        "fixtures/portrait.mp4",
        640,
        360,
        Fit::ContainBlur,
    );
    assert_eq!((frame.width, frame.height), (640, 360));
    // ContainBlur overlays the whole 9:16 source unchanged at ~203x360 over a
    // blurred, darkened fill of itself. The fill is bright right next to the
    // seams, so measure the marker square inside the centered subject band
    // (inset a couple of pixels from the seam at x=218 and x=421).
    let (band_left, band_width) = (220_u32, 198_u32);
    let mut band = Vec::with_capacity((band_width * frame.height * 4) as usize);
    for y in 0..frame.height {
        let start = ((y * frame.width + band_left) * 4) as usize;
        band.extend_from_slice(&frame.rgba[start..start + (band_width * 4) as usize]);
    }
    let subject = Frame::new(band_width, frame.height, band).unwrap();
    let (x, y, w, h) = marker_bbox(&subject);
    assert!(
        w.abs_diff(h) <= 2,
        "subject stretched: {w}x{h} (expected ~1:1)"
    );
    assert!(
        (108..=118).contains(&w),
        "subject should keep the contained scale, got square {w}x{h}"
    );
    assert!(
        (band_left + x + w / 2).abs_diff(frame.width / 2) <= 2
            && y.abs_diff((frame.height - h) / 2) <= 2,
        "subject not centered: ({}..{},{y}) size={w}x{h}",
        band_left + x,
        band_left + x + w
    );
    // Both flanks carry the blurred fill: a soft gradient that peaks bright next
    // to the subject, never the flat #0B0F17 bars of `Contain` nor plain black.
    let mid = (frame.height / 2 * frame.width) as usize * 4;
    for (name, flank) in [
        ("left", (0..band_left).collect::<Vec<_>>()),
        ("right", (band_left + band_width..frame.width).collect()),
    ] {
        let lumas: Vec<u8> = flank
            .into_iter()
            .map(|fx| {
                let i = mid + fx as usize * 4;
                ((u32::from(frame.rgba[i])
                    + u32::from(frame.rgba[i + 1])
                    + u32::from(frame.rgba[i + 2]))
                    / 3) as u8
            })
            .collect();
        let peak = lumas.iter().copied().max().unwrap();
        let steps = lumas.windows(2).filter(|p| p[0] != p[1]).count();
        assert!(
            peak >= 128,
            "{name} flank is black, not blurred fill: peak={peak}"
        );
        assert!(
            steps >= 16,
            "{name} flank is a flat bar, not a blurred fill: {steps} gradient steps"
        );
    }
}
