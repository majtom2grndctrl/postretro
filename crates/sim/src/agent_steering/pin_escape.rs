// Pinned agents step clear: a living agent a non-crush mover yields to walks out
// of that mover's course, whatever its motion verb or knockback response, so a
// hold always ends. With nowhere to go it yields as a corpse does.
// See: context/lib/movement.md §6

use glam::Vec3;

use crate::collision::CollisionCapsule;
use crate::collision::moving::CombinedCollisionWorld;
use crate::kinematic_mover::{AgentMoverPair, find_mover_clear_point};
use crate::nav::distance_xz;
use crate::scripting_systems::health::is_quiescent;
use postretro_entities::components::agent::{AgentComponent, PinEscape};
use postretro_entities::{EntityId, EntityRegistry, Transform};
use postretro_foundation::GroundRef;

/// How far a pinned agent searches, as seconds of its own travel. Short of the
/// two seconds a mover may wait on it, with room left for the mover to finish.
const ESCAPE_REACH_SECONDS: f32 = 1.25;

/// Ticks an agent may spend stepping clear before it yields as a corpse, so a
/// crowd or a second mover in the way cannot hold the first one forever. At
/// 60 Hz that is 1.5 s: the search reaches 1.25 s of travel, so a walk that has
/// not arrived by then is being held, and the mover still yields well inside the
/// two seconds it may wait on a body.
const ESCAPE_TIMEOUT_TICKS: u32 = 90;

/// Arrival band around the clear point, in metres.
const ESCAPE_ARRIVAL_RADIUS: f32 = 0.1;

/// Answer this tick's yields: each living agent newly pinned gets a clear point
/// to walk to, or joins `corpse_yields` when it has none. Search runs on the pin
/// edge, so an agent already stepping clear costs a lookup. An agent that died
/// since the pin was recorded is a corpse now and takes no steering.
pub(super) fn plan_escapes(
    registry: &mut EntityRegistry,
    collision: &CombinedCollisionWorld<'_>,
    yields: &[AgentMoverPair],
    corpse_yields: &mut Vec<AgentMoverPair>,
) {
    for &(id, mover_id) in yields {
        if is_quiescent(registry, id) {
            continue;
        }
        let Ok(agent) = registry.get_component::<AgentComponent>(id) else {
            continue;
        };
        if agent.pin_escape.is_some() {
            continue;
        }
        let Ok(position) = registry.get_component::<Transform>(id).map(|t| t.position) else {
            continue;
        };
        let clear_point = find_mover_clear_point(
            registry,
            collision,
            mover_id,
            position,
            CollisionCapsule::new(agent.radius, agent.half_height()),
            agent.step_height,
            agent.slopes.cos_footing(),
            agent.move_speed * ESCAPE_REACH_SECONDS,
        );
        let Some((target, floor)) = clear_point else {
            corpse_yields.push((id, mover_id));
            continue;
        };
        // A spot on the pinning mover's own top is kept in that mover's frame,
        // read from the pose the search stood it on. A `reverse` mover is
        // already backing off, and any mover moves on once the agent leaves its
        // pin, carrying the agent with it either way.
        let deck_offset = if floor == GroundRef::Mover(mover_id) {
            collision
                .poses
                .pose(mover_id)
                .map(|pose| pose.transform.rotation.inverse() * (target - pose.transform.position))
        } else {
            None
        };
        let mut updated = agent.clone();
        updated.pin_escape = Some(PinEscape {
            mover_id,
            target,
            deck_offset,
            ticks_left: ESCAPE_TIMEOUT_TICKS,
        });
        // A latched `blocked` is no reason to stand under a mover. Replan from
        // wherever the walk ends.
        updated.blocked = false;
        updated.planned_destination = None;
        let _ = registry.set_component(id, updated);
    }
}

/// The mover and velocity that walk `agent` to its clear point this tick, or
/// `None` once the walk is over and authored motion resumes. A timed-out walk
/// joins `corpse_yields`. Ignores `control` and knockback scale on purpose: both
/// can be zero, and a hold must still end. The last step lands on the point
/// rather than past it, so a fast agent cannot overshoot the arrival band
/// back and forth.
///
/// A clear point on the pinning mover's own top is aimed at where that spot on
/// the deck stands now, not where it stood at the pin: the walk runs to it
/// whether the mover still holds, backs off or has moved on, since the search
/// checked that spot and no other on the deck. A body that lands off that deck
/// (knocked onto the floor or another mover) stops chasing it: the spot travels
/// the mover's course, so following it from outside would walk back into that
/// course. Airborne, it keeps the walk.
pub(super) fn escape_velocity(
    id: EntityId,
    agent: &mut AgentComponent,
    position: Vec3,
    collision: &CombinedCollisionWorld<'_>,
    corpse_yields: &mut Vec<AgentMoverPair>,
    dt: f32,
    ticks: u32,
) -> Option<(u32, Vec3)> {
    let escape = agent.pin_escape.as_mut()?;
    let off_the_deck = !matches!(agent.ground, GroundRef::Airborne)
        && agent.ground != GroundRef::Mover(escape.mover_id);
    if escape.deck_offset.is_some() && off_the_deck {
        agent.pin_escape = None;
        return None;
    }
    if let Some(offset) = escape.deck_offset
        && let Some(target) = deck_point_at_tick_start(collision, escape.mover_id, offset)
    {
        escape.target = target;
    }
    let remaining = escape.target - position;
    let distance = distance_xz(escape.target, position);
    if distance <= ESCAPE_ARRIVAL_RADIUS {
        agent.pin_escape = None;
        return None;
    }
    if escape.ticks_left == 0 {
        corpse_yields.push((id, escape.mover_id));
        agent.pin_escape = None;
        return None;
    }
    // Counted in elapsed ticks: a step spanning several spends them all.
    escape.ticks_left = escape.ticks_left.saturating_sub(ticks.max(1));
    // The base speed, not the activity's: a walk out of a mover's course is
    // engine safety, so a strolling activity never slows it into a crush.
    let speed = if dt > 0.0 {
        agent.move_speed.min(distance / dt)
    } else {
        agent.move_speed
    };
    let walk = Vec3::new(remaining.x, 0.0, remaining.z).normalize_or_zero() * speed;
    Some((escape.mover_id, walk))
}

/// Where the spot `offset` in `mover_id`'s frame stood as this tick began. The
/// agent's `position` is read before the carry moves it by this tick's mover
/// step, so its target is read in that same frame: the carry then moves both
/// together, and the walk is the deck-relative step alone. Mirrors the carry's
/// pivot, so a turning deck agrees with it too. An id lookup in the pose table,
/// so it allocates nothing.
fn deck_point_at_tick_start(
    collision: &CombinedCollisionWorld<'_>,
    mover_id: u32,
    offset: Vec3,
) -> Option<Vec3> {
    let pose = collision.poses.pose(mover_id)?;
    let start_rotation = pose.tick_rotation_delta.inverse() * pose.transform.rotation;
    Some(pose.transform.position - pose.tick_delta + start_rotation * offset)
}
