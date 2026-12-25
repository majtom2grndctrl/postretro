// Tool-facing static frame-capture scene vocabulary and validation.
// See: context/lib/rendering_pipeline.md §7.8

use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
use postretro_render_cpu::fluid_surface::reflection_style::FluidReflectionStyle;
use postretro_render_cpu::frame_uniforms::SpecularStyle;
use postretro_render_cpu::lightmap_pool::PerPool;
use serde::Deserialize;
use thiserror::Error;

use super::ghosts::{CaptureGhostStyle, CaptureGhostTransparency, validate_ghost_styles};
use crate::render::LightTermMask;

/// Default horizontal field of view in degrees, matching `camera::HFOV`.
pub(crate) const DEFAULT_FOV_DEG: f32 = 100.0;
use crate::camera::{MAX_FOV_DEG, MIN_FOV_DEG};
const MAX_ABS_PITCH_DEG: f32 = 89.0;
const MAX_CAPTURE_DIMENSION: u32 = 8192;
pub(super) const MAX_MEASUREMENT_WARMUP_FRAMES: u32 = 10_000;
pub(super) const MAX_MEASUREMENT_SAMPLE_FRAMES: u32 = 100_000;
// Capture overrides are linear HDR radiance. Six stops above unit white
// cover diagnostic lighting while leaving roughly 1023x headroom below the
// Rgba16Float atlas/scene ceiling (65504) for transport and accumulation.
// This is a capture-authoring budget, not a new scripting intensity limit.
const MAX_FORCED_RADIANCE: f32 = 64.0;
/// Upper bound on a capture's reflection march step budget: well past the
/// ultra preset, short of a runaway march stalling the GPU.
const MAX_REFLECTION_MARCH_STEPS: u32 = 4096;
/// Bounds on a capture's Surface Depth range: the reach the player's switch
/// turns on, and a floor below the authored distances for measuring.
const MIN_SURFACE_DEPTH_RANGE: f32 = 0.25;
const MAX_SURFACE_DEPTH_RANGE: f32 = 10.0;

/// A deterministic capture of world geometry and authored receivers.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) struct CaptureScene {
    pub(crate) map: String,
    pub(crate) camera: CameraPose,
    pub(crate) resolution: [u32; 2],
    pub(crate) output: String,
    pub(crate) force_active: Option<Vec<ForcedAnimLight>>,
    /// Capture-only fixed crossfade values for animated-baked and
    /// compiler-selected static promotion. A one-frame capture cannot advance
    /// the normal ramp, so these expose known `(1 - w)` / `w` splits for
    /// same-adapter golden comparisons.
    pub(crate) force_promotion: Option<Vec<ForcedPromotion>>,
    /// Exactness oracle for streamed SH compose. This is capture-only and
    /// defaults off so ordinary scenes exercise the shipped sampled-row gate.
    #[serde(default)]
    pub(crate) force_full_resident_sh_compose: bool,
    /// Optional stepped-frame measurement. Warmup and samples advance renderer
    /// animation at fixed 1/60-second steps; omission keeps the single readback.
    pub(crate) measurement: Option<CaptureMeasurement>,
    /// Capture-only light-term mask, as `LightTermMask` bits (bit 3 static
    /// baked direct, bit 6 specular, ...). Omitted keeps every term, so a
    /// capture can drop terms without dev-tools.
    pub(crate) light_term_mask: Option<u32>,
    /// Capture-only forced lightmap misses: these streamed block ids stay
    /// non-resident through the capture. Requires a streamed lightmap.
    #[serde(default)]
    pub(crate) force_missing_lightmap_blocks: Vec<u32>,
    /// Capture-only first generation of the streamed lightmap pool, in
    /// layers: that generation's size and nothing else. Omitted sizes the pool
    /// from the level's id 58. Requires a streamed lightmap.
    pub(crate) lightmap_pool_layers: Option<u32>,
    /// As `lightmap_pool_layers`, for the mask pool.
    pub(crate) mask_pool_layers: Option<u32>,
    /// Capture-only fluid reflection tier, by the player option's names:
    /// `"off"`, `"low"`, `"medium"`, `"high"`, `"very_high"` or `"ultra"`.
    /// Read from this scene file alone, never from player options, so one
    /// binary times every tier. Omitted keeps the renderer's default, high.
    pub(crate) reflection_quality: Option<CaptureReflectionQuality>,
    /// Capture-only Surface Depth range: a multiplier on every material's fade
    /// distance, 0.25 to 10. A number and not the player's switch, so a
    /// measurement can use any reach. Omitted renders at 1.0, the distances the
    /// materials author, and not at the reach players see, so frames taken
    /// before that reach grew still compare.
    pub(crate) surface_depth_range: Option<f32>,
    /// Capture-only fluid reflection style, `"pixel"` or `"smooth"`. Capture
    /// loads no mod manifest, so this stands in for `render.reflections.style`.
    /// Omitted keeps the renderer's default, pixel.
    pub(crate) reflection_style: Option<CaptureReflectionStyle>,
    /// Capture-only specular style, `"pixel"` or `"smooth"`. Capture loads no
    /// mod manifest, so this stands in for `render.specular.style`. Omitted
    /// keeps the renderer's default, pixel; an unknown name rejects the scene.
    pub(crate) specular_style: Option<CaptureSpecularStyle>,
    /// Capture-only overrides on the tier's screen-space preset, applied
    /// after `reflection_quality`. Every member is optional. Ignored, with a
    /// warning, at a tier that runs no screen-space layer (off, low).
    pub(crate) reflection_march: Option<CaptureReflectionMarch>,
    /// Capture-only overrides on the tier's planar preset, plus the mirror
    /// crop switch. Planar runs exactly when `reflection_quality` is
    /// `very_high` or `ultra`, as in play; ignored, with a warning, below.
    pub(crate) planar_reflection: Option<super::planar::CapturePlanarReflection>,
    /// Capture-only ghost styles the map's `ghost_link` styles resolve
    /// against. Capture loads no mod manifest, so this stands in for
    /// `ghostStyles`. Omitted, every link presents the floor style with no
    /// warning; given, a link naming a style it lacks presents the floor and
    /// warns once, as at a level install.
    pub(crate) ghost_styles: Option<Vec<CaptureGhostStyle>>,
    /// Capture-only ghost transparency, `"blend"` or `"dither"`, standing in
    /// for `render.ghosts`. Omitted keeps the renderer's default, blend.
    pub(crate) ghost_transparency: Option<CaptureGhostTransparency>,
    /// Capture-only forced mover travel: each named mover rests at travel
    /// fraction `t` (0 at its first waypoint, 1 at its last, by arc length).
    /// This sets its whole pose: drawn geometry, shadow casters, occluder
    /// bounds, the portal seal at t = 0, and the travel state the game would
    /// hand the renderer at that phase, its author ramp applied. Movers not
    /// named rest at their seeded pose with no travel state, as before.
    pub(crate) force_movers: Option<Vec<ForcedMover>>,
    /// Capture-only glow every placed prop declares, and the time to show it
    /// at. Capture runs no scripts, so this stands in for a `glow`. Omitted
    /// leaves every model's glow as its materials author it.
    pub(crate) model_glow: Option<super::model_glow::CaptureModelGlow>,
    /// Capture-only changes to the example sky that faces in `sky/rooftop`
    /// wear. Omitted leaves it whole, every control at its start value.
    pub(crate) sky: Option<super::sky::CaptureSky>,
}

