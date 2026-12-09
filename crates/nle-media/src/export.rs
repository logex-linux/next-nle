//! Bounded producer/encoder pipeline; no full-resolution raw-video spool.
use crate::{Frame, MediaError, RenderEngine, RenderSnapshot, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::ffi::OsString;
use std::io::Write;
use std::sync::Mutex;
use std::time::Instant;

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
        if start_us < 0
            || end_us <= start_us
            || end_us - start_us > 300_000_000
            || !(if profile == ExportProfile::Ffv1 {
                extension == "mkv"
            } else {
                ["mkv", "mp4", "mov"].contains(&extension)
            })
        {
            return Err(MediaError::new(
                "INVALID_EXPORT",
                "invalid profile, range or container",
            ));
        }
        let output = self.root.output(locator)?;
        if output.exists() {
            return Err(MediaError::new(
                "OUTPUT_EXISTS",
                "export never overwrites user output",
            ));
        }
        let fps = &snapshot.project["timebase"]["fps"];
        let n = i128::from(fps["numerator"].as_i64().unwrap());
        let d = i128::from(fps["denominator"].as_i64().unwrap());
        let count = ((i128::from(end_us - start_us - 1) * n) / (1_000_000 * d) + 1) as u64;
        let (width, height) = crate::render::dimensions(&snapshot.canvas)?;
        let frame_bytes = crate::render::frame_bytes(width, height)?;
        if count > 100_000
            || count
                .checked_mul(frame_bytes as u64)
                .map_or(true, |b| b > 8 * 1024 * 1024 * 1024)
        {
            return Err(MediaError::new(
                "RESOURCE_LIMIT",
                "export frame/byte budget exceeded",
            ));
        }
        let staged = crate::temporary_sibling(&output)?;
        let audio = staged.with_extension("f32le");
        let started = Instant::now();
        let result = (|| {
            progress("mixAudio", 0, count);
            let pcm = crate::audio::mix_project(self, snapshot, start_us, end_us, voice)?;
            let mut sound = std::io::BufWriter::new(
                std::fs::OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(&audio)?,
            );
            for sample in pcm {
                sound.write_all(&sample.to_le_bytes())?;
            }
            sound.flush()?;
            drop(sound);
            let available = self.ffmpeg.encoders()?;
            let mut choices = Vec::new();
            match profile {
                ExportProfile::Ffv1 => choices.push(("ffv1", "bgra", None)),
                ExportProfile::H264 => {
                    choices.extend([
                        ("h264_videotoolbox", "nv12", Some(false)),
                        ("h264_videotoolbox", "nv12", Some(true)),
                        ("libx264", "yuv420p", None),
                    ]);
                }
                ExportProfile::Hevc => {
                    choices.extend([
                        ("hevc_videotoolbox", "nv12", Some(false)),
                        ("hevc_videotoolbox", "nv12", Some(true)),
                        ("libx265", "yuv420p", None),
                    ]);
                }
            }
            let mut fallbacks = Vec::new();
            for (codec, pixel_format, software) in choices {
                if !available.iter().any(|e| e == codec) {
                    fallbacks.push(json!({"codec":codec,"code":"ENCODER_UNAVAILABLE"}));
                    continue;
                }
                if staged.exists() {
                    std::fs::remove_file(&staged)?;
                }
                let mut args: Vec<OsString> = vec![
                    "-n".into(),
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
                if let Some(allowed) = software {
                    args.extend([
                        "-allow_sw".into(),
                        if allowed { "1" } else { "0" }.into(),
                        "-b:v".into(),
                        "40M".into(),
                        "-realtime".into(),
                        "1".into(),
                    ]);
                }
                if codec.starts_with("libx") {
                    args.extend(["-preset".into(), "fast".into(), "-crf".into(), "15".into()]);
                }
                if profile != ExportProfile::Ffv1 {
                    args.extend([
                        "-vf".into(),
                        "scale=out_color_matrix=bt709:out_range=tv".into(),
                    ]);
                }
                if profile == ExportProfile::Hevc && extension != "mkv" {
                    args.extend(["-tag:v".into(), "hvc1".into()]);
                }
                args.push(staged.as_os_str().to_owned());
                let hashes = Mutex::new(Vec::new());
                progress("encode", 0, count);
                let encoded = self.ffmpeg.run_stream(&args, |stdin| {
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
                        hashes.lock().unwrap().push(frame.hash());
                        let frame = if profile == ExportProfile::Ffv1 {
                            frame
                        } else {
                            opaque_black(&frame)?
                        };
                        writer.write_all(&frame.rgba)?;
                        progress("render", k + 1, count);
                    }
                    writer.flush()?;
                    Ok(())
                });
                match encoded {
                    Ok(()) => {
                        std::fs::hard_link(&staged, &output).map_err(|e| {
                            if e.kind() == std::io::ErrorKind::AlreadyExists {
                                MediaError::new(
                                    "OUTPUT_EXISTS",
                                    "destination appeared during export",
                                )
                            } else {
                                e.into()
                            }
                        })?;
                        progress("complete", count, count);
                        return Ok(
                            json!({"relativePath":locator,"frameCount":count,"frameHashes":hashes.into_inner().unwrap(),"contentHash":crate::hash_file(&output)?,"revision":snapshot.project["revision"],"snapshotHash":snapshot.determinant,"pipeline":"preview-frame-export-shared","codec":codec,"profile":profile,"acceleration":match software { Some(false)=>"hardware-required",Some(true)=>"software-allowed",None=>"software" },"alphaPolicy":if profile==ExportProfile::Ffv1{"straight-rgba"}else{"opaque-black"},"referenceSpoolBytes":0,"producerFrameLimit":1,"writerBufferBytes":256*1024,"seconds":started.elapsed().as_secs_f64(),"fallbacks":fallbacks}),
                        );
                    }
                    Err(error) => {
                        if !["MEDIA_PROCESS_FAILED", "IO"].contains(&error.code.as_str()) {
                            return Err(error);
                        }
                        fallbacks
                            .push(json!({"codec":codec,"softwareAllowed":software,"error":error}));
                    }
                }
            }
            Err(MediaError::new(
                "NO_EXPORT_ENCODER",
                serde_json::to_string(&fallbacks)?,
            ))
        })();
        for temporary in [&staged, &audio] {
            if temporary.exists() {
                std::fs::remove_file(temporary)?;
            }
        }
        result
    }
}
