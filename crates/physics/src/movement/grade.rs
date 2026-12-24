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

/// How far past a facet's end the next is looked for, as height along it.
const NEXT_FACET: f32 = 0.02;

/// A wall that rises less than this along its length, 2 degrees, runs level: the
/// body goes along it as it would across the open face.
const LEVEL_WALL_RISE: f32 = 0.035;

/// Facets counted each way before a broken face's height is settled.
const MAX_FACETS: u32 = 6;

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
    pub(super) grade: Option<Grade>,
    /// The normal of a face a jump leaves with its climb. `None` on a tick that
    /// jumps off no ground, and on a face no taller than a step: a curb's bevel
    /// is no ramp.
    pub(super) launching: Option<Vec3>,
}

impl Slope {
    pub(super) fn of(
        collision: &CombinedCollisionWorld<'_>,
        face: Face,
        slopes: &SlopeParams,
        step_height: f32,
        jumping: bool,
    ) -> Self {
        let grade = Grade::of(collision, face, slopes, step_height);
        let tall = grade.is_some()
            || jumping
                && is_taller_than(collision, face, step_height + TALLER_MARGIN, |deg| {
                    // The launch is the bevel's, so a slab tilted a little
                    // beyond it adds nothing to its height.
                    deg > 0.5 * slope_deg(face.normal.y)
                });
        Self {
            grade,
            launching: (jumping && tall).then_some(face.normal),
        }
    }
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
        let uphill = uphill_of(face.normal);
        (scale < 1.0
            && uphill != Vec3::ZERO
            && is_taller_than(collision, face, step_height + TALLER_MARGIN, |deg| {
                slopes.speed_scale(deg) < 1.0
            }))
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
    /// higher here than a running start does.
    pub(super) fn held_to_a_run(&self, velocity: Vec3, run_speed: f32) -> Vec3 {
        let climb = velocity.dot(self.uphill);
        velocity + self.uphill * (climb.min(run_speed) - climb)
    }

    /// The climb a dash or slide keeps of `velocity`. Past what this face lets a
    /// run keep, it loses the share `lost`, as a run-up does to ground friction,
    /// and steering, which `steered` from that velocity, adds none.
    pub(super) fn held_burst(
        &self,
        velocity: Vec3,
        run_speed: f32,
        lost: f32,
        steered: Option<Vec3>,
    ) -> Vec3 {
        let climb = velocity.dot(self.uphill);
        let kept = run_speed * self.scale.max(0.0);
        let most = steered.map_or(run_speed, |from| from.dot(self.uphill).max(kept));
        let mut held = climb.min(run_speed).min(most);
        if held > kept {
            held = kept + (held - kept) * (1.0 - lost).max(0.0);
        }
        velocity + self.uphill * (held - climb)
    }

    /// The climb a wall may turn a body moving itself at `speed` into.
    pub(super) fn wall_climb(&self, speed: f32) -> WallClimb {
        WallClimb {
            uphill: self.uphill,
            most: speed * self.scale.max(0.0),
        }
    }
}

/// How much climb a wall that crosses a slope may add: what the slope would let
/// the body gain by heading straight up it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct WallClimb {
    uphill: Vec3,
    most: f32,
}

impl WallClimb {
    /// What a wall leaves of `velocity` when it turns it to `turned`. The body
    /// slows along the wall, since losing the uphill part alone would press it
    /// in. Climb it already had stays.
    pub(super) fn held(&self, velocity: Vec3, turned: Vec3) -> Vec3 {
        let climb = turned.dot(self.uphill);
        let level = LEVEL_WALL_RISE * turned.length();
        let most = velocity.dot(self.uphill).max(self.most);
        if climb <= most.max(level) {
            return turned;
        }
        turned * (most / climb)
    }
}

/// Unit horizontal direction straight up a face. Zero for level ground.
pub(super) fn uphill_of(normal: Vec3) -> Vec3 {
    Vec3::new(-normal.x, 0.0, -normal.z).normalize_or_zero()
}

/// Whether the ground around `face` rises more than `height` without a break,
/// foot to top, on faces whose slope in degrees `counts`. A cliff built of small
/// facets is as tall as one built of a single face.
fn is_taller_than(
    collision: &CombinedCollisionWorld<'_>,
    face: Face,
    height: f32,
    counts: impl Fn(f32) -> bool,
) -> bool {
    // A long ramp answers here, on the first ray or the second.
    if is_on_face(collision, face, height) || is_on_face(collision, face, -height) {
        return true;
    }
    let above = extent(collision, face, height, 1.0, &counts);
    above > height || above + extent(collision, face, height, -1.0, &counts) > height
}

/// A displacement along `face` that rises one metre.
fn climb_along(face: Face) -> Vec3 {
    let flat = Vec3::new(face.normal.x, 0.0, face.normal.z).length();
    uphill_of(face.normal) * (face.normal.y / flat) + Vec3::Y
}

/// The ground `rise` up the line of `face`, if any is there.
fn ground_along(collision: &CombinedCollisionWorld<'_>, face: Face, rise: f32) -> Option<Face> {
    let above = face.point + climb_along(face) * rise + Vec3::Y * PROBE_BAND;
    cast_ray_combined_parry(
        collision.static_world,
        collision.movers,
        collision.poses,
        above,
        Vec3::NEG_Y,
        2.0 * PROBE_BAND,
    )
    .map(|hit| Face {
        normal: hit.normal,
        point: above - Vec3::Y * hit.time_of_impact,
    })
}

fn is_on_face(collision: &CombinedCollisionWorld<'_>, face: Face, rise: f32) -> bool {
    ground_along(collision, face, rise)
        .is_some_and(|hit| hit.normal.dot(face.normal) > SAME_FACE_DOT)
}

/// How far the ground rises above `face`'s point (`way` 1) or falls below it
/// (-1) on faces that count, looking a little past `height` at most.
fn extent(
    collision: &CombinedCollisionWorld<'_>,
    face: Face,
    height: f32,
    way: f32,
    counts: &impl Fn(f32) -> bool,
) -> f32 {
    let start = face.point.y;
    let mut facet = face;
    let mut total = 0.0;
    for _ in 0..MAX_FACETS {
        let (mut on, mut off) = (0.0, height);
        for _ in 0..END_SEARCH_STEPS {
            let middle = 0.5 * (on + off);
            if is_on_face(collision, facet, way * middle) {
                on = middle;
            } else {
                off = middle;
            }
        }
        total = (facet.point.y - start) * way + on;
        if total > height {
            break;
        }
        // The next facet, unless the ground turns back past a ridge or a gully.
        let next = ground_along(collision, facet, way * (off + NEXT_FACET)).filter(|next| {
            (next.point.y - facet.point.y) * way > on
                && uphill_of(next.normal).dot(uphill_of(facet.normal)) > 0.0
                && counts(slope_deg(next.normal.y))
        });
        let Some(next) = next else { break };
        facet = next;
    }
    total
}
