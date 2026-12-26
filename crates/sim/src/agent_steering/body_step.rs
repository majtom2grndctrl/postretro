// One agent's body moved through the world for its step: slope, spacing from
// players, the swept capsule, and the write-back every branch of steering shares.
// See: context/lib/movement.md §2 (Slopes), §6

use glam::Vec3;

use super::xz_length;
use crate::collision::moving::CombinedCollisionWorld;
use crate::movement::agent_motion::{
    AgentCapsule, AgentClimb, AgentMotion, SlideResult, collide_and_slide_in_parts, escape_slide,
    space_from_players, steering_held_on_slope,
};
use crate::movement::body_spacing::NearBodies;
use postretro_collision::EnvironmentView;
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::{EntityId, EntityRegistry, Transform};

/// The world one step moves through and the span it covers.
#[derive(Clone, Copy)]
pub(super) struct StepSpan<'a> {
    pub(super) collision: &'a CombinedCollisionWorld<'a>,
    pub(super) environment: EnvironmentView<'a>,
    /// Seconds the step covers: `ticks` ticks.
    pub(super) dt: f32,
    pub(super) ticks: u32,
}

/// What drives one step.
pub(super) struct Drive<'a> {
    /// The agent's own walk, before the slope takes its share.
    pub(super) steering: Vec3,
    /// Knockback's travel, which no slope slows.
    pub(super) knockback_travel: Vec3,
    /// The mover the agent is stepping clear of. It ignores players then:
    /// spacing must never hold it under a mover.
    pub(super) escaping: Option<u32>,
    pub(super) near_players: &'a NearBodies,
}

pub(super) struct Moved {
    pub(super) result: SlideResult,
    /// A player stood near enough to hold or shove the agent.
    pub(super) spaced: bool,
}

/// Move `agent` from `position` and store what the step leaves in it.
pub(super) fn move_body(
    agent: &mut AgentComponent,
    position: Vec3,
    drive: &Drive<'_>,
    span: StepSpan<'_>,
) -> Moved {
    let StepSpan {
        collision,
        environment,
        dt,
        ticks,
    } = span;
    let capsule = AgentCapsule::of(agent);
    let climb = AgentClimb {
        slopes: &agent.slopes,
        walk_speed: agent.move_speed,
    };
    let mut motion = AgentMotion {
        steering: drive.steering,
        thrown: drive.knockback_travel,
        shove: Vec3::ZERO,
        climb: Some(climb),
    };
    let mut lost_before_the_sweep = Vec3::ZERO;
    let mut held_before_the_sweep = false;
    let mut spaced = false;
    if drive.escaping.is_none() && !drive.near_players.as_slice().is_empty() {
        // Spacing judges the velocity the step will have, so the slope takes
        // its share first, and the sweep must not take it again.
        let held = steering_held_on_slope(
            collision,
            &capsule,
            climb,
            position,
            agent.ground,
            drive.steering,
        );
        let mut own = held.steering + drive.knockback_travel;
        if let Some(shove) = space_from_players(
            collision,
            &capsule,
            crate::body_spacing::agent_size(agent),
            position,
            agent.ground,
            &mut own,
            &mut agent.knockback_velocity,
            drive.near_players,
            dt,
        ) {
            spaced = true;
            lost_before_the_sweep = drive.steering - held.steering;
            held_before_the_sweep = held.on_unclimbable;
            motion = AgentMotion {
                steering: own - drive.knockback_travel,
                shove,
                climb: None,
                ..motion
            };
        }
    }
    let parts = sweep_parts(
        motion.steering + motion.thrown + motion.shove,
        agent.slopes.steepest_slip() * agent.move_speed,
        agent.radius,
        dt,
        ticks,
    );
    let vertical = agent.velocity.y;
    let mut result = match drive.escaping {
        Some(mover_id) => escape_slide(
            collision,
            &capsule,
            position,
            agent.ground,
            mover_id,
            &motion,
            vertical,
            &mut agent.knockback_velocity,
            environment,
            dt,
            parts,
        ),
        None => collide_and_slide_in_parts(
            collision,
            &capsule,
            position,
            agent.ground,
            &motion,
            vertical,
            &mut agent.knockback_velocity,
            environment,
            dt,
            parts,
        ),
    };
    result.lost_to_slope += lost_before_the_sweep;
    agent.velocity = result.velocity;
    agent.ground = result.ground;
    let on_unclimbable = result.on_unclimbable || held_before_the_sweep;
    if agent.on_unclimbable != on_unclimbable {
        // Its plan started from the other side of the slope's edge.
        agent.on_unclimbable = on_unclimbable;
        agent.planned_destination = None;
    }
    Moved { result, spaced }
}

/// Store a moved agent and where it ended, and report a step that ended inside
/// static geometry.
pub(super) fn write_back(
    registry: &mut EntityRegistry,
    collision: &CombinedCollisionWorld<'_>,
    id: EntityId,
    agent: AgentComponent,
    result: &SlideResult,
) {
    if let Some(overlap) = &result.overlap {
        crate::sim::report_static_overlap(collision.static_world, registry, id, overlap);
    }
    if let Ok(transform) = registry.get_component::<Transform>(id) {
        let mut t = *transform;
        t.position = result.position;
        let _ = registry.set_component(id, t);
    }
    let _ = registry.set_component(id, agent);
}

/// How many parts a step spanning `ticks` sweeps in: enough that no part
/// travels further horizontally than the capsule's radius, so stairs and
/// crests meet one step-up or snap per part, and never more than one a tick.
/// `slip` is the fastest the agent's slopes could carry it down, wherever in
/// the step it meets one. A body at rest, or an ordinary tick, sweeps once.
fn sweep_parts(velocity: Vec3, slip: f32, radius: f32, dt: f32, ticks: u32) -> u32 {
    if ticks <= 1 || radius <= 0.0 {
        return 1;
    }
    let travel = xz_length(velocity).max(slip) * dt;
    ((travel / radius).ceil() as u32).clamp(1, ticks)
}