/// One mover a capture scene holds at a travel fraction.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ForcedMover {
    /// The `kinematic_mover`'s authored `name`.
    pub(crate) name: String,
    /// Arc-length travel fraction in `[0, 1]`, before the author ramp.
    pub(crate) t: f32,
}

impl CaptureScene {
    /// The scene's light-term mask; validated bits only.
    pub(crate) fn light_term_mask(&self) -> Option<LightTermMask> {
        self.light_term_mask.map(light_term_mask_from_bits)
    }

    /// The scene's first generation for each streamed pool, where it sets one.
    pub(crate) fn lightmap_first_generation(&self) -> PerPool<Option<u32>> {
        PerPool {
            lightmap: self.lightmap_pool_layers,
            mask: self.mask_pool_layers,
        }
    }
}

/// A capture scene's reflection tier: the player option's vocabulary, mapped
/// here to the renderer's without reading player options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CaptureReflectionQuality {
    Off,
    Low,
    Medium,
    High,
    VeryHigh,
    Ultra,
}

impl CaptureReflectionQuality {
    pub(crate) const fn renderer(self) -> FluidReflectionQuality {
        match self {
            Self::Off => FluidReflectionQuality::Off,
            Self::Low => FluidReflectionQuality::Low,
            Self::Medium => FluidReflectionQuality::Medium,
            Self::High => FluidReflectionQuality::High,
            Self::VeryHigh => FluidReflectionQuality::VeryHigh,
            Self::Ultra => FluidReflectionQuality::Ultra,
        }
    }
}

/// A capture scene's reflection style: the manifest's vocabulary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CaptureReflectionStyle {
    Pixel,
    Smooth,
}

impl CaptureReflectionStyle {
    pub(crate) const fn renderer(self) -> FluidReflectionStyle {
        match self {
            Self::Pixel => FluidReflectionStyle::Pixel,
            Self::Smooth => FluidReflectionStyle::Smooth,
        }
    }
}

/// A capture scene's specular style: the manifest's vocabulary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CaptureSpecularStyle {
    Pixel,
    Smooth,
}

impl CaptureSpecularStyle {
    pub(crate) const fn renderer(self) -> SpecularStyle {
        match self {
            Self::Pixel => SpecularStyle::Pixel,
            Self::Smooth => SpecularStyle::Smooth,
        }
    }
}

/// Overrides on the tier's screen-space preset, each optional: the target's
/// per-axis `fraction` of the scene extent in (0, 1] (sized as a tier's,
/// rounded up and at least 1×1), the march's `steps` per ray in
/// 1..=4096, its stride `divisor` (scene rows per full-resolution pixel of
/// stride, at least 1), and its hit band's `thickness` in metres, finite and
/// at least 0.
#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) struct CaptureReflectionMarch {
    pub(crate) fraction: Option<f32>,
    pub(crate) steps: Option<u32>,
    pub(crate) divisor: Option<u32>,
    pub(crate) thickness: Option<f32>,
}

fn light_term_mask_from_bits(bits: u32) -> LightTermMask {
    let mut mask = LightTermMask::ALL;
    for term in LightTermMask::ALL_TERMS {
        mask.set_enabled(term, bits & term.bits() != 0);
    }
    mask
}

/// Author-controlled output and bounds for a stepped capture measurement.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) struct CaptureMeasurement {
    pub(crate) report: String,
    pub(crate) warmup_frames: u32,
    pub(crate) sample_frames: u32,
}

/// An authored, single-instant active state for tagged baked animated lights.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) struct ForcedAnimLight {
    pub(crate) tag: String,
    pub(crate) radiance: [f32; 3],
}

/// A capture-only requested promotion weight for each light matching `tag`:
/// a section-45 animated baked light or a compiler-selected static light
/// (`EntityShadowLights`). It never changes gameplay state or normal pool
/// ranking, and fails the capture when a matched light holds no slot.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) struct ForcedPromotion {
    pub(crate) tag: String,
    pub(crate) weight: f32,
}

/// Static camera pose expressed in degrees for author-facing JSON.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) struct CameraPose {
    pub(crate) position: [f32; 3],
    pub(crate) yaw_deg: f32,
    pub(crate) pitch_deg: f32,
    #[serde(default = "default_fov_deg")]
    pub(crate) fov_deg: f32,
}

const fn default_fov_deg() -> f32 {
    DEFAULT_FOV_DEG
}

