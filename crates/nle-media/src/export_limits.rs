use crate::{MediaError, Result};
use serde::Serialize;
use serde_json::Value;
use std::ffi::OsString;
use std::time::Duration;

pub(crate) const MIXED_PCM_LIMIT_BYTES: u64 = 4 * 1024 * 1024 * 1024;
pub(crate) const ENCODED_LIMIT_BYTES: u64 = 8 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportLimits {
    pub max_duration_seconds: u64,
    pub max_frames: u64,
    pub encoder_timeout_seconds: Option<u64>,
}
impl Default for ExportLimits {
    fn default() -> Self {
        Self {
            max_duration_seconds: 3600,
            max_frames: 1_000_000,
            encoder_timeout_seconds: None,
        }
    }
}
impl ExportLimits {
    pub fn from_environment(get: impl Fn(&str) -> Option<OsString>) -> Result<Self> {
        let number = |name: &str| -> Result<Option<u64>> {
            get(name)
                .map(|value| {
                    let value = value.into_string().map_err(|_| {
                        MediaError::new(
                            "INVALID_CONFIG",
                            format!("{name} must be UTF-8 decimal seconds/count"),
                        )
                    })?;
                    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                        return Err(MediaError::new(
                            "INVALID_CONFIG",
                            format!("{name} must be an unsigned decimal"),
                        ));
                    }
                    value.parse().map_err(|_| {
                        MediaError::new("INVALID_CONFIG", format!("{name} exceeds u64"))
                    })
                })
                .transpose()
        };
        let defaults = Self::default();
        let result = Self {
            max_duration_seconds: number("NLE_EXPORT_MAX_DURATION_SECONDS")?
                .unwrap_or(defaults.max_duration_seconds),
            max_frames: number("NLE_EXPORT_MAX_FRAMES")?.unwrap_or(defaults.max_frames),
            encoder_timeout_seconds: number("NLE_EXPORT_ENCODER_TIMEOUT_SECONDS")?,
        };
        result.validate()?;
        Ok(result)
    }
    pub fn validate(&self) -> Result<()> {
        if !(1..=86400).contains(&self.max_duration_seconds)
            || !(1..=1_000_000).contains(&self.max_frames)
            || self
                .encoder_timeout_seconds
                .is_some_and(|n| !(1..=86400).contains(&n))
        {
            return Err(MediaError::new(
                "INVALID_CONFIG",
                "export duration/timeout must be 1..86400 s and frames 1..1000000",
            ));
        }
        Ok(())
    }
    pub fn validate_duration(&self, start: i64, end: i64) -> Result<i64> {
        self.validate()?;
        if start < 0 || end <= start {
            return Err(MediaError::new(
                "INVALID_EXPORT",
                "export requires a nonnegative positive range",
            ));
        }
        let duration = end - start;
        if duration as u64 > self.max_duration_seconds * 1_000_000 {
            return Err(MediaError::new(
                "RESOURCE_LIMIT",
                format!(
                    "export exceeds configured {} s duration limit",
                    self.max_duration_seconds
                ),
            ));
        }
        Ok(duration)
    }
    pub fn frame_count(&self, start: i64, end: i64, fps: &Value) -> Result<u64> {
        let duration = self.validate_duration(start, end)?;
        let pcm_bytes = crate::audio::sample_at(duration) as u64 * 8;
        if pcm_bytes == 0 || pcm_bytes > MIXED_PCM_LIMIT_BYTES {
            return Err(MediaError::new(
                "RESOURCE_LIMIT",
                "export requires a nonempty audio range within the 4 GiB mixed PCM budget",
            ));
        }
        let positive = |key| {
            fps[key]
                .as_i64()
                .filter(|n| *n > 0)
                .ok_or_else(|| MediaError::new("INVALID_TIME", "fps must be positive"))
        };
        let n = i128::from(positive("numerator")?);
        let d = i128::from(positive("denominator")?);
        let count = u64::try_from(i128::from(duration - 1) * n / (1_000_000 * d) + 1)
            .map_err(|_| MediaError::new("RESOURCE_LIMIT", "export frame count overflow"))?;
        if count > self.max_frames {
            return Err(MediaError::new(
                "RESOURCE_LIMIT",
                format!("export exceeds configured {} frame limit", self.max_frames),
            ));
        }
        Ok(count)
    }
    pub fn encoder_timeout(&self, duration_us: i64) -> Result<Duration> {
        self.validate_duration(0, duration_us)?;
        Ok(Duration::from_secs(self.encoder_timeout_seconds.unwrap_or(
            ((duration_us as u64).div_ceil(1_000_000) * 4).clamp(120, 86400),
        )))
    }
}
