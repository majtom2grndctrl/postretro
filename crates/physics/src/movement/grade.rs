//! What a slope does to the body climbing it: the share of its speed it keeps
//! uphill, or how fast it slips, by the character's own `slopes`.
//! See: context/lib/movement.md §2

use glam::Vec3;
use postretro_foundation::{SlopeParams, slope_deg};

use super::surface_follow::Face;
use crate::collision::moving::{CombinedCollisionWorld, cast_ray_combined_parry};

/// A face must stand this much taller than a step before it slows anyone, so
/// one built at exactly the step height never does.
const TALLER_MARGIN: f32 = 0.01;

/// How far above and below a face a probe looks for it.
const PROBE_BAND: f32 = 0.05;

/// Two surfaces this parallel are one face.
const SAME_FACE_DOT: f32 = 0.999;

/// Halvings that place a short face's end to within a hundredth of a step.
const END_SEARCH_STEPS: u32 = 6;

/// A face that takes speed from whoever climbs it. A face the character climbs
/// at full speed has none.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Grade {
    /// Unit horizontal direction straight up the face.
    pub(super) uphill: Vec3,
    /// Share of the wanted uphill speed kept, below 1. Below 0 the body slips.
    pub(super) scale: f32,
}

/// The slope a pawn stands on at tick start, read once for its intent, which may
/// not query collision itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Slope {
    pub(super) normal: Vec3,
    pub(super) grade: Option<Grade>,
}

impl Grade {
    /// The grade of the face carrying a body. `None` where it moves freely: a
    /// slope within its climb angle, or a face no taller than a step, since
    /// curbs, bevels and stairs slow nobody.
    pub(super) fn of(
        collision: &CombinedCollisionWorld<'_>,
        face: Face,
        slopes: &SlopeParams,
        step_height: f32,
    ) -> Option<Self> {
        let scale = slopes.speed_scale(slope_deg(face.normal.y));
        let uphill = Vec3::new(-face.normal.x, 0.0, -face.normal.z).normalize_or_zero();
        (scale < 1.0
            && uphill != Vec3::ZERO
            && is_taller_than(collision, face, uphill, step_height + TALLER_MARGIN))
        .then_some(Self { uphill, scale })
    }

    /// The horizontal velocity a character can hold here when it wants `wish`.
    /// Only the uphill part changes. On a slipping face the body goes downhill
    /// at its share of `walk_speed`, unless `wish` takes it down faster.
    pub(super) fn holdable(&self, wish: Vec3, walk_speed: f32) -> Vec3 {
        let wanted = wish.dot(self.uphill);
        let held = if self.scale < 0.0 {
            wanted.min(self.scale * walk_speed)
        } else {
            wanted.min(wanted * self.scale)
        };
        wish + self.uphill * (held - wanted)
    }

    /// `velocity` with its uphill part held to `run_speed`, so nothing climbs
    /// higher here than a running start does. A dash or slide (`bleeding`) then
    /// loses the share given of what this face would not let a run keep, as a
    /// run-up does to ground friction.
    pub(super) fn held_to_a_run(
        &self,
        velocity: Vec3,
        run_speed: f32,
        bleeding: Option<f32>,
    ) -> Vec3 {
        let climb = velocity.dot(self.uphill);
        let mut held = climb.min(run_speed);
        let kept = run_speed * self.scale.max(0.0);
        if let Some(lost) = bleeding
            && held > kept
        {
            held = kept + (held - kept) * (1.0 - lost).max(0.0);
        }
        velocity + self.uphill * (held - climb)
    }
}

/// Whether `face` stands taller than `height`, foot to top.
fn is_taller_than(
    collision: &CombinedCollisionWorld<'_>,
    face: Face,
    uphill: Vec3,
    height: f32,
) -> bool {
    // One metre of height along the face, as a displacement.
    let flat = Vec3::new(face.normal.x, 0.0, face.normal.z).length();
    let climb = uphill * (face.normal.y / flat) + Vec3::Y;
    let is_on_face = |rise: f32| {
        cast_ray_combined_parry(
            collision.static_world,
            collision.movers,
            collision.poses,
            face.point + climb * rise + Vec3::Y * PROBE_BAND,
            Vec3::NEG_Y,
            2.0 * PROBE_BAND,
        )
        .is_some_and(|hit| hit.normal.dot(face.normal) > SAME_FACE_DOT)
    };
    // A long ramp answers here, on the first ray or the second.
    if is_on_face(height) || is_on_face(-height) {
        return true;
    }
    let reach = |way: f32| {
        let (mut on, mut off) = (0.0, height);
        for _ in 0..END_SEARCH_STEPS {
            let middle = 0.5 * (on + off);
            if is_on_face(way * middle) {
                on = middle;
            } else {
                off = middle;
            }
        }
        on
    };
    reach(1.0) + reach(-1.0) > height
}