#[derive(Debug, Error)]
pub(crate) enum SceneError {
    #[error("invalid capture scene: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("invalid capture scene: map must not be empty")]
    EmptyMap,
    #[error("invalid capture scene: output must not be empty")]
    EmptyOutput,
    #[error("invalid capture scene: measurement report must not be empty")]
    EmptyMeasurementReport,
    #[error("invalid capture scene: measurement warmup_frames must be in 1..=10000, got {value}")]
    MeasurementWarmupFramesOutOfRange { value: u32 },
    #[error("invalid capture scene: measurement sample_frames must be in 1..=100000, got {value}")]
    MeasurementSampleFramesOutOfRange { value: u32 },
    #[error("invalid capture scene: force_active tag must not be empty")]
    EmptyForcedAnimLightTag,
    #[error("invalid capture scene: force_promotion tag must not be empty")]
    EmptyForcedPromotionTag,
    #[error("invalid capture scene: force_active radiance must be finite")]
    NonFiniteForcedAnimLightRadiance,
    #[error(
        "invalid capture scene: force_active radiance channels must be in 0..={MAX_FORCED_RADIANCE}, got {value}"
    )]
    ForcedAnimLightRadianceOutOfRange { value: f32 },
    #[error("invalid capture scene: force_movers name must not be empty")]
    EmptyForcedMoverName,
    #[error("invalid capture scene: force_movers names mover `{0}` twice")]
    DuplicateForcedMover(String),
    #[error("invalid capture scene: force_movers t must be finite and in 0.0..=1.0, got {value}")]
    ForcedMoverTOutOfRange { value: f32 },
    #[error("invalid capture scene: force_promotion weight must be finite")]
    NonFiniteForcedPromotionWeight,
    #[error("invalid capture scene: force_promotion weight must be in 0.0..=1.0, got {value}")]
    ForcedPromotionWeightOutOfRange { value: f32 },
    #[error(
        "invalid capture scene: fov_deg must be between {MIN_FOV_DEG} and {MAX_FOV_DEG}, got {value}"
    )]
    FovOutOfRange { value: f32 },
    #[error(
        "invalid capture scene: resolution dimensions must be in 1..={MAX_CAPTURE_DIMENSION}, got {width}x{height}"
    )]
    ResolutionOutOfRange { width: u32, height: u32 },
    #[error("invalid capture scene: camera position, yaw_deg, and pitch_deg must be finite")]
    NonFiniteCamera,
    #[error(
        "invalid capture scene: pitch_deg must be between -{MAX_ABS_PITCH_DEG} and {MAX_ABS_PITCH_DEG}, got {value}"
    )]
    PitchOutOfRange { value: f32 },
    #[error("invalid capture scene: camera position is too large to form a stable view matrix")]
    DegenerateCamera,
    #[error(
        "invalid capture scene: light_term_mask {bits:#x} sets bits outside the wired terms {:#x}",
        LightTermMask::ALL.bits()
    )]
    LightTermMaskOutOfRange { bits: u32 },
    #[error("invalid capture scene: lightmap_pool_layers and mask_pool_layers must be at least 1")]
    LightmapPoolLayersZero,
    #[error(
        "invalid capture scene: surface_depth_range must be finite and in {MIN_SURFACE_DEPTH_RANGE}..={MAX_SURFACE_DEPTH_RANGE}, got {value}"
    )]
    SurfaceDepthRangeOutOfRange { value: f32 },
    #[error("invalid capture scene: reflection_march fraction must be finite")]
    NonFiniteReflectionFraction,
    #[error("invalid capture scene: reflection_march fraction must be in (0.0, 1.0], got {value}")]
    ReflectionFractionOutOfRange { value: f32 },
    #[error(
        "invalid capture scene: reflection_march steps must be in 1..={MAX_REFLECTION_MARCH_STEPS}, got {value}"
    )]
    ReflectionStepsOutOfRange { value: u32 },
    #[error("invalid capture scene: reflection_march divisor must be at least 1")]
    ReflectionDivisorZero,
    #[error("invalid capture scene: reflection_march thickness must be finite")]
    NonFiniteReflectionThickness,
    #[error("invalid capture scene: reflection_march thickness must be at least 0, got {value}")]
    ReflectionThicknessNegative { value: f32 },
    #[error("invalid capture scene: model_glow {0}")]
    InvalidModelGlow(&'static str),
    #[error("invalid capture scene: planar_reflection {0}")]
    InvalidPlanarReflection(&'static str),
    #[error("invalid capture scene: ghost_styles[{index}].{field} {requirement}, got {got}")]
    GhostStyleField {
        index: usize,
        field: &'static str,
        requirement: &'static str,
        got: String,
    },
    #[error(
        "invalid capture scene: ghost_styles[{index}].name repeats an earlier style's name `{name}`"
    )]
    DuplicateGhostStyle { index: usize, name: String },
}

/// Parse a scene document and validate all GPU-independent authoring limits.
pub(crate) fn parse_scene(json: &str) -> Result<CaptureScene, SceneError> {
    let scene: CaptureScene = serde_json::from_str(json)?;
    validate_scene(&scene)?;
    Ok(scene)
}

fn validate_reflection_march(march: &CaptureReflectionMarch) -> Result<(), SceneError> {
    if let Some(value) = march.fraction {
        if !value.is_finite() {
            return Err(SceneError::NonFiniteReflectionFraction);
        }
        if !(value > 0.0 && value <= 1.0) {
            return Err(SceneError::ReflectionFractionOutOfRange { value });
        }
    }
    if let Some(value) = march.steps
        && !(1..=MAX_REFLECTION_MARCH_STEPS).contains(&value)
    {
        return Err(SceneError::ReflectionStepsOutOfRange { value });
    }
    if march.divisor == Some(0) {
        return Err(SceneError::ReflectionDivisorZero);
    }
    if let Some(value) = march.thickness {
        if !value.is_finite() {
            return Err(SceneError::NonFiniteReflectionThickness);
        }
        if value < 0.0 {
            return Err(SceneError::ReflectionThicknessNegative { value });
        }
    }
    Ok(())
}

