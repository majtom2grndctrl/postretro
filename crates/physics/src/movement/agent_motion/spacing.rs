// The navigation agent's side of body spacing: it stops short of players and
// gives way when one presses in.
// See: context/lib/movement.md §6 (Body spacing)

use glam::Vec3;

use super::{AgentCapsule, CombinedCollisionWorld};
use crate::movement::body_spacing::{BodyKind, NearBodies, SpacedBody, drop_blocked, space_motion};
use crate::movement::mover_carry::apply_mover_carry;
use crate::movement::shove_ledge::hold_shove_at_ledge;
use postretro_foundation::GroundRef;

/// Hold one step's `desired` velocity to spacing against `players`, read where
/// they stand after their own movement this tick. Drops the part of `desired`
/// and `knockback` that closes inside the distance, and returns the shove that
/// moves the agent out from a player pressing into it: motion for this step
/// only, for [`collide_and_slide_in_parts`](super::collide_and_slide_in_parts).
/// `None` when no player is near enough to matter.
#[allow(clippy::too_many_arguments)]
pub fn space_from_players(
    collision: &CombinedCollisionWorld<'_>,
    capsule: &AgentCapsule,
    position: Vec3,
    ground: GroundRef,
    desired: &mut Vec3,
    knockback: &mut Vec3,
    players: &NearBodies,
    dt: f32,
) -> Option<Vec3> {
    if players.as_slice().is_empty() {
        return None;
    }
    let shape = capsule.collision_shape();
    let agent = SpacedBody {
        // A player sharing the agent's mover has already ridden it this tick.
        centre: apply_mover_carry(position, ground, collision),
        radius: shape.radius,
        half_extent: shape.half_height + shape.radius,
        kind: BodyKind::Npc,
    };
    let motion = space_motion(&agent, *desired, players.as_slice(), dt)?;
    drop_blocked(knockback, *desired - motion.own);
    *desired = motion.own;
    Some(if ground.is_grounded() {
        hold_shove_at_ledge(
            collision,
            shape,
            agent.centre,
            *desired,
            motion.shove,
            dt,
            capsule.step_params(),
        )
    } else {
        motion.shove
    })
}
