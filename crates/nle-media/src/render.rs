use crate::{cache::FrameCache, Ffmpeg, MediaError, ProjectRoot, Result};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::sync::{Arc, Mutex};

pub fn composite(output: &mut [u8], width: u32, height: u32, source: &Frame, x: u32, y: u32) {
    for sy in 0..source.height.min(height.saturating_sub(y)) {
        for sx in 0..source.width.min(width.saturating_sub(x)) {
            let si = ((sy * source.width + sx) * 4) as usize;
            let di = (((y + sy) * width + x + sx) * 4) as usize;
            let s = &source.rgba[si..si + 4];
            let d = &mut output[di..di + 4];
            let a = u32::from(s[3]);
            let da = u32::from(d[3]);
            if a == 0 {
                continue;
            }
            if a == 255 || da == 0 {
                d.copy_from_slice(s);
                continue;
            }
            let alpha = a * 255 + da * (255 - a);
            for c in 0..3 {
                d[c] = ((u32::from(s[c]) * a * 255 + u32::from(d[c]) * da * (255 - a) + alpha / 2)
                    / alpha) as u8;
            }
            d[3] = ((alpha + 127) / 255) as u8;
        }
    }
}

/// Maximum fraction of high-opacity pixels (alpha >= 240) allowed in a
/// `behind_subject` MG frame. Above this the frame is an opaque background
/// plate that would cover the live-action subject/background instead of
/// sitting behind it.
pub const BEHIND_SUBJECT_MAX_OPAQUE_RATIO: f64 = 0.45;
/// Alpha threshold used for the `behind_subject` transparency guard.
pub const BEHIND_SUBJECT_OPAQUE_ALPHA: u8 = 240;

/// Fraction of pixels whose alpha is at least `BEHIND_SUBJECT_OPAQUE_ALPHA`.
pub fn high_opacity_ratio(rgba: &[u8]) -> f64 {
    let pixels = rgba.len() / 4;
    if pixels == 0 {
        return 0.0;
    }
    let opaque = rgba
        .chunks_exact(4)
        .filter(|pixel| pixel[3] >= BEHIND_SUBJECT_OPAQUE_ALPHA)
        .count();
    opaque as f64 / pixels as f64
}

/// Whether a frame exceeds the `behind_subject` high-opacity pixel budget.
/// Uses integer arithmetic so the strict `> 45%` boundary is exact.
pub fn exceeds_behind_subject_opaque_limit(rgba: &[u8]) -> bool {
    let pixels = (rgba.len() / 4) as u64;
    if pixels == 0 {
        return false;
    }
    let opaque = rgba
        .chunks_exact(4)
        .filter(|pixel| pixel[3] >= BEHIND_SUBJECT_OPAQUE_ALPHA)
        .count() as u64;
    opaque * 100 > pixels * 45
}

/// Fail-closed guard for a `behind_subject` MG frame: an opaque background
/// would paint over the live-action plate, so reject it before admission,
/// baking, QC or compositing.
pub fn validate_behind_subject_frame(rgba: &[u8], frame_index: u64) -> Result<()> {
    if rgba.is_empty() || rgba.len() % 4 != 0 {
        return Err(MediaError::new(
            "INVALID_FRAME",
            "behind_subject frame is not nonempty straight RGBA",
        ));
    }
    if exceeds_behind_subject_opaque_limit(rgba) {
        let ratio = high_opacity_ratio(rgba);
        return Err(MediaError::new(
            "BEHIND_SUBJECT_OPAQUE_BACKGROUND",
            format!(
                "behind_subject frame {frame_index} has {:.2}% high-opacity pixels (alpha >= {}), exceeding the {:.0}% limit",
                ratio * 100.0,
                BEHIND_SUBJECT_OPAQUE_ALPHA,
                BEHIND_SUBJECT_MAX_OPAQUE_RATIO * 100.0
            ),
        ));
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}
impl Frame {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self> {
        let bytes = frame_bytes(width, height)?;
        if rgba.len() != bytes {
            return Err(MediaError::new(
                "INVALID_FRAME",
                "RGBA frame length mismatch",
            ));
        }
        Ok(Self {
            width,
            height,
            rgba: rgba.into(),
        })
    }
    pub fn hash(&self) -> String {
        format!("sha256:{}", crate::digest(&self.rgba))
    }
}
pub fn dimensions(canvas: &Value) -> Result<(u32, u32)> {
    let value = |key: &str| {
        canvas[key]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| MediaError::new("INVALID_CANVAS", "canvas dimensions must fit u32"))
    };
    let (width, height) = (value("width")?, value("height")?);
    frame_bytes(width, height)?;
    Ok((width, height))
}
pub fn frame_bytes(width: u32, height: u32) -> Result<usize> {
    let n = u64::from(width) * u64::from(height) * 4;
    if width == 0 || height == 0 || width > 8192 || height > 8192 || n > 128 * 1024 * 1024 {
        return Err(MediaError::new(
            "RESOURCE_LIMIT",
            "frame must be nonempty and <=128 MiB",
        ));
    }
    Ok(n as usize)
}
#[derive(Clone)]
pub struct RenderSnapshot {
    pub project: nle_core::Snapshot,
    pub canvas: Value,
    pub mg: BTreeMap<String, crate::mg::MgCache>,
    pub determinant: String,
    /// Determinant of only the material that can change rendered picture bytes: project
    /// timeline/assets/canvas, variant selector and bound MG caches. Perception truth,
    /// review metadata, cue audio and revision bookkeeping are excluded, so recording a run
    /// or approving an anchor never invalidates the picture a run was measured from.
    pub picture_determinant: String,
    /// Normalized selector this snapshot was pinned to (`base:` or `variant:<id>`).
    pub variant: String,
    pub semantic_anchors: Arc<[Value]>,
    pub cue_sfx: Arc<[Value]>,
    layers: Arc<[RenderLayer]>,
}
impl std::fmt::Debug for RenderSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenderSnapshot")
            .field("variant", &self.variant)
            .field("determinant", &self.determinant)
            .field("canvas", &self.canvas)
            .field("mg", &self.mg.keys().collect::<Vec<_>>())
            .finish()
    }
}
/// Binding identity: one MG cache per `(clipId, canvasId, variantId)`.
/// `canvas: None` is the legacy `bind_mg` wildcard; determinants still gate it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct MgBindingKey {
    clip: String,
    canvas: Option<String>,
    variant: String,
}
/// Normalize an optional variant selector to a distinct, non-colliding token.
/// `None` (base project) and every variant id keep separate identities even when
/// their evaluated content is equal.
/// Tracks of the live-action plate: only footage clips are picture truth here.
/// MG, subtitle and overlay tracks are graphics/overlay material, never the plate,
/// so they are stripped while non-empty video tracks and their footage clips keep
/// their order and verbatim fields.
fn plate_tracks(project: &Value) -> Result<Vec<Value>> {
    let tracks = project["tracks"]
        .as_array()
        .ok_or_else(|| MediaError::new("INVALID_SNAPSHOT", "track list is invalid"))?;
    let mut output = Vec::new();
    for track in tracks {
        let clips = track["clips"]
            .as_array()
            .ok_or_else(|| MediaError::new("INVALID_SNAPSHOT", "clip list is invalid"))?;
        let kept: Vec<Value> = clips
            .iter()
            .filter(|clip| clip["type"] == "footage")
            .cloned()
            .collect();
        // Only tracks that actually carry footage are part of the plate.
        if track["kind"] != "video" || kept.is_empty() {
            continue;
        }
        let mut filtered = track.clone();
        filtered["clips"] = Value::Array(kept);
        output.push(filtered);
    }
    Ok(output)
}