fn validate_scene(scene: &CaptureScene) -> Result<(), SceneError> {
    if scene.map.trim().is_empty() {
        return Err(SceneError::EmptyMap);
    }
    if scene.output.trim().is_empty() {
        return Err(SceneError::EmptyOutput);
    }
    if let Some(measurement) = &scene.measurement {
        if measurement.report.trim().is_empty() {
            return Err(SceneError::EmptyMeasurementReport);
        }
        if !(1..=MAX_MEASUREMENT_WARMUP_FRAMES).contains(&measurement.warmup_frames) {
            return Err(SceneError::MeasurementWarmupFramesOutOfRange {
                value: measurement.warmup_frames,
            });
        }
        if !(1..=MAX_MEASUREMENT_SAMPLE_FRAMES).contains(&measurement.sample_frames) {
            return Err(SceneError::MeasurementSampleFramesOutOfRange {
                value: measurement.sample_frames,
            });
        }
    }
    if let Some(forced_lights) = &scene.force_active {
        for light in forced_lights {
            if light.tag.trim().is_empty() {
                return Err(SceneError::EmptyForcedAnimLightTag);
            }
            if !light.radiance.into_iter().all(f32::is_finite) {
                return Err(SceneError::NonFiniteForcedAnimLightRadiance);
            }
            for value in light.radiance {
                if !(0.0..=MAX_FORCED_RADIANCE).contains(&value) {
                    return Err(SceneError::ForcedAnimLightRadianceOutOfRange { value });
                }
            }
        }
    }
    if let Some(forced_promotions) = &scene.force_promotion {
        for promotion in forced_promotions {
            if promotion.tag.trim().is_empty() {
                return Err(SceneError::EmptyForcedPromotionTag);
            }
            if !promotion.weight.is_finite() {
                return Err(SceneError::NonFiniteForcedPromotionWeight);
            }
            if !(0.0..=1.0).contains(&promotion.weight) {
                return Err(SceneError::ForcedPromotionWeightOutOfRange {
                    value: promotion.weight,
                });
            }
        }
    }
    if let Some(movers) = &scene.force_movers {
        for (index, mover) in movers.iter().enumerate() {
            if mover.name.trim().is_empty() {
                return Err(SceneError::EmptyForcedMoverName);
            }
            if !mover.t.is_finite() || !(0.0..=1.0).contains(&mover.t) {
                return Err(SceneError::ForcedMoverTOutOfRange { value: mover.t });
            }
            if movers[..index]
                .iter()
                .any(|earlier| earlier.name == mover.name)
            {
                return Err(SceneError::DuplicateForcedMover(mover.name.clone()));
            }
        }
    }
    if let Some(bits) = scene.light_term_mask
        && bits & !LightTermMask::ALL.bits() != 0
    {
        return Err(SceneError::LightTermMaskOutOfRange { bits });
    }
    if scene.lightmap_pool_layers == Some(0) || scene.mask_pool_layers == Some(0) {
        return Err(SceneError::LightmapPoolLayersZero);
    }
    // A NaN is in no range.
    if let Some(value) = scene.surface_depth_range
        && !(MIN_SURFACE_DEPTH_RANGE..=MAX_SURFACE_DEPTH_RANGE).contains(&value)
    {
        return Err(SceneError::SurfaceDepthRangeOutOfRange { value });
    }
    if let Some(march) = &scene.reflection_march {
        validate_reflection_march(march)?;
    }
    if let Some(planar) = scene.planar_reflection {
        planar
            .validate()
            .map_err(SceneError::InvalidPlanarReflection)?;
    }
    if let Some(glow) = &scene.model_glow {
        glow.validate().map_err(SceneError::InvalidModelGlow)?;
    }
    if let Some(styles) = &scene.ghost_styles {
        validate_ghost_styles(styles)?;
    }
    if !(MIN_FOV_DEG..=MAX_FOV_DEG).contains(&scene.camera.fov_deg) {
        return Err(SceneError::FovOutOfRange {
            value: scene.camera.fov_deg,
        });
    }
    let [width, height] = scene.resolution;
    if width == 0 || height == 0 || width > MAX_CAPTURE_DIMENSION || height > MAX_CAPTURE_DIMENSION
    {
        return Err(SceneError::ResolutionOutOfRange { width, height });
    }
    if !scene.camera.position.into_iter().all(f32::is_finite)
        || !scene.camera.yaw_deg.is_finite()
        || !scene.camera.pitch_deg.is_finite()
    {
        return Err(SceneError::NonFiniteCamera);
    }
    if !(-MAX_ABS_PITCH_DEG..=MAX_ABS_PITCH_DEG).contains(&scene.camera.pitch_deg) {
        return Err(SceneError::PitchOutOfRange {
            value: scene.camera.pitch_deg,
        });
    }

    // `look_at_mat4` subtracts eye from center in f32. At very large finite
    // coordinates, adding a unit look vector can round back to the eye and
    // produce a zero basis. Reject that pose before visibility or GPU work.
    let yaw = scene.camera.yaw_deg.to_radians();
    let pitch = scene.camera.pitch_deg.to_radians();
    let look_dir = glam::Vec3::new(
        -yaw.sin() * pitch.cos(),
        pitch.sin(),
        -yaw.cos() * pitch.cos(),
    );
    let eye = glam::Vec3::from_array(scene.camera.position);
    let rounded_forward = (eye + look_dir) - eye;
    if !rounded_forward.is_finite()
        || rounded_forward.length_squared() <= f32::EPSILON
        || rounded_forward.cross(glam::Vec3::Y).length_squared() <= f32::EPSILON
    {
        return Err(SceneError::DegenerateCamera);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCENE_WITH_DEFAULT_FOV: &str = r#"
        {
          "map": "content/dev/maps/test.prl",
          "camera": { "position": [1.0, 2.0, 3.0], "yaw_deg": 45.0, "pitch_deg": -10.0 },
          "resolution": [1280, 720],
          "output": "capture.png"
        }
    "#;

    #[test]
    fn parse_scene_applies_default_fov() {
        let scene = parse_scene(SCENE_WITH_DEFAULT_FOV).expect("scene must parse");
        assert_eq!(scene.camera.fov_deg, DEFAULT_FOV_DEG);
        assert!(
            scene.measurement.is_none(),
            "an omitted measurement block must retain the legacy one-frame capture path"
        );
        assert!(!scene.force_full_resident_sh_compose);
    }

    #[test]
    fn parse_scene_defaults_leave_lighting_and_lightmap_residency_untouched() {
        let scene = parse_scene(SCENE_WITH_DEFAULT_FOV).expect("scene must parse");
        assert_eq!(scene.light_term_mask(), None);
        assert!(scene.force_missing_lightmap_blocks.is_empty());
        assert_eq!(scene.lightmap_first_generation(), PerPool::default());
    }

    #[test]
    fn parse_scene_accepts_capture_only_light_mask_and_lightmap_overrides() {
        let masked = LightTermMask::ALL.bits()
            & !(LightTermMask::BAKED_DIRECT_STATIC.bits() | LightTermMask::SPECULAR.bits());
        let json = SCENE_WITH_DEFAULT_FOV.replace(
            "\"output\": \"capture.png\"",
            &format!(
                "\"output\": \"capture.png\", \"light_term_mask\": {masked}, \
                 \"force_missing_lightmap_blocks\": [3, 7], \"lightmap_pool_layers\": 128, \
                 \"mask_pool_layers\": 9"
            ),
        );

        let scene = parse_scene(&json).expect("lightmap override scene must parse");
        let mask = scene.light_term_mask().expect("mask set");
        assert_eq!(mask.bits(), masked);
        assert!(!mask.contains(LightTermMask::BAKED_DIRECT_STATIC));
        assert!(!mask.contains(LightTermMask::SPECULAR));
        assert!(mask.contains(LightTermMask::INDIRECT_STATIC));
        assert_eq!(scene.force_missing_lightmap_blocks, vec![3, 7]);
        assert_eq!(
            scene.lightmap_first_generation(),
            PerPool {
                lightmap: Some(128),
                mask: Some(9),
            }
        );
    }

    #[test]
    fn parse_scene_rejects_unwired_mask_bits_and_a_zero_pool_figure() {
        // Bit 7 is the reserved, unwired emissive term.
        let reserved = SCENE_WITH_DEFAULT_FOV.replace(
            "\"output\": \"capture.png\"",
            "\"output\": \"capture.png\", \"light_term_mask\": 128",
        );
        assert!(matches!(
            parse_scene(&reserved),
            Err(SceneError::LightTermMaskOutOfRange { bits: 128 })
        ));
        for field in ["lightmap_pool_layers", "mask_pool_layers"] {
            let zero = SCENE_WITH_DEFAULT_FOV.replace(
                "\"output\": \"capture.png\"",
                &format!("\"output\": \"capture.png\", \"{field}\": 0"),
            );
            assert!(matches!(
                parse_scene(&zero),
                Err(SceneError::LightmapPoolLayersZero)
            ));
        }
    }

    // Absent reflection fields keep the renderer's defaults: high, pixel, the
    // high preset. Every field parses by the option's and manifest's names.
    #[test]
    fn parse_scene_reflection_fields_default_absent_and_parse_every_name() {
        let scene = parse_scene(SCENE_WITH_DEFAULT_FOV).expect("scene must parse");
        assert_eq!(scene.reflection_quality, None);
        assert_eq!(scene.reflection_style, None);
        assert_eq!(scene.reflection_march, None);

        for (name, expected) in [
            ("off", FluidReflectionQuality::Off),
            ("low", FluidReflectionQuality::Low),
            ("medium", FluidReflectionQuality::Medium),
            ("high", FluidReflectionQuality::High),
            ("very_high", FluidReflectionQuality::VeryHigh),
            ("ultra", FluidReflectionQuality::Ultra),
        ] {
            let json = SCENE_WITH_DEFAULT_FOV.replace(
                "\"output\": \"capture.png\"",
                &format!("\"output\": \"capture.png\", \"reflection_quality\": \"{name}\""),
            );
            let scene = parse_scene(&json).expect("tier scene must parse");
            assert_eq!(
                scene.reflection_quality.map(|q| q.renderer()),
                Some(expected)
            );
        }
        // Every renderer tier has a capture name.
        assert_eq!(FluidReflectionQuality::ALL.len(), 6);

        let json = SCENE_WITH_DEFAULT_FOV.replace(
            "\"output\": \"capture.png\"",
            "\"output\": \"capture.png\", \"reflection_quality\": \"medium\", \
             \"reflection_style\": \"smooth\", \"reflection_march\": { \"fraction\": 0.75, \
             \"steps\": 128, \"divisor\": 200, \"thickness\": 1.25 }",
        );
        let scene = parse_scene(&json).expect("full reflection scene must parse");
        assert_eq!(
            scene.reflection_style.map(CaptureReflectionStyle::renderer),
            Some(FluidReflectionStyle::Smooth)
        );
        assert_eq!(
            scene.reflection_march,
            Some(CaptureReflectionMarch {
                fraction: Some(0.75),
                steps: Some(128),
                divisor: Some(200),
                thickness: Some(1.25),
            })
        );
        let partial = SCENE_WITH_DEFAULT_FOV.replace(
            "\"output\": \"capture.png\"",
            "\"output\": \"capture.png\", \"reflection_style\": \"pixel\", \
             \"reflection_march\": { \"steps\": 64 }",
        );
        let scene = parse_scene(&partial).expect("partial march must parse");
        assert_eq!(
            scene.reflection_march,
            Some(CaptureReflectionMarch {
                steps: Some(64),
                ..CaptureReflectionMarch::default()
            })
        );
    }

    // Absent keeps the authored distances; both bounds parse, and a value past
    // either, or one JSON overflows to infinity, names the field.
    #[test]
    fn parse_scene_surface_depth_range_defaults_absent_and_rejects_values_out_of_bounds() {
        let scene = parse_scene(SCENE_WITH_DEFAULT_FOV).expect("scene must parse");
        assert_eq!(scene.surface_depth_range, None);
        let with = |value: &str| {
            SCENE_WITH_DEFAULT_FOV.replace(
                "\"output\": \"capture.png\"",
                &format!("\"output\": \"capture.png\", \"surface_depth_range\": {value}"),
            )
        };
        for (value, expected) in [("0.25", 0.25), ("1", 1.0), ("10", 10.0)] {
            let scene = parse_scene(&with(value)).expect("a range in bounds parses");
            assert_eq!(scene.surface_depth_range, Some(expected));
        }
        for value in ["0", "0.24", "10.01", "-1.0", "1e39"] {
            let err = parse_scene(&with(value)).expect_err("a range out of bounds must fail");
            assert!(
                err.to_string().contains("surface_depth_range"),
                "{value}: {err}"
            );
        }
        let mut scene = scene;
        scene.surface_depth_range = Some(f32::NAN);
        assert!(matches!(
            validate_scene(&scene),
            Err(SceneError::SurfaceDepthRangeOutOfRange { .. })
        ));
        assert!(parse_scene(&with("\"far\"")).is_err());
    }

    // Capture half: `specular_style` is capture's only source of the
    // specular style. Absent keeps pixel; each manifest name parses to its
    // renderer style; an unknown name or wrong type rejects the scene.
    #[test]
    fn parse_scene_specular_style_defaults_absent_parses_each_name_and_rejects_unknown() {
        let scene = parse_scene(SCENE_WITH_DEFAULT_FOV).expect("scene must parse");
        assert_eq!(scene.specular_style, None);
        for style in SpecularStyle::ALL {
            let name = match style {
                SpecularStyle::Pixel => "pixel",
                SpecularStyle::Smooth => "smooth",
            };
            let json = SCENE_WITH_DEFAULT_FOV.replace(
                "\"output\": \"capture.png\"",
                &format!("\"output\": \"capture.png\", \"specular_style\": \"{name}\""),
            );
            let scene = parse_scene(&json).expect("a named style parses");
            assert_eq!(
                scene.specular_style.map(CaptureSpecularStyle::renderer),
                Some(style)
            );
        }
        for value in ["\"glossy\"", "\"Smooth\"", "\"\"", "1", "true"] {
            let json = SCENE_WITH_DEFAULT_FOV.replace(
                "\"output\": \"capture.png\"",
                &format!("\"output\": \"capture.png\", \"specular_style\": {value}"),
            );
            assert!(
                parse_scene(&json).is_err(),
                "specular_style {value} must reject the scene"
            );
        }
    }

    // Unknown names, unknown march members and out-of-range or non-finite
    // values fail with a named error.
    #[test]
    fn parse_scene_rejects_unknown_reflection_names_and_bad_march_values() {
        for (field, value) in [
            ("reflection_quality", "\"probes\""),
            ("reflection_quality", "\"High\""),
            ("reflection_style", "\"blurry\""),
        ] {
            let json = SCENE_WITH_DEFAULT_FOV.replace(
                "\"output\": \"capture.png\"",
                &format!("\"output\": \"capture.png\", \"{field}\": {value}"),
            );
            let err = parse_scene(&json).expect_err("an unknown name must fail");
            assert!(
                err.to_string().contains("unknown variant"),
                "{field}={value}: {err}"
            );
        }
        let unknown = SCENE_WITH_DEFAULT_FOV.replace(
            "\"output\": \"capture.png\"",
            "\"output\": \"capture.png\", \"reflection_march\": { \"stride\": 2 }",
        );
        let err = parse_scene(&unknown).expect_err("an unknown march member must fail");
        assert!(err.to_string().contains("unknown field"), "{err}");

        let march = |member: &str| {
            SCENE_WITH_DEFAULT_FOV.replace(
                "\"output\": \"capture.png\"",
                &format!("\"output\": \"capture.png\", \"reflection_march\": {{ {member} }}"),
            )
        };
        for fraction in ["0.0", "-0.5", "1.01"] {
            assert!(matches!(
                parse_scene(&march(&format!("\"fraction\": {fraction}"))),
                Err(SceneError::ReflectionFractionOutOfRange { .. })
            ));
        }
        for steps in ["0", "4097"] {
            assert!(matches!(
                parse_scene(&march(&format!("\"steps\": {steps}"))),
                Err(SceneError::ReflectionStepsOutOfRange { .. })
            ));
        }
        assert!(matches!(
            parse_scene(&march("\"divisor\": 0")),
            Err(SceneError::ReflectionDivisorZero)
        ));
        assert!(matches!(
            parse_scene(&march("\"thickness\": -0.1")),
            Err(SceneError::ReflectionThicknessNegative { .. })
        ));
        // JSON carries no NaN or infinity; a scene built in code can.
        let mut scene = parse_scene(SCENE_WITH_DEFAULT_FOV).unwrap();
        for (fraction, thickness, expected) in [
            (Some(f32::NAN), None, "fraction must be finite"),
            (Some(f32::INFINITY), None, "fraction must be finite"),
            (None, Some(f32::NAN), "thickness must be finite"),
            (None, Some(f32::INFINITY), "thickness must be finite"),
        ] {
            scene.reflection_march = Some(CaptureReflectionMarch {
                fraction,
                thickness,
                ..CaptureReflectionMarch::default()
            });
            let err = validate_scene(&scene).expect_err("a non-finite value must fail");
            assert!(err.to_string().contains(expected), "{err}");
        }
        // The bounds themselves pass.
        assert!(
            parse_scene(&march(
                "\"fraction\": 1.0, \"steps\": 4096, \"divisor\": 1, \"thickness\": 0.0"
            ))
            .is_ok()
        );
    }

    #[test]
    fn parse_scene_rejects_malformed_json() {
        assert!(matches!(
            parse_scene("{ \"map\": "),
            Err(SceneError::Parse(_))
        ));
    }

    #[test]
    fn parse_scene_rejects_unknown_fields() {
        let json = SCENE_WITH_DEFAULT_FOV.replace(
            "\"output\": \"capture.png\"",
            "\"output\": \"capture.png\", \"unexpected\": true",
        );
        let err = parse_scene(&json).expect_err("unknown field must fail");
        assert!(err.to_string().contains("unknown field"));
    }

    #[test]
    fn parse_scene_accepts_force_active_lights() {
        let json = SCENE_WITH_DEFAULT_FOV.replace(
            "\"output\": \"capture.png\"",
            "\"output\": \"capture.png\", \"force_active\": [{ \"tag\": \"alarm_light\", \"radiance\": [4.0, 0.0, 0.0] }]",
        );

        let scene = parse_scene(&json).expect("force_active scene must parse");
        assert_eq!(
            scene.force_active,
            Some(vec![ForcedAnimLight {
                tag: "alarm_light".into(),
                radiance: [4.0, 0.0, 0.0],
            }])
        );
    }

    #[test]
    fn parse_scene_accepts_forced_mover_travel_and_rejects_bad_entries() {
        let with = |movers: &str| {
            SCENE_WITH_DEFAULT_FOV.replace(
                "\"output\": \"capture.png\"",
                &format!("\"output\": \"capture.png\", \"force_movers\": [{movers}]"),
            )
        };
        let scene = parse_scene(&with(
            "{ \"name\": \"closet_door\", \"t\": 0.0 }, { \"name\": \"lift\", \"t\": 0.5 }",
        ))
        .expect("forced mover travel must parse");
        assert_eq!(
            scene.force_movers,
            Some(vec![
                ForcedMover {
                    name: "closet_door".into(),
                    t: 0.0
                },
                ForcedMover {
                    name: "lift".into(),
                    t: 0.5
                },
            ])
        );
        assert_eq!(
            parse_scene(SCENE_WITH_DEFAULT_FOV).unwrap().force_movers,
            None
        );

        for (movers, expected) in [
            ("{ \"name\": \" \", \"t\": 0.0 }", "name must not be empty"),
            ("{ \"name\": \"door\", \"t\": 1.5 }", "t must be finite"),
            ("{ \"name\": \"door\", \"t\": -0.25 }", "t must be finite"),
            (
                "{ \"name\": \"door\", \"t\": 0.0 }, { \"name\": \"door\", \"t\": 1.0 }",
                "names mover `door` twice",
            ),
            (
                "{ \"name\": \"door\", \"t\": 0.0, \"pose\": 1 }",
                "unknown field",
            ),
        ] {
            let error = parse_scene(&with(movers))
                .expect_err("a bad forced mover must be refused")
                .to_string();
            assert!(error.contains(expected), "{movers}: {error}");
        }
    }

    #[test]
    fn parse_scene_accepts_capture_only_forced_promotion_weight() {
        let json = SCENE_WITH_DEFAULT_FOV.replace(
            "\"output\": \"capture.png\"",
            "\"output\": \"capture.png\", \"force_promotion\": [{ \"tag\": \"alarm_light\", \"weight\": 0.5 }]",
        );

        let scene = parse_scene(&json).expect("forced promotion scene must parse");
        assert_eq!(
            scene.force_promotion,
            Some(vec![ForcedPromotion {
                tag: "alarm_light".into(),
                weight: 0.5,
            }])
        );
    }

    #[test]
    fn parse_scene_accepts_full_resident_compose_exactness_oracle() {
        let json = SCENE_WITH_DEFAULT_FOV.replace(
            "\"output\": \"capture.png\"",
            "\"output\": \"capture.png\", \"force_full_resident_sh_compose\": true",
        );

        let scene = parse_scene(&json).expect("full-resident oracle scene must parse");
        assert!(scene.force_full_resident_sh_compose);
    }

    #[test]
    fn sampled_row_exactness_scenes_pair_two_stepped_times_with_the_oracle() {
        let cases = [
            (
                include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../measurements/sh-probe-streaming/sampled-row-gating/animroom-gated-t050.scene.json"
                )),
                false,
                29,
            ),
            (
                include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../measurements/sh-probe-streaming/sampled-row-gating/animroom-full-t050.scene.json"
                )),
                true,
                29,
            ),
            (
                include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../measurements/sh-probe-streaming/sampled-row-gating/animroom-gated-t100.scene.json"
                )),
                false,
                59,
            ),
            (
                include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../measurements/sh-probe-streaming/sampled-row-gating/animroom-full-t100.scene.json"
                )),
                true,
                59,
            ),
        ];
        for (json, forced, sample_frames) in cases {
            let scene = parse_scene(json).expect("checked-in exactness scene must remain valid");
            assert_eq!(scene.force_full_resident_sh_compose, forced);
            assert_eq!(scene.measurement.unwrap().sample_frames, sample_frames);
        }
    }

    #[test]
    fn parse_scene_accepts_measurement_v1_fields() {
        let json = SCENE_WITH_DEFAULT_FOV.replace(
            "\"output\": \"capture.png\"",
            "\"output\": \"capture.png\", \"measurement\": { \"report\": \"capture.json\", \"warmup_frames\": 12, \"sample_frames\": 240 }",
        );

        let scene = parse_scene(&json).expect("measurement scene must parse");
        assert_eq!(
            scene.measurement,
            Some(CaptureMeasurement {
                report: "capture.json".into(),
                warmup_frames: 12,
                sample_frames: 240,
            })
        );
    }

    #[test]
    fn parse_scene_rejects_invalid_measurement_bounds_and_unknown_fields() {
        for (field, value) in [
            ("warmup_frames", "0"),
            ("warmup_frames", "10001"),
            ("sample_frames", "0"),
            ("sample_frames", "100001"),
        ] {
            let json = SCENE_WITH_DEFAULT_FOV.replace(
                "\"output\": \"capture.png\"",
                &format!(
                    "\"output\": \"capture.png\", \"measurement\": {{ \"report\": \"capture.json\", \"{field}\": {value}, \"{}\": {} }}",
                    if field == "warmup_frames" { "sample_frames" } else { "warmup_frames" },
                    "1",
                ),
            );
            assert!(parse_scene(&json).is_err(), "{field}={value} must fail");
        }

        let empty = SCENE_WITH_DEFAULT_FOV.replace(
            "\"output\": \"capture.png\"",
            "\"output\": \"capture.png\", \"measurement\": { \"report\": \"  \", \"warmup_frames\": 1, \"sample_frames\": 1 }",
        );
        assert!(matches!(
            parse_scene(&empty),
            Err(SceneError::EmptyMeasurementReport)
        ));

        let unknown = SCENE_WITH_DEFAULT_FOV.replace(
            "\"output\": \"capture.png\"",
            "\"output\": \"capture.png\", \"measurement\": { \"report\": \"capture.json\", \"warmup_frames\": 1, \"sample_frames\": 1, \"unexpected\": true }",
        );
        let err = parse_scene(&unknown).expect_err("unknown measurement field must fail");
        assert!(err.to_string().contains("unknown field"));
    }

    #[test]
    fn parse_scene_rejects_invalid_forced_promotion_weights() {
        for weight in [f32::NAN, -0.01, 1.01] {
            let json = SCENE_WITH_DEFAULT_FOV.replace(
                "\"output\": \"capture.png\"",
                &format!(
                    "\"output\": \"capture.png\", \"force_promotion\": [{{ \"tag\": \"alarm_light\", \"weight\": {weight} }}]"
                ),
            );
            assert!(
                parse_scene(&json).is_err(),
                "invalid forced-promotion weight {weight:?} must fail"
            );
        }
    }

    #[test]
    fn parse_scene_rejects_unknown_force_active_light_fields() {
        let json = SCENE_WITH_DEFAULT_FOV.replace(
            "\"output\": \"capture.png\"",
            "\"output\": \"capture.png\", \"force_active\": [{ \"tag\": \"alarm_light\", \"radiance\": [4.0, 0.0, 0.0], \"unexpected\": true }]",
        );
        let err = parse_scene(&json).expect_err("unknown nested field must fail");
        assert!(err.to_string().contains("unknown field"));
    }

    #[test]
    fn parse_scene_rejects_empty_force_active_tag() {
        let json = SCENE_WITH_DEFAULT_FOV.replace(
            "\"output\": \"capture.png\"",
            "\"output\": \"capture.png\", \"force_active\": [{ \"tag\": \"  \", \"radiance\": [4.0, 0.0, 0.0] }]",
        );
        assert!(matches!(
            parse_scene(&json),
            Err(SceneError::EmptyForcedAnimLightTag)
        ));
    }

    #[test]
    fn force_active_radiance_respects_nonnegative_hdr_capture_budget() {
        for value in [-0.001, 64.01, f32::MAX] {
            let mut scene = parse_scene(SCENE_WITH_DEFAULT_FOV).unwrap();
            scene.force_active = Some(vec![ForcedAnimLight {
                tag: "alarm_light".into(),
                radiance: [0.0, value, 0.0],
            }]);
            assert!(matches!(
                validate_scene(&scene),
                Err(SceneError::ForcedAnimLightRadianceOutOfRange { .. })
            ));
        }
        let mut scene = parse_scene(SCENE_WITH_DEFAULT_FOV).unwrap();
        scene.force_active = Some(vec![ForcedAnimLight {
            tag: "alarm_light".into(),
            radiance: [0.0, 4.0, MAX_FORCED_RADIANCE],
        }]);
        assert!(validate_scene(&scene).is_ok());
    }

    #[test]
    fn validate_scene_rejects_non_finite_force_active_radiance() {
        let scene = CaptureScene {
            map: "content/dev/maps/test.prl".into(),
            camera: CameraPose {
                position: [1.0, 2.0, 3.0],
                yaw_deg: 45.0,
                pitch_deg: -10.0,
                fov_deg: DEFAULT_FOV_DEG,
            },
            resolution: [1280, 720],
            output: "capture.png".into(),
            force_active: Some(vec![ForcedAnimLight {
                tag: "alarm_light".into(),
                radiance: [f32::NAN, 0.0, 0.0],
            }]),
            force_promotion: None,
            force_full_resident_sh_compose: false,
            measurement: None,
            light_term_mask: None,
            force_missing_lightmap_blocks: Vec::new(),
            lightmap_pool_layers: None,
            mask_pool_layers: None,
            reflection_quality: None,
            surface_depth_range: None,
            reflection_style: None,
            specular_style: None,
            reflection_march: None,
            planar_reflection: None,
            ghost_styles: None,
            ghost_transparency: None,
            force_movers: None,
            model_glow: None,
            sky: None,
        };
        assert!(matches!(
            validate_scene(&scene),
            Err(SceneError::NonFiniteForcedAnimLightRadiance)
        ));
    }

    #[test]
    fn parse_scene_rejects_missing_map() {
        let json = SCENE_WITH_DEFAULT_FOV.replace("\"map\": \"content/dev/maps/test.prl\",", "");
        let err = parse_scene(&json).expect_err("missing map must fail");
        assert!(err.to_string().contains("missing field `map`"));
    }

    #[test]
    fn parse_scene_rejects_fov_outside_configurable_range() {
        let json = SCENE_WITH_DEFAULT_FOV.replace(
            "\"pitch_deg\": -10.0 }",
            "\"pitch_deg\": -10.0, \"fov_deg\": 59.9 }",
        );
        assert!(matches!(
            parse_scene(&json),
            Err(SceneError::FovOutOfRange { .. })
        ));
    }

    #[test]
    fn parse_scene_rejects_zero_or_oversized_resolution() {
        let zero = SCENE_WITH_DEFAULT_FOV.replace("[1280, 720]", "[0, 720]");
        assert!(matches!(
            parse_scene(&zero),
            Err(SceneError::ResolutionOutOfRange {
                width: 0,
                height: 720
            })
        ));

        let oversized = SCENE_WITH_DEFAULT_FOV.replace("[1280, 720]", "[8193, 720]");
        assert!(matches!(
            parse_scene(&oversized),
            Err(SceneError::ResolutionOutOfRange {
                width: 8193,
                height: 720
            })
        ));
    }

    #[test]
    fn parse_scene_rejects_vertical_or_out_of_contract_pitch() {
        for pitch in [-90.0, 90.0, 180.0] {
            let json = SCENE_WITH_DEFAULT_FOV
                .replace("\"pitch_deg\": -10.0", &format!("\"pitch_deg\": {pitch}"));
            assert!(matches!(
                parse_scene(&json),
                Err(SceneError::PitchOutOfRange { .. })
            ));
        }
    }

    #[test]
    fn parse_scene_rejects_position_that_collapses_the_look_vector() {
        let json = SCENE_WITH_DEFAULT_FOV
            .replace("[1.0, 2.0, 3.0]", "[3.402823e38, 3.402823e38, 3.402823e38]");
        assert!(matches!(
            parse_scene(&json),
            Err(SceneError::DegenerateCamera)
        ));
    }
}
