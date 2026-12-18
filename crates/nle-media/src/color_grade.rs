//! Non-destructive film color grading for straight RGBA8 frames.
//!
//! Attribution: this grading model is an independent Rust implementation inspired by
//! OpenFilm's `adjust.mjs` / `page-grade-film` concepts for filmic color.
//! OpenFilm — MIT License — Copyright (c) OpenFilm contributors.
//! See `THIRD_PARTY_NOTICES.md` for the full third-party notice.

use crate::{MediaError, Result};
use serde_json::Value;

/// Fully resolved grade parameters (all sliders applied, preset defaults merged).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedGrade {
    pub temperature: f64,
    pub tint: f64,
    pub exposure: f64,
    pub contrast: f64,
    pub saturation: f64,
    pub highlights: f64,
    pub shadows: f64,
    pub fade: f64,
    pub vignette: f64,
    pub grain: f64,
}

const COLOR_GRADE_RANGES: [(&str, f64, f64); 10] = [
    ("temperature", -100.0, 100.0),
    ("tint", -100.0, 100.0),
    ("exposure", -2.0, 2.0),
    ("contrast", -100.0, 100.0),
    ("saturation", -100.0, 100.0),
    ("highlights", -100.0, 100.0),
    ("shadows", -100.0, 100.0),
    ("fade", 0.0, 100.0),
    ("vignette", 0.0, 100.0),
    ("grain", 0.0, 100.0),
];

/// Preset default slider values. Unknown presets return `None`.
pub fn preset_defaults(preset: &str) -> Option<ResolvedGrade> {
    let grade = match preset {
        "clean_editorial" => ResolvedGrade {
            temperature: 0.0,
            tint: 0.0,
            exposure: 0.0,
            contrast: 5.0,
            saturation: -5.0,
            highlights: 0.0,
            shadows: 0.0,
            fade: 0.0,
            vignette: 0.0,
            grain: 0.0,
        },
        "cine_warm" => ResolvedGrade {
            temperature: 15.0,
            tint: -5.0,
            exposure: 0.1,
            contrast: 10.0,
            saturation: 5.0,
            highlights: -10.0,
            shadows: 10.0,
            fade: 5.0,
            vignette: 15.0,
            grain: 10.0,
        },
        "teal_orange" => ResolvedGrade {
            temperature: -10.0,
            tint: 5.0,
            exposure: 0.05,
            contrast: 15.0,
            saturation: 15.0,
            highlights: -5.0,
            shadows: 5.0,
            fade: 5.0,
            vignette: 20.0,
            grain: 12.0,
        },
        "kodak_2383" => ResolvedGrade {
            temperature: 8.0,
            tint: 2.0,
            exposure: 0.05,
            contrast: 12.0,
            saturation: 8.0,
            highlights: -8.0,
            shadows: 8.0,
            fade: 6.0,
            vignette: 18.0,
            grain: 18.0,
        },
        "noir_mono" => ResolvedGrade {
            temperature: 0.0,
            tint: 0.0,
            exposure: 0.0,
            contrast: 20.0,
            saturation: -100.0,
            highlights: -5.0,
            shadows: 5.0,
            fade: 8.0,
            vignette: 25.0,
            grain: 20.0,
        },
        "custom" => ResolvedGrade {
            temperature: 0.0,
            tint: 0.0,
            exposure: 0.0,
            contrast: 0.0,
            saturation: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            fade: 0.0,
            vignette: 0.0,
            grain: 0.0,
        },
        _ => return None,
    };
    Some(grade)
}

/// Resolve an optional `colorGrade` document into concrete parameters.
///
/// `Ok(None)` when the value is null or `enabled != true`. Otherwise optional slider
/// overrides merge over the preset defaults so an explicit `0` can zero a preset slider.
pub fn resolve_color_grade(value: &Value) -> Result<Option<ResolvedGrade>> {
    if value.is_null() || value["enabled"] != true {
        return Ok(None);
    }
    let preset = value["preset"].as_str().ok_or_else(|| {
        MediaError::new(
            "VALIDATION_FAILED",
            "colorGrade preset must be a known preset name",
        )
    })?;
    let mut grade = preset_defaults(preset)
        .ok_or_else(|| MediaError::new("VALIDATION_FAILED", "unknown colorGrade preset"))?;
    for (key, min, max) in COLOR_GRADE_RANGES {
        let Some(specified) = value.get(key).filter(|field| !field.is_null()) else {
            continue;
        };
        let number = specified
            .as_f64()
            .filter(|n| n.is_finite() && (min..=max).contains(n))
            .ok_or_else(|| {
                MediaError::new(
                    "VALIDATION_FAILED",
                    format!("colorGrade {key} must be a finite number in [{min}, {max}]"),
                )
            })?;
        match key {
            "temperature" => grade.temperature = number,
            "tint" => grade.tint = number,
            "exposure" => grade.exposure = number,
            "contrast" => grade.contrast = number,
            "saturation" => grade.saturation = number,
            "highlights" => grade.highlights = number,
            "shadows" => grade.shadows = number,
            "fade" => grade.fade = number,
            "vignette" => grade.vignette = number,
            "grain" => grade.grain = number,
            _ => {}
        }
    }
    Ok(Some(grade))
}

