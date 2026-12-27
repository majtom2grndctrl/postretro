// What a capture is viewed with, in the words a capture scene and a runspec's
// `capture` section share: camera pose, resolution and reflection tier.
// See: context/lib/rendering_pipeline.md §7.8

use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
use serde::{Deserialize, Deserializer};
use thiserror::Error;

use crate::camera::{LookError, MAX_FOV_DEG, MIN_FOV_DEG, validate_look};
use crate::json_key::named;

/// Default horizontal field of view in degrees, matching `camera::HFOV`.
pub(crate) const DEFAULT_FOV_DEG: f32 = 100.0;
const MAX_CAPTURE_DIMENSION: u32 = 8192;

/// Static camera pose expressed in degrees for author-facing JSON.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) struct CameraPose {
    #[serde(deserialize_with = "position")]
    pub(crate) position: [f32; 3],
    #[serde(deserialize_with = "yaw_deg")]
    pub(crate) yaw_deg: f32,
    #[serde(deserialize_with = "pitch_deg")]
    pub(crate) pitch_deg: f32,
    #[serde(default = "default_fov_deg", deserialize_with = "fov_deg")]
    pub(crate) fov_deg: f32,
}

pub(crate) const fn default_fov_deg() -> f32 {
    DEFAULT_FOV_DEG
}

pub(crate) fn position<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[f32; 3], D::Error> {
    named("position", deserializer)
}

pub(crate) fn yaw_deg<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f32, D::Error> {
    named("yaw_deg", deserializer)
}

pub(crate) fn pitch_deg<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f32, D::Error> {
    named("pitch_deg", deserializer)
}

pub(crate) fn fov_deg<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f32, D::Error> {
    named("fov_deg", deserializer)
}

/// A capture's reflection tier: the player option's vocabulary, mapped here to
/// the renderer's without reading player options.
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

/// A camera or resolution no capture can draw. Each message opens with the
/// JSON key at fault; the caller adds which document it came from.
#[derive(Debug, Error)]
pub(crate) enum ViewError {
    #[error("fov_deg must be between {MIN_FOV_DEG} and {MAX_FOV_DEG}, got {value}")]
    FovOutOfRange { value: f32 },
    #[error("resolution dimensions must be in 1..={MAX_CAPTURE_DIMENSION}, got {width}x{height}")]
    ResolutionOutOfRange { width: u32, height: u32 },
    #[error("camera position must be finite")]
    NonFinitePosition,
    #[error(transparent)]
    Look(#[from] LookError),
    #[error("camera position is too large to form a stable view matrix")]
    DegenerateCamera,
}

pub(crate) fn validate_resolution([width, height]: [u32; 2]) -> Result<(), ViewError> {
    let drawable = 1..=MAX_CAPTURE_DIMENSION;
    if !drawable.contains(&width) || !drawable.contains(&height) {
        return Err(ViewError::ResolutionOutOfRange { width, height });
    }
    Ok(())
}

pub(crate) fn validate_camera(camera: &CameraPose) -> Result<(), ViewError> {
    if !(MIN_FOV_DEG..=MAX_FOV_DEG).contains(&camera.fov_deg) {
        return Err(ViewError::FovOutOfRange {
            value: camera.fov_deg,
        });
    }
    if !camera.position.into_iter().all(f32::is_finite) {
        return Err(ViewError::NonFinitePosition);
    }
    validate_look(camera.yaw_deg, camera.pitch_deg)?;

    // `look_at_mat4` subtracts eye from center in f32. At very large finite
    // coordinates, adding a unit look vector can round back to the eye and
    // produce a zero basis. Reject that pose before visibility or GPU work.
    let yaw = camera.yaw_deg.to_radians();
    let pitch = camera.pitch_deg.to_radians();
    let look_dir = glam::Vec3::new(
        -yaw.sin() * pitch.cos(),
        pitch.sin(),
        -yaw.cos() * pitch.cos(),
    );
    let eye = glam::Vec3::from_array(camera.position);
    let rounded_forward = (eye + look_dir) - eye;
    if !rounded_forward.is_finite()
        || rounded_forward.length_squared() <= f32::EPSILON
        || rounded_forward.cross(glam::Vec3::Y).length_squared() <= f32::EPSILON
    {
        return Err(ViewError::DegenerateCamera);
    }
    Ok(())
}
