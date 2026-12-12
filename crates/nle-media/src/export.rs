//! Bounded producer/encoder pipeline; no full-resolution raw-video spool.
use crate::{Frame, MediaError, RenderEngine, RenderSnapshot, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

struct Workspace(PathBuf);
impl Drop for Workspace {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.0) {
            eprintln!("export staging cleanup failed: {error}");
        }
    }
}

fn disk_budget(path: &Path) -> Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|error| MediaError::new("IO", error.to_string()))?;
    let mut buffer = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: path is NUL-terminated and buffer has the required layout.
    let status = unsafe { libc::statvfs(path.as_ptr(), buffer.as_mut_ptr()) };
    if status != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let stat = unsafe { buffer.assume_init() };
    // Leave headroom and budget for two concurrent queue workers. This is an
    // availability check, not a filesystem reservation against other writers.
    Ok(u64::from(stat.f_bavail)
        .saturating_mul(stat.f_frsize)
        .saturating_sub(512 * 1024 * 1024)
        / 2)
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ExportProfile {
    #[default]
    Ffv1,
    H264,
    Hevc,
}
pub struct ExportRequest<'a> {
    pub snapshot: &'a RenderSnapshot,
    pub locator: &'a str,
    pub start_us: i64,
    pub end_us: i64,
    pub voice: &'a [crate::audio::VoiceInterval],
    pub profile: ExportProfile,
}
pub fn frame_time(start: i64, index: u64, fps: &Value) -> Result<i64> {
    let n = i128::from(
        fps["numerator"]
            .as_i64()
            .filter(|n| *n > 0)
            .ok_or_else(|| MediaError::new("INVALID_TIME", "nonpositive fps"))?,
    );
    let d = i128::from(
        fps["denominator"]
            .as_i64()
            .filter(|n| *n > 0)
            .ok_or_else(|| MediaError::new("INVALID_TIME", "nonpositive fps"))?,
    );
    let delta = i64::try_from((i128::from(index) * 1_000_000 * d + n - 1) / n)
        .map_err(|_| MediaError::new("INVALID_TIME", "frame time overflow"))?;
    start
        .checked_add(delta)
        .ok_or_else(|| MediaError::new("INVALID_TIME", "frame time overflow"))
}
/// Bitstream filter that writes the C05 delivery signal into the elementary
/// stream. The `-color_primaries`/`-color_trc`/`-colorspace` output options only
/// reach the container/codecpar layer and are dropped by FFmpeg 8.0.1 muxing for
/// these encoders, so the primaries and transfer characteristics have to be set
/// in the SPS/VPS as well. Verified to leave decoded pixel data unchanged.
fn delivery_signal_filter(codec: &str) -> Option<&'static str> {
    match codec {
        "h264_videotoolbox" | "libx264" => Some(
            "h264_metadata=colour_primaries=1:transfer_characteristics=13:matrix_coefficients=1",
        ),
        "hevc_videotoolbox" | "libx265" => Some(
            "hevc_metadata=colour_primaries=1:transfer_characteristics=13:matrix_coefficients=1",
        ),
        _ => None,
    }
}

/// Fixed RGB -> 8-bit 4:2:0 conversion shared by every lossy production
/// profile: BT.709 matrix, studio/limited range and left chroma siting with
/// deterministic swscale rounding. It is the approximate inverse of the frozen
/// parity decode in `consistency::export_parity`
/// (`scale=in_color_matrix=bt709:in_range=tv:out_range=pc`; for 4:2:0 that
/// decoder's `in_chroma_loc` resolves to the same left siting), so paired
/// residuals measure the encoder rather than a mismatched scaler.
const DELIVERY_SCALE_FILTER: &str =
    "scale=out_color_matrix=bt709:out_range=tv:out_chroma_loc=left:flags=accurate_rnd+full_chroma_int+bitexact";