fn srgb_to_linear_table() -> &'static [f64; 256] {
    static TABLE: std::sync::OnceLock<[f64; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = [0.0f64; 256];
        for (index, slot) in table.iter_mut().enumerate() {
            let c = index as f64 / 255.0;
            *slot = if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            };
        }
        table
    })
}

fn linear_to_srgb_u8(linear: f64) -> u8 {
    let c = if linear <= 0.0 {
        0.0
    } else if linear >= 1.0 {
        1.0
    } else if linear <= 0.0031308 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    (c.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Monotone pivot contrast around the 0.18 mid-grey in linear light.
fn pivot_contrast(value: f64, pivot: f64, exponent: f64) -> f64 {
    if value <= 0.0 {
        return 0.0;
    }
    pivot * (value / pivot).powf(exponent)
}

fn splitmix64(mut state: u64) -> u64 {
    state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Zero-state deterministic per-pixel grain source seeded by `(frame_seed, x, y)`.
fn pixel_noise(frame_seed: u64, x: u32, y: u32) -> f64 {
    let seed = frame_seed
        ^ u64::from(x).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ u64::from(y).wrapping_mul(0xD1B5_4A32_D192_ED03);
    let hash = splitmix64(seed);
    let unit = (hash >> 11) as f64 / (1u64 << 53) as f64;
    unit * 2.0 - 1.0
}

/// Apply a resolved grade in place to straight RGBA8 pixels.
///
/// Pixels with `alpha == 0` are skipped and every alpha byte is preserved. The
/// transform is a pure, deterministic function of the pixel, its coordinates,
/// `frame_seed` and the grade (no RNG state is carried between pixels).
pub fn apply_color_grade(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    grade: &ResolvedGrade,
    frame_seed: u64,
) {
    if width == 0 || height == 0 || rgba.is_empty() {
        return;
    }
    let width_usize = width as usize;
    let pixels = width_usize * height as usize;
    let to_linear = srgb_to_linear_table();
    let ev = 2.0_f64.powf(grade.exposure);
    let temperature = grade.temperature / 100.0;
    let tint = grade.tint / 100.0;
    // Warm/cool is an opposing red/blue gain; tint drives green/magenta.
    let gains = [
        ev * (1.0 + 0.25 * temperature),
        ev * (1.0 + 0.20 * tint),
        ev * (1.0 - 0.25 * temperature),
    ];
    let contrast = (1.0 + grade.contrast / 100.0 * 0.8).max(0.05);
    let saturation = 1.0 + grade.saturation / 100.0;
    let highlights = grade.highlights / 100.0;
    let shadows = grade.shadows / 100.0;
    let lift = grade.fade / 100.0 * 0.2;
    let vignette = grade.vignette / 100.0 * 0.75;
    let grain = grade.grain / 100.0 * 0.06;
    let inv_width = 1.0 / f64::from(width);
    let inv_height = 1.0 / f64::from(height);

    for (index, pixel) in rgba.chunks_exact_mut(4).take(pixels).enumerate() {
        if pixel[3] == 0 {
            continue;
        }
        let x = index % width_usize;
        let y = index / width_usize;
        let mut rgb = [
            to_linear[usize::from(pixel[0])] * gains[0],
            to_linear[usize::from(pixel[1])] * gains[1],
            to_linear[usize::from(pixel[2])] * gains[2],
        ];
        for channel in &mut rgb {
            *channel = pivot_contrast(*channel, 0.18, contrast);
        }
        for channel in &mut rgb {
            let highlight_weight = smoothstep(0.18, 0.9, *channel);
            let shadow_weight = 1.0 - smoothstep(0.02, 0.35, *channel);
            *channel *= 1.0 + highlights * 0.5 * highlight_weight;
            *channel = (*channel + shadows * 0.15 * shadow_weight).max(0.0);
        }
        let luma = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
        for channel in &mut rgb {
            *channel = luma + (*channel - luma) * saturation;
        }
        for channel in &mut rgb {
            *channel = lift + (*channel).max(0.0) * (1.0 - lift);
        }
        if vignette > 0.0 {
            let nx = ((x as f64 + 0.5) * inv_width) * 2.0 - 1.0;
            let ny = ((y as f64 + 0.5) * inv_height) * 2.0 - 1.0;
            let radius = (nx * nx + ny * ny).sqrt();
            let gain = 1.0 - vignette * smoothstep(0.35, 1.15, radius);
            for channel in &mut rgb {
                *channel *= gain;
            }
        }
        if grain > 0.0 {
            let noise = pixel_noise(frame_seed, x as u32, y as u32) * grain;
            for channel in &mut rgb {
                *channel += noise;
            }
        }
        for (slot, value) in pixel.iter_mut().take(3).zip(rgb.iter()) {
            *slot = linear_to_srgb_u8(*value);
        }
    }
}
