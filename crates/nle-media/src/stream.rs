//! Persistent, backpressured decode sessions: at most two processes and two queued
//! frames per session. Random seeks restart only the affected decoder.
use crate::{Frame, MediaError, Result};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
/// How a decoded source frame is mapped into the requested canvas size. No mode
/// stretches the source: `Cover` scales up proportionally and center-crops,
/// `Contain` scales down proportionally and letterboxes, `ContainBlur` keeps the
/// whole source at its own aspect ratio over a blurred, darkened fill of itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Fit {
    #[default]
    Cover,
    Contain,
    ContainBlur,
}

/// Letterbox color used by `Fit::Contain`, matching the renderer background.
pub const FIT_PAD_COLOR: &str = "#0B0F17";

impl Fit {
    /// FFmpeg `-vf` chain mapping any source aspect ratio onto `width`x`height`.
    pub fn filter(self, width: u32, height: u32) -> String {
        match self {
            Fit::Cover => format!(
                "scale={width}:{height}:force_original_aspect_ratio=increase:flags=bitexact+accurate_rnd,crop={width}:{height}"
            ),
            Fit::Contain => format!(
                "scale={width}:{height}:force_original_aspect_ratio=decrease:flags=bitexact+accurate_rnd,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2:color={FIT_PAD_COLOR}"
            ),
            Fit::ContainBlur => format!(
                "split[bg][fg];[bg]scale={width}:{height}:force_original_aspect_ratio=increase:flags=bitexact+accurate_rnd,crop={width}:{height},gblur=sigma=28,eq=brightness=-0.15[bg2];[fg]scale={width}:{height}:force_original_aspect_ratio=decrease:flags=bitexact+accurate_rnd[fg2];[bg2][fg2]overlay=(W-w)/2:(H-h)/2"
            ),
        }
    }
}
struct Session {
    child: Arc<Mutex<Child>>,
    receiver: Option<mpsc::Receiver<Result<Frame>>>,
    reader: Option<std::thread::JoinHandle<()>>,
    stderr: Option<std::thread::JoinHandle<Vec<u8>>>,
    next: usize,
    last: Instant,
}
impl Drop for Session {
    fn drop(&mut self) {
        self.receiver.take();
        {
            let mut child = self.child.lock().unwrap();
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(worker) = self.reader.take() {
            let _ = worker.join();
        }
        if let Some(worker) = self.stderr.take() {
            let _ = worker.join();
        }
    }
}
impl Session {
    fn start(
        executable: &Path,
        input: &Path,
        index: usize,
        seek_us: i64,
        width: u32,
        height: u32,
        fit: Fit,
    ) -> Result<Self> {
        let bytes = crate::render::frame_bytes(width, height)?;
        if bytes > 32 * 1024 * 1024 {
            return Err(MediaError::new(
                "RESOURCE_LIMIT",
                "persistent decode frame exceeds 32 MiB queue budget",
            ));
        }
        let mut command = Command::new(executable);
        command.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-threads",
            "2",
            "-filter_threads",
            "1",
            "-seek_timestamp",
            "1",
            "-ss",
            &crate::seconds(seek_us),
            "-protocol_whitelist",
            "file,pipe",
            "-i",
        ]);
        command
            .arg(input)
            .args([
                "-map",
                "0:v:0",
                "-vf",
                &fit.filter(width, height),
                "-fps_mode",
                "passthrough",
                "-pix_fmt",
                "rgba",
                "-f",
                "rawvideo",
                "pipe:1",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn()?;
        let mut stdout = child.stdout.take().unwrap();
        let mut diagnostic = child.stderr.take().unwrap();
        let stderr = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = diagnostic
                .by_ref()
                .take(256 * 1024 + 1)
                .read_to_end(&mut bytes);
            bytes
        });
        let (sender, receiver) = mpsc::sync_channel(2);
        let reader = std::thread::spawn(move || loop {
            let mut rgba = vec![0; bytes];
            let frame = stdout
                .read_exact(&mut rgba)
                .map_err(|e| MediaError::new("DECODE_STREAM_ENDED", e.to_string()))
                .and_then(|_| Frame::new(width, height, rgba));
            let failed = frame.is_err();
            if sender.send(frame).is_err() || failed {
                break;
            }
        });
        Ok(Self {
            child: Arc::new(Mutex::new(child)),
            receiver: Some(receiver),
            reader: Some(reader),
            stderr: Some(stderr),
            next: index,
            last: Instant::now(),
        })
    }
    fn receive(&mut self, deadline: Duration) -> Result<Frame> {
        self.last = Instant::now();
        let frame = self
            .receiver
            .as_ref()
            .unwrap()
            .recv_timeout(deadline)
            .map_err(|_| {
                MediaError::new("DECODE_TIMEOUT", "persistent decoder deadline exceeded")
            })??;
        self.next += 1;
        Ok(frame)
    }
}
pub struct DecodeRequest<'a> {
    pub key: &'a str,
    pub executable: &'a Path,
    pub input: &'a Path,
    pub index: usize,
    pub pts: &'a [i64],
    pub width: u32,
    pub height: u32,
    pub fit: Fit,
}

pub struct DecoderPool {
    sessions: BTreeMap<String, Session>,
    limit: usize,
    deadline: Duration,
    pub peak: usize,
    pub restarts: u64,
    pub frames: u64,
}
impl DecoderPool {
    pub fn new(limit: usize, deadline: Duration) -> Self {
        Self {
            sessions: BTreeMap::new(),
            limit: limit.clamp(1, 4),
            deadline,
            peak: 0,
            restarts: 0,
            frames: 0,
        }
    }
    pub fn get(&mut self, request: DecodeRequest<'_>) -> Result<Frame> {
        let DecodeRequest {
            key,
            executable,
            input,
            index,
            pts,
            width,
            height,
            fit,
        } = request;
        // A session bakes the `Fit` filter into its ffmpeg process, so two
        // requests with the same logical key but different fits must not share one.
        let key = format!("{key}|{fit:?}");
        self.sessions
            .retain(|_, s| s.last.elapsed() < Duration::from_secs(60));
        let restart = self
            .sessions
            .get(&key)
            .map_or(true, |s| index < s.next || index > s.next + 8);
        if restart {
            self.sessions.remove(&key);
            if self.sessions.len() >= self.limit {
                let oldest = self
                    .sessions
                    .iter()
                    .min_by_key(|(_, s)| s.last)
                    .map(|(k, _)| k.clone())
                    .unwrap();
                self.sessions.remove(&oldest);
            }
            let seek = if index == 0 {
                pts[index]
            } else {
                pts[index].saturating_sub(1)
            };
            self.sessions.insert(
                key.clone(),
                Session::start(executable, input, index, seek, width, height, fit)?,
            );
            self.restarts += 1;
            self.peak = self.peak.max(self.sessions.len());
        }
        let session = self.sessions.get_mut(&key).unwrap();
        while session.next < index {
            session.receive(self.deadline)?;
            self.frames += 1;
        }
        let frame = session.receive(self.deadline);
        if frame.is_err() {
            self.sessions.remove(&key);
        } else {
            self.frames += 1;
        }
        frame
    }
    pub fn sessions(&self) -> usize {
        self.sessions.len()
    }
}