/// Production lossy profiles are software-only and quality-first. VideoToolbox
/// realtime encoding cannot satisfy the frozen C05 colour windows, so it is no
/// longer offered as a delivery choice: a missing software encoder is an
/// explicit `ENCODER_UNAVAILABLE`/`NO_EXPORT_ENCODER` error instead of a silent
/// fallback to a known-failing profile.
fn encoder_choices(profile: ExportProfile) -> Vec<(&'static str, &'static str)> {
    match profile {
        ExportProfile::Ffv1 => vec![("ffv1", "bgra")],
        ExportProfile::H264 => vec![("libx264", "yuv420p")],
        ExportProfile::Hevc => vec![("libx265", "yuv420p")],
    }
}

/// Highest-fidelity rate control these encoders expose. Quantiser 1 is still
/// lossy, so these profiles are never advertised as lossless.
fn software_quality_args(codec: &str) -> Vec<OsString> {
    match codec {
        "libx264" => vec!["-qp".into(), "1".into()],
        "libx265" => vec![
            "-preset".into(),
            "ultrafast".into(),
            "-x265-params".into(),
            "qp=1".into(),
        ],
        _ => Vec::new(),
    }
}

/// Actual encoder label recorded in the export receipt: binary plus the exact
/// rate-control option, never a generic hardware/software claim.
fn encoder_label(codec: &str) -> &'static str {
    match codec {
        "libx264" => "libx264 -qp 1",
        "libx265" => "libx265 -preset ultrafast -x265-params qp=1",
        _ => "ffv1",
    }
}

