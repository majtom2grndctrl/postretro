// How steep a walkable face is: its angle, its rise per metre, and the map's ceiling.
// See: context/lib/build_pipeline.md §Navigation bake

use glam::{DVec3, Vec2};
use postretro_foundation::SLOPE_TOLERANCE_DEG;

use crate::bake_math;
use crate::map_data::NavParams;

/// Below this a face is level: a floor built level reads slightly off once its
/// corners are f32.
pub(super) const LEVEL_DEG: f64 = 0.01;

/// Two floors whose slopes differ by no more than this are equally steep, so
/// rounding never splits one face into many regions.
pub(super) const SAME_SLOPE_DEG: f32 = 0.05;

/// The slope of the face a floor lies on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct FaceSlope {
    /// Which face, or `None` for level ground, whose faces are never told apart.
    pub(super) face: Option<u32>,
    /// Rise per metre travelled along world X and Z.
    pub(super) gradient: Vec2,
    /// Degrees from level as the section records it: 0 when the whole face is no
    /// taller than a step, whatever its gradient.
    pub(super) recorded_deg: f32,
}

impl FaceSlope {
    pub(super) const LEVEL: Self = Self {
        face: None,
        gradient: Vec2::ZERO,
        recorded_deg: 0.0,
    };

    pub(super) fn is_level(&self) -> bool {
        self.gradient == Vec2::ZERO
    }
}

/// The angle from level, in degrees, of a surface with this normal, which need
/// not be unit length: 0 for a floor, 90 for a wall, more for a ceiling.
pub(super) fn slope_deg(normal: DVec3) -> f64 {
    bake_math::atan2(bake_math::hypot(normal.x, normal.z), normal.y).to_degrees()
}

/// Whether a face this steep is walkable. Shares its slack with motion and
/// routing, so a face built at exactly the ceiling counts on every heading.
pub(super) fn within_ceiling(slope_deg: f64, params: &NavParams) -> bool {
    slope_deg <= f64::from(params.max_slope_deg) + f64::from(SLOPE_TOLERANCE_DEG)
}
