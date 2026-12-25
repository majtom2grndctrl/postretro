// Where a dropped item, or a dropped enemy, comes to rest ahead of the pawn.
// See: context/lib/entity_model.md §7

use glam::{Quat, Vec3};
use postretro_foundation::CapsuleParams;

use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::{
    COS_WALKABLE, CollisionCapsule, MovingBody, SKIN_DISTANCE, capsule_fits_combined, cast_ray,
    sphere_fits_world,
};

/// The pawn letting go, where it stands this tick.
#[derive(Debug, Clone, Copy)]
pub(super) struct DropCarrier {
    pub(super) center: Vec3,
    pub(super) facing: Quat,
    pub(super) capsule: CollisionCapsule,
    pub(super) step_height: f32,
}

/// What is let go.
#[derive(Debug, Clone, Copy)]
pub(super) enum Dropped {
    /// The touchable radius is an item's world-collision radius as well as its
    /// pickup volume.
    Item { radius: f32 },
    /// A body on its own capsule, which walls, movers and volumes that stop NPCs
    /// must leave room for.
    Enemy(CollisionCapsule),
}

/// Transform position for something `carrier` drops, or `None` when no spot
/// ahead takes it and it stays in hand.
///
/// The floor under it is drawn, static ground: something dropped never moves
/// again, so a mover's deck would leave it in the air. The pawn must be able to
/// carry its own body there, so nothing that stops the pawn ends up between them.
pub(super) fn resolve_drop_position(
    world: &CombinedCollisionWorld<'_>,
    carrier: &DropCarrier,
    dropped: Dropped,
) -> Option<Vec3> {
    // These are deliberately a small, fixed forward-only search rather than a
    // radial search around the pawn. A drop should read as a gentle toss in the
    // facing direction. Placement candidates are forward-only; final
    // clearance still considers all nearby static geometry.
    const FORWARD_DISTANCES: [f32; 3] = [1.0, 0.75, 1.25];
    const MAX_FLOOR_BELOW_FEET: f32 = 1.0;

    if !carrier.center.is_finite() || !is_capsule(carrier.capsule) || !dropped.is_valid() {
        return None;
    }

    let forward = (carrier.facing * Vec3::NEG_Z)
        .with_y(0.0)
        .normalize_or_zero();
    let forward = if forward == Vec3::ZERO {
        Vec3::NEG_Z
    } else {
        forward
    };

    let max_ground_distance =
        carrier.capsule.half_height + carrier.capsule.radius + MAX_FLOOR_BELOW_FEET;
    FORWARD_DISTANCES.into_iter().find_map(|forward_distance| {
        let probe_origin = carrier.center + forward * forward_distance;
        let floor = cast_ray(
            world.static_world,
            probe_origin,
            Vec3::NEG_Y,
            max_ground_distance,
        )?;
        let floor_normal = floor.normal.try_normalize()?;
        if floor_normal.y < COS_WALKABLE {
            return None;
        }
        let hit_point = probe_origin - Vec3::Y * floor.time_of_impact;
        let rest = dropped.rest_on(hit_point, floor_normal);
        let clear = dropped.fits(world, rest.position)
            && world.for_body(MovingBody::Player).body_carries_to(
                carrier.center,
                carrier.capsule,
                carrier.step_height,
                rest.floor,
                floor_normal,
            );
        clear.then_some(rest.position)
    })
}

/// A resting place on a walkable plane.
struct Rest {
    position: Vec3,
    /// The plane's point straight below `position`.
    floor: Vec3,
}

impl Dropped {
    fn is_valid(self) -> bool {
        match self {
            Self::Item { radius } => radius.is_finite() && radius > 0.0,
            Self::Enemy(capsule) => is_capsule(capsule) && capsule.radius > 0.0,
        }
    }

    /// Rest a skin above the plane through `hit_point`. An item is moved off it
    /// along `normal`, so a slope carries it sideways; an upright body rises.
    fn rest_on(self, hit_point: Vec3, normal: Vec3) -> Rest {
        match self {
            Self::Item { radius } => {
                let gap = radius + SKIN_DISTANCE;
                let position = hit_point + normal * gap;
                Rest {
                    position,
                    floor: position - Vec3::Y * (gap / normal.y),
                }
            }
            Self::Enemy(capsule) => Rest {
                position: hit_point
                    + Vec3::Y * (capsule.half_height + (capsule.radius + SKIN_DISTANCE) / normal.y),
                floor: hit_point,
            },
        }
    }

    fn fits(self, world: &CombinedCollisionWorld<'_>, position: Vec3) -> bool {
        match self {
            Self::Item { radius } => sphere_fits_world(world.static_world, position, radius),
            Self::Enemy(capsule) => capsule_fits_combined(
                &world.for_body(MovingBody::Npc),
                position,
                &CapsuleParams {
                    radius: capsule.radius,
                    half_height: capsule.half_height,
                    eye_height: capsule.half_height,
                    spacing_radius: None,
                },
            ),
        }
    }
}

fn is_capsule(capsule: CollisionCapsule) -> bool {
    capsule.radius.is_finite()
        && capsule.half_height.is_finite()
        && capsule.radius >= 0.0
        && capsule.half_height >= 0.0
}