/// Encoder arguments that carry the C05 signal; empty for lossless FFV1, which
/// stores straight RGBA and has no 4:2:0 signalling contract.
fn delivery_signal_args(codec: &str) -> Vec<OsString> {
    match delivery_signal_filter(codec) {
        Some(filter) => vec!["-bsf:v".into(), filter.into()],
        None => Vec::new(),
    }
}
pub fn opaque_black(frame: &Frame) -> Result<Frame> {
    let mut bytes = frame.rgba.to_vec();
    for p in bytes.chunks_exact_mut(4) {
        for c in 0..3 {
            p[c] = ((u32::from(p[c]) * u32::from(p[3]) + 127) / 255) as u8;
        }
        p[3] = 255;
    }
    Frame::new(frame.width, frame.height, bytes)
}
impl RenderEngine {
    /// Direct callers must provide a nonblocking progress hook. The queue isolates
    /// application observers from this hook and from the encoder deadline.
    pub fn export_profile(
        &self,
        request: ExportRequest<'_>,
        progress: impl Fn(&str, u64, u64) + Sync,
    ) -> Result<Value> {
        let ExportRequest {
            snapshot,
            locator,
            start_us,
            end_us,
            voice,
            profile,
        } = request;
        let extension = std::path::Path::new(locator)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if !(if profile == ExportProfile::Ffv1 {
            extension == "mkv"
        } else {
            ["mkv", "mp4", "mov"].contains(&extension)
        }) {
            return Err(MediaError::new(
                "INVALID_EXPORT",
                "invalid profile, range or container",
            ));
        }
        let fps = &snapshot.project["timebase"]["fps"];
        let limits = self.ffmpeg.export_limits();
        let count = limits.frame_count(start_us, end_us, fps)?;
        let encoder_timeout = limits.encoder_timeout(end_us - start_us)?;
        let encoder_process = self.ffmpeg.with_timeout(encoder_timeout);
        let n = fps["numerator"].as_i64().unwrap();
        let d = fps["denominator"].as_i64().unwrap();
        let (width, height) = crate::render::dimensions(&snapshot.canvas)?;
        crate::audio::validate_export_voice(snapshot, voice)?;
        let output = self.root.output(locator)?;
        if output.exists() {
            return Err(MediaError::new(
                "OUTPUT_EXISTS",
                "export never overwrites user output",
            ));
        }
        let workspace = Workspace(crate::audio_export::create_temporary_directory(&output)?);
        let staged = workspace.0.join("encoded").with_extension(extension);
        let audio = workspace.0.join("mixed.f32le");
        let started = Instant::now();
        let available = self.ffmpeg.encoders()?;
        progress("mixAudio", 0, count);
        let mixed_bytes = crate::audio::sample_at(end_us - start_us) as u64 * 8;
        let budget = disk_budget(&workspace.0)?;
        let prep_budget = budget.checked_sub(mixed_bytes).ok_or_else(|| {
            MediaError::new("RESOURCE_LIMIT", "insufficient disk space for mixed audio")
        })?;
        let preparation = crate::audio_export::AudioPreparation::prepare(
            self,
            snapshot,
            start_us..end_us,
            &audio,
            prep_budget,
        )?;
        let mut sound = std::io::BufWriter::new(
            std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&audio)?,
        );
        crate::audio::mix_project_chunks_prepared(
            self,
            snapshot,
            start_us,
            end_us,
            voice,
            &preparation,
            |pcm| {
                for sample in pcm {
                    sound.write_all(&sample.to_le_bytes())?;
                }
                Ok(())
            },
        )?;
        sound.flush()?;
        drop(sound);
        if std::fs::metadata(&audio)?.len() != mixed_bytes {
            return Err(MediaError::new(
                "INVALID_PCM",
                "mixed audio length does not match the export range",
            ));
        }
        let audio_preparation = preparation.receipt();
        preparation.cleanup()?;
        let encoded_limit =
            disk_budget(&workspace.0)?.min(crate::export_limits::ENCODED_LIMIT_BYTES);
        if encoded_limit == 0 {
            return Err(MediaError::new(
                "RESOURCE_LIMIT",
                "insufficient disk space for export encoder",
            ));
        }
        let mut fallbacks = Vec::new();
        for (codec, pixel_format) in encoder_choices(profile) {
            if !available.iter().any(|e| e == codec) {
                fallbacks.push(json!({"codec":codec,"code":"ENCODER_UNAVAILABLE"}));
                continue;
            }
            if staged.exists() {
                std::fs::remove_file(&staged)?;
            }
            let mut args: Vec<OsString> = vec![
                "-n".into(),
                "-xerror".into(),
                "-f".into(),
                "rawvideo".into(),
                "-pixel_format".into(),
                "rgba".into(),
                "-video_size".into(),
                format!("{width}x{height}").into(),
                "-framerate".into(),
                format!("{n}/{d}").into(),
                "-i".into(),
                "pipe:0".into(),
                "-f".into(),
                "f32le".into(),
                "-ar".into(),
                "48000".into(),
                "-ac".into(),
                "2".into(),
                "-i".into(),
                audio.as_os_str().to_owned(),
                "-map".into(),
                "0:v:0".into(),
                "-map".into(),
                "1:a:0".into(),
                "-c:v".into(),
                codec.into(),
                "-pix_fmt".into(),
                pixel_format.into(),
                "-c:a".into(),
                if extension == "mkv" {
                    "pcm_f32le"
                } else {
                    "aac"
                }
                .into(),
                "-color_primaries".into(),
                "bt709".into(),
                "-color_trc".into(),
                "iec61966-2-1".into(),
                "-colorspace".into(),
                "bt709".into(),
            ];
            args.extend(software_quality_args(codec));
            if profile != ExportProfile::Ffv1 {
                args.extend(["-vf".into(), DELIVERY_SCALE_FILTER.into()]);
                args.extend(delivery_signal_args(codec));
            }
            if profile == ExportProfile::Hevc && extension != "mkv" {
                args.extend(["-tag:v".into(), "hvc1".into()]);
            }
            args.push(staged.as_os_str().to_owned());
            let hashes = Mutex::new((Vec::new(), Sha256::new()));
            progress("encode", 0, count);
            let encoded = encoder_process.run_file(&args, encoded_limit, |stdin| {
                let mut writer = std::io::BufWriter::with_capacity(256 * 1024, stdin);
                progress("render", 0, count);
                for k in 0..count {
                    let frame = self
                        .render_frame(snapshot, frame_time(start_us, k, fps)?)
                        .map_err(|e| {
                            if e.code == "IO" {
                                MediaError::new("RENDER_SOURCE_IO", e.message)
                            } else {
                                e
                            }
                        })?;
                    {
                        let hash = frame.hash();
                        let mut evidence = hashes.lock().unwrap();
                        evidence.1.update(hash.as_bytes());
                        if evidence.0.len() < 4096 {
                            evidence.0.push(hash);
                        }
                    }
                    let frame = if profile == ExportProfile::Ffv1 {
                        frame
                    } else {
                        opaque_black(&frame)?
                    };
                    writer.write_all(&frame.rgba)?;
                    if (k + 1) * 100 / count > k * 100 / count {
                        progress("render", k + 1, count);
                    }
                }
                writer.flush()?;
                Ok(())
            });
            match encoded {
                Ok(()) => {
                    let len = std::fs::metadata(&staged)?.len();
                    if len == 0 || len >= encoded_limit {
                        return Err(MediaError::new(
                            "RESOURCE_LIMIT",
                            "encoded file is empty or reached its disk cap",
                        ));
                    }
                    let content_hash = crate::hash_file(&staged)?;
                    std::fs::hard_link(&staged, &output).map_err(|e| {
                        if e.kind() == std::io::ErrorKind::AlreadyExists {
                            MediaError::new("OUTPUT_EXISTS", "destination appeared during export")
                        } else {
                            e.into()
                        }
                    })?;
                    progress("complete", count, count);
                    let (frame_hashes, reference_sequence) = hashes.into_inner().unwrap();
                    let reference_sequence = format!(
                        "sha256:{}",
                        reference_sequence
                            .finalize()
                            .iter()
                            .map(|b| format!("{b:02x}"))
                            .collect::<String>()
                    );
                    return Ok(
                        json!({"relativePath":locator,"frameCount":count,"frameHashes":frame_hashes,"frameHashesComplete":count<=4096,"referenceFrameHashSequence":reference_sequence,"audioChunkMicros":crate::audio::EXPORT_CHUNK_MICROS,"audioPreparation":audio_preparation,"exportLimits":limits,"encoderTimeoutSeconds":encoder_timeout.as_secs(),"encodedLimitBytes":encoded_limit,"mixedPcmBytes":mixed_bytes,"contentHash":content_hash,"revision":snapshot.project["revision"],"snapshotHash":snapshot.determinant,"pipeline":"preview-frame-export-shared","codec":codec,"encoder":encoder_label(codec),"conversion":if profile==ExportProfile::Ffv1{Value::Null}else{json!(DELIVERY_SCALE_FILTER)},"profile":profile,"acceleration":"software","alphaPolicy":if profile==ExportProfile::Ffv1{"straight-rgba"}else{"opaque-black"},"referenceSpoolBytes":0,"producerFrameLimit":1,"writerBufferBytes":256*1024,"seconds":started.elapsed().as_secs_f64(),"fallbacks":fallbacks}),
                    );
                }
                Err(error) => {
                    if !["MEDIA_PROCESS_FAILED", "IO"].contains(&error.code.as_str()) {
                        return Err(error);
                    }
                    fallbacks.push(json!({"codec":codec,"error":error}));
                }
            }
        }
        Err(MediaError::new(
            "NO_EXPORT_ENCODER",
            serde_json::to_string(&fallbacks)?,
        ))
    }
}

