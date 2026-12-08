use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc,
};
use std::time::{Duration, Instant};
pub struct Monitor {
    stop: Arc<AtomicBool>,
    peak: Arc<AtomicUsize>,
    valid: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    start: Instant,
}
impl Monitor {
    pub fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let peak = Arc::new(AtomicUsize::new(0));
        let valid = Arc::new(AtomicBool::new(false));
        let finished = stop.clone();
        let count = peak.clone();
        let sampled = valid.clone();
        let thread = std::thread::spawn(move || {
            while !finished.load(Ordering::Relaxed) {
                if let Some(fds) = fd_count() {
                    sampled.store(true, Ordering::Relaxed);
                    count.fetch_max(fds, Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        Self {
            stop,
            peak,
            valid,
            thread: Some(thread),
            start: Instant::now(),
        }
    }
    pub fn finish(mut self) -> Value {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.take().unwrap().join().unwrap();
        json!({"measurementSeconds":self.start.elapsed().as_secs_f64(),"parentPeakRssBytes":rss_peak(),"parentFdPeakSampled":if self.valid.load(Ordering::Relaxed){Some(self.peak.load(Ordering::Relaxed))}else{None},"fdSamplingIntervalMs":20,"scope":"parent process only; sampled FD peak may miss transients; not an aggregate child-process or long-duration soak measurement","hardware":{"cpu":command("sysctl",&["-n","machdep.cpu.brand_string"]),"memoryBytes":command("sysctl",&["-n","hw.memsize"]),"logicalCpus":command("sysctl",&["-n","hw.logicalcpu"]),"osVersion":command("sw_vers",&["-productVersion"])},"rustc":command("rustc",&["--version"]),"longDurationSoak":"not_run"})
    }
}
impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.join().expect("resource sampler failed");
        }
    }
}
fn command(name: &str, args: &[&str]) -> Option<String> {
    let output = std::process::Command::new(name).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8(output.stdout).ok()?.trim().into())
}
#[cfg(unix)]
fn fd_count() -> Option<usize> {
    let path = if cfg!(target_os = "linux") {
        "/proc/self/fd"
    } else {
        "/dev/fd"
    };
    let entries = std::fs::read_dir(path).ok()?;
    let mut count: usize = 0;
    for entry in entries {
        entry.ok()?;
        count += 1;
    }
    Some(count.saturating_sub(1))
}
#[cfg(not(unix))]
fn fd_count() -> Option<usize> {
    None
}
#[cfg(unix)]
fn rss_peak() -> Option<u64> {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } != 0 {
        return None;
    }
    let raw = unsafe { usage.assume_init() }.ru_maxrss;
    let factor = if cfg!(target_os = "macos") { 1 } else { 1024 };
    u64::try_from(raw).ok()?.checked_mul(factor)
}
#[cfg(not(unix))]
fn rss_peak() -> Option<u64> {
    None
}
