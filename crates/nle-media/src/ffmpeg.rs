use crate::{cache, hash_file, parse_seconds, MediaError, ProjectRoot, Result};
use serde_json::{json, Value};
use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};
#[cfg(test)]
#[path = "ffmpeg_limits_tests.rs"]
mod limits_tests;

struct WriterRequest<'a, F> {
    executable: &'a Path,
    args: &'a [OsString],
    input: Option<F>,
    max_output: usize,
    file_limit: Option<u64>,
    stdin_file: Option<std::fs::File>,
}

struct ChildGuard(std::process::Child);
impl std::ops::Deref for ChildGuard {
    type Target = std::process::Child;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl std::ops::DerefMut for ChildGuard {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
impl ChildGuard {
    fn kill_group(&self) {
        // Every child is launched in its own group; kill descendants that could keep pipes open.
        unsafe { libc::kill(-(self.id() as libc::pid_t), libc::SIGKILL) };
    }
}
impl Drop for ChildGuard {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            self.kill_group();
            let _ = self.0.wait();
        }
    }
}

#[derive(Debug, Clone)]
pub struct MediaConfig {
    pub ffmpeg: Option<PathBuf>,
    pub ffprobe: Option<PathBuf>,
    pub max_processes: usize,
    pub timeout: Duration,
    pub export_limits: Option<crate::ExportLimits>,
}
impl Default for MediaConfig {
    fn default() -> Self {
        Self {
            ffmpeg: None,
            ffprobe: None,
            max_processes: 2,
            timeout: Duration::from_secs(120),
            export_limits: None,
        }
    }
}
/// Exact first-video-stream timing; `pts` are ceil-microsecond timestamps and the
/// numerator/denominator describe the source stream's timestamp tick.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoTiming {
    pub pts: Vec<i64>,
    pub timebase_numerator: i64,
    pub timebase_denominator: i64,
}
impl VideoTiming {
    fn validate(&self) -> Result<()> {
        if self.timebase_numerator <= 0 || self.timebase_denominator <= 0 {
            return Err(MediaError::new("UNSUPPORTED_PTS", "nonpositive timebase"));
        }
        if self.pts.is_empty() || self.pts.windows(2).any(|p| p[1] <= p[0]) {
            return Err(MediaError::new(
                "UNSUPPORTED_PTS",
                "source PTS must be strictly increasing at microsecond precision",
            ));
        }
        Ok(())
    }
}
struct Pool {
    active: Mutex<usize>,
    available: Condvar,
    max: usize,
    peak: AtomicUsize,
}
struct Permit<'a>(&'a Pool);
impl Drop for Permit<'_> {
    fn drop(&mut self) {
        *self.0.active.lock().unwrap() -= 1;
        self.0.available.notify_one();
    }
}
impl Pool {
    fn acquire(&self, timeout: Duration) -> Result<Permit<'_>> {
        let (mut n, _) = self
            .available
            .wait_timeout_while(self.active.lock().unwrap(), timeout, |n| *n >= self.max)
            .unwrap();
        if *n >= self.max {
            return Err(MediaError::new(
                "TIMEOUT",
                "media process pool wait exceeded deadline",
            ));
        }
        *n += 1;
        self.peak.fetch_max(*n, Ordering::Relaxed);
        Ok(Permit(self))
    }
}
#[derive(Clone)]
pub struct Ffmpeg {
    pub executable: PathBuf,
    pub ffprobe: Option<PathBuf>,
    pool: Arc<Pool>,
    timeout: Duration,
    export_limits: crate::ExportLimits,
    encoders: Arc<OnceLock<Vec<String>>>,
}
fn locate(name: &str, custom: Option<&Path>, sibling: Option<&Path>) -> Result<Option<PathBuf>> {
    if let Some(path) = custom {
        if path.is_file() {
            return Ok(Some(path.to_path_buf()));
        }
        return Err(MediaError::new(
            "TOOL_NOT_FOUND",
            "configured media executable missing",
        ));
    }
    let filename = name;
    if let Some(dir) = sibling {
        let p = dir.join(filename);
        if p.is_file() {
            return Ok(Some(p));
        }
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let p = dir.join(filename);
            if p.is_file() {
                return Ok(Some(p));
            }
        }
    }
    let p = Path::new("/Applications").join(filename);
    if p.is_file() {
        return Ok(Some(p));
    }
    Ok(None)
}
impl Ffmpeg {
    pub fn discover(config: MediaConfig) -> Result<Self> {
        if config.max_processes == 0 || config.max_processes > 8 {
            return Err(MediaError::new(
                "INVALID_CONFIG",
                "process pool must be 1..8",
            ));
        }
        let export_limits = match config.export_limits {
            Some(limits) => limits,
            None => crate::ExportLimits::from_environment(|name| std::env::var_os(name))?,
        };
        export_limits.validate()?;
        let executable = locate("ffmpeg", config.ffmpeg.as_deref(), None)?.ok_or_else(|| {
            MediaError::new(
                "TOOL_NOT_FOUND",
                "FFmpeg is unavailable; configure executable or PATH",
            )
        })?;
        let ffprobe = locate("ffprobe", config.ffprobe.as_deref(), executable.parent())?;
        Ok(Self {
            executable,
            ffprobe,
            pool: Arc::new(Pool {
                active: Mutex::new(0),
                available: Condvar::new(),
                max: config.max_processes,
                peak: AtomicUsize::new(0),
            }),
            timeout: config.timeout,
            export_limits,
            encoders: Arc::new(OnceLock::new()),
        })
    }
    pub(crate) fn process_timeout(&self) -> Duration {
        self.timeout
    }
    pub fn export_limits(&self) -> &crate::ExportLimits {
        &self.export_limits
    }
    pub(crate) fn with_timeout(&self, timeout: Duration) -> Self {
        let mut scoped = self.clone();
        scoped.timeout = timeout;
        scoped
    }
    pub fn peak_processes(&self) -> usize {
        self.pool.peak.load(Ordering::Relaxed)
    }
    pub fn run(
        &self,
        args: &[OsString],
        input: Option<Vec<u8>>,
        max_output: usize,
    ) -> Result<Vec<u8>> {
        let mut options: Vec<OsString> = [
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-threads",
            "2",
            "-filter_threads",
            "1",
            "-filter_complex_threads",
            "1",
        ]
        .iter()
        .map(OsString::from)
        .collect();
        options.extend_from_slice(args);
        self.run_executable(&self.executable, &options, input, max_output)
    }
    pub fn run_executable(
        &self,
        executable: &Path,
        args: &[OsString],
        input: Option<Vec<u8>>,
        max_output: usize,
    ) -> Result<Vec<u8>> {
        self.run_full(executable, args, input, max_output)
            .map(|(output, _)| output)
    }
    fn run_full(
        &self,
        executable: &Path,
        args: &[OsString],
        input: Option<Vec<u8>>,
        max_output: usize,
    ) -> Result<(Vec<u8>, String)> {
        self.run_with_writer(WriterRequest {
            executable,
            args,
            input: input.map(|bytes| {
                move |stdin: &mut std::process::ChildStdin| {
                    stdin.write_all(&bytes)?;
                    Ok(())
                }
            }),
            max_output,
            file_limit: None,
            stdin_file: None,
        })
    }
    /// Run the decoder with a held, immutable file as its stdin descriptor.
    ///
    /// The descriptor is handed to the child as fd 0 and the caller addresses it
    /// as the `fd:` protocol input, so no path is ever passed to FFmpeg and no
    /// second file can be opened for this input.
    fn run_held_stdin(
        &self,
        args: &[OsString],
        file: std::fs::File,
        max_output: usize,
    ) -> Result<Vec<u8>> {
        let mut options: Vec<OsString> = [
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-threads",
            "2",
            "-filter_threads",
            "1",
            "-filter_complex_threads",
            "1",
        ]
        .iter()
        .map(OsString::from)
        .collect();
        options.extend_from_slice(args);
        self.run_with_writer(WriterRequest {
            executable: &self.executable,
            args: &options,
            input: None::<fn(&mut std::process::ChildStdin) -> Result<()>>,
            max_output,
            file_limit: None,
            stdin_file: Some(file),
        })
        .map(|(output, _)| output)
    }
    pub(crate) fn run_file(
        &self,
        args: &[OsString],
        file_limit: u64,
        producer: impl FnOnce(&mut std::process::ChildStdin) -> Result<()> + Send,
    ) -> Result<()> {
        self.run_stream_with_limit(args, producer, Some(file_limit))
    }
    pub fn run_stream(
        &self,
        args: &[OsString],
        producer: impl FnOnce(&mut std::process::ChildStdin) -> Result<()> + Send,
    ) -> Result<()> {
        self.run_stream_with_limit(args, producer, None)
    }
    fn run_stream_with_limit(
        &self,
        args: &[OsString],
        producer: impl FnOnce(&mut std::process::ChildStdin) -> Result<()> + Send,
        file_limit: Option<u64>,
    ) -> Result<()> {
        let mut options: Vec<OsString> = [
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-threads",
            "2",
            "-filter_threads",
            "1",
        ]
        .iter()
        .map(OsString::from)
        .collect();
        options.extend_from_slice(args);
        self.run_with_writer(WriterRequest {
            executable: &self.executable,
            args: &options,
            input: Some(producer),
            max_output: 1024,
            file_limit,
            stdin_file: None,
        })
        .map(|_| ())
    }
    fn run_with_writer<F>(&self, request: WriterRequest<'_, F>) -> Result<(Vec<u8>, String)>
    where
        F: FnOnce(&mut std::process::ChildStdin) -> Result<()> + Send,
    {
        let WriterRequest {
            executable,
            args,
            input,
            max_output,
            file_limit,
            stdin_file,
        } = request;
        std::thread::scope(|scope| {
            let start = Instant::now();
            let _permit = self.pool.acquire(self.timeout)?;
            let mut command = Command::new(executable);
            command
                .args(args)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .stdin(match (input.is_some(), stdin_file) {
                    (true, _) => Stdio::piped(),
                    (false, Some(file)) => Stdio::from(file),
                    (false, None) => Stdio::null(),
                });
            command.process_group(0);
            if let Some(limit) = file_limit {
                // SAFETY: the post-fork hook calls only async-signal-safe syscalls.
                unsafe {
                    command.pre_exec(move || {
                        let mut current = libc::rlimit {
                            rlim_cur: 0,
                            rlim_max: 0,
                        };
                        if libc::getrlimit(libc::RLIMIT_FSIZE, &mut current) != 0 {
                            return Err(std::io::Error::last_os_error());
                        }
                        current.rlim_cur = current.rlim_cur.min(limit);
                        if libc::setrlimit(libc::RLIMIT_FSIZE, &current) != 0 {
                            return Err(std::io::Error::last_os_error());
                        }
                        Ok(())
                    });
                }
            }
            let mut child = ChildGuard(command.spawn()?);
            let overflow = Arc::new(AtomicBool::new(false));
            fn reader(
                mut stream: impl Read,
                limit: usize,
                overflow: Arc<AtomicBool>,
            ) -> std::io::Result<Vec<u8>> {
                let mut out = Vec::new();
                let mut buf = [0; 65536];
                loop {
                    let n = stream.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    if out.len() + n > limit {
                        overflow.store(true, Ordering::Relaxed);
                        break;
                    }
                    out.extend_from_slice(&buf[..n]);
                }
                Ok(out)
            }
            let stdout = child.stdout.take().unwrap();
            let flag = overflow.clone();
            let out = std::thread::spawn(move || reader(stdout, max_output, flag));
            let error_limit = max_output.clamp(256 * 1024, 32 * 1024 * 1024);
            let stderr = child.stderr.take().unwrap();
            let flag = overflow.clone();
            let err = std::thread::spawn(move || reader(stderr, error_limit, flag));
            let feed = input.map(|producer| {
                let mut stdin = child.stdin.take().unwrap();
                scope.spawn(move || producer(&mut stdin))
            });
            let mut timed_out = false;
            let status = loop {
                if let Some(status) = child.try_wait()? {
                    while !out.is_finished() || !err.is_finished() {
                        if start.elapsed() >= self.timeout {
                            timed_out = true;
                            child.kill_group();
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    break status;
                }
                if start.elapsed() >= self.timeout || overflow.load(Ordering::Relaxed) {
                    timed_out = true;
                    child.kill_group();
                    break child.wait()?;
                }
                std::thread::sleep(Duration::from_millis(2));
            };
            let stdout = out
                .join()
                .map_err(|_| MediaError::new("INTERNAL", "stdout worker panicked"))??;
            let stderr = err
                .join()
                .map_err(|_| MediaError::new("INTERNAL", "stderr worker panicked"))??;
            let feed_result = feed.map(|thread| {
                thread
                    .join()
                    .map_err(|_| MediaError::new("INTERNAL", "media producer panicked"))
            });
            if overflow.load(Ordering::Relaxed) {
                return Err(MediaError::new(
                    "RESOURCE_LIMIT",
                    "media process output cap exceeded",
                ));
            }
            if timed_out {
                return Err(MediaError::new(
                    "TIMEOUT",
                    "media process deadline exceeded",
                ));
            }
            if status.signal() == Some(libc::SIGXFSZ) {
                return Err(MediaError::new(
                    "RESOURCE_LIMIT",
                    "media file size cap exceeded",
                ));
            }
            let diagnostic = String::from_utf8(stderr)
                .map_err(|_| MediaError::new("INVALID_UTF8", "media diagnostics not UTF-8"))?;
            let feed_error = match feed_result {
                Some(result) => result?.err(),
                None => None,
            };
            if let Some(error) = feed_error.as_ref().filter(|e| e.code != "IO") {
                return Err(error.clone());
            }
            if !status.success() {
                return Err(MediaError::new("MEDIA_PROCESS_FAILED", diagnostic));
            }
            if let Some(error) = feed_error {
                return Err(error);
            }
            Ok((stdout, diagnostic))
        })
    }
    fn diagnostic(&self, args: &[OsString]) -> Result<String> {
        let mut options = vec![
            "-hide_banner".into(),
            "-nostdin".into(),
            "-loglevel".into(),
            "info".into(),
            "-threads".into(),
            "2".into(),
        ];
        options.extend_from_slice(args);
        self.run_full(&self.executable, &options, None, 32 * 1024 * 1024)
            .map(|(_, stderr)| stderr)
    }
    pub fn encoders(&self) -> Result<Vec<String>> {
        if let Some(e) = self.encoders.get() {
            return Ok(e.clone());
        }
        let bytes = self.run(&["-encoders".into()], None, 1024 * 1024)?;
        let text = String::from_utf8(bytes)
            .map_err(|_| MediaError::new("INVALID_UTF8", "encoder listing"))?;
        let names: Vec<String> = text
            .lines()
            .filter_map(|line| {
                let cols: Vec<_> = line.split_whitespace().collect();
                if cols.len() > 1 && cols[0].starts_with('V') {
                    Some(cols[1].to_owned())
                } else {
                    None
                }
            })
            .collect();
        let _ = self.encoders.set(names.clone());
        Ok(names)
    }
    pub fn probe(&self, root: &ProjectRoot, locator: &str) -> Result<Value> {
        let path = root.resolve(locator)?;
        if self.ffprobe.is_none() {
            return self.probe_via_ffmpeg(&path);
        }
        let executable = self.ffprobe.as_ref().ok_or_else(|| {
            MediaError::new(
                "FFPROBE_UNAVAILABLE",
                "exact probe/PTS requires local ffprobe; configure its path",
            )
        })?;
        let bytes = self.run_executable(
            executable,
            &[
                "-v".into(),
                "error".into(),
                "-protocol_whitelist".into(),
                "file,pipe".into(),
                "-show_format".into(),
                "-show_streams".into(),
                "-of".into(),
                "json".into(),
                path.into(),
            ],
            None,
            8 * 1024 * 1024,
        )?;
        let raw: Value = serde_json::from_slice(&bytes)?;
        let mut streams = Vec::new();
        for s in raw["streams"]
            .as_array()
            .ok_or_else(|| MediaError::new("INVALID_PROBE", "streams missing"))?
        {
            let kind = match s["codec_type"].as_str() {
                Some("video") => "video",
                Some("audio") => "audio",
                Some("subtitle") => "subtitle",
                _ => "data",
            };
            let mut stream = json!({"index":s["index"],"kind":kind,"codec":s["codec_name"].as_str().unwrap_or("unknown")});
            for (wire, key) in [
                ("width", "width"),
                ("height", "height"),
                ("sampleRate", "sample_rate"),
                ("channels", "channels"),
            ] {
                if let Some(n) = s[key]
                    .as_u64()
                    .or_else(|| s[key].as_str().and_then(|v| v.parse().ok()))
                {
                    if n > 0 {
                        stream[wire] = n.into();
                    }
                }
            }
            streams.push(stream);
        }
        let duration = raw["format"]["duration"]
            .as_str()
            .map(parse_seconds)
            .transpose()?
            .unwrap_or(0);
        let probe = json!({"container":raw["format"]["format_name"].as_str().unwrap_or("unknown"),"durationMicros":duration.to_string(),"streams":streams});
        nle_core::schema::contract(nle_core::schema::Contract::Project)
            .definition("MediaProbe", &probe)?;
        Ok(probe)
    }
    pub fn timestamps(&self, root: &ProjectRoot, locator: &str) -> Result<Vec<i64>> {
        Ok(self.video_timing(root, locator)?.pts)
    }
    /// Returns the exact source video timebase and ceil-microsecond PTS,
    /// cached by source content hash.
    pub fn video_timing(&self, root: &ProjectRoot, locator: &str) -> Result<VideoTiming> {
        let input = root.resolve(locator)?;
        let source_hash = hash_file(&input)?;
        let key = crate::digest(format!("video-timing-v1-ceil:{source_hash}").as_bytes());
        let path = root.output(&format!(".analysis/{key}.timing.json"))?;
        if path.exists() {
            let timing: VideoTiming = serde_json::from_slice(&std::fs::read(path)?)?;
            timing.validate()?;
            return Ok(timing);
        }
        let timing = if self.ffprobe.is_none() {
            self.timestamps_via_ffmpeg(&input)?
        } else {
            self.timestamps_via_ffprobe(&input)?
        };
        timing.validate()?;
        cache::atomic_write(&path, &serde_json::to_vec(&timing)?)?;
        Ok(timing)
    }
    fn timestamps_via_ffprobe(&self, input: &Path) -> Result<VideoTiming> {
        let executable = self.ffprobe.as_ref().ok_or_else(|| {
            MediaError::new(
                "FFPROBE_UNAVAILABLE",
                "zero-tolerance VFR seek requires ffprobe PTS index",
            )
        })?;
        let bytes = self.run_executable(
            executable,
            &[
                "-v".into(),
                "error".into(),
                "-protocol_whitelist".into(),
                "file,pipe".into(),
                "-select_streams".into(),
                "v:0".into(),
                "-show_frames".into(),
                "-show_entries".into(),
                "stream=time_base:frame=best_effort_timestamp".into(),
                "-show_streams".into(),
                "-of".into(),
                "json".into(),
                input.into(),
            ],
            None,
            64 * 1024 * 1024,
        )?;
        let value: Value = serde_json::from_slice(&bytes)?;
        let timebase = value["streams"][0]["time_base"]
            .as_str()
            .and_then(|s| s.split_once('/'))
            .ok_or_else(|| MediaError::new("UNSUPPORTED_PTS", "source timebase missing"))?;
        let n = timebase
            .0
            .parse::<i64>()
            .map_err(|_| MediaError::new("UNSUPPORTED_PTS", "timebase numerator"))?;
        let d = timebase
            .1
            .parse::<i64>()
            .map_err(|_| MediaError::new("UNSUPPORTED_PTS", "timebase denominator"))?;
        let mut pts = Vec::new();
        for frame in value["frames"]
            .as_array()
            .ok_or_else(|| MediaError::new("INVALID_PROBE", "frame timestamps missing"))?
        {
            let t = frame["best_effort_timestamp"].as_i64().ok_or_else(|| {
                MediaError::new(
                    "UNSUPPORTED",
                    "source has no integer presentation timestamp",
                )
            })?;
            pts.push(crate::rational_micros_ceil(t, n, d)?);
        }
        Ok(VideoTiming {
            pts,
            timebase_numerator: n,
            timebase_denominator: d,
        })
    }
    fn probe_via_ffmpeg(&self, input: &Path) -> Result<Value> {
        let text = self.diagnostic(&[
            "-protocol_whitelist".into(),
            "file,pipe".into(),
            "-i".into(),
            input.as_os_str().to_owned(),
            "-t".into(),
            "0".into(),
            "-f".into(),
            "null".into(),
            "-".into(),
        ])?;
        let mut container = None;
        let mut duration = 0;
        let mut streams = Vec::new();
        for line in text.lines() {
            if line.starts_with("Stream mapping:") {
                break;
            }
            if let Some(format) = line.strip_prefix("Input #0, ") {
                container = format.split(", from ").next().map(str::to_owned);
            }
            if let Some(rest) = line.trim().strip_prefix("Duration: ") {
                let t = rest.split(',').next().unwrap().trim();
                if t != "N/A" {
                    let parts: Vec<_> = t.split(':').collect();
                    if parts.len() != 3 {
                        return Err(MediaError::new(
                            "UNSUPPORTED_PROBE",
                            "unrecognized FFmpeg duration",
                        ));
                    }
                    duration = parts[0]
                        .parse::<i64>()
                        .ok()
                        .and_then(|h| h.checked_mul(3_600_000_000))
                        .and_then(|h| {
                            h.checked_add(parts[1].parse::<i64>().ok()?.checked_mul(60_000_000)?)
                        })
                        .and_then(|h| h.checked_add(parse_seconds(parts[2]).ok()?))
                        .ok_or_else(|| MediaError::new("INVALID_TIME", "duration overflow"))?;
                }
            }
            let stream = line.trim();
            if !stream.starts_with("Stream #0:") {
                continue;
            }
            let index = stream[10..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse::<u32>()
                .map_err(|_| MediaError::new("UNSUPPORTED_PROBE", "stream index"))?;
            let (kind, description) = if let Some((_, d)) = stream.split_once("Video: ") {
                ("video", d)
            } else if let Some((_, d)) = stream.split_once("Audio: ") {
                ("audio", d)
            } else if let Some((_, d)) = stream.split_once("Subtitle: ") {
                ("subtitle", d)
            } else {
                continue;
            };
            let mut result = json!({"index":index,"kind":kind,"codec":description.split([' ', ',']).next().unwrap_or("unknown")});
            let tokens: Vec<_> = description.split_whitespace().collect();
            if kind == "video" {
                for token in &tokens {
                    if let Some((w, h)) = token.trim_end_matches(',').split_once('x') {
                        if let (Ok(w), Ok(h)) = (w.parse::<u32>(), h.parse::<u32>()) {
                            if w > 0 && h > 0 {
                                result["width"] = w.into();
                                result["height"] = h.into();
                                break;
                            }
                        }
                    }
                }
            } else if kind == "audio" {
                for pair in tokens.windows(2) {
                    if pair[1].trim_end_matches(',') == "Hz" {
                        if let Ok(rate) = pair[0].parse::<u32>() {
                            result["sampleRate"] = rate.into();
                        }
                    }
                }
                let channels = if description.contains("stereo") {
                    2
                } else if description.contains("mono") {
                    1
                } else if description.contains("5.1") {
                    6
                } else if description.contains("7.1") {
                    8
                } else {
                    0
                };
                if channels > 0 {
                    result["channels"] = channels.into();
                }
            }
            streams.push(result);
        }
        let container = container.ok_or_else(|| {
            MediaError::new("UNSUPPORTED_PROBE", "unrecognized FFmpeg input header")
        })?;
        let result =
            json!({"container":container,"durationMicros":duration.to_string(),"streams":streams});
        nle_core::schema::contract(nle_core::schema::Contract::Project)
            .definition("MediaProbe", &result)?;
        Ok(result)
    }
    fn timestamps_via_ffmpeg(&self, input: &Path) -> Result<VideoTiming> {
        let text = self.diagnostic(&[
            "-protocol_whitelist".into(),
            "file,pipe".into(),
            "-i".into(),
            input.as_os_str().to_owned(),
            "-an".into(),
            "-vf".into(),
            "showinfo".into(),
            "-fps_mode".into(),
            "passthrough".into(),
            "-f".into(),
            "null".into(),
            "-".into(),
        ])?;
        let mut timebase = None;
        let mut pts = Vec::new();
        for line in text.lines() {
            if let Some((_, rest)) = line.split_once("config in time_base: ") {
                if let Some((n, d)) = rest.split(',').next().unwrap_or("").split_once('/') {
                    timebase = Some((
                        n.parse::<i64>().map_err(|_| {
                            MediaError::new("UNSUPPORTED_PTS", "timebase numerator")
                        })?,
                        d.parse::<i64>().map_err(|_| {
                            MediaError::new("UNSUPPORTED_PTS", "timebase denominator")
                        })?,
                    ));
                }
            }
            if let Some((_, rest)) = line.split_once(" pts:") {
                let value = rest
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .parse::<i64>()
                    .map_err(|_| {
                        MediaError::new("UNSUPPORTED_PTS", "integer presentation timestamp")
                    })?;
                let (n, d) = timebase.ok_or_else(|| {
                    MediaError::new("UNSUPPORTED_PTS", "showinfo timebase missing")
                })?;
                if n <= 0 || d <= 0 {
                    return Err(MediaError::new("UNSUPPORTED_PTS", "nonpositive timebase"));
                }
                pts.push(crate::rational_micros_ceil(value, n, d)?);
            }
        }
        let (n, d) = timebase
            .ok_or_else(|| MediaError::new("UNSUPPORTED_PTS", "showinfo timebase missing"))?;
        Ok(VideoTiming {
            pts,
            timebase_numerator: n,
            timebase_denominator: d,
        })
    }
    pub fn prepare(
        &self,
        root: &ProjectRoot,
        locator: &str,
        max_width: Option<u32>,
    ) -> Result<Value> {
        if max_width.is_some_and(|w| !(2..=8192).contains(&w)) {
            return Err(MediaError::new(
                "INVALID_SIZE",
                "proxy width must be 2..8192",
            ));
        }
        let input = root.resolve(locator)?;
        let hash = hash_file(&input)?;
        let available = self.encoders()?;
        let key = proxy_cache_key(&hash, max_width, &available)?;
        let namespace = if max_width.is_some() {
            ".proxies"
        } else {
            ".transcoded"
        };
        let relative = format!("{namespace}/{key}.mp4");
        let output = root.output(&relative)?;
        let manifest = root.output(&format!("{namespace}/{key}.json"))?;
        if output.exists() && manifest.exists() {
            return Ok(serde_json::from_slice(&std::fs::read(manifest)?)?);
        }
        let mut attempts = Vec::new();
        for encoder in proxy_encoder_candidates(max_width, &available) {
            let staged = crate::temporary_sibling(&output)?;
            let mut args = vec![
                "-n".into(),
                "-protocol_whitelist".into(),
                "file,pipe".into(),
                "-i".into(),
                input.as_os_str().to_owned(),
            ];
            args.extend(proxy_encoder_args(&encoder, max_width));
            args.extend([
                "-movflags".into(),
                "+faststart".into(),
                staged.as_os_str().to_owned(),
            ]);
            match self.run(&args, None, 1024) {
                Ok(_) => {
                    if output.exists() {
                        std::fs::remove_file(&staged)?;
                    } else {
                        std::fs::rename(&staged, &output)?;
                    }
                    let result = json!({"relativePath":relative,"contentHash":hash_file(&output)?,"encoder":encoder,"fallbacks":attempts});
                    cache::atomic_write(&manifest, &serde_json::to_vec(&result)?)?;
                    return Ok(result);
                }
                Err(e) => {
                    if staged.exists() {
                        std::fs::remove_file(&staged)?;
                    }
                    attempts.push(json!({"encoder":encoder,"error":e}));
                }
            }
        }
        Err(MediaError::new(
            "NO_ENCODER",
            serde_json::to_string(&attempts)?,
        ))
    }
    /// Native-only confined proxy preparation.
    ///
    /// The source is admitted as one held, exact-case, symlink-free project file
    /// and its bytes are copied into immutable project-private staging. The
    /// checksum that keys the cache and that is compared against
    /// `expected_source_hash` is computed over those same admitted bytes, never
    /// over the mutable locator path. FFmpeg reads the staged descriptor as the
    /// `fd:` protocol input with `-protocol_whitelist fd`, so the decode cannot
    /// open a second file and cannot escape the project root; the output stays a
    /// generated, confined MP4. Cache reuse requires a confined keyed receipt
    /// whose recorded hash still matches the artifact, and a receipt is only
    /// published after the encoded artifact has been decoded successfully.
    pub fn prepare_confined(
        &self,
        root: &ProjectRoot,
        locator: &str,
        max_width: Option<u32>,
        expected_source_hash: Option<&str>,
    ) -> Result<Value> {
        if max_width.is_some_and(|w| !(2..=8192).contains(&w)) {
            return Err(MediaError::new(
                "INVALID_SIZE",
                "proxy width must be 2..8192",
            ));
        }
        if let Some(expected) = expected_source_hash {
            if !is_source_hash(expected) {
                return Err(MediaError::new(
                    "INVALID_HASH",
                    "expectedSourceHash must be sha256:<64 lowercase hex>",
                ));
            }
        }
        // Admission happens once: the held descriptor is copied to immutable
        // project-private staging and the digest covers exactly those bytes.
        // The admitted descriptor length bounds the copy.
        let provider = root.confine_input(locator, u64::MAX)?;
        if let Some(expected) = expected_source_hash {
            if provider.digest() != expected {
                return Err(MediaError::new(
                    "SOURCE_CHANGED",
                    "admitted source bytes differ from the imported checksum",
                ));
            }
        }
        let available = self.encoders()?;
        let key = proxy_cache_key(provider.digest(), max_width, &available)?;
        let namespace = if max_width.is_some() {
            ".proxies"
        } else {
            ".transcoded"
        };
        let relative = format!("{namespace}/{key}.mp4");
        let output = root.output(&relative)?;
        let manifest = root.output(&format!("{namespace}/{key}.json"))?;
        // Serialize same-key work so concurrent callers either reuse one
        // verified artifact or publish one artifact plus one receipt.
        let _lock = cache::lock_entry(&manifest)?;
        if let Some(receipt) = read_confined_proxy(&output, &manifest, &relative)? {
            return Ok(receipt);
        }
        let mut attempts = Vec::new();
        for encoder in proxy_encoder_candidates(max_width, &available) {
            let staged = crate::temporary_sibling(&output)?;
            let mut args = vec![
                "-n".into(),
                "-protocol_whitelist".into(),
                "fd".into(),
                "-fd".into(),
                "0".into(),
                "-i".into(),
                "fd:".into(),
            ];
            args.extend(proxy_encoder_args(&encoder, max_width));
            args.extend([
                "-movflags".into(),
                "+faststart".into(),
                staged.as_os_str().to_owned(),
            ]);
            let encoded = std::fs::File::open(provider.path())
                .map_err(MediaError::from)
                .and_then(|descriptor| self.run_held_stdin(&args, descriptor, 1024))
                .and_then(|_| self.decode_check(&staged));
            match encoded {
                Ok(()) => {
                    let content_hash = hash_file(&staged)?;
                    match cache::publish_new(&staged, &output) {
                        Ok(()) => (),
                        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                            let existing = hash_file(&output)?;
                            std::fs::remove_file(&staged)?;
                            if existing != content_hash {
                                return Err(MediaError::new(
                                    "CACHE_CONFLICT",
                                    "same proxy key already holds different bytes",
                                ));
                            }
                        }
                        Err(error) => {
                            std::fs::remove_file(&staged)?;
                            return Err(error.into());
                        }
                    }
                    let result = json!({"relativePath":relative,"contentHash":content_hash,"encoder":encoder,"fallbacks":attempts});
                    cache::atomic_write(&manifest, &serde_json::to_vec(&result)?)?;
                    return Ok(result);
                }
                Err(e) => {
                    if staged.exists() {
                        std::fs::remove_file(&staged)?;
                    }
                    attempts.push(json!({"encoder":encoder,"error":e}));
                }
            }
        }
        Err(MediaError::new(
            "NO_ENCODER",
            serde_json::to_string(&attempts)?,
        ))
    }
}

/// Encoder attempts in the historical order: stream copy first (only when no
/// width limit is requested), then hardware H.264, then software fallbacks that
/// are actually present in this FFmpeg build.
fn proxy_encoder_candidates(max_width: Option<u32>, available: &[String]) -> Vec<String> {
    let mut candidates = Vec::new();
    if max_width.is_none() {
        candidates.push("copy".to_owned());
    }
    let platform = ["h264_videotoolbox"];
    candidates.extend(
        platform
            .into_iter()
            .filter(|name| available.iter().any(|e| e == name))
            .map(str::to_owned),
    );
    candidates.extend(
        ["libx264", "libopenh264", "mpeg4"]
            .into_iter()
            .filter(|name| available.iter().any(|e| e == name))
            .map(str::to_owned),
    );
    candidates
}
fn proxy_encoder_args(encoder: &str, max_width: Option<u32>) -> Vec<OsString> {
    if encoder == "copy" {
        return ["-map", "0", "-c", "copy"]
            .iter()
            .map(OsString::from)
            .collect();
    }
    let mut args: Vec<OsString> = ["-map", "0:v:0", "-map", "0:a?", "-c:v"]
        .iter()
        .map(OsString::from)
        .collect();
    args.push(encoder.into());
    if encoder.ends_with("videotoolbox") {
        args.extend(["-allow_sw", "1"].iter().map(OsString::from));
    }
    if encoder == "libx264" {
        args.extend(
            ["-preset", "veryfast", "-crf", "18"]
                .iter()
                .map(OsString::from),
        );
    }
    if let Some(width) = max_width {
        args.extend(["-vf".into(), format!("scale='min({width},iw)':-2").into()]);
    }
    args.extend(
        ["-pix_fmt", "yuv420p", "-c:a", "aac", "-threads", "2"]
            .iter()
            .map(OsString::from),
    );
    args
}

fn is_source_hash(value: &str) -> bool {
    value.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    })
}

/// A receipt may only be reused when both keyed cache files exist inside the
/// project, the receipt is structurally valid and its recorded hash still names
/// the artifact bytes. Existing content is never deleted on a failed check.
fn read_confined_proxy(output: &Path, manifest: &Path, relative: &str) -> Result<Option<Value>> {
    let artifact = output.try_exists()?;
    let receipt = manifest.try_exists()?;
    if !artifact && !receipt {
        return Ok(None);
    }
    let corrupt = |message: &str| MediaError::new("INVALID_CACHE", message);
    if !artifact {
        return Err(corrupt(
            "proxy receipt exists without its confined artifact",
        ));
    }
    if !receipt {
        return Err(corrupt("proxy artifact exists without a keyed receipt"));
    }
    let metadata = std::fs::symlink_metadata(output)?;
    if !metadata.is_file() {
        return Err(corrupt("proxy artifact must be a regular confined file"));
    }
    if metadata.len() == 0 {
        return Err(corrupt("proxy artifact is empty"));
    }
    let bytes = std::fs::read(manifest)?;
    if bytes.len() > 64 * 1024 {
        return Err(corrupt("proxy receipt exceeds its budget"));
    }
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|_| corrupt("proxy receipt is not JSON"))?;
    let content_hash = value["contentHash"]
        .as_str()
        .ok_or_else(|| corrupt("proxy receipt has no contentHash"))?;
    if value["relativePath"].as_str() != Some(relative) {
        return Err(corrupt("proxy receipt names a different artifact"));
    }
    if !is_source_hash(content_hash) {
        return Err(corrupt("proxy receipt contentHash is malformed"));
    }
    if value["encoder"].as_str().map_or(true, str::is_empty) {
        return Err(corrupt("proxy receipt has no encoder"));
    }
    if !value["fallbacks"].is_array() {
        return Err(corrupt("proxy receipt has no fallback record"));
    }
    if hash_file(output)? != content_hash {
        return Err(corrupt("proxy artifact bytes do not match its receipt"));
    }
    Ok(Some(value))
}

/// Bounded decode of a freshly encoded artifact. A non-decoding file must never
/// be reported as an available proxy.
impl Ffmpeg {
    fn decode_check(&self, staged: &Path) -> Result<()> {
        self.run(
            &[
                "-protocol_whitelist".into(),
                "file,pipe".into(),
                "-i".into(),
                staged.as_os_str().to_owned(),
                "-t".into(),
                "1".into(),
                "-f".into(),
                "null".into(),
                "-".into(),
            ],
            None,
            1024,
        )
        .map(|_| ())
    }
}

/// Stable proxy cache identity. Keep this serialization unchanged: historical
/// benchmark receipts are keyed by the source bytes, requested width and the
/// encoder capability list, never by the source locator.
pub fn proxy_cache_key(
    source_hash: &str,
    max_width: Option<u32>,
    encoders: &[String],
) -> Result<String> {
    Ok(crate::digest(&serde_json::to_vec(
        &json!({"version":1,"sourceHash":source_hash,"width":max_width,"encoders":encoders}),
    )?))
}