#[cfg(test)]
mod signal_tests {
    use super::{
        delivery_signal_args, delivery_signal_filter, encoder_choices, encoder_label,
        software_quality_args, ExportProfile, DELIVERY_SCALE_FILTER,
    };
    use std::ffi::OsString;

    /// The production lossy profiles are software-only quality encoders. The
    /// VideoToolbox realtime profiles that fail the frozen C05 windows must not
    /// be offered as a silent fallback.
    #[test]
    fn production_lossy_choices_are_software_only() {
        assert_eq!(
            encoder_choices(ExportProfile::H264),
            vec![("libx264", "yuv420p")]
        );
        assert_eq!(
            encoder_choices(ExportProfile::Hevc),
            vec![("libx265", "yuv420p")]
        );
        assert_eq!(encoder_choices(ExportProfile::Ffv1), vec![("ffv1", "bgra")]);
        for profile in [ExportProfile::H264, ExportProfile::Hevc] {
            for (codec, _) in encoder_choices(profile) {
                assert!(!codec.ends_with("videotoolbox"), "{codec}");
            }
        }
    }

    /// Quality-first rate control is the exact option pair the C06 trials used.
    #[test]
    fn software_quality_options_are_exact_and_lossless_is_untouched() {
        let x264 = software_quality_args("libx264");
        assert_eq!(x264, vec![OsString::from("-qp"), OsString::from("1")]);
        let x265 = software_quality_args("libx265");
        assert_eq!(
            x265,
            vec![
                OsString::from("-preset"),
                OsString::from("ultrafast"),
                OsString::from("-x265-params"),
                OsString::from("qp=1"),
            ]
        );
        assert!(software_quality_args("ffv1").is_empty());
        assert_eq!(encoder_label("libx264"), "libx264 -qp 1");
        assert_eq!(
            encoder_label("libx265"),
            "libx265 -preset ultrafast -x265-params qp=1"
        );
        assert_eq!(encoder_label("ffv1"), "ffv1");
    }