fn plate_project(snapshot: &RenderSnapshot) -> Result<Value> {
    Ok(json!({
        "id": snapshot.project["id"],
        "timebase": snapshot.project["timebase"],
        "canvases": snapshot.project["canvases"],
        "assets": snapshot.project["assets"],
        "tracks": plate_tracks(&snapshot.project)?,
        "variants": snapshot.project["variants"],
    }))
}

/// Identity of the live-action plate: non-MG picture material plus canvas, variant and
/// asset/timebase identity. MG clips, MG bindings, anchors, review metadata and provenance
/// never enter this determinant, so inserting or rebinding MG cannot invalidate a plate run.
pub fn plate_picture_determinant(snapshot: &RenderSnapshot) -> Result<String> {
    let project = plate_project(snapshot)?;
    let identity = json!({
        "version": 1,
        "variant": snapshot.variant,
        "project": project,
        "canvas": snapshot.canvas,
    });
    Ok(crate::digest(&crate::canonical_json(&identity)?))
}

/// Normalize an optional variant selector to a distinct, non-colliding token.
/// `None` (base project) and every variant id keep separate identities even when
/// their evaluated content is equal.
pub fn normalize_variant(variant: Option<&str>) -> Result<String> {
    match variant {
        None => Ok("base:".into()),
        Some(id) => {
            if id.is_empty() || id.len() > 128 || id.chars().any(|c| c.is_control()) {
                return Err(MediaError::new(
                    "INVALID_ARGUMENTS",
                    "invalid variant selector",
                ));
            }
            Ok(format!("variant:{id}"))
        }
    }
}
#[derive(Clone)]
struct RenderLayer {
    clip: Value,
    start: i64,
    duration: i64,
    asset: Option<Value>,
    source: Option<SourceIndex>,
}
#[derive(Clone)]
struct SourceIndex {
    pts: Arc<Vec<i64>>,
    len: u64,
    modified: std::time::SystemTime,
}
pub struct RenderEngine {
    pub root: ProjectRoot,
    pub ffmpeg: Ffmpeg,
    cache: Mutex<FrameCache>,
    decoder: Mutex<crate::stream::DecoderPool>,
    indices: Mutex<BTreeMap<String, SourceIndex>>,
    sizes: Mutex<BTreeMap<String, Option<(u32, u32)>>>,
    mg: Mutex<BTreeMap<MgBindingKey, crate::mg::MgCache>>,
}
impl RenderEngine {
    pub fn new(root: ProjectRoot, ffmpeg: Ffmpeg, budget: usize) -> Self {
        Self {
            root,
            ffmpeg,
            cache: Mutex::new(FrameCache::new(budget)),
            decoder: Mutex::new(crate::stream::DecoderPool::new(
                2,
                std::time::Duration::from_secs(30),
            )),
            indices: Mutex::new(BTreeMap::new()),
            sizes: Mutex::new(BTreeMap::new()),
            mg: Mutex::new(BTreeMap::new()),
        }
    }
    pub fn cache_stats(&self) -> crate::cache::CacheStats {
        self.cache.lock().unwrap().stats()
    }
    pub fn resource_stats(&self) -> Value {
        let p = self.decoder.lock().unwrap();
        json!({"cache":self.cache_stats(),"decoderSessions":p.sessions(),"decoderSessionPeak":p.peak,"decoderRestarts":p.restarts,"decodedFrames":p.frames,"jobProcessPeak":self.ffmpeg.peak_processes(),"decoderQueueFramesPerSession":2,"decoderSessionLimit":2})
    }
    /// Legacy public binder: preserved for existing callers/tests. The cache is
    /// stored against the base (no-variant) selector and any canvas; its admitted
    /// determinants still gate selection in `snapshot`.
    pub fn bind_mg(&self, clip_id: String, cache: crate::mg::MgCache) {
        let key = MgBindingKey {
            clip: clip_id,
            canvas: None,
            variant: normalize_variant(None).expect("base selector is valid"),
        };
        self.mg.lock().unwrap().insert(key, cache);
    }
    /// Scoped binder: isolate one clip's cache to an exact canvas/variant pair.
    pub fn bind_mg_scoped(
        &self,
        clip_id: &str,
        canvas_id: &str,
        variant: Option<&str>,
        cache: crate::mg::MgCache,
    ) -> Result<()> {
        if clip_id.is_empty()
            || canvas_id.is_empty()
            || canvas_id.len() > 128
            || canvas_id.chars().any(|c| c.is_control())
        {
            return Err(MediaError::new(
                "INVALID_ARGUMENTS",
                "invalid MG binding scope",
            ));
        }
        let key = MgBindingKey {
            clip: clip_id.into(),
            canvas: Some(canvas_id.into()),
            variant: normalize_variant(variant)?,
        };
        self.mg.lock().unwrap().insert(key, cache);
        Ok(())
    }
    pub fn mg_binding_count(&self) -> usize {
        self.mg.lock().unwrap().len()
    }
    pub fn snapshot(
        &self,
        project: nle_core::Snapshot,
        canvas_id: Option<&str>,
    ) -> Result<RenderSnapshot> {
        self.snapshot_variant(project, canvas_id, None)
    }
    /// Derive a snapshot that contains only the non-MG live-action plate layers.
    /// The project keeps its id/timebase/canvases/assets/variants and non-MG tracks in order,
    /// with every MG clip and MG binding removed. The source revision is carried along so
    /// consumers keep reporting the measured revision, but it never enters the plate
    /// determinant (revision bookkeeping is not picture material).
    pub fn plate_snapshot(&self, snapshot: &RenderSnapshot) -> Result<RenderSnapshot> {
        let plate_determinant = plate_picture_determinant(snapshot)?;
        let mut project = plate_project(snapshot)?;
        project["revision"] = snapshot.project["revision"].clone();
        let layers: Vec<RenderLayer> = snapshot
            .layers
            .iter()
            .filter(|layer| layer.clip["type"] == "footage")
            .cloned()
            .collect();
        Ok(RenderSnapshot {
            project: Arc::new(project),
            canvas: snapshot.canvas.clone(),
            mg: BTreeMap::new(),
            determinant: plate_determinant.clone(),
            picture_determinant: plate_determinant,
            variant: snapshot.variant.clone(),
            semantic_anchors: snapshot.semantic_anchors.clone(),
            cue_sfx: snapshot.cue_sfx.clone(),
            layers: layers.into(),
        })
    }
    /// Build the live-action plate snapshot straight from a project snapshot.
    ///
    /// MG tracks, MG clips and every MG binding are stripped *before* the snapshot is
    /// derived, so a stale, missing or foreign MG binding (including a Web Scene identity
    /// mismatch) can never fail or pollute plate analysis, plate rendering or the
    /// re-verification of a recorded anchor run. The result carries only the non-MG
    /// picture material, canvas, variant, assets and timebase, and its determinants are
    /// the plate determinants.
    pub fn plate_snapshot_for(
        &self,
        project: nle_core::Snapshot,
        canvas_id: Option<&str>,
        variant: Option<&str>,
    ) -> Result<RenderSnapshot> {
        let mut stripped = (*project).clone();
        stripped["tracks"] = Value::Array(plate_tracks(project.as_ref())?);
        let snapshot = self.snapshot_variant(Arc::new(stripped), canvas_id, variant)?;
        self.plate_snapshot(&snapshot)
    }
    /// Variant-aware snapshot: selects only MG bindings scoped to the resolved
    /// canvas and the normalized variant, from a single consistent table view.
    pub fn snapshot_variant(
        &self,
        project: nle_core::Snapshot,
        canvas_id: Option<&str>,
        variant: Option<&str>,
    ) -> Result<RenderSnapshot> {
        self.snapshot_variant_inner(project, canvas_id, variant, None)
    }
    /// Variant-aware snapshot for re-rendering one clip whose previous MG binding may
    /// be stale. Only that clip's `MG_CACHE_STALE` binding is omitted; every other clip
    /// remains strictly validated. Normal snapshot callers must use `snapshot_variant`.
    pub fn snapshot_variant_for_clip_rerender(
        &self,
        project: nle_core::Snapshot,
        canvas_id: Option<&str>,
        variant: Option<&str>,
        clip_id: &str,
    ) -> Result<RenderSnapshot> {
        self.snapshot_variant_inner(project, canvas_id, variant, Some(clip_id))
    }
    fn snapshot_variant_inner(
        &self,
        project: nle_core::Snapshot,
        canvas_id: Option<&str>,
        variant: Option<&str>,
        allow_stale_clip: Option<&str>,
    ) -> Result<RenderSnapshot> {
        let normalized_variant = normalize_variant(variant)?;
        nle_core::timeline::validate_project(&project)?;
        let canvas = project["canvases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| canvas_id.map_or(true, |id| c["id"] == id))
            .ok_or_else(|| MediaError::new("NOT_FOUND", "canvas missing"))?
            .clone();
        dimensions(&canvas)?;
        let canvas_id = canvas["id"].as_str().unwrap_or_default().to_owned();
        // One consistent view of the binding table for the whole pin.
        let table = self.mg.lock().unwrap().clone();
        let mut selected_mg: BTreeMap<String, crate::mg::MgCache> = BTreeMap::new();
        let mut layers = Vec::new();
        let mut sources: BTreeMap<String, SourceIndex> = BTreeMap::new();
        for track in project["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["muted"] != true)
        {
            for clip in track["clips"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|c| c["type"] != "audio")
            {
                let asset = project["assets"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|a| a["id"] == clip["assetId"])
                    .cloned();
                let source = if clip["type"] == "footage" {
                    let asset = asset.as_ref().unwrap();
                    let locator = asset["relativePath"].as_str().unwrap();
                    let key = format!("{locator}:{}", asset["contentHash"]);
                    if !sources.contains_key(&key) {
                        let path = self.root.resolve(locator)?;
                        if crate::hash_file(&path)? != asset["contentHash"].as_str().unwrap() {
                            return Err(MediaError::new(
                                "SOURCE_CHANGED",
                                "snapshot source hash mismatch",
                            ));
                        }
                        let pts = self.ffmpeg.timestamps(&self.root, locator)?;
                        if sources.len() >= 64
                            || (sources.values().map(|s| s.pts.len()).sum::<usize>() + pts.len())
                                * 8
                                > 32 * 1024 * 1024
                        {
                            return Err(MediaError::new(
                                "RESOURCE_LIMIT",
                                "snapshot PTS budget exceeded",
                            ));
                        }
                        let metadata = std::fs::metadata(path)?;
                        sources.insert(
                            key.clone(),
                            SourceIndex {
                                pts: Arc::new(pts),
                                len: metadata.len(),
                                modified: metadata.modified()?,
                            },
                        );
                    }
                    Some(sources[&key].clone())
                } else {
                    None
                };
                if clip["type"] == "mg" {
                    let clip_id = clip["id"].as_str().unwrap_or_default();
                    let binding = table.iter().find(|(key, _)| {
                        key.clip == clip_id
                            && key.variant == normalized_variant
                            && key.canvas.as_deref().map_or(true, |c| c == canvas_id)
                    });
                    if let Some((_, cache)) = binding {
                        match cache.matches_clip(clip, &canvas, &project["timebase"]["fps"]) {
                            Ok(()) => {
                                selected_mg.insert(clip_id.into(), cache.clone());
                            }
                            Err(error)
                                if allow_stale_clip == Some(clip_id)
                                    && error.code == "MG_CACHE_STALE" =>
                            {
                                // The clip is being re-rendered specifically to replace this
                                // stale binding. Do not let it block its own replacement.
                            }
                            Err(error) => return Err(error),
                        }
                    }
                }
                layers.push(RenderLayer {
                    clip: clip.clone(),
                    start: nle_core::timeline::micros(&clip["startMicros"])?,
                    duration: nle_core::timeline::micros(&clip["durationMicros"])?,
                    asset,
                    source,
                });
            }
        }
        // Only selected MG bindings, with hash provenance, enter the identity.
        let bindings: BTreeMap<_, _> = selected_mg
            .iter()
            .map(|(id, c)| {
                (
                    id.clone(),
                    json!({
                        "key":c.key,
                        "frameCount":c.frame_count,
                        "rawLocator":c.relative_path,
                        "rawBytes":c.raw_bytes,
                        "encodedLocator":c.encoded_relative_path,
                        "encodedCodec":c.encoded_codec,
                        "encodedBytes":c.encoded_bytes,
                        "frameHashes":c.frame_hashes,
                        "codecValidation":c.codec_validation,
                    }),
                )
            })
            .collect();
        let compute_determinants = |project: &nle_core::Snapshot,
                                    canvas: &Value,
                                    variant: &str,
                                    bindings: BTreeMap<_, _>|
         -> Result<(String, String)> {
            // Whitelist only material the renderer can read. Revision bookkeeping, perception
            // truth, review metadata and cue audio are deliberately absent, so recording a run or
            // approving an anchor cannot change the picture a run was measured from.
            let picture_project = json!({
                "id": project["id"],
                "timebase": project["timebase"],
                "canvases": project["canvases"],
                "assets": project["assets"],
                "tracks": project["tracks"],
                "variants": project["variants"],
            });
            let has_depth_layers = project["tracks"]
                .as_array()
                .map(|tracks| {
                    tracks.iter().any(|track| {
                        track["clips"].as_array().is_some_and(|clips| {
                            clips.iter().any(|clip| {
                                clip["type"] == "mg" && clip["depthLayer"] == "behind_subject"
                            })
                        })
                    })
                })
                .unwrap_or(false);
            let mut picture_identity = json!({"version":1,"variant":variant,"project":picture_project,"canvas":canvas,"mg":bindings.clone()});
            if has_depth_layers {
                picture_identity["depthCompositing"] = crate::matte::segmentation_identity();
            }
            // A disabled or absent grade never enters the identity, keeping legacy
            // picture determinants byte-identical.
            if project
                .get("colorGrade")
                .is_some_and(|grade| grade["enabled"] == true)
            {
                picture_identity["colorGrade"] = project["colorGrade"].clone();
            }
            let picture_determinant = crate::digest(&crate::canonical_json(&picture_identity)?);
            let determinant = crate::digest(&crate::canonical_json(&json!({
                "version":3,"variant":variant,"project":project.as_ref(),"canvas":canvas,"mg":bindings
            }))?);
            Ok((picture_determinant, determinant))
        };
        // Web Scene identity validation needs the picture determinant during validation.
        let (picture_determinant, determinant) =
            compute_determinants(&project, &canvas, &normalized_variant, bindings)?;
        let semantic_anchors = project["semanticAnchors"]
            .as_array()
            .unwrap()
            .clone()
            .into();
        let cue_sfx = project["cueToSfx"].as_array().unwrap().clone().into();
        let mut snapshot = RenderSnapshot {
            project,
            canvas,
            mg: selected_mg,
            determinant,
            picture_determinant,
            variant: normalized_variant,
            semantic_anchors,
            cue_sfx,
            layers: layers.into(),
        };
        let mut removed_stale = false;
        let selected_clip_ids: Vec<String> = snapshot.mg.keys().cloned().collect();
        for clip_id in selected_clip_ids {
            let Some(cache) = snapshot.mg.get(&clip_id) else {
                continue;
            };
            let clip = snapshot.project["tracks"].as_array().and_then(|tracks| {
                tracks.iter().find_map(|track| {
                    track["clips"].as_array().and_then(|clips| {
                        clips
                            .iter()
                            .find(|clip| clip["id"] == clip_id.as_str() && clip["type"] == "mg")
                    })
                })
            });
            let Some(clip) = clip else { continue };
            if clip.get("webScene").is_none() {
                continue;
            }
            let validation = (|| {
                let (scene_sha, context_hash, overrides_hash) =
                    crate::web_scene::expected_web_scene_identity(
                        self,
                        &self.root,
                        &snapshot,
                        clip,
                        &snapshot.canvas,
                    )?;
                let web = cache.determinants.web_scene.as_ref().ok_or_else(|| {
                    MediaError::new("MG_CACHE_STALE", "Web Scene cache has no scene identity")
                })?;
                if web["path"] != clip["webScene"]["path"]
                    || web["sha256"] != json!(scene_sha)
                    || web["contextHash"] != json!(context_hash)
                    || web["overridesHash"] != json!(overrides_hash)
                {
                    return Err(MediaError::new(
                        "MG_CACHE_STALE",
                        "Web Scene identity changed; re-render and re-ingest the scene",
                    ));
                }
                Ok(())
            })();
            match validation {
                Ok(()) => {}
                Err(error)
                    if allow_stale_clip == Some(clip_id.as_str())
                        && error.code == "MG_CACHE_STALE" =>
                {
                    snapshot.mg.remove(&clip_id);
                    removed_stale = true;
                }
                Err(error) => return Err(error),
            }
        }
        if removed_stale {
            // Recompute both identities only when validation actually omitted a stale binding.
            let bindings: BTreeMap<_, _> = snapshot
                .mg
                .iter()
                .map(|(id, c)| {
                    (
                        id.clone(),
                        json!({
                            "key":c.key,
                            "frameCount":c.frame_count,
                            "rawLocator":c.relative_path,
                            "rawBytes":c.raw_bytes,
                            "encodedLocator":c.encoded_relative_path,
                            "encodedCodec":c.encoded_codec,
                            "encodedBytes":c.encoded_bytes,
                            "frameHashes":c.frame_hashes,
                            "codecValidation":c.codec_validation,
                        }),
                    )
                })
                .collect();
            (snapshot.picture_determinant, snapshot.determinant) = compute_determinants(
                &snapshot.project,
                &snapshot.canvas,
                &snapshot.variant,
                bindings,
            )?;
        }
        Ok(snapshot)
    }
    pub fn decode_frame(
        &self,
        locator: &str,
        source_hash: &str,
        time_us: i64,
        width: u32,
        height: u32,
    ) -> Result<Frame> {
        let path = self.root.resolve(locator)?;
        let metadata = std::fs::metadata(&path)?;
        let index_key = format!("{locator}:{source_hash}");
        let pts = {
            let mut indices = self.indices.lock().unwrap();
            if let Some(p) = indices.get(&index_key) {
                if p.len != metadata.len() || p.modified != metadata.modified()? {
                    return Err(MediaError::new(
                        "SOURCE_CHANGED",
                        "immutable snapshot source was modified",
                    ));
                }
                p.pts.clone()
            } else {
                if crate::hash_file(&path)? != source_hash {
                    return Err(MediaError::new(
                        "SOURCE_CHANGED",
                        "source content hash mismatch",
                    ));
                }
                let p = Arc::new(self.ffmpeg.timestamps(&self.root, locator)?);
                if p.len() * 8 > 32 * 1024 * 1024 {
                    return Err(MediaError::new(
                        "RESOURCE_LIMIT",
                        "source PTS index exceeds 32 MiB",
                    ));
                }
                if indices.len() >= 64
                    || indices.values().map(|v| v.pts.len() * 8).sum::<usize>() + p.len() * 8
                        > 32 * 1024 * 1024
                {
                    indices.clear();
                }
                indices.insert(
                    index_key,
                    SourceIndex {
                        pts: p.clone(),
                        len: metadata.len(),
                        modified: metadata.modified()?,
                    },
                );
                p
            }
        };
        let index = pts
            .partition_point(|p| *p <= time_us)
            .checked_sub(1)
            .ok_or_else(|| {
                MediaError::new("SOURCE_GAP", "no displayed source frame at requested time")
            })?;
        let fit = self.fit_for(locator, source_hash, width, height);
        let key = format!("{source_hash}:{}:{width}:{height}:{fit:?}", pts[index]);
        if let Some(frame) = self.cache.lock().unwrap().get(&key) {
            return Ok(frame);
        }
        let frame = self
            .decoder
            .lock()
            .unwrap()
            .get(crate::stream::DecodeRequest {
                key: &format!("{source_hash}:{width}:{height}"),
                executable: &self.ffmpeg.executable,
                input: &path,
                index,
                pts: &pts,
                width,
                height,
                fit,
            })?;
        self.cache.lock().unwrap().insert(key, frame.clone());
        Ok(frame)
    }
    /// One compiled immutable plan for playback, inspection, capture and export.
    pub fn render_frame(&self, snapshot: &RenderSnapshot, time_us: i64) -> Result<Frame> {
        let frame = self.render_layers(snapshot, time_us, false)?;
        if let Some(grade) = snapshot
            .project
            .get("colorGrade")
            .map(crate::color_grade::resolve_color_grade)
            .transpose()?
            .flatten()
        {
            let mut rgba = frame.rgba.to_vec();
            crate::color_grade::apply_color_grade(
                &mut rgba,
                frame.width,
                frame.height,
                &grade,
                time_us as u64,
            );
            return Frame::new(frame.width, frame.height, rgba);
        }
        Ok(frame)
    }
    /// Live-action plate frame: the same base composite used by `render_depth_layers`, with
    /// every MG layer omitted. Footage/overlay layers are composited in order; subtitles and
    /// enabled overlays keep their existing explicit-renderer errors.
    pub fn plate_frame(&self, snapshot: &RenderSnapshot, time_us: i64) -> Result<Frame> {
        if time_us < 0 {
            return Err(MediaError::new(
                "INVALID_TIME",
                "negative timeline render time",
            ));
        }
        let (width, height) = dimensions(&snapshot.canvas)?;
        let active: Vec<_> = snapshot
            .layers
            .iter()
            .filter(|layer| time_us >= layer.start && time_us < layer.start + layer.duration)
            .filter(|layer| layer.clip["type"] != "mg")
            .collect();
        let mut base = vec![0u8; frame_bytes(width, height)?];
        for layer in active {
            let (frame, x, y) = self.depth_layer_frame(snapshot, layer, time_us, width, height)?;
            composite(&mut base, width, height, &frame, x, y);
        }
        Frame::new(width, height, base)
    }
    /// Actual active MG/subtitle foreground alpha, without footage backgrounds.
    pub(crate) fn render_foreground_frame(
        &self,
        snapshot: &RenderSnapshot,
        time_us: i64,
    ) -> Result<Frame> {
        self.render_layers(snapshot, time_us, true)
    }
    fn render_layers(
        &self,
        snapshot: &RenderSnapshot,
        time_us: i64,
        foreground_only: bool,
    ) -> Result<Frame> {
        if time_us < 0 {
            return Err(MediaError::new(
                "INVALID_TIME",
                "negative timeline render time",
            ));
        }
        let (width, height) = dimensions(&snapshot.canvas)?;
        let active: Vec<_> = snapshot
            .layers
            .iter()
            .filter(|l| time_us >= l.start && time_us < l.start + l.duration)
            .filter(|l| {
                !foreground_only || matches!(l.clip["type"].as_str(), Some("mg") | Some("subtitle"))
            })
            .collect();
        if !foreground_only
            && active.iter().any(|layer| {
                layer.clip["type"] == "mg" && layer.clip["depthLayer"] == "behind_subject"
            })
        {
            return self.render_depth_layers(snapshot, time_us, &active, width, height);
        }
        let mut output = None;
        for layer in &active {
            let clip = &layer.clip;
            let (frame, x, y) = match clip["type"].as_str().unwrap() {
                "footage" => {
                    let rate = &clip["playbackRate"];
                    let source = i128::from(nle_core::timeline::micros(&clip["sourceInMicros"])?)
                        + i128::from(time_us - layer.start)
                            * i128::from(rate["numerator"].as_i64().unwrap())
                            / i128::from(rate["denominator"].as_i64().unwrap());
                    let source = i64::try_from(source)
                        .map_err(|_| MediaError::new("INVALID_TIME", "source overflow"))?;
                    let rect = clip.get("transform");
                    let rw = rect.map_or(width, |r| {
                        (r["width"].as_f64().unwrap() * f64::from(width)).round() as u32
                    });
                    let rh = rect.map_or(height, |r| {
                        (r["height"].as_f64().unwrap() * f64::from(height)).round() as u32
                    });
                    if rw == 0 || rh == 0 {
                        continue;
                    }
                    let frame = self.decode_planned(layer, source, (rw, rh))?;
                    (
                        frame,
                        rect.map_or(0, |r| {
                            (r["x"].as_f64().unwrap() * f64::from(width)).round() as u32
                        }),
                        rect.map_or(0, |r| {
                            (r["y"].as_f64().unwrap() * f64::from(height)).round() as u32
                        }),
                    )
                }
                "mg" => {
                    let cache = snapshot
                        .mg
                        .get(clip["id"].as_str().unwrap())
                        .ok_or_else(|| {
                            MediaError::new(
                                "MG_CACHE_MISSING",
                                "B must bake and bind deterministic RGBA output before rendering",
                            )
                        })?;
                    let fps = &snapshot.project["timebase"]["fps"];
                    let index = (i128::from(time_us - layer.start)
                        * i128::from(fps["numerator"].as_i64().unwrap())
                        / (1_000_000 * i128::from(fps["denominator"].as_i64().unwrap())))
                        as u64;
                    let frame = cache.frame(&self.root, index)?;
                    if clip["depthLayer"] == "behind_subject" {
                        validate_behind_subject_frame(&frame.rgba, index)?;
                    }
                    (frame, 0, 0)
                }
                "overlay" if clip["enabled"] == false => continue,
                "subtitle" => {
                    return Err(MediaError::new(
                        "SUBTITLE_RENDERER_REQUIRED",
                        "supply B raster output",
                    ))
                }
                "overlay" => {
                    return Err(MediaError::new(
                        "OVERLAY_EVALUATION_REQUIRED",
                        "evaluate variant explicitly before rendering overlay",
                    ))
                }
                _ => continue,
            };
            if active.len() == 1
                && x == 0
                && y == 0
                && frame.width == width
                && frame.height == height
                && frame
                    .rgba
                    .chunks_exact(4)
                    .all(|p| p[3] != 0 || p[..3] == [0, 0, 0])
            {
                return Ok(frame);
            }
            let bytes = frame_bytes(width, height)?;
            composite(
                output.get_or_insert_with(|| vec![0; bytes]),
                width,
                height,
                &frame,
                x,
                y,
            );
        }
        Frame::new(
            width,
            height,
            output.unwrap_or_else(|| vec![0; (width * height * 4) as usize]),
        )
    }
    /// Shared depth-layered composite used by preview, capture, audit and export:
    /// background footage -> behind_subject MG -> masked subject foreground -> above_subject MG.
    fn render_depth_layers(
        &self,
        snapshot: &RenderSnapshot,
        time_us: i64,
        active: &[&RenderLayer],
        width: u32,
        height: u32,
    ) -> Result<Frame> {
        let mut base = vec![0u8; crate::render::frame_bytes(width, height)?];
        let mut has_footage = false;
        for layer in active {
            let clip = &layer.clip;
            let kind = clip["type"].as_str().unwrap_or("");
            if kind == "mg" {
                continue;
            }
            let (frame, x, y) = self.depth_layer_frame(snapshot, layer, time_us, width, height)?;
            if kind == "footage" {
                has_footage = true;
            }
            composite(&mut base, width, height, &frame, x, y);
        }
        if !has_footage {
            return Err(MediaError::new(
                "SEGMENTATION_UNAVAILABLE",
                "behind_subject compositing requires an active footage background",
            ));
        }
        let mut behind = base.clone();
        for layer in active {
            if layer.clip["type"] == "mg" && layer.clip["depthLayer"] == "behind_subject" {
                let (frame, x, y) =
                    self.depth_layer_frame(snapshot, layer, time_us, width, height)?;
                composite(&mut behind, width, height, &frame, x, y);
            }
        }
        let base_frame = Frame::new(width, height, base)?;
        let mask = crate::matte::segment_person_mask(
            &self.root,
            &base_frame,
            crate::matte::SEGMENT_QUALITY,
        )?;
        let subject = crate::matte::masked_subject_frame(&base_frame, &mask)?;
        composite(&mut behind, width, height, &subject, 0, 0);
        for layer in active {
            if layer.clip["type"] == "mg" && layer.clip["depthLayer"] != "behind_subject" {
                let (frame, x, y) =
                    self.depth_layer_frame(snapshot, layer, time_us, width, height)?;
                composite(&mut behind, width, height, &frame, x, y);
            }
        }
        Frame::new(width, height, behind)
    }

    fn depth_layer_frame(
        &self,
        snapshot: &RenderSnapshot,
        layer: &RenderLayer,
        time_us: i64,
        width: u32,
        height: u32,
    ) -> Result<(Frame, u32, u32)> {
        let clip = &layer.clip;
        match clip["type"].as_str().unwrap_or("") {
            "footage" => {
                let rate = &clip["playbackRate"];
                let source = i128::from(nle_core::timeline::micros(&clip["sourceInMicros"])?)
                    + i128::from(time_us - layer.start)
                        * i128::from(rate["numerator"].as_i64().unwrap())
                        / i128::from(rate["denominator"].as_i64().unwrap());
                let source = i64::try_from(source)
                    .map_err(|_| MediaError::new("INVALID_TIME", "source overflow"))?;
                let rect = clip.get("transform");
                let rw = rect.map_or(width, |r| {
                    (r["width"].as_f64().unwrap() * f64::from(width)).round() as u32
                });
                let rh = rect.map_or(height, |r| {
                    (r["height"].as_f64().unwrap() * f64::from(height)).round() as u32
                });
                if rw == 0 || rh == 0 {
                    return Err(MediaError::new(
                        "INVALID_CANVAS",
                        "footage transform is empty",
                    ));
                }
                let frame = self.decode_planned(layer, source, (rw, rh))?;
                let x = rect.map_or(0, |r| {
                    (r["x"].as_f64().unwrap() * f64::from(width)).round() as u32
                });
                let y = rect.map_or(0, |r| {
                    (r["y"].as_f64().unwrap() * f64::from(height)).round() as u32
                });
                Ok((frame, x, y))
            }
            "mg" => {
                let cache = snapshot
                    .mg
                    .get(clip["id"].as_str().unwrap())
                    .ok_or_else(|| {
                        MediaError::new(
                            "MG_CACHE_MISSING",
                            "B must bake and bind deterministic RGBA output before rendering",
                        )
                    })?;
                let fps = &snapshot.project["timebase"]["fps"];
                let index = (i128::from(time_us - layer.start)
                    * i128::from(fps["numerator"].as_i64().unwrap())
                    / (1_000_000 * i128::from(fps["denominator"].as_i64().unwrap())))
                    as u64;
                let frame = cache.frame(&self.root, index)?;
                if clip["depthLayer"] == "behind_subject" {
                    validate_behind_subject_frame(&frame.rgba, index)?;
                }
                Ok((frame, 0, 0))
            }
            "overlay" if clip["enabled"] == false => Err(MediaError::new(
                "OVERLAY_EVALUATION_REQUIRED",
                "disabled overlay should not be active",
            )),
            "subtitle" => Err(MediaError::new(
                "SUBTITLE_RENDERER_REQUIRED",
                "supply B raster output",
            )),
            "overlay" => Err(MediaError::new(
                "OVERLAY_EVALUATION_REQUIRED",
                "evaluate variant explicitly before rendering overlay",
            )),
            _ => Err(MediaError::new("INVALID_CLIP", "unsupported layer type")),
        }
    }

    /// Cross-aspect-ratio footage (portrait source in a landscape canvas or the
    /// reverse) is fitted with `ContainBlur` so the whole subject stays in frame
    /// over a blurred fill of itself instead of a center crop that can cut off a
    /// speaker's head. Same-orientation footage keeps the `Cover` fill.
    fn fit_for(
        &self,
        locator: &str,
        source_hash: &str,
        width: u32,
        height: u32,
    ) -> crate::stream::Fit {
        match self.source_size(locator, source_hash) {
            Some((source_width, source_height))
                if (source_width < source_height) != (width < height) =>
            {
                crate::stream::Fit::ContainBlur
            }
            _ => crate::stream::Fit::Cover,
        }
    }
    /// Source pixel size of an immutable source, probed once and cached by content
    /// hash. `None` when the probe cannot report video dimensions; callers then
    /// keep `Fit::Cover`.
    fn source_size(&self, locator: &str, source_hash: &str) -> Option<(u32, u32)> {
        if let Some(size) = self.sizes.lock().unwrap().get(source_hash) {
            return *size;
        }
        let size = self
            .ffmpeg
            .probe(&self.root, locator)
            .ok()
            .and_then(|probe| {
                probe["streams"].as_array()?.iter().find_map(|stream| {
                    if stream["kind"] != "video" {
                        return None;
                    }
                    let width = u32::try_from(stream["width"].as_u64()?).ok()?;
                    let height = u32::try_from(stream["height"].as_u64()?).ok()?;
                    (width > 0 && height > 0).then_some((width, height))
                })
            });
        let mut sizes = self.sizes.lock().unwrap();
        if sizes.len() >= 256 {
            sizes.clear();
        }
        sizes.insert(source_hash.to_owned(), size);
        size
    }
    fn decode_planned(&self, layer: &RenderLayer, time: i64, size: (u32, u32)) -> Result<Frame> {
        let asset = layer.asset.as_ref().unwrap();
        let source = layer.source.as_ref().unwrap();
        let path = self.root.resolve(asset["relativePath"].as_str().unwrap())?;
        let metadata = std::fs::metadata(&path)?;
        if source.len != metadata.len() || source.modified != metadata.modified()? {
            return Err(MediaError::new(
                "SOURCE_CHANGED",
                "immutable snapshot source changed",
            ));
        }
        let index = source
            .pts
            .partition_point(|p| *p <= time)
            .checked_sub(1)
            .ok_or_else(|| MediaError::new("SOURCE_GAP", "no displayed source frame"))?;
        let hash = asset["contentHash"].as_str().unwrap();
        let (width, height) = size;
        let fit = self.fit_for(asset["relativePath"].as_str().unwrap(), hash, width, height);
        let key = format!("{hash}:{}:{width}:{height}:{fit:?}", source.pts[index]);
        if let Some(frame) = self.cache.lock().unwrap().get(&key) {
            return Ok(frame);
        }
        let frame = self
            .decoder
            .lock()
            .unwrap()
            .get(crate::stream::DecodeRequest {
                key: &format!("{hash}:{width}:{height}"),
                executable: &self.ffmpeg.executable,
                input: &path,
                index,
                pts: &source.pts,
                width,
                height,
                fit,
            })?;
        self.cache.lock().unwrap().insert(key, frame.clone());
        Ok(frame)
    }
    pub fn export_lossless(
        &self,
        snapshot: &RenderSnapshot,
        locator: &str,
        start_us: i64,
        end_us: i64,
    ) -> Result<Value> {
        self.export_lossless_with_voice(snapshot, locator, start_us, end_us, &[])
    }
    pub fn export_lossless_with_voice(
        &self,
        snapshot: &RenderSnapshot,
        locator: &str,
        start_us: i64,
        end_us: i64,
        voice: &[crate::audio::VoiceInterval],
    ) -> Result<Value> {
        self.export_with_progress(snapshot, locator, start_us, end_us, voice, |_, _, _| {})
    }
    pub fn export_with_progress(
        &self,
        snapshot: &RenderSnapshot,
        locator: &str,
        start_us: i64,
        end_us: i64,
        voice: &[crate::audio::VoiceInterval],
        progress: impl Fn(&str, u64, u64) + Sync,
    ) -> Result<Value> {
        self.export_profile(
            crate::export::ExportRequest {
                snapshot,
                locator,
                start_us,
                end_us,
                voice,
                profile: crate::export::ExportProfile::Ffv1,
            },
            progress,
        )
    }
    pub fn export_reference_spooled(
        &self,
        snapshot: &RenderSnapshot,
        locator: &str,
        start_us: i64,
        end_us: i64,
        voice: &[crate::audio::VoiceInterval],
        progress: impl Fn(&str, u64, u64),
    ) -> Result<Value> {
        if start_us < 0 || end_us <= start_us || !locator.ends_with(".mkv") {
            return Err(MediaError::new(
                "INVALID_EXPORT",
                "lossless export requires positive range and .mkv destination",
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
        let (width, height) = dimensions(&snapshot.canvas)?;
        let bytes = frame_bytes(width, height)?;
        if count > 100_000
            || count
                .checked_mul(bytes as u64)
                .map_or(true, |v| v > 8 * 1024 * 1024 * 1024)
        {
            return Err(MediaError::new(
                "RESOURCE_LIMIT",
                "reference export raw spool exceeds 8 GiB/100000 frames",
            ));
        }
        progress("render", 0, count);
        let raw = crate::temporary_sibling(&output.with_extension("rgba"))?;
        let audio = raw.with_extension("f32le");
        let staged = raw.with_extension("mkv");
        let result = (|| {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&raw)?;
            let mut hashes = Vec::new();
            for k in 0..count {
                let at = start_us
                    + i64::try_from((i128::from(k) * 1_000_000 * d + n - 1) / n)
                        .map_err(|_| MediaError::new("INVALID_TIME", "export time overflow"))?;
                let frame = self.render_frame(snapshot, at)?;
                file.write_all(&frame.rgba)?;
                hashes.push(frame.hash());
                progress("render", k + 1, count);
            }
            file.sync_all()?;
            drop(file);
            progress("mixAudio", count, count);
            let pcm = crate::audio::mix_project(self, snapshot, start_us, end_us, voice)?;
            let mut sound = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&audio)?;
            for sample in pcm {
                sound.write_all(&sample.to_le_bytes())?;
            }
            drop(sound);
            let args = vec![
                "-n".into(),
                "-f".into(),
                "rawvideo".into(),
                "-pixel_format".into(),
                "rgba".into(),
                "-video_size".into(),
                format!("{}x{}", snapshot.canvas["width"], snapshot.canvas["height"]).into(),
                "-framerate".into(),
                format!("{}/{}", fps["numerator"], fps["denominator"]).into(),
                "-i".into(),
                raw.as_os_str().to_owned(),
                "-f".into(),
                "f32le".into(),
                "-ar".into(),
                "48000".into(),
                "-ac".into(),
                "2".into(),
                "-i".into(),
                audio.as_os_str().to_owned(),
                "-c:v".into(),
                "ffv1".into(),
                "-pix_fmt".into(),
                "bgra".into(),
                "-c:a".into(),
                "pcm_f32le".into(),
                "-threads".into(),
                "2".into(),
                "-color_primaries".into(),
                "bt709".into(),
                "-color_trc".into(),
                "iec61966-2-1".into(),
                staged.as_os_str().to_owned(),
            ];
            progress("encode", count, count);
            self.ffmpeg.run(&args, None, 1024)?;
            std::fs::hard_link(&staged, &output).map_err(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    MediaError::new("OUTPUT_EXISTS", "destination appeared during export")
                } else {
                    MediaError::from(e)
                }
            })?;
            progress("complete", count, count);
            Ok(
                json!({"relativePath":locator,"frameCount":count,"frameHashes":hashes,"contentHash":crate::hash_file(&output)?,"revision":snapshot.project["revision"],"pipeline":"preview-frame-export-shared","codec":"ffv1","colorSpace":"sRGB","referenceSpoolBytes":count*bytes as u64}),
            )
        })();
        for path in [&raw, &audio, &staged] {
            if path.exists() {
                std::fs::remove_file(path)?;
            }
        }
        result
    }
    pub fn write_png(&self, frame: &Frame, locator: &str) -> Result<Value> {
        let path = self.root.output(locator)?;
        if path.exists() {
            return Err(MediaError::new("OUTPUT_EXISTS", "PNG destination exists"));
        }
        let args = vec![
            "-n".into(),
            "-f".into(),
            "rawvideo".into(),
            "-pixel_format".into(),
            "rgba".into(),
            "-video_size".into(),
            format!("{}x{}", frame.width, frame.height).into(),
            "-i".into(),
            "pipe:0".into(),
            "-frames:v".into(),
            "1".into(),
            path.as_os_str().to_owned(),
        ];
        self.ffmpeg.run(&args, Some(frame.rgba.to_vec()), 1024)?;
        Ok(
            json!({"relativePath":locator,"sha256":crate::hash_file(&path)?,"rgbaHash":frame.hash(),"width":frame.width,"height":frame.height}),
        )
    }
}
