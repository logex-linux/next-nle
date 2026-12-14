//! Snapshot-keyed motion evidence. PNGs are thumbnails; raw preview pixels stay untouched.
use crate::{Frame, MediaError, RenderEngine, RenderSnapshot, Result};
use next_nle_contracts::I64Micros;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;
fn samples() -> u32 {
    12
}
fn columns() -> u32 {
    4
}
fn thumb() -> u32 {
    320
}
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CaptureOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_micros: Option<I64Micros>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_micros: Option<I64Micros>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub times_micros: Option<Vec<I64Micros>>,
    #[serde(default)]
    pub auto_mg: bool,
    #[serde(default = "samples")]
    pub sample_count: u32,
    #[serde(default = "columns")]
    pub columns: u32,
    #[serde(default = "thumb")]
    pub thumbnail_width: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variant_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub canvas_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_revision: Option<u64>,
}
impl Default for CaptureOptions {
    fn default() -> Self {
        Self::defaults()
    }
}
impl CaptureOptions {
    pub fn defaults() -> Self {
        serde_json::from_value(json!({})).unwrap()
    }
}
fn index(time: i64, fps: &Value) -> u64 {
    (i128::from(time) * i128::from(fps["numerator"].as_i64().unwrap())
        / (1_000_000 * i128::from(fps["denominator"].as_i64().unwrap()))) as u64
}
fn thumbnail(frame: &Frame, width: u32) -> Result<Frame> {
    let height =
        (u64::from(width) * u64::from(frame.height) / u64::from(frame.width)).max(1) as u32;
    let mut bytes = vec![0; crate::render::frame_bytes(width, height)?];
    for y in 0..height {
        for x in 0..width {
            let a = (((y * frame.height / height) * frame.width + x * frame.width / width) * 4)
                as usize;
            let b = ((y * width + x) * 4) as usize;
            bytes[b..b + 4].copy_from_slice(&frame.rgba[a..a + 4]);
        }
    }
    Frame::new(width, height, bytes)
}
fn cached_array<'a>(value: &'a Value, name: &str, max: usize) -> Result<&'a [Value]> {
    value[name]
        .as_array()
        .map(Vec::as_slice)
        .filter(|v| !v.is_empty() && v.len() <= max)
        .ok_or_else(|| MediaError::new("CACHE_CORRUPT", format!("invalid capture {name}")))
}
fn validate_cached(cached: &Value, snapshot: &RenderSnapshot, key: &str, path: &str) -> Result<()> {
    let corrupt = || {
        MediaError::new(
            "CACHE_CORRUPT",
            "capture receipt structure or identity differs",
        )
    };
    if cached["snapshotHash"] != snapshot.determinant
        || cached["captureHash"] != key
        || cached["relativePath"] != path
        || cached["revision"] != snapshot.project["revision"]
    {
        return Err(corrupt());
    }
    let schema = nle_core::schema::contract(nle_core::schema::Contract::Audit);
    let artifacts = cached_array(cached, "artifacts", 208)?;
    let covered = |frame: &Value| {
        artifacts
            .iter()
            .any(|a| a["path"] == frame["path"] && a["sha256"] == frame["sha256"])
    };
    for frame in cached_array(cached, "representativeFrames", 192)? {
        schema
            .definition("RepresentativeFrame", frame)
            .map_err(|_| corrupt())?;
        if !covered(frame) {
            return Err(corrupt());
        }
    }
    schema
        .definition("ArtifactFrame", &cached["finalFreezeFrame"])
        .map_err(|_| corrupt())?;
    if !covered(&cached["finalFreezeFrame"]) {
        return Err(corrupt());
    }
    for contact in cached_array(cached, "contactSheets", 16)? {
        schema
            .definition("ContactSheet", contact)
            .map_err(|_| corrupt())?;
        if !covered(contact) {
            return Err(corrupt());
        }
    }
    for window in cached_array(cached, "motionWindows", 16)? {
        let mut fields = serde_json::Map::new();
        for key in [
            "windowId",
            "startFrame",
            "endFrame",
            "startTimeMicros",
            "endTimeMicros",
            "contactSheetPath",
            "metrics",
        ] {
            fields.insert(key.into(), window[key].clone());
        }
        schema
            .definition("MotionWindow", &Value::Object(fields))
            .map_err(|_| corrupt())?;
        for frame in cached_array(window, "frames", 24)? {
            let mut fields = serde_json::Map::new();
            for key in ["frame", "timeMicros", "path", "sha256", "orientation"] {
                fields.insert(key.into(), frame[key].clone());
            }
            schema
                .definition("ArtifactFrame", &Value::Object(fields))
                .map_err(|_| corrupt())?;
            if !covered(frame) {
                return Err(corrupt());
            }
            for key in ["visibleRatio", "meanLuma", "safeOutsideRatio"] {
                if frame["metrics"][key]
                    .as_f64()
                    .map_or(true, |n| !(0.0..=1.0).contains(&n))
                {
                    return Err(corrupt());
                }
            }
        }
    }
    Ok(())
}
impl RenderEngine {
    pub fn capture_window(
        &self,
        snapshot: &RenderSnapshot,
        options: &CaptureOptions,
    ) -> Result<Value> {
        if !(1..=24).contains(&options.sample_count)
            || !(1..=8).contains(&options.columns)
            || !(96..=640).contains(&options.thumbnail_width)
        {
            return Err(MediaError::new(
                "RESOURCE_LIMIT",
                "capture supports1..24 samples/window,1..8 columns,96..640px thumbnails",
            ));
        }
        if options
            .expected_revision
            .is_some_and(|r| snapshot.project["revision"].as_u64() != Some(r))
        {
            return Err(MediaError::new(
                "REVISION_CONFLICT",
                "capture snapshot revision differs",
            ));
        }
        let key = crate::digest(&crate::canonical_json(
            &json!({"version":4,"snapshotHash":snapshot.determinant,"options":options}),
        )?);
        let base = format!(".analysis/{}/{key}", snapshot.determinant);
        let receipt = self.root.output(&format!("{base}/capture.json"))?;
        if receipt.exists() {
            let mut cached = crate::cache::read_receipt(&receipt)?;
            validate_cached(&cached, snapshot, &key, &format!("{base}/capture.json"))?;
            for artifact in cached["artifacts"]
                .as_array()
                .ok_or_else(|| MediaError::new("CACHE_CORRUPT", "missing capture artifacts"))?
            {
                if crate::hash_file(
                    &self.root.resolve(artifact["path"].as_str().ok_or_else(|| {
                        MediaError::new("CACHE_CORRUPT", "invalid artifact path")
                    })?)?,
                )? != artifact["sha256"].as_str().unwrap_or("")
                {
                    return Err(MediaError::new(
                        "CACHE_CORRUPT",
                        "capture artifact hash differs",
                    ));
                }
            }
            cached["cacheHit"] = true.into();
            return Ok(cached);
        }
        let fps = &snapshot.project["timebase"]["fps"];
        let clips: Vec<_> = snapshot.project["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["muted"] != true)
            .flat_map(|t| t["clips"].as_array().unwrap())
            .filter(|c| options.clip_id.as_ref().map_or(true, |id| c["id"] == *id))
            .collect();
        if options.clip_id.is_some() && clips.is_empty() {
            return Err(MediaError::new("NOT_FOUND", "capture clip absent"));
        }
        let mut ranges = Vec::new();
        if options.auto_mg {
            if options.times_micros.is_some()
                || options.start_micros.is_some()
                || options.end_micros.is_some()
            {
                return Err(MediaError::new(
                    "INVALID_CAPTURE",
                    "autoMg cannot be combined with explicit times/range",
                ));
            }
            for clip in clips.iter().filter(|c| c["type"] == "mg") {
                let start = nle_core::timeline::micros(&clip["startMicros"])?;
                ranges.push((
                    clip["id"].as_str().unwrap().to_owned(),
                    start,
                    start + nle_core::timeline::micros(&clip["durationMicros"])?,
                ));
            }
            if ranges.is_empty() {
                return Err(MediaError::new("NOT_FOUND", "no MG windows"));
            }
        } else {
            let default_start = if options.clip_id.is_some() {
                nle_core::timeline::micros(&clips[0]["startMicros"])?
            } else {
                0
            };
            let end = clips
                .iter()
                .map(|c| {
                    Ok(nle_core::timeline::micros(&c["startMicros"])?
                        + nle_core::timeline::micros(&c["durationMicros"])?)
                })
                .collect::<Result<Vec<_>>>()?
                .into_iter()
                .max()
                .unwrap_or(crate::export::frame_time(0, 1, fps)?);
            let (default_start, end) = if options.clip_id.is_none()
                && options.start_micros.is_none()
                && options.end_micros.is_none()
            {
                match options.times_micros.as_ref().filter(|t| !t.is_empty()) {
                    Some(times) => (
                        times.iter().map(I64Micros::as_i64).min().unwrap(),
                        times
                            .iter()
                            .map(I64Micros::as_i64)
                            .max()
                            .unwrap()
                            .checked_add(1)
                            .ok_or_else(|| {
                                MediaError::new("INVALID_CAPTURE", "capture end overflows i64")
                            })?,
                    ),
                    None => (default_start, end),
                }
            } else {
                (default_start, end)
            };
            ranges.push((
                "timeline".into(),
                options
                    .start_micros
                    .as_ref()
                    .map_or(default_start, I64Micros::as_i64),
                options.end_micros.as_ref().map_or(end, I64Micros::as_i64),
            ));
        }
        if ranges.len() > 16 {
            return Err(MediaError::new(
                "RESOURCE_LIMIT",
                "capture supports at most16 windows; specify clipId",
            ));
        }
        ranges.sort_by(|a, b| (a.1, a.2, &a.0).cmp(&(b.1, b.2, &b.0)));
        if options.auto_mg && options.sample_count < 3 {
            return Err(MediaError::new(
                "INVALID_CAPTURE",
                "autoMg requires at least3 samples for opening/action/result",
            ));
        }
        if options.auto_mg && ranges.len() * options.sample_count as usize > 192 {
            return Err(MediaError::new(
                "RESOURCE_LIMIT",
                "planned capture candidate budget192 exceeded; specify clipId or fewer samples",
            ));
        }
        for (_, start, end) in &ranges {
            if *start < 0 || end <= start || end - start > 300_000_000 {
                return Err(MediaError::new(
                    "INVALID_CAPTURE",
                    "window must be nonnegative and at most300s",
                ));
            }
        }
        let mut windows = Vec::new();
        let mut sheets = Vec::new();
        let mut representatives = Vec::new();
        let mut artifacts = Vec::new();
        let mut rendered = 0;
        for (wi, (id, start, end)) in ranges.into_iter().enumerate() {
            if start < 0 || end <= start || end - start > 300_000_000 {
                return Err(MediaError::new(
                    "INVALID_CAPTURE",
                    "window must be nonnegative and at most300s",
                ));
            }
            let times: BTreeSet<i64> = if let Some(times) = &options.times_micros {
                if times.is_empty() || times.len() > 24 || times.iter().any(|t| t.as_i64() < 0) {
                    return Err(MediaError::new(
                        "RESOURCE_LIMIT",
                        "explicit capture supports1..24 nonnegative times",
                    ));
                }
                if times
                    .iter()
                    .any(|t| t.as_i64() < start || t.as_i64() >= end)
                {
                    return Err(MediaError::new(
                        "INVALID_CAPTURE",
                        "explicit times must lie inside the half-open capture window",
                    ));
                }
                times.iter().map(I64Micros::as_i64).collect()
            } else {
                (0..options.sample_count)
                    .map(|k| {
                        start
                            + (end - start - 1) * i64::from(k)
                                / i64::from((options.sample_count - 1).max(1))
                    })
                    .collect()
            };
            rendered += times.len();
            if rendered > 192 {
                return Err(MediaError::new(
                    "RESOURCE_LIMIT",
                    "capture candidate budget192 exceeded",
                ));
            }
            let mut candidates = Vec::new();
            for time in times {
                let frame = self.render_frame(snapshot, time)?;
                let image = thumbnail(&frame, options.thumbnail_width)?;
                let metrics = image_metrics(&image, &snapshot.canvas);
                let visual = crate::analysis::analyze_frame(&image);
                candidates.push((time, image, metrics, visual));
            }
            let mut jumps = Vec::new();
            for pair in candidates.windows(2) {
                jumps.push(crate::consistency::compare(&pair[0].1, &pair[1].1, 8)?.rgb_mae / 255.0);
            }
            let action = if candidates.len() > 2 {
                (1..candidates.len() - 1)
                    .max_by(|a, b| jumps[a - 1].total_cmp(&jumps[b - 1]))
                    .unwrap()
            } else {
                0
            };
            let selected: Vec<usize> = if options.auto_mg {
                [0, action, candidates.len() - 1]
                    .into_iter()
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect()
            } else {
                (0..candidates.len()).collect()
            };
            let window_id = format!("window-{wi}-{id}");
            let mut refs = Vec::new();
            let mut thumbnails = Vec::new();
            for selected_index in 0..candidates.len() {
                let (time, image, metrics, visual) = &candidates[selected_index];
                let frame_index = index(*time, fps);
                let path = format!("{base}/w{wi}-f{frame_index}-t{time}.png");
                write_png(&self.root.output(&path)?, image)?;
                let reference = json!({"frame":frame_index,"timeMicros":time.to_string(),"path":path,"sha256":crate::hash_file(&self.root.resolve(&path)?)?,"orientation":snapshot.canvas["aspectRatio"]});
                artifacts.push(reference.clone());
                let mut frame = reference.clone();
                frame["metrics"] = metrics.clone();
                frame["visual"] = visual.clone();
                frame["purpose"] = if selected_index == 0 {
                    "opening"
                } else if selected_index == candidates.len() - 1 {
                    "result"
                } else {
                    "action"
                }
                .into();
                refs.push(frame);
                let mut rep = reference;
                rep["frameId"] = format!("w{wi}-f{frame_index}-t{time}").into();
                rep["purpose"] = if selected_index == 0 {
                    "opening"
                } else if selected_index == candidates.len() - 1 {
                    "result"
                } else {
                    "action"
                }
                .into();
                if selected.contains(&selected_index) {
                    representatives.push(rep);
                }
                thumbnails.push((*time, frame_index, image.clone()));
            }
            let sheet = sheet(&thumbnails, options.columns)?;
            let path = format!("{base}/w{wi}-contact.png");
            write_png(&self.root.output(&path)?, &sheet)?;
            let contact = json!({"sheetId":format!("sheet-{wi}"),"windowId":window_id,"path":path,"sha256":crate::hash_file(&self.root.resolve(&path)?)?,"frameCount":thumbnails.len()});
            artifacts.push(contact.clone());
            sheets.push(contact);
            // `max_jump` is only a measurement when there is at least one
            // adjacent pair of distinct samples. A single-sample window reports
            // 0.0 by construction, so the audit blocks that layout check instead
            // of accepting this value as a pass; `candidateCount` is the evidence
            // the audit uses, and this window shape stays schema-compatible.
            let max_jump = jumps.into_iter().fold(0.0, f64::max).min(1.0);
            let violations = candidates
                .iter()
                .filter(|c| c.2["safeOutsideRatio"].as_f64().unwrap() > 0.001)
                .count();
            windows.push(json!({"windowId":window_id,"startFrame":index(start,fps),"endFrame":index(end-1,fps),"startTimeMicros":start.to_string(),"endTimeMicros":end.to_string(),"contactSheetPath":path,"metrics":{"layoutJumpScore":max_jump,"subjectOverlapScore":0,"temporalStabilityScore":1.0-max_jump,"safeAreaViolations":violations,"subjectOcclusions":0},"frames":refs,"candidateCount":candidates.len(),"actionPeakMethod":"maximum-sampled-adjacent-RGB-delta","sampledActionPeakTimeMicros":candidates[action].0.to_string()}));
        }
        representatives.sort_by_key(|f| nle_core::timeline::micros(&f["timeMicros"]).unwrap());
        let final_frame = representatives
            .iter()
            .max_by_key(|f| nle_core::timeline::micros(&f["timeMicros"]).unwrap())
            .ok_or_else(|| MediaError::new("INVALID_CAPTURE", "no capture frames"))?;
        let mut freeze = final_frame.clone();
        freeze.as_object_mut().unwrap().remove("frameId");
        freeze.as_object_mut().unwrap().remove("purpose");
        let result = json!({"snapshotHash":snapshot.determinant,"captureHash":key,"revision":snapshot.project["revision"],"representativeFrames":representatives,"motionWindows":windows,"contactSheets":sheets,"finalFreezeFrame":freeze,"artifacts":artifacts,"candidateFrameCount":rendered,"thumbnailWidth":options.thumbnail_width,"relativePath":format!("{base}/capture.json")});
        crate::cache::write_receipt(&receipt, &result)?;
        let mut result = result;
        result["cacheHit"] = false.into();
        Ok(result)
    }
}

fn sheet(images: &[(i64, u64, Frame)], columns: u32) -> Result<Frame> {
    let tw = images[0].2.width;
    let th = images[0].2.height;
    let width = tw * columns;
    let height = (th + 20) * (images.len() as u32).div_ceil(columns);
    let mut bytes = vec![0; crate::render::frame_bytes(width, height)?];
    for p in bytes.chunks_exact_mut(4) {
        p.copy_from_slice(&[18, 23, 31, 255]);
    }
    for (i, (time, number, frame)) in images.iter().enumerate() {
        let x = i as u32 % columns * tw;
        let y = i as u32 / columns * (th + 20);
        for sy in 0..th {
            for sx in 0..tw {
                let a = ((sy * tw + sx) * 4) as usize;
                let b = (((y + sy) * width + x + sx) * 4) as usize;
                let background = if (sx / 8 + sy / 8) % 2 == 0 {
                    44u32
                } else {
                    64
                };
                for c in 0..3 {
                    bytes[b + c] = ((u32::from(frame.rgba[a + c]) * u32::from(frame.rgba[a + 3])
                        + background * (255 - u32::from(frame.rgba[a + 3]))
                        + 127)
                        / 255) as u8;
                }
                bytes[b + 3] = 255;
            }
        }
        let seconds = time / 1_000_000;
        let label = format!(
            "F{number:06} {:02}:{:02}:{:02}.{:06}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60,
            time % 1_000_000
        );
        if label.len() as u32 * 8 + 4 <= tw {
            draw_label(
                &mut bytes,
                (width, height),
                (x + 4, y + th + 4),
                &label,
                tw - 4,
                2,
            );
        } else {
            draw_label(
                &mut bytes,
                (width, height),
                (x + 4, y + th + 3),
                &format!("F{number:06}"),
                tw - 4,
                1,
            );
            let timestamp = label.split_once(' ').unwrap().1;
            draw_label(
                &mut bytes,
                (width, height),
                (x + 4, y + th + 11),
                timestamp,
                tw - 4,
                1,
            );
        }
    }
    Frame::new(width, height, bytes)
}
fn draw_label(
    bytes: &mut [u8],
    size: (u32, u32),
    origin: (u32, u32),
    text: &str,
    max_width: u32,
    scale: u32,
) {
    const DIGITS: [[u8; 5]; 10] = [
        [7, 5, 5, 5, 7],
        [2, 6, 2, 2, 7],
        [7, 1, 7, 4, 7],
        [7, 1, 7, 1, 7],
        [5, 5, 7, 1, 1],
        [7, 4, 7, 1, 7],
        [7, 4, 7, 5, 7],
        [7, 1, 1, 1, 1],
        [7, 5, 7, 5, 7],
        [7, 5, 7, 1, 7],
    ];
    for (i, c) in text.bytes().enumerate() {
        if i as u32 * 4 * scale + 3 * scale > max_width {
            break;
        }
        let glyph = match c {
            b'0'..=b'9' => DIGITS[(c - b'0') as usize],
            b'F' => [7, 4, 6, 4, 4],
            b':' => [0, 2, 0, 2, 0],
            b'.' => [0, 0, 0, 0, 2],
            _ => [0; 5],
        };
        for (row, bits) in glyph.iter().enumerate() {
            for col in 0..3 {
                if bits & (1 << (2 - col)) != 0 {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            let x = origin.0 + i as u32 * 4 * scale + col * scale + dx;
                            let y = origin.1 + row as u32 * scale + dy;
                            if x < size.0 && y < size.1 {
                                let p = ((y * size.0 + x) * 4) as usize;
                                bytes[p..p + 4].copy_from_slice(&[232, 238, 245, 255]);
                            }
                        }
                    }
                }
            }
        }
    }
}
fn write_png(path: &std::path::Path, frame: &Frame) -> Result<()> {
    fn crc(bytes: &[u8]) -> u32 {
        let mut n = !0u32;
        for b in bytes {
            n ^= u32::from(*b);
            for _ in 0..8 {
                n = (n >> 1) ^ if n & 1 != 0 { 0xedb88320 } else { 0 };
            }
        }
        !n
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend(kind);
        out.extend(data);
        let checksum = crc(&out[start..]);
        out.extend(checksum.to_be_bytes());
    }
    let row = frame.width as usize * 4;
    let mut raw = Vec::with_capacity(frame.rgba.len() + frame.height as usize);
    for scan in frame.rgba.chunks_exact(row) {
        raw.push(0);
        raw.extend(scan);
    }
    let mut z = vec![0x78, 0x01];
    let mut adler_a = 1u32;
    let mut adler_b = 0u32;
    for (i, block) in raw.chunks(65535).enumerate() {
        z.push(u8::from((i + 1) * 65535 >= raw.len()));
        let len = block.len() as u16;
        z.extend(len.to_le_bytes());
        z.extend((!len).to_le_bytes());
        z.extend(block);
        for b in block {
            adler_a = (adler_a + u32::from(*b)) % 65521;
            adler_b = (adler_b + adler_a) % 65521;
        }
    }
    z.extend(((adler_b << 16) | adler_a).to_be_bytes());
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = frame.width.to_be_bytes().to_vec();
    ihdr.extend(frame.height.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"sRGB", &[0]);
    chunk(&mut png, b"IDAT", &z);
    chunk(&mut png, b"IEND", &[]);
    crate::cache::atomic_write(path, &png)
}
pub(crate) fn foreground_safe_outside_ratio(
    frame: &Frame,
    canvas: &Value,
    thumbnail_width: u32,
) -> Result<f64> {
    // Reuse the legacy sampled grid and alpha cutoff, but over foreground-only pixels.
    let image = thumbnail(frame, thumbnail_width)?;
    image_metrics(&image, canvas)["safeOutsideRatio"]
        .as_f64()
        .ok_or_else(|| MediaError::new("INTERNAL", "missing foreground safe-area ratio"))
}
fn image_metrics(frame: &Frame, canvas: &Value) -> Value {
    let safe = canvas["safeArea"].as_object().map(|r|json!({"x":r["left"],"y":r["top"],"width":1.0-r["left"].as_f64().unwrap()-r["right"].as_f64().unwrap(),"height":1.0-r["top"].as_f64().unwrap()-r["bottom"].as_f64().unwrap()}));
    let mut visible = 0usize;
    let mut outside = 0usize;
    let mut luma = 0u64;
    for (i, p) in frame.rgba.chunks_exact(4).enumerate() {
        luma += (u64::from(p[0]) * 54 + u64::from(p[1]) * 183 + u64::from(p[2]) * 19)
            * u64::from(p[3])
            / 255;
        if p[3] < 16 {
            continue;
        }
        visible += 1;
        if let Some(r) = &safe {
            let x = (i as u32 % frame.width) as f64 / f64::from(frame.width);
            let y = (i as u32 / frame.width) as f64 / f64::from(frame.height);
            if x < r["x"].as_f64().unwrap()
                || y < r["y"].as_f64().unwrap()
                || x > r["x"].as_f64().unwrap() + r["width"].as_f64().unwrap()
                || y > r["y"].as_f64().unwrap() + r["height"].as_f64().unwrap()
            {
                outside += 1;
            }
        }
    }
    let count = frame.rgba.len() / 4;
    json!({"visibleRatio":visible as f64/count as f64,"meanLuma":luma as f64/(count as f64*256.0*255.0),"safeOutsideRatio":outside as f64/count as f64,"safeAreaConfigured":safe.is_some(),"method":"thumbnail-alpha-and-luminance"})
}

#[cfg(test)]
mod tests {
    #[test]
    fn minimum_width_sheet_renders_the_last_microsecond_digit() {
        let frame = crate::Frame::new(96, 54, vec![0; 96 * 54 * 4]).unwrap();
        let sheet = super::sheet(&[(123456, 0, frame)], 1).unwrap();
        let pixel = ((54 + 11 + 4) * 96 + (4 + 14 * 4 + 2)) * 4;
        assert_eq!(&sheet.rgba[pixel..pixel + 4], &[232, 238, 245, 255]);
    }
}
