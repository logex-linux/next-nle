//! Apple Vision person matte and pure-Rust edge-antialiased compositing helpers.
//!
//! The helper is a bounded subprocess; its output is validated and cached by content
//! SHA-256 under `.analysis/masks/`. Every read verifies the cache file against the hash,
//! so tampering returns `MASK_CORRUPT` and never silently uses a modified mask.

use crate::{Frame, MediaError, ProjectRoot, Result};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub const MASK_CACHE_ROOT: &str = ".analysis/masks";
pub const SEGMENT_QUALITY: &str = "balanced";

#[derive(Debug, Clone)]
pub struct PersonMask {
    pub width: u32,
    pub height: u32,
    pub gray: Vec<u8>,
    pub sha256: String,
}

/// Run `nle-vision-helper --segment <quality>` on one exact frame. The helper prints one
/// JSON header line followed by exactly width*height gray8 bytes on stdout.
fn run_segment_helper(frame: &Frame, quality: &str) -> Result<(u32, u32, Vec<u8>)> {
    if quality != "balanced" && quality != "accurate" {
        return Err(MediaError::new(
            "INVALID_ARGUMENTS",
            "segmentation quality must be balanced or accurate",
        ));
    }
    let helper = crate::perception::vision_helper_path().ok_or_else(|| {
        MediaError::new(
            "SEGMENTATION_UNAVAILABLE",
            "no Apple Vision helper is bundled or configured for person segmentation",
        )
    })?;
    let mut child = Command::new(&helper)
        .arg("--segment")
        .arg(quality)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            MediaError::new(
                "SEGMENTATION_UNAVAILABLE",
                format!("segmentation helper could not start: {error}"),
            )
        })?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| MediaError::new("SEGMENTATION_UNAVAILABLE", "helper stdin unavailable"))?;
    let header = format!(
        "{{\"width\":{},\"height\":{}}}\n",
        frame.width, frame.height
    );
    let pixels = frame.rgba.clone();
    let writer = std::thread::spawn(move || -> std::io::Result<()> {
        stdin.write_all(header.as_bytes())?;
        stdin.write_all(&pixels)?;
        stdin.flush()
    });
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| MediaError::new("SEGMENTATION_UNAVAILABLE", "helper stdout unavailable"))?;
    let (tx, rx) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut stdout = stdout;
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        let _ = tx.send(bytes);
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match child.try_wait()? {
            Some(_) => break,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(MediaError::new(
                    "SEGMENTATION_TIMEOUT",
                    "person segmentation exceeded its deadline",
                ));
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    let output = child.wait_with_output()?;
    let stdout = rx.recv_timeout(Duration::from_secs(5)).unwrap_or_default();
    let _ = reader.join();
    let _ = writer.join();
    if !output.status.success() {
        return Err(MediaError::new(
            "SEGMENTATION_FAILED",
            format!(
                "segmentation helper exited with {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    }
    let split = stdout
        .iter()
        .position(|b| *b == b'\n')
        .ok_or_else(|| MediaError::new("SEGMENTATION_FAILED", "mask header line is missing"))?;
    let header: Value = serde_json::from_slice(&stdout[..split]).map_err(|error| {
        MediaError::new(
            "SEGMENTATION_FAILED",
            format!("mask header is invalid JSON: {error}"),
        )
    })?;
    let width = header["width"].as_u64().and_then(|n| u32::try_from(n).ok());
    let height = header["height"]
        .as_u64()
        .and_then(|n| u32::try_from(n).ok());
    let (Some(width), Some(height)) = (width, height) else {
        return Err(MediaError::new(
            "SEGMENTATION_FAILED",
            "mask header dimensions are missing",
        ));
    };
    if header["format"] != "gray8" || width == 0 || height == 0 || width > 8192 || height > 8192 {
        return Err(MediaError::new(
            "SEGMENTATION_FAILED",
            "mask header is outside the approved gray8 budget",
        ));
    }
    let payload = &stdout[split + 1..];
    let expected = width as usize * height as usize;
    if payload.len() != expected {
        return Err(MediaError::new(
            "SEGMENTATION_FAILED",
            format!(
                "mask payload has {} bytes, expected {expected}",
                payload.len()
            ),
        ));
    }
    Ok((width, height, payload.to_vec()))
}

pub fn segment_person_mask(root: &ProjectRoot, frame: &Frame, quality: &str) -> Result<PersonMask> {
    let (width, height, gray) = run_segment_helper(frame, quality)?;
    let sha256 = format!("sha256:{}", crate::digest(&gray));
    let locator = format!(
        "{MASK_CACHE_ROOT}/{}-{quality}.gray8",
        sha256.trim_start_matches("sha256:")
    );
    let path = root.output(&locator)?;
    if path.try_exists()? {
        if crate::hash_file(&path)? != sha256 {
            return Err(MediaError::new(
                "MASK_CORRUPT",
                "cached person matte failed its SHA-256 integrity check",
            ));
        }
    } else {
        crate::cache::atomic_write(&path, &gray)?;
        if crate::hash_file(&path)? != sha256 {
            return Err(MediaError::new(
                "MASK_CORRUPT",
                "person matte cache publication failed integrity verification",
            ));
        }
    }
    if gray.iter().all(|value| *value == 0) {
        return Err(MediaError::new(
            "SEGMENTATION_EMPTY",
            "person segmentation produced an empty matte",
        ));
    }
    Ok(PersonMask {
        width,
        height,
        gray,
        sha256,
    })
}

/// Bilinear scaling of the gray8 matte to the render canvas.
pub fn scale_mask(mask: &PersonMask, width: u32, height: u32) -> Vec<u8> {
    let mut output = vec![0u8; (width * height) as usize];
    if width == 0 || height == 0 || mask.width == 0 || mask.height == 0 {
        return output;
    }
    let sample = |x: u32, y: u32| -> f64 { f64::from(mask.gray[(y * mask.width + x) as usize]) };
    for y in 0..height {
        let fy = ((f64::from(y) + 0.5) * f64::from(mask.height) / f64::from(height) - 0.5)
            .clamp(0.0, f64::from(mask.height - 1));
        let y0 = fy.floor() as u32;
        let y1 = (y0 + 1).min(mask.height - 1);
        let ty = fy - f64::from(y0);
        for x in 0..width {
            let fx = ((f64::from(x) + 0.5) * f64::from(mask.width) / f64::from(width) - 0.5)
                .clamp(0.0, f64::from(mask.width - 1));
            let x0 = fx.floor() as u32;
            let x1 = (x0 + 1).min(mask.width - 1);
            let tx = fx - f64::from(x0);
            let top = sample(x0, y0) * (1.0 - tx) + sample(x1, y0) * tx;
            let bottom = sample(x0, y1) * (1.0 - tx) + sample(x1, y1) * tx;
            let value = (top * (1.0 - ty) + bottom * ty).round().clamp(0.0, 255.0) as u8;
            output[(y * width + x) as usize] = value;
        }
    }
    output
}

/// Build the subject foreground frame from a base frame and a mask, preserving RGB and
/// multiplying alpha by the bilinearly scaled matte.
pub fn masked_subject_frame(base: &Frame, mask: &PersonMask) -> Result<Frame> {
    let scaled = scale_mask(mask, base.width, base.height);
    let mut rgba = base.rgba.to_vec();
    for (index, alpha) in scaled.iter().enumerate() {
        let pixel = index * 4;
        let base_alpha = u16::from(rgba[pixel + 3]);
        rgba[pixel + 3] = ((base_alpha * u16::from(*alpha) + 127) / 255) as u8;
    }
    Frame::new(base.width, base.height, rgba)
}

/// Deterministic metadata for the currently configured segmentation helper.
pub fn segmentation_identity() -> Value {
    let fingerprint =
        crate::perception::vision_backend_fingerprint().unwrap_or_else(|_| "unavailable".into());
    json!({
        "algorithm": "VNGeneratePersonSegmentationRequest",
        "algorithmVersion": "1.0.0",
        "quality": SEGMENT_QUALITY,
        "helperFingerprint": fingerprint,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bilinear_mask_scaling_and_alpha_masking_are_deterministic() {
        let mask = PersonMask {
            width: 2,
            height: 2,
            gray: vec![0, 255, 255, 255],
            sha256: "sha256:test".into(),
        };
        let scaled = scale_mask(&mask, 4, 4);
        assert_eq!(scaled.len(), 16);
        assert_eq!(scaled[0], 0);
        assert!(scaled.iter().any(|value| *value > 0));
        let base = Frame::new(4, 4, [10, 20, 30, 255].repeat(16)).unwrap();
        let subject = masked_subject_frame(&base, &mask).unwrap();
        assert_eq!(subject.rgba[3], 0);
        assert!(subject.rgba.chunks_exact(4).any(|p| p[3] > 0));
        assert_eq!(subject.rgba[0..3], [10, 20, 30]);
    }
}