    /// The fixed conversion must stay the approximate inverse of the frozen
    /// parity decode: BT.709 limited range and explicit left 4:2:0 chroma
    /// siting with deterministic rounding.
    #[test]
    fn delivery_scale_filter_is_fixed_bt709_limited_left_chroma() {
        assert_eq!(
            DELIVERY_SCALE_FILTER,
            "scale=out_color_matrix=bt709:out_range=tv:out_chroma_loc=left:flags=accurate_rnd+full_chroma_int+bitexact"
        );
    }

    /// Every lossy delivery encoder must carry explicit BT.709 primaries,
    /// sRGB transfer and BT.709 matrix in the elementary stream, because the
    /// plain output colour options are dropped on mux (A07 Decision 1).
    #[test]
    fn delivery_signal_args_cover_every_lossy_encoder() {
        for (codec, bsf) in [
            ("h264_videotoolbox", "h264_metadata"),
            ("libx264", "h264_metadata"),
            ("hevc_videotoolbox", "hevc_metadata"),
            ("libx265", "hevc_metadata"),
        ] {
            let args = delivery_signal_args(codec);
            assert_eq!(args.len(), 2, "{codec}");
            assert_eq!(args[0], "-bsf:v", "{codec}");
            let filter = args[1].to_str().unwrap();
            assert!(filter.starts_with(bsf), "{codec}: {filter}");
            assert!(filter.contains("colour_primaries=1"), "{codec}: {filter}");
            assert!(
                filter.contains("transfer_characteristics=13"),
                "{codec}: {filter}"
            );
            assert!(
                filter.contains("matrix_coefficients=1"),
                "{codec}: {filter}"
            );
        }
    }

    #[test]
    fn delivery_signal_args_leave_lossless_and_unknown_encoders_alone() {
        assert!(delivery_signal_args("ffv1").is_empty());
        assert!(delivery_signal_args("prores_ks").is_empty());
        assert!(delivery_signal_filter("ffv1").is_none());
    }
}

/// Real-encoder check for the production software option set. It drives the
/// configured FFmpeg with exactly the arguments `export_profile` builds and
/// reads the resulting stream back, so the fixed conversion and bitstream
/// signal are verified against actual bytes rather than strings alone.
#[cfg(all(test, feature = "external-tools"))]
mod delivery_option_tests {
    use super::{delivery_signal_args, software_quality_args, DELIVERY_SCALE_FILTER};
    use crate::{Ffmpeg, MediaConfig};
    use serde_json::Value;
    use std::ffi::OsString;

    fn frames(width: u32, height: u32, count: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        for frame in 0..count {
            for y in 0..height {
                for x in 0..width {
                    bytes.extend([
                        ((x + frame * 3) % 256) as u8,
                        ((y * 2 + frame) % 256) as u8,
                        ((x + y + frame * 7) % 256) as u8,
                        if (x + frame) % 7 == 0 { 64 } else { 255 },
                    ]);
                }
            }
        }
        bytes
    }

    #[test]
    fn production_software_options_write_tagged_bt709_limited_420_left_chroma() {
        let ffmpeg = Ffmpeg::discover(MediaConfig::default())
            .expect("external-tools gate requires a local FFmpeg");
        let available = ffmpeg.encoders().unwrap();
        let (width, height, count) = (64u32, 36u32, 3u32);
        let dir = std::env::temp_dir().join(format!("nle-c06-delivery-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let raw = dir.join("frames.rgba");
        std::fs::write(&raw, frames(width, height, count)).unwrap();
        let probe = ffmpeg
            .ffprobe
            .as_ref()
            .expect("external-tools gate requires a local ffprobe");
        for (codec, name) in [("libx264", "h264"), ("libx265", "hevc")] {
            if !available.iter().any(|encoder| encoder == codec) {
                continue;
            }
            let output = dir.join(format!("{codec}.mp4"));
            let mut args: Vec<OsString> = vec![
                "-n".into(),
                "-xerror".into(),
                "-f".into(),
                "rawvideo".into(),
                "-pixel_format".into(),
                "rgba".into(),
                "-video_size".into(),
                format!("{width}x{height}").into(),
                "-framerate".into(),
                "30/1".into(),
                "-i".into(),
                raw.as_os_str().to_owned(),
                "-c:v".into(),
                codec.into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
                "-color_primaries".into(),
                "bt709".into(),
                "-color_trc".into(),
                "iec61966-2-1".into(),
                "-colorspace".into(),
                "bt709".into(),
            ];
            args.extend(software_quality_args(codec));
            args.extend(["-vf".into(), DELIVERY_SCALE_FILTER.into()]);
            args.extend(delivery_signal_args(codec));
            if codec == "libx265" {
                args.extend(["-tag:v".into(), "hvc1".into()]);
            }
            args.push(output.as_os_str().to_owned());
            ffmpeg.run(&args, None, 8 * 1024 * 1024).unwrap();
            let bytes = ffmpeg
                .run_executable(
                    probe,
                    &[
                        "-v".into(),
                        "error".into(),
                        "-protocol_whitelist".into(),
                        "file,pipe".into(),
                        "-show_streams".into(),
                        "-of".into(),
                        "json".into(),
                        output.as_os_str().to_owned(),
                    ],
                    None,
                    1024 * 1024,
                )
                .unwrap();
            let streams: Value = serde_json::from_slice(&bytes).unwrap();
            let stream = &streams["streams"][0];
            assert_eq!(stream["codec_name"], name, "{codec}");
            assert_eq!(stream["pix_fmt"], "yuv420p", "{codec}");
            assert_eq!(stream["color_range"], "tv", "{codec}");
            assert_eq!(stream["color_space"], "bt709", "{codec}");
            assert_eq!(stream["color_primaries"], "bt709", "{codec}");
            assert_eq!(stream["color_transfer"], "iec61966-2-1", "{codec}");
            assert_eq!(stream["chroma_location"], "left", "{codec}");
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
